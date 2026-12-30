//! Logical areas reference immutable local XML files. A section becomes visible
//! only after validation and atomic publication of its owner's manifest.
use super::*;
use anyhow::bail;
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum AreaAction {
    Preview { bounds: Bounds },
    Create { bounds: Bounds, name: String },
    Step { id: String },
}

#[derive(Serialize)]
pub struct Removal {
    pub regions: Vec<Region>,
    pub failed: Vec<String>,
}

fn numeric(id: &str) -> bool {
    !id.is_empty() && id.len() <= 24 && id.bytes().all(|c| c.is_ascii_digit())
}

fn unique() -> Result<String> {
    Ok(chrono::Utc::now()
        .timestamp_nanos_opt()
        .context("Clock error")?
        .to_string())
}

fn contains(outer: Bounds, inner: Bounds) -> bool {
    (0..2).all(|i| outer[0][i] <= inner[0][i] && outer[1][i] >= inner[1][i])
}

// Clip existing downloads to a planned cell. Reuse a mosaic only if it
// covers the whole cell. A partial overlap keeps one bounded request instead
// of sending many narrow strips to the server. Imports have no such guarantee.
fn reuse(bounds: Bounds, saved: &[&Section], budget: usize) -> Vec<Section> {
    let missing = || {
        vec![Section {
            bounds,
            source: None,
            bytes: 0,
        }]
    };
    if let Some(s) = saved.iter().find(|s| contains(s.bounds, bounds)) {
        return vec![Section {
            bounds,
            ..(*s).clone()
        }];
    }
    let mut pending = vec![bounds];
    let mut clips = Vec::new();
    for s in saved {
        let [[a, b], [c, d]] = s.bounds;
        if c <= bounds[0][0] || d <= bounds[0][1] || a >= bounds[1][0] || b >= bounds[1][1] {
            continue;
        }
        let mut next = Vec::new();
        for cell @ [[w, south], [e, n]] in pending {
            let (left, right, low, high) = (w.max(a), e.min(c), south.max(b), n.min(d));
            if left >= right || low >= high {
                next.push(cell);
                continue;
            }
            clips.push(Section {
                bounds: [[left, low], [right, high]],
                ..(*s).clone()
            });
            for rest in [
                [[w, south], [left, n]],
                [[right, south], [e, n]],
                [[left, south], [right, low]],
                [[left, high], [right, n]],
            ] {
                if rest[0][0] < rest[1][0] && rest[0][1] < rest[1][1] {
                    next.push(rest);
                }
            }
            if clips.len() + next.len() > budget {
                return missing();
            }
        }
        if next.is_empty() {
            return clips;
        }
        pending = next;
    }
    missing()
}

// Every border is computed once at Overpass coordinate precision. Sharing
// edges plus complete way membership keeps adjacent cells connected.
fn split([[w, s], [e, n]]: Bounds) -> Result<Vec<Bounds>> {
    ensure!(
        valid([w, s]) && valid([e, n]) && s >= -85. && n <= 85. && w < e && s < n,
        "Draw inside the map, on one side of the date line."
    );
    let width = (e - w) * 111.2 * ((s + n) * 0.5).to_radians().cos();
    let height = (n - s) * 111.2;
    ensure!(
        width >= 0.1 && height >= 0.1,
        "Each side must be at least 100 m."
    );
    ensure!(
        width <= 60.001 && height <= 60.001 && width * height <= 2600.1,
        "Choose up to 60 km per side and 2,600 km² in total."
    );
    let ticks = |lo: f64, hi: f64, km: f64| {
        let count = ((km - 0.001) / 10.).ceil() as usize;
        (0..=count)
            .map(|i| ((lo + (hi - lo) * (i as f64) / (count as f64)) * 1e6).round() / 1e6)
            .collect::<Vec<_>>()
    };
    let xs = ticks(w, e, width);
    let ys = ticks(s, n, height);
    let mut cells = Vec::new();
    for lat in ys.windows(2) {
        for lon in xs.windows(2) {
            cells.push([[lon[0], lat[0]], [lon[1], lat[1]]]);
        }
    }
    Ok(cells)
}

#[derive(Serialize, Deserialize, Default)]
struct Usage {
    #[serde(default)]
    resume_after: i64,
    since: i64,
    requests: u32,
    bytes: u64,
}

const SHARED: &str = "https://overpass-api.de/api/interpreter";
const SECTION_LIMIT: u64 = 48 * 1024 * 1024;

impl Router {
    pub(super) fn fetch(&self, [[west, south], [east, north]]: Bounds) -> Result<Vec<u8>> {
        // A manifest from an external disk must obey the same request bounds
        // as one produced by the in-app selection tool.
        ensure!(
            valid([west, south])
                && valid([east, north])
                && west < east
                && south < north
                && (north - south) * 111.2 <= 10.01
                && (east - west) * 111.2 * ((north + south) * 0.5).to_radians().cos() <= 10.75,
            "Invalid download section. Draw the area again."
        );
        let mut gate = self
            .download
            .try_lock()
            .map_err(|_| anyhow::anyhow!("A section is already downloading."))?;
        let url = std::env::var("TRAJECTORY_OVERPASS_URL").unwrap_or_else(|_| SHARED.into());
        ensure!(url.starts_with("https://"), "Overpass requires HTTPS.");
        let shared = url.contains("overpass-api.de");
        self.ensure_writable()?;
        fs::create_dir_all(&self.usage_dir)?;
        let log = self.usage_dir.join("overpass-usage.json");
        let mut usage = if shared && log.exists() {
            serde_json::from_slice::<Usage>(&fs::read(&log)?)?
        } else {
            Usage::default()
        };
        let save = |u: &Usage| -> Result<()> {
            if shared {
                let mut f = tempfile::NamedTempFile::new_in(&self.usage_dir)?;
                serde_json::to_writer(&mut f, u)?;
                f.persist(&log)?;
            }
            Ok(())
        };
        if shared {
            let now = chrono::Utc::now().timestamp();
            if now.saturating_sub(usage.since) >= 86400 {
                usage = Usage {
                    since: now,
                    ..Default::default()
                };
            }
            ensure!(
                now >= usage.resume_after,
                "Overpass asked us to pause. Resume in {} seconds.",
                usage.resume_after - now
            );
            ensure!(usage.requests < 36 && usage.bytes < 256*1024*1024,"Daily public download limit reached. Resume tomorrow, use your own Overpass server or import XML.");
        }
        if let Some(next) = *gate {
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        usage.requests += 1;
        save(&usage)?;
        let query=format!("[out:xml][timeout:40];way[highway]({south:.6},{west:.6},{north:.6},{east:.6})->.w;(.w;node(w.w);rel(bw.w)[type=restriction];);out body;");
        let result = client()
            .get(url.as_str())
            .query("data", &query)
            .call()
            .and_then(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(SECTION_LIMIT)
                    .read_to_vec()
            });
        *gate = Some(Instant::now() + Duration::from_secs(if shared { 15 } else { 1 }));
        let bytes = match result {
            Err(ureq::Error::StatusCode(429)) => {
                usage.resume_after = chrono::Utc::now().timestamp() + 60;
                save(&usage)?;
                *gate = Some(Instant::now() + Duration::from_secs(60));
                bail!("Overpass is rate limiting requests. Wait at least a minute before resuming.")
            }
            res => res.context(
                "Overpass download failed. Resume later or use a smaller area (48 MiB per section)",
            )?,
        };
        usage.bytes += bytes.len() as u64;
        save(&usage)?;
        Ok(bytes)
    }

    pub(super) fn descriptor(&self, region: &Region) -> PathBuf {
        let dir = if region.grouped {
            self.dir.join("areas")
        } else {
            self.dir.clone()
        };
        dir.join(format!("{}.json", region.id))
    }

    pub(super) fn list(&self) -> Result<Vec<Region>> {
        self.ready()?;
        let mut regions = vec![];
        for grouped in [false, true] {
            let dir = if grouped {
                self.dir.join("areas")
            } else {
                self.dir.clone()
            };
            if !dir.try_exists()? || !fs::symlink_metadata(&dir)?.is_dir() {
                continue;
            }
            for file in fs::read_dir(dir)? {
                let path = file?.path();
                if path.extension().is_none_or(|ext| ext != "json")
                    || !fs::symlink_metadata(&path)?.is_file()
                {
                    continue;
                }
                let id = path.file_stem().unwrap().to_string_lossy();
                if !numeric(&id) || (!grouped && !path.with_extension("osm").is_file()) {
                    continue;
                }
                if fs::metadata(&path)?.len() > 1024 * 1024 {
                    continue;
                }
                let bytes = fs::read(&path)?;
                let Ok(mut r) = serde_json::from_slice::<Region>(&bytes) else {
                    continue;
                };
                if r.id != id
                    || r.name.is_empty()
                    || !r.bounds.iter().copied().all(valid)
                    || (grouped
                        && (r.requested_bounds.is_none() || !(1..=36).contains(&r.sections.len())))
                    || (!grouped && !r.sections.is_empty())
                {
                    continue;
                }
                r.descriptor_bytes = bytes.len() as u64;
                r.grouped = grouped;
                r.id = id.into_owned();
                if !grouped {
                    r.requested_bounds = r.requested_bounds.or_else(|| legacy_bounds(&r.name));
                    r.sections = vec![Section {
                        bounds: r.requested_bounds.unwrap_or(r.bounds),
                        source: Some(r.id.clone()),
                        bytes: 0,
                    }];
                }
                ensure!(
                    (1..=36).contains(&r.sections.len()),
                    "Invalid section count."
                );
                if r.sections.iter().any(|s| {
                    s.source.as_ref().is_some_and(|id| !numeric(id))
                        || !s.bounds.iter().copied().all(valid)
                }) {
                    continue;
                }
                for part in &mut r.sections {
                    if let Some(source) = &part.source {
                        ensure!(numeric(source), "Invalid local section ID.");
                        let path = self.dir.join(format!("{source}.osm"));
                        match fs::symlink_metadata(&path) {
                            Ok(meta)
                                if meta.is_file() && (!grouped || meta.len() == part.bytes) =>
                            {
                                part.bytes = meta.len()
                            }
                            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                                return Err(e.into())
                            }
                            _ => {
                                part.source = None;
                                part.bytes = 0;
                            }
                        }
                    }
                }
                if grouped || r.sections[0].source.is_some() {
                    regions.push(r);
                }
            }
        }
        regions.sort_by(|a, b| b.id.cmp(&a.id));
        ensure!(
            !regions.windows(2).any(|p| p[0].id == p[1].id),
            "Duplicate saved area IDs."
        );
        Ok(regions)
    }

    pub(super) fn sources(&self) -> Result<Vec<Source>> {
        let mut by_file = BTreeMap::new();
        for area in self.list()? {
            for section in area.sections {
                if let Some(id) = section.source {
                    let value = by_file.entry(id.clone()).or_insert_with(|| Source {
                        id: id.clone(),
                        requested: None,
                        size: section.bytes,
                        modified: fs::metadata(self.dir.join(format!("{id}.osm")))
                            .and_then(|m| m.modified())
                            .ok(),
                    });
                    if area.requested_bounds.is_some() {
                        value.requested = Some(match value.requested {
                            Some([[w, s], [e, n]]) => {
                                let [[a, b], [c, d]] = section.bounds;
                                [[a.min(w), b.min(s)], [c.max(e), d.max(n)]]
                            }
                            None => section.bounds,
                        });
                    }
                }
            }
        }
        Ok(by_file.into_values().rev().collect())
    }

    fn publish(&self, area: &mut Region, create: bool) -> Result<()> {
        let path = self.descriptor(area);
        let parent = path.parent().unwrap();
        self.ensure_writable()?;
        self.area_dir()?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        let bytes = serde_json::to_vec(area)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if create {
            tmp.persist_noclobber(path)?;
        } else {
            tmp.persist(path)?;
        }
        area.descriptor_bytes = bytes.len() as u64;
        *self.graph.lock().unwrap() = None;
        Ok(())
    }

    fn plan(&self, bounds: Bounds, name: String) -> Result<Region> {
        let cells = split(bounds)?;
        let existing = self.list()?;
        let saved = existing
            .iter()
            .filter(|r| r.requested_bounds.is_some())
            .flat_map(|r| &r.sections)
            .filter(|s| s.source.is_some())
            .collect::<Vec<_>>();
        let mut sections = Vec::new();
        let mut extra = 36 - cells.len();
        for bounds in cells {
            let planned = reuse(bounds, &saved, extra + 1);
            extra -= planned.len() - 1;
            sections.extend(planned);
        }
        Ok(Region {
            id: unique()?,
            name,
            bounds,
            requested_bounds: Some(bounds),
            sections,
            descriptor_bytes: 0,
            grouped: true,
        })
    }

    pub fn area(&self, request: AreaAction) -> Result<Region> {
        self.ensure_writable()?;
        let guard = self.files.lock().unwrap();
        match request {
            AreaAction::Preview { bounds } => self.plan(bounds, String::new()),
            AreaAction::Create { bounds, name } => {
                let name = name.trim();
                ensure!(
                    !name.is_empty()
                        && name.chars().count() <= 80
                        && !name.chars().any(char::is_control),
                    "Enter an area name up to 80 characters."
                );
                let mut area = self.plan(bounds, name.into())?;
                self.publish(&mut area, true)?;
                Ok(area)
            }
            AreaAction::Step { id } => {
                let mut area = self.group(&id)?;
                let Some(index) = area.sections.iter().position(|p| p.source.is_none()) else {
                    return Ok(area);
                };
                let bounds = area.sections[index].bounds;
                if let Some(part) = self
                    .list()?
                    .iter()
                    .filter(|r| r.requested_bounds.is_some())
                    .flat_map(|r| &r.sections)
                    .find(|p| p.source.is_some() && contains(p.bounds, bounds))
                {
                    area.sections[index] = Section {
                        bounds,
                        ..part.clone()
                    };
                    self.publish(&mut area, false)?;
                    return Ok(area);
                }
                drop(guard);
                let bytes = self.fetch(bounds)?;
                self.finish(&id, index, bounds, &bytes)
            }
        }
    }

    fn group(&self, id: &str) -> Result<Region> {
        self.list()?
            .into_iter()
            .find(|r| r.id == id && r.grouped)
            .context("Saved area no longer exists.")
    }

    fn finish(&self, id: &str, index: usize, bounds: Bounds, bytes: &[u8]) -> Result<Region> {
        Graph::default().load_region(bytes, Some(bounds), true)?;
        self.ensure_writable()?;
        let _guard = self.files.lock().unwrap();
        let mut area = self.group(id)?;
        let part = area.sections.get_mut(index).context("Section changed.")?;
        ensure!(
            part.bounds == bounds && part.source.is_none(),
            "Section changed. Refresh the area."
        );
        let source = unique()?;
        let path = self.dir.join(format!("{source}.osm"));
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&path)?;
        part.source = Some(source);
        part.bytes = bytes.len() as u64;
        if let Err(e) = self.publish(&mut area, false) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
        Ok(area)
    }

    pub fn remove(&self, ids: Vec<String>) -> Result<Removal> {
        self.ensure_writable()?;
        let _guard = self.files.lock().unwrap();
        let regions = self.list()?;
        let selected: HashSet<_> = ids.iter().collect();
        let known: HashSet<_> = regions.iter().map(|r| &r.id).collect();
        ensure!(
            !ids.is_empty()
                && ids.len() == selected.len()
                && ids.iter().all(|id| numeric(id) && known.contains(id)),
            "Unknown or duplicate saved area. Refresh and try again."
        );
        let mut owners = HashMap::new();
        for area in &regions {
            for key in area.keys() {
                *owners.entry(key).or_insert(0usize) += 1;
            }
        }
        let mut failed = vec![];
        let mut removed = 0;
        for area in regions.iter().filter(|r| selected.contains(&r.id)) {
            let keys = area.keys();
            let mut paths = vec![self.descriptor(area)];
            for key in &keys {
                if owners[key] == 1 {
                    paths.push(self.dir.join(format!("{key}.osm")));
                }
            }
            match self.discard(&paths) {
                Ok(()) => {
                    for key in keys {
                        *owners.get_mut(key).unwrap() -= 1;
                    }
                    removed += 1;
                }
                Err(e) => failed.push(format!("{} ({}): {e}", area.name, area.id)),
            }
        }
        if removed > 0 {
            *self.graph.lock().unwrap() = None;
        }
        Ok(Removal {
            regions: self.list()?,
            failed,
        })
    }

    // Move an entire group out of view before unlinking. Roll back in reverse
    // order if any file cannot be moved, then continue with other selections.
    fn discard(&self, paths: &[PathBuf]) -> Result<()> {
        let trash = tempfile::tempdir_in(&self.dir)?;
        let mut moved = vec![];
        for path in paths {
            let dest = trash.path().join(path.file_name().unwrap());
            if let Err(e) = fs::rename(path, &dest) {
                let recovery = trash.keep();
                for (from, to) in moved.into_iter().rev() {
                    fs::rename(from, to)
                        .with_context(|| format!("Recovery files in {}", recovery.display()))?;
                }
                let _ = fs::remove_dir(recovery);
                return Err(e.into());
            }
            moved.push((dest, path));
        }
        trash
            .close()
            .context("Area removed but cached bytes could not be released")?;
        Ok(())
    }
}

impl Region {
    fn keys(&self) -> HashSet<&str> {
        self.sections
            .iter()
            .filter_map(|s| s.source.as_deref())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Explicit live benchmark only. Set TRAJECTORY_BENCH_DIR to a disposable directory."]
    fn alpine_area_download() -> Result<()> {
        let dir = PathBuf::from(std::env::var("TRAJECTORY_BENCH_DIR")?);
        ensure!(
            dir.is_absolute() && dir.join(".benchmark").exists(),
            "Use a disposable marked directory."
        );
        let mut router = Router::new(dir.clone());
        for km in [20., 50.] {
            let name = format!("Monte Rosa {km} km");
            let (x, y) = (7.78, 45.965_f64);
            let dy = km / 222.4;
            let dx = dy / y.to_radians().cos();
            let bounds = [[x - dx, y - dy], [x + dx, y + dy]];
            let mut r = match router.list()?.into_iter().find(|a| a.name == name) {
                Some(r) => r,
                None => router.area(AreaAction::Create { bounds, name })?,
            };
            let start = Instant::now();
            let count = r.sections.len();
            assert_eq!(count, if km == 20. { 4 } else { 25 });
            while r.sections.iter().any(|s| s.source.is_none()) {
                let before = Instant::now();
                r = router.area(AreaAction::Step { id: r.id })?;
                let done = r.sections.iter().filter(|s| s.source.is_some()).count();
                eprintln!(
                    "{km} km {done}/{count} section {:?} total {:?}, {} bytes",
                    before.elapsed(),
                    start.elapsed(),
                    r.sections.iter().map(|s| s.bytes).sum::<u64>()
                );
                if done == 2 {
                    router = Router::new(dir.clone());
                    assert_eq!(router.group(&r.id)?.sections, r.sections);
                    eprintln!("reopened cache at {done} sections");
                    std::thread::sleep(Duration::from_secs(15));
                }
            }
            eprintln!(
                "{} done, {} bytes with manifest, {:?}",
                r.name,
                r.sections.iter().map(|s| s.bytes).sum::<u64>() + r.descriptor_bytes,
                start.elapsed()
            );
            let before = Instant::now();
            router.active()?;
            eprintln!("graph load {:?}", before.elapsed());
        }
        Ok(())
    }
    const LEFT:&[u8]=br#"<osm><node id="1" lat="0" lon="0.01"/><node id="2" lat="0" lon="0.09"/><node id="3" lat="0" lon="0.099"/><way id="1"><nd ref="1"/><nd ref="2"/><nd ref="3"/><tag k="highway" v="path"/></way></osm>"#;
    const RIGHT:&[u8]=br#"<osm><node id="2" lat="0" lon="0.09"/><node id="3" lat="0" lon="0.099"/><node id="4" lat="0" lon="0.16"/><way id="2"><nd ref="3"/><nd ref="4"/><tag k="highway" v="path"/></way></osm>"#;
    const BOX: Bounds = [[0., -0.01], [0.17, 0.01]];

    #[test]
    fn mosaic_reuses_only_complete_coverage_within_the_section_budget() {
        let west = Section {
            bounds: [[0., 0.], [0.5, 1.]],
            source: Some("1".into()),
            bytes: 100,
        };
        let east = Section {
            bounds: [[0.5, 0.], [1., 1.]],
            source: Some("2".into()),
            bytes: 200,
        };
        let b = [[0.4, 0.1], [0.6, 0.5]];
        let parts = reuse(b, &[&west, &east], 2);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].bounds, [[0.4, 0.1], [0.5, 0.5]]);
        assert_eq!(parts[1].bounds, [[0.5, 0.1], [0.6, 0.5]]);
        assert!(reuse(b, &[&west], 2)[0].source.is_none());
        assert!(reuse(b, &[&west, &east], 1)[0].source.is_none());
    }

    #[test]
    fn grid_is_contiguous_and_bounded() -> Result<()> {
        for (km, expected) in [(20., 4), (50., 25)] {
            let span = km / 222.4;
            let cells = split([[-span, -span], [span, span]])?;
            assert_eq!(cells.len(), expected);
            let cols = (expected as f64).sqrt() as usize;
            for (i, b) in cells.iter().enumerate() {
                if i % cols != 0 {
                    assert_eq!(b[0][0], cells[i - 1][1][0]);
                }
                if i >= cols {
                    assert_eq!(b[0][1], cells[i - cols][1][1]);
                }
            }
        }
        for bounds in [
            [[0., 0.], [0., 1.]],
            [[0., 0.], [0.54, 0.5]],
            [[179.99, 0.], [-179., 1.]],
            [[0., 85.], [0.1, 85.2]],
            [[0., 0.], [0.1, 0.6]],
        ] {
            assert!(split(bounds).is_err());
        }
        Ok(())
    }

    #[test]
    fn incomplete_download_recovers_and_shares_sections() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let router = Router::new(dir.to_owned());
        let create = || AreaAction::Create {
            bounds: BOX,
            name: "Test ridge".into(),
        };
        let a = router.area(create())?;
        assert_eq!(a.sections.len(), 2);
        let [first, last] = [a.sections[0].bounds, a.sections[1].bounds];
        let left = router.finish(&a.id, 0, first, LEFT)?;
        let key = left.sections[0].source.clone().unwrap();
        for bad in [b"<osm><remark>partial</remark></osm>".as_slice(),b"<osm>",br#"<osm><way id="10"><tag k="highway" v="path"/><nd ref="1"/><nd ref="2"/></way></osm>"#] {
            assert!(router.finish(&a.id,1,last,bad).is_err());
            assert!(router.group(&a.id)?.sections[1].source.is_none());
        }
        drop(router);
        let router = Router::new(dir.to_owned());
        assert_eq!(router.group(&a.id)?.sections, left.sections);
        assert!(router.route([0.01, 0.], [0.16, 0.], Profile::Hike).is_err());
        let b = router.area(create())?;
        assert_eq!(b.sections[0].source.as_ref(), Some(&key));
        assert!(b.sections[1].source.is_none());
        let whole = router.finish(&a.id, 1, last, RIGHT)?;
        // No network call. A second group can adopt a section saved during a pause.
        let adopted = router.area(AreaAction::Step { id: b.id.clone() })?;
        assert_eq!(adopted.sections, whole.sections);
        assert_eq!(router.sources()?.len(), 2);
        let line = router.route([0.01, 0.], [0.16, 0.], Profile::Hike)?;
        assert_eq!(
            line.iter().map(|p| p.xy[0]).collect::<Vec<_>>(),
            [0.01, 0.09, 0.099, 0.16]
        );
        let overlay = router.overlay(BOX)?;
        assert_eq!(overlay.lines.len(), 3);
        assert!(!overlay.truncated);
        assert_eq!(router.remove(vec![a.id])?.regions.len(), 1);
        assert!(router.route([0.16, 0.], [0.01, 0.], Profile::Hike).is_ok());
        assert!(router.remove(vec![b.id.clone()])?.regions.is_empty());
        assert!(router.overlay(BOX)?.lines.is_empty());
        assert!(!dir.join(format!("{key}.osm")).exists());
        assert!(router.finish(&b.id, 1, last, RIGHT).is_err());
        Ok(())
    }

    #[test]
    fn batch_removal_is_validated_and_keeps_imports_and_legacy_shares() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("cache");
        let router = Router::new(dir.clone());
        let source = tmp.path().join("1.osm");
        fs::write(&source, LEFT)?;
        router.data(DataAction::Import {
            path: source.clone(),
        })?;
        let imported = router.list()?[0].id.clone();
        router.store("Legacy".into(), LEFT.to_vec(), Some(BOX))?;
        let legacy = router.list()?[0].id.clone();
        let area = router.area(AreaAction::Create {
            bounds: BOX,
            name: "Shared legacy".into(),
        })?;
        assert_eq!(area.keys().len(), 1);
        assert!(area.keys().contains(legacy.as_str()));
        for bad in [
            vec![],
            vec![legacy.clone(), "../1".into()],
            vec![legacy.clone(), "999".into()],
            vec![legacy.clone(), legacy.clone()],
        ] {
            assert!(router.remove(bad).is_err());
            assert_eq!(router.list()?.len(), 3);
        }
        let result = router.remove(vec![imported, legacy.clone()])?;
        assert!(result.failed.is_empty());
        assert_eq!(result.regions.len(), 1);
        assert_eq!(result.regions[0].id, area.id);
        assert_eq!(fs::read(source)?, LEFT);
        assert!(dir.join(format!("{legacy}.osm")).exists());
        assert!(router.start([0.01, 0.], Profile::Foot).is_ok());
        router.remove(vec![area.id])?;
        assert!(!dir.join(format!("{legacy}.osm")).exists());
        Ok(())
    }
    #[test]
    fn staging_failure_rolls_back_the_descriptor() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let router = Router::new(tmp.path().into());
        let file = tmp.path().join("42.json");
        fs::write(&file, b"original")?;
        assert!(router
            .discard(&[file.clone(), tmp.path().join("missing.osm")])
            .is_err());
        assert_eq!(fs::read(file)?, b"original");
        Ok(())
    }

    #[test]
    #[ignore = "Uses a previously completed TRAJECTORY_BENCH_DIR without network requests"]
    fn alpine_cached_benchmark() -> Result<()> {
        let dir = PathBuf::from(std::env::var("TRAJECTORY_BENCH_DIR")?);
        ensure!(
            dir.is_absolute() && dir.join(".benchmark").exists(),
            "Use a disposable marked directory."
        );
        let r = Router::new(dir.clone());
        let km = std::env::var("TRAJECTORY_BENCH_KM")?;
        let area = r
            .list()?
            .into_iter()
            .find(|x| x.name == format!("Monte Rosa {km} km"))
            .context("Missing benchmark")?;
        let tmp = tempfile::tempdir()?;
        let test = Router::new(tmp.path().into());
        fs::create_dir_all(tmp.path().join("areas"))?;
        fs::copy(r.descriptor(&area), test.descriptor(&area))?;
        for key in area.keys() {
            let name = format!("{key}.osm");
            fs::copy(dir.join(&name), tmp.path().join(&name))?;
        }
        let a = [7.7482485, 46.0238930];
        let b = if km == "20" {
            [7.7882867, 46.0134171]
        } else {
            [7.7542444, 45.9980565]
        };
        assert!(!area
            .sections
            .iter()
            .any(|s| contains(s.bounds, [a, a]) && contains(s.bounds, [b, b])));
        let before = Instant::now();
        let g = test.active()?;
        let cold = before.elapsed();
        let before = Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(g.start(a, Profile::Hike)?);
        }
        let snap = before.elapsed();
        let before = Instant::now();
        let line = test.route(a, b, Profile::Hike)?;
        let elapsed = before.elapsed();
        let d = line
            .windows(2)
            .map(|p| distance(p[0].xy, p[1].xy))
            .sum::<f64>();
        assert!(d > distance(a, b));
        assert!(distance(a, line[0].xy) < 0.1 && distance(b, line.last().unwrap().xy) < 0.1);
        assert!(test.route(b, a, Profile::Hike).is_ok());
        eprintln!(
            "{km} km cold {cold:?}, 1000 snaps {snap:?}, warm {elapsed:?}, {} points {d:.3} m",
            line.len()
        );
        Ok(())
    }
}
