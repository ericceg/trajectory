//! Indexed regional OSM graph. Edges retain the original OSM way id for
//! node-via turn restrictions. Search states include the incoming way.
use super::{
    gpx::{coord, required},
    model::*,
};
use anyhow::{bail, ensure, Result};
use quick_xml::{events::Event, Reader};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

const SNAP_METERS: f64 = 150.;

pub(super) fn diagnostics() -> bool {
    cfg!(debug_assertions) && std::env::var_os("TRAJECTORY_ROUTING_DEBUG").is_some()
}

type Tags = HashMap<String, String>;
fn tag<'a>(tags: &'a Tags, k: &str) -> &'a str {
    tags.get(k).map(String::as_str).unwrap_or("")
}
fn yes(v: &str) -> bool {
    matches!(
        v,
        "yes" | "true" | "1" | "permissive" | "designated" | "official"
    )
}
fn allowed(tags: &Tags, bike: bool, direction: Option<&str>, default: bool) -> bool {
    let keys = if bike {
        &["bicycle", "vehicle", "access"][..]
    } else {
        &["foot", "access"][..]
    };
    for key in keys {
        if let Some(dir) = direction {
            let specific = tag(tags, &format!("{key}:{dir}"));
            if !specific.is_empty() {
                return yes(specific);
            }
        }
        let value = tag(tags, key);
        if !value.is_empty() {
            return yes(value);
        }
    }
    default
}

#[derive(Clone, Copy)]
struct Edge {
    to: i64,
    way: i64,
    // Integer costs in hundredths of the edge length. Zero forbids passage.
    weights: [u16; 3],
    grade: u8,
}

impl Edge {
    fn cost(&self, profile: Profile, limit: u8) -> u16 {
        if profile == Profile::Hike && self.grade > limit {
            0
        } else {
            self.weights[profile as usize]
        }
    }
}

// Keep unknown SAC values separate from both ungraded ways and strolling.
// Visibility, surface and trail markings are not access permissions.
fn grade(t: &Tags) -> u8 {
    match tag(t, "sac_scale") {
        "" | "strolling" => 0,
        "hiking" => 1,
        "mountain_hiking" => 2,
        "demanding_mountain_hiking" => 3,
        "alpine_hiking" => 4,
        "demanding_alpine_hiking" => 5,
        "difficult_alpine_hiking" => 6,
        _ => u8::MAX,
    }
}
#[derive(Default)]
struct Node {
    xy: Coord,
    elevation: Option<f64>,
    blocked: [bool; 2],
    parent: i64,
    rank: u8,
    edges: Vec<Edge>,
}
impl Node {
    fn point(&self) -> Point {
        Point {
            xy: self.xy,
            elevation: self.elevation,
            ..Default::default()
        }
    }
}

// OSM represents sidewalks either as separate ways, or as attributes of
// a street. Attribute-only sidewalks follow the host geometry. Never invent a
// parallel line or make a crossing between ways that do not share a node.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Walking {
    Sidewalk,
    Path,
    WithSidewalk,
    Road,
}
fn walking(t: &Tags) -> Walking {
    let highway = tag(t, "highway");
    if matches!(
        tag(t, "footway"),
        "sidewalk" | "crossing" | "traffic_island"
    ) || matches!(highway, "sidewalk" | "crossing")
        || tag(t, "path") == "sidewalk"
    {
        Walking::Sidewalk
    } else if matches!(
        highway,
        "pedestrian" | "footway" | "path" | "steps" | "corridor"
    ) {
        Walking::Path
    } else if [
        "sidewalk",
        "sidewalk:both",
        "sidewalk:left",
        "sidewalk:right",
    ]
    .iter()
    .any(|key| matches!(tag(t, key), "both" | "left" | "right" | "yes" | "lane"))
    {
        Walking::WithSidewalk
    } else {
        Walking::Road
    }
}

fn weights(t: &Tags, reverse: bool) -> [u16; 3] {
    let hw = tag(t, "highway");
    if matches!(
        hw,
        "" | "motorway"
            | "motorway_link"
            | "construction"
            | "proposed"
            | "raceway"
            | "abandoned"
            | "platform"
            | "bus_guideway"
    ) || yes(tag(t, "area"))
        || yes(tag(t, "motorroad"))
    {
        return [0; 3];
    }
    let road = matches!(
        hw,
        "primary"
            | "primary_link"
            | "secondary"
            | "secondary_link"
            | "tertiary"
            | "tertiary_link"
            | "unclassified"
            | "residential"
            | "living_street"
            | "service"
            | "road"
            | "track"
    );
    let trail = matches!(hw, "track" | "path" | "bridleway");
    let paved = matches!(
        tag(t, "surface"),
        "asphalt" | "paved" | "concrete" | "paving_stones"
    );
    let major = matches!(
        hw,
        "primary" | "secondary" | "primary_link" | "secondary_link" | "trunk" | "trunk_link"
    );
    let walking = walking(t);
    let sidewalk = matches!(walking, Walking::WithSidewalk | Walking::Sidewalk);
    let direction = if reverse { "backward" } else { "forward" };
    let foot = allowed(
        t,
        false,
        Some(direction),
        road || sidewalk
            || matches!(
                hw,
                "footway" | "pedestrian" | "path" | "steps" | "bridleway" | "corridor"
            ),
    );
    let bike = allowed(
        t,
        true,
        Some(direction),
        road || matches!(hw, "cycleway" | "path"),
    ) && hw != "steps";
    let one_way = |key: &str, bicycle: bool| {
        let mut v = tag(t, key);
        if bicycle && v.is_empty() {
            if tag(t, "cycleway").starts_with("opposite") {
                return false;
            }
            v = tag(t, "oneway");
            if v.is_empty() && tag(t, "junction") == "roundabout" {
                v = "yes";
            }
        }
        (reverse && yes(v)) || (!reverse && v == "-1")
    };
    let mut w = [0; 3];
    if foot && !one_way("oneway:foot", false) {
        let difficulty = grade(t);
        if difficulty <= 6 {
            let base = if trail {
                100
            } else if major {
                230
            } else if road {
                145
            } else {
                110
            };
            w[1] = base + [0, 0, 5, 12, 28, 48, 75][difficulty as usize];
            if difficulty <= 1 {
                w[0] = if walking == Walking::Sidewalk {
                    100
                } else if walking == Walking::WithSidewalk {
                    108
                } else if tag(t, "sidewalk") == "separate" || tag(t, "sidewalk:both") == "separate"
                {
                    300
                } else if major {
                    210
                } else if hw == "steps" {
                    150
                } else if road && !trail {
                    155
                } else if trail && !paved {
                    112
                } else {
                    100
                };
            }
        }
    }
    if bike && grade(t) <= 3 && !one_way("oneway:bicycle", true) {
        w[2] = if hw == "cycleway" {
            100
        } else if (trail && !paved)
            || matches!(tag(t, "surface"), "sand" | "mud" | "gravel" | "unpaved")
        {
            210
        } else if major {
            175
        } else if tag(t, "cycleway") != "" {
            108
        } else {
            120
        };
    }
    w
}

// Index each physical segment once, including impassable segments for precise
// access errors. Directed traversal and costs stay in the adjacency lists.
struct Segment {
    a: i64,
    b: i64,
    way: i64,
    walking: Walking,
    grade: u8,
    allowed: [bool; 3],
}
#[derive(Default)]
struct Grid {
    segments: Vec<Segment>,
    cells: HashMap<(i32, i32), Vec<usize>>,
    long: Vec<usize>,
}
fn cell(value: f64) -> i32 {
    (value * 200.).floor() as i32
}
impl Grid {
    fn insert(&mut self, a: Coord, b: Coord, seg: Segment) {
        let key = self.segments.len();
        self.segments.push(seg);
        let (x, y) = (cell(a[0].min(b[0])), cell(a[1].min(b[1])));
        let (u, v) = (cell(a[0].max(b[0])), cell(a[1].max(b[1])));
        // Do not explode memory on an unusually long imported segment.
        if (u - x + 1) as i64 * (v - y + 1) as i64 > 128 {
            self.long.push(key);
            return;
        }
        for i in x..=u {
            for j in y..=v {
                self.cells.entry((i, j)).or_default().push(key);
            }
        }
    }
    fn query(&self, [[w, s], [e, n]]: [Coord; 2]) -> impl Iterator<Item = &Segment> {
        let mut keys = self.long.clone();
        for i in cell(w)..=cell(e) {
            for j in cell(s)..=cell(n) {
                if let Some(ids) = self.cells.get(&(i, j)) {
                    keys.extend_from_slice(ids);
                }
            }
        }
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter().map(|key| &self.segments[key])
    }
}

#[derive(serde::Serialize)]
pub struct Overlay {
    pub lines: Vec<(Coord, Coord, u8)>,
    pub truncated: bool,
}

struct Turn {
    from: i64,
    to: i64,
    only: bool,
    bike: bool,
}
#[derive(Default)]
pub struct Graph {
    nodes: HashMap<i64, Node>,
    turns: HashMap<i64, Vec<Turn>>,
    ways: HashSet<i64>,
    index: Grid,
    relations: HashSet<i64>,
    coverage: Vec<[Coord; 2]>,
}

#[derive(Clone, Copy, Default)]
struct Snap {
    a: i64,
    b: i64,
    way: i64,
    xy: Coord,
}

impl Graph {
    // Connectivity alone never permits travel. This union-find includes
    // blocked edges and lets us distinguish missing geometry from restrictions.
    fn component(&self, mut id: i64) -> i64 {
        while self.nodes[&id].parent != id {
            id = self.nodes[&id].parent;
        }
        id
    }

    fn link(&mut self, a: i64, b: i64) {
        let (mut a, mut b) = (self.component(a), self.component(b));
        if a == b {
            return;
        }
        if self.nodes[&a].rank < self.nodes[&b].rank {
            std::mem::swap(&mut a, &mut b);
        }
        if self.nodes[&a].rank == self.nodes[&b].rank {
            self.nodes.get_mut(&a).unwrap().rank += 1;
        }
        self.nodes.get_mut(&b).unwrap().parent = a;
    }

    #[cfg(test)]
    pub fn load(&mut self, bytes: &[u8]) -> Result<[Coord; 2]> {
        self.load_region(bytes, None, false)
    }

    pub fn load_region(
        &mut self,
        bytes: &[u8],
        requested: Option<[Coord; 2]>,
        validating: bool,
    ) -> Result<[Coord; 2]> {
        let mut xml = Reader::from_reader(bytes);
        xml.config_mut().expand_empty_elements = true;
        let mut inside = false;
        let mut complete = false;
        let mut osm_snapshot = false;
        let mut id = 0;
        let mut xy = [0.; 2];
        let mut tags = Tags::new();
        let mut refs = Vec::new();
        let mut members = HashMap::new();
        let mut nodes = 0usize;
        let mut ways = 0usize;
        let mut missing = 0usize;
        let mut blocked = 0usize;
        let mut edges = [0usize; 3];
        let mut overlap = 0usize;
        let mut bounds = [[180.0f64, 90.], [-180., -90.]];
        loop {
            match xml.read_event()? {
                Event::Start(e) => match e.local_name().as_ref() {
                    b"osm" => inside = true,
                    b"meta" if inside => osm_snapshot = required(&e, b"osm_base").is_ok(),
                    b"remark" => {
                        bail!("OpenStreetMap returned an incomplete region. Try a smaller area.")
                    }
                    b"node" | b"way" | b"relation" => {
                        ensure!(inside, "Expected OpenStreetMap XML.");
                        id = required(&e, b"id")?.parse()?;
                        if e.local_name().as_ref() == b"node" {
                            xy = coord(&e)?;
                        }
                        refs.clear();
                        tags.clear();
                        members.clear();
                    }
                    b"nd" => refs.push(required(&e, b"ref")?.parse::<i64>()?),
                    b"tag" => {
                        tags.insert(required(&e, b"k")?, required(&e, b"v")?);
                    }
                    b"member" => {
                        let role = required(&e, b"role")?;
                        if role != "via" || required(&e, b"type")? == "node" {
                            members.insert(role, required(&e, b"ref")?.parse::<i64>()?);
                        }
                    }
                    _ => {}
                },
                Event::End(e) => match e.local_name().as_ref() {
                    b"osm" => {
                        complete = true;
                        inside = false;
                    }
                    b"node" => {
                        nodes += 1;
                        // Sources load newest first. Keep newer geometry and access rules in overlaps.
                        if self.nodes.contains_key(&id) {
                            continue;
                        }
                        let barrier = tag(&tags, "barrier");
                        let pass = !matches!(
                            barrier,
                            "wall" | "fence" | "block" | "retaining_wall" | "jersey_barrier"
                        ) && !yes(tag(&tags, "locked"));
                        let node = self.nodes.entry(id).or_default();
                        node.xy = xy;
                        node.parent = id;
                        node.elevation = tag(&tags, "ele")
                            .parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite());
                        node.blocked = [
                            !allowed(&tags, false, None, pass),
                            !allowed(
                                &tags,
                                true,
                                None,
                                pass && !matches!(barrier, "stile" | "turnstile" | "kissing_gate"),
                            ),
                        ];
                    }
                    b"way" => {
                        if tag(&tags, "highway").is_empty() {
                            continue;
                        }
                        ways += 1;
                        if !self.ways.insert(id) {
                            overlap += 1;
                            continue;
                        }
                        // A plaza outline is neither a road nor a prohibited path.
                        if yes(tag(&tags, "area")) {
                            continue;
                        }
                        let dirs = [weights(&tags, false), weights(&tags, true)];
                        let walking = walking(&tags);
                        let grade = grade(&tags);
                        for pair in refs.windows(2) {
                            let (Some(a), Some(b)) =
                                (self.nodes.get(&pair[0]), self.nodes.get(&pair[1]))
                            else {
                                missing += 1;
                                continue;
                            };
                            if pair[0] == pair[1] || a.xy == b.xy {
                                continue;
                            }
                            let mut w = dirs;
                            for side in &mut w {
                                if a.blocked[0] || b.blocked[0] {
                                    side[0] = 0;
                                    side[1] = 0;
                                }
                                if a.blocked[1] || b.blocked[1] {
                                    side[2] = 0;
                                }
                            }
                            self.index.insert(
                                a.xy,
                                b.xy,
                                Segment {
                                    a: pair[0],
                                    b: pair[1],
                                    way: id,
                                    walking,
                                    grade,
                                    allowed: std::array::from_fn(|i| w[0][i] > 0 || w[1][i] > 0),
                                },
                            );
                            let ends = [a.xy, b.xy];
                            self.link(pair[0], pair[1]);
                            if w == [[0; 3]; 2] {
                                blocked += 1;
                                continue;
                            }
                            for c in ends {
                                for i in 0..2 {
                                    bounds[0][i] = bounds[0][i].min(c[i]);
                                    bounds[1][i] = bounds[1][i].max(c[i]);
                                }
                            }
                            for i in 0..2 {
                                let outgoing = &mut self.nodes.get_mut(&pair[i]).unwrap().edges;
                                let to = pair[1 - i];
                                if w[i] != [0; 3]
                                    && !outgoing.iter().any(|e| e.to == to && e.way == id)
                                {
                                    for (total, weight) in edges.iter_mut().zip(w[i]) {
                                        *total += usize::from(weight != 0);
                                    }
                                    outgoing.push(Edge {
                                        to,
                                        way: id,
                                        weights: w[i],
                                        grade,
                                    });
                                }
                            }
                        }
                    }
                    b"relation"
                        if tag(&tags, "type") == "restriction" && self.relations.insert(id) =>
                    {
                        if let (Some(&from), Some(&via), Some(&to)) =
                            (members.get("from"), members.get("via"), members.get("to"))
                        {
                            for bike in [true, false] {
                                let key = if bike { "bicycle" } else { "foot" };
                                if tag(&tags, "except").split(';').any(|v| v.trim() == key) {
                                    continue;
                                }
                                let mut rule = tag(&tags, &format!("restriction:{key}"));
                                if rule.is_empty() && bike {
                                    rule = tag(&tags, "restriction");
                                }
                                if rule.starts_with("no_") || rule.starts_with("only_") {
                                    self.turns.entry(via).or_default().push(Turn {
                                        from,
                                        to,
                                        bike,
                                        only: rule.starts_with("only_"),
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                },
                Event::DocType(_) => bail!("Unsupported OSM document type."),
                Event::Eof => break,
                _ => {}
            }
        }
        if diagnostics() {
            eprintln!("Routing: requested {requested:?}, geometry {bounds:?}, {nodes} nodes, {ways} highway ways, {overlap} duplicates, {missing} missing references, {blocked} excluded segments, directed edges [walk, hike, cycle] {edges:?}");
        }
        ensure!(
            !validating || requested.is_none() || missing == 0,
            "Incomplete routing download. Some road nodes are missing. Retry or choose a smaller area."
        );
        // Empty high-altitude or sea sections in a valid server snapshot are
        // still complete. A truncated response or a remark is never committed.
        if let Some(area) = requested
            .filter(|_| osm_snapshot && complete && !inside && !edges.iter().any(|&n| n > 0))
        {
            self.coverage.push(area);
            return Ok(area);
        }
        ensure!(
            complete && !inside && (edges.iter().any(|&n| n > 0) || overlap > 0),
            "No routable ways found. Choose an uncompressed .osm XML extract with nodes and ways."
        );
        if let Some(area) = requested.or_else(|| (bounds[0][0] <= bounds[1][0]).then_some(bounds)) {
            self.coverage.push(area);
        }
        Ok(bounds)
    }

    pub fn overlay(&self, bounds: [Coord; 2]) -> Result<Overlay> {
        let [[w, s], [e, n]] = bounds;
        ensure!(
            valid([w, s]) && valid([e, n]) && e >= w && n >= s,
            "Invalid viewport."
        );
        let mut lines = vec![];
        if e - w > 3. || n - s > 2. {
            return Ok(Overlay {
                lines,
                truncated: true,
            });
        }
        for seg in self.index.query(bounds) {
            if !seg.allowed.contains(&true) {
                continue;
            }
            let (a, b) = (self.nodes[&seg.a].xy, self.nodes[&seg.b].xy);
            if a[0].min(b[0]) > e || a[0].max(b[0]) < w || a[1].min(b[1]) > n || a[1].max(b[1]) < s
            {
                continue;
            }
            if lines.len() == 18000 {
                return Ok(Overlay {
                    lines,
                    truncated: true,
                });
            }
            let style = if seg.grade >= 4 {
                2
            } else if matches!(seg.walking, Walking::Sidewalk | Walking::Path) {
                1
            } else {
                0
            };
            lines.push((a, b, style));
        }
        Ok(Overlay {
            lines,
            truncated: false,
        })
    }

    fn candidates(
        &self,
        xy: Coord,
        profile: Profile,
        limit: u8,
        endpoint: &str,
    ) -> Result<Vec<(f64, Snap)>> {
        let debug = diagnostics();
        if debug {
            eprintln!("Routing: {endpoint} click [lng, lat] {xy:?} {profile:?}");
        }
        ensure!(valid(xy), "{endpoint} is outside the map.");
        ensure!(
            !self.coverage.is_empty(),
            "{endpoint} has no routing data. Download an area or import local OSM data."
        );
        let inside = self
            .coverage
            .iter()
            .any(|[lo, hi]| (0..2).all(|i| (lo[i]..=hi[i]).contains(&xy[i])));
        let mut nearest = (f64::INFINITY, 0);
        let mut restricted = f64::INFINITY;
        let mut harder = (f64::INFINITY, 0);
        let mut distant = 0;
        // A street, driveway, crossing and two sidewalks can be a few metres
        // apart. Keep alternatives on nearby ways for ambiguous pedestrian
        // clicks. A point on a mapped pedestrian path stays on that path.
        let mut hits = Vec::new();
        let scale = xy[1].to_radians().cos().max(0.001);
        let radius = SNAP_METERS / 111_190.;
        let nearby = |a: Coord, b: Coord| {
            xy[1] >= a[1].min(b[1]) - radius
                && xy[1] <= a[1].max(b[1]) + radius
                && xy[0] >= a[0].min(b[0]) - radius / scale
                && xy[0] <= a[0].max(b[0]) + radius / scale
        };
        let project = |a: Coord, b: Coord| {
            let dx = (b[0] - a[0]) * scale;
            let dy = b[1] - a[1];
            let t = (((xy[0] - a[0]) * scale * dx + (xy[1] - a[1]) * dy) / (dx * dx + dy * dy))
                .clamp(0., 1.);
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + dy * t];
            (p, distance(p, xy))
        };
        let bounds = [
            [xy[0] - radius / scale, xy[1] - radius],
            [xy[0] + radius / scale, xy[1] + radius],
        ];
        for edge in self.index.query(bounds) {
            let (a, b) = (self.nodes[&edge.a].xy, self.nodes[&edge.b].xy);
            if !nearby(a, b) {
                continue;
            }
            let (p, d) = project(a, b);
            if !edge.allowed[profile as usize] {
                restricted = restricted.min(d);
                continue;
            }
            if profile == Profile::Hike && edge.grade > limit {
                if d < harder.0 || (d == harder.0 && edge.grade < harder.1) {
                    harder = (d, edge.grade);
                }
                continue;
            }
            if d < nearest.0 {
                nearest = (d, edge.way);
            }
            if d > SNAP_METERS {
                distant += 1;
                continue;
            }
            // A waypoint already on the network must stay there on subsequent
            // edits. Apply sidewalk preference only to ambiguous off-way clicks.
            let penalty = if profile == Profile::Foot && d > 0.01 {
                match edge.walking {
                    Walking::Sidewalk => 0.,
                    Walking::Path => {
                        if d < 1. {
                            0.
                        } else {
                            2.
                        }
                    }
                    Walking::WithSidewalk => 5.,
                    Walking::Road => 10.,
                }
            } else {
                0.
            };
            hits.push((
                d + penalty,
                d,
                Snap {
                    a: edge.a,
                    b: edge.b,
                    way: edge.way,
                    xy: p,
                },
            ));
        }
        hits.sort_by(|(a, da, x), (b, db, y)| {
            a.total_cmp(b)
                .then(da.total_cmp(db))
                .then(x.way.cmp(&y.way))
                .then(x.a.cmp(&y.a))
        });
        // Do not slide a deliberate click on an excluded trail onto a
        // parallel way. At a shared junction the permitted side remains usable.
        let cutoff = if hits.is_empty() { SNAP_METERS } else { 12. };
        if harder.0 <= cutoff && harder.0 + 0.05 < nearest.0 && harder.0 <= restricted + 0.05 {
            bail!("{endpoint} requires T{} on this trail. Review hiking difficulty or choose another trail.",harder.1);
        }
        if restricted <= cutoff
            && restricted + 0.05 < nearest.0
            && (inside || !hits.is_empty() || restricted < 1.)
        {
            bail!("{endpoint} has no accessible way at the selected path. Access, a barrier or this profile prohibits it.");
        }
        if debug {
            eprintln!("Routing: {endpoint} inside={inside}, nearest eligible way {} at {:.2} m, {} hits, nearest prohibited {restricted:.1} m, {distant} beyond radius", nearest.1, nearest.0, hits.len());
        }
        let Some((best, d, _)) = hits.first().copied() else {
            if !inside {
                bail!("{endpoint} is outside saved routing coverage. Add an area here or move the point inside a saved area.");
            }
            if restricted <= SNAP_METERS {
                bail!("{endpoint} has no accessible way within 150 m for this profile. Check access or move to a permitted path.");
            }
            bail!("{endpoint} has no mapped path within 150 m. Move the point closer to a road or trail.");
        };
        if debug {
            eprintln!(
                "Routing: selected {endpoint} on way {} at {d:.2} m",
                hits[0].2.way
            );
        }
        let mut selected = vec![];
        for (score, _, candidate) in hits {
            if score > best + 12. {
                break;
            }
            if selected.iter().any(|(_, s): &(f64, Snap)| {
                s.way == candidate.way || distance(s.xy, candidate.xy) < 0.01
            }) {
                continue;
            }
            selected.push((score, candidate));
            if profile != Profile::Foot || d < 1.0 || selected.len() == 4 {
                break;
            }
        }
        Ok(selected)
    }

    #[cfg(test)]
    pub fn start(&self, xy: Coord, profile: Profile) -> Result<Coord> {
        self.start_with_limit(xy, profile, 3)
    }
    pub fn start_with_limit(&self, xy: Coord, profile: Profile, limit: u8) -> Result<Coord> {
        ensure!(limit <= 6, "Invalid hiking difficulty.");
        Ok(self.candidates(xy, profile, limit, "Start")?[0].1.xy)
    }

    #[cfg(test)]
    pub fn route(&self, a: Coord, b: Coord, profile: Profile) -> Result<Vec<Point>> {
        self.route_with_limit(a, b, profile, 3)
    }
    pub fn route_with_limit(
        &self,
        a: Coord,
        b: Coord,
        profile: Profile,
        limit: u8,
    ) -> Result<Vec<Point>> {
        ensure!(limit <= 6, "Invalid hiking difficulty.");
        let starts = self.candidates(a, profile, limit, "Start")?;
        let finishes = self.candidates(b, profile, limit, "Destination")?;
        ensure!(
            distance(starts[0].1.xy, finishes[0].1.xy) > 0.01,
            "Both points snap to the same location."
        );
        let mut pairs = vec![];
        for (s, start) in &starts {
            for (f, finish) in &finishes {
                pairs.push((s + f, *start, *finish));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut connected = false;
        for (_, start, finish) in pairs {
            if self.component(start.a) != self.component(finish.a) {
                continue;
            }
            connected = true;
            if distance(start.xy, finish.xy) > 0.01 {
                if let Some(line) = self.search(start, finish, profile, limit) {
                    return Ok(line);
                }
            }
        }
        if diagnostics() {
            eprintln!("Routing: both endpoints snapped but no permitted connection was found");
        }
        ensure!(connected,"Start and destination are disconnected in the saved geometry. Check for gaps in coverage or trails that cross without a junction.");
        let (start, finish) = (starts[0].1, finishes[0].1);
        if profile == Profile::Hike {
            // Only report a higher requirement if a real, legal path exists
            // between these same snaps. Never return it without an opt-in.
            for level in limit + 1..=6 {
                if self.search(start, finish, profile, level).is_some() {
                    bail!("This connection requires T{level}. Review hiking difficulty or choose another trail.");
                }
            }
        }
        if self.search(finish, start, profile, limit).is_some() {
            bail!("The mapped connection is only available in reverse. Check one-way and turn restrictions.");
        }
        bail!("These paths are disconnected for this profile by access limits, a barrier or directional restrictions. Choose a permitted connection.")
    }

    fn search(&self, start: Snap, finish: Snap, profile: Profile, limit: u8) -> Option<Vec<Point>> {
        let cost = |a, b, w: u16| (distance(a, b) * w as f64).round() as u64;
        let weight = |u, v, way| {
            self.nodes[&u]
                .edges
                .iter()
                .find(|e| e.to == v && e.way == way)
                .map(|e| e.cost(profile, limit))
                .unwrap_or(0)
        };
        let mut queue = BinaryHeap::new();
        let mut costs = HashMap::new();
        let mut previous = HashMap::new();
        let mut best = u64::MAX;
        let mut end = None;
        for (u, v) in [(start.a, start.b), (start.b, start.a)] {
            let w = weight(u, v, start.way);
            let at_node = distance(start.xy, self.nodes[&v].xy) < 0.01;
            if w == 0 && !at_node {
                continue;
            }
            let key = (v, if at_node { None } else { Some(start.way) });
            let g = cost(start.xy, self.nodes[&v].xy, w);
            costs.insert(key, g);
            queue.push(Reverse((g, g, key)));
            if w > 0
                && finish.way == start.way
                && [finish.a, finish.b].contains(&u)
                && [finish.a, finish.b].contains(&v)
                && distance(self.nodes[&u].xy, finish.xy) >= distance(self.nodes[&u].xy, start.xy)
            {
                best = cost(start.xy, finish.xy, w);
            }
        }
        while let Some(Reverse((f, g, key))) = queue.pop() {
            if f >= best {
                break;
            }
            if costs[&key] < g {
                continue;
            }
            let (at, incoming) = key;
            let node = &self.nodes[&at];
            let permitted = |way| {
                !self.turns.get(&at).is_some_and(|turns| {
                    turns.iter().any(|t| {
                        t.bike == (profile == Profile::Bike)
                            && Some(t.from) == incoming
                            && (way == t.to) != t.only
                    })
                })
            };
            if at == finish.a || at == finish.b {
                let other = if at == finish.a { finish.b } else { finish.a };
                let w = weight(at, other, finish.way);
                let total = g + cost(node.xy, finish.xy, w);
                if total < best
                    && ((w > 0 && permitted(finish.way)) || distance(node.xy, finish.xy) < 0.01)
                {
                    best = total;
                    end = Some(key);
                }
            }
            for edge in &node.edges {
                let w = edge.cost(profile, limit);
                if w == 0 || !permitted(edge.way) {
                    continue;
                }
                let next = (edge.to, Some(edge.way));
                let xy = self.nodes[&edge.to].xy;
                let candidate = g + cost(node.xy, xy, w);
                if candidate < *costs.get(&next).unwrap_or(&u64::MAX) {
                    previous.insert(next, key);
                    costs.insert(next, candidate);
                    queue.push(Reverse((
                        candidate + cost(xy, finish.xy, 100),
                        candidate,
                        next,
                    )));
                }
            }
        }
        if best == u64::MAX {
            return None;
        }
        let mut line = vec![Point::new(finish.xy)];
        while let Some(key) = end {
            line.push(self.nodes[&key.0].point());
            end = previous.get(&key).copied();
        }
        line.push(Point::new(start.xy));
        line.reverse();
        line.dedup_by(|p, q| {
            if distance(p.xy, q.xy) < 0.001 {
                q.elevation = q.elevation.or(p.elevation);
                true
            } else {
                false
            }
        });
        Some(line)
    }
}
