use super::{model::*, routing::Router};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum Edit {
    Add {
        xy: Coord,
        mode: Mode,
        profile: Profile,
    },
    Move {
        part: usize,
        index: usize,
        xy: Coord,
    },
    Insert {
        part: usize,
        index: usize,
        origin: Coord,
        xy: Coord,
    },
    Delete {
        part: usize,
        index: usize,
    },
    Change {
        part: usize,
        index: usize,
        mode: Mode,
        profile: Profile,
    },
    Recalculate,
    Reverse,
    Return,
    Close {
        mode: Mode,
        profile: Profile,
    },
}

struct Builder<'a> {
    router: &'a Router,
    manual: bool,
    limit: u8,
}

impl Builder<'_> {
    fn start(&self, xy: Coord, profile: Option<Profile>) -> Result<Point> {
        if let Some(profile) = profile.filter(|_| !self.manual) {
            let snapped = self
                .router
                .start_with_limit(xy, profile, self.limit)
                .map_err(|e| anyhow::anyhow!("Routing failed. {e:#}"))?;
            return Ok(Point::new(snapped));
        }
        Ok(Point::new(xy))
    }

    // A fixed endpoint may already be the end of a straight or imported leg.
    // Keep it exactly and include the short access link to the snapped edge.
    fn connect(
        &self,
        a: &Point,
        b: &Point,
        mode: Mode,
        profile: Profile,
        fix_start: bool,
        fix_end: bool,
    ) -> Result<Leg> {
        ensure!(valid(a.xy) && valid(b.xy), "Point outside the map.");
        ensure!(distance(a.xy, b.xy) > 0.001, "Choose two different points.");
        let straight = || Leg {
            mode: Mode::Straight,
            profile,
            points: vec![a.clone(), b.clone()].into(),
        };
        match mode {
            Mode::Follow => {
                let mut points = match self
                    .router
                    .route_with_limit(a.xy, b.xy, profile, self.limit)
                {
                    Ok(line) => line,
                    Err(_) if self.manual => return Ok(straight()),
                    Err(e) => bail!("Routing failed. {e:#}"),
                };
                // Hike must never insert an unverified access link at a fixed
                // end, including when a technical trail has left the cache.
                if profile == Profile::Hike
                    && ((fix_start && distance(points[0].xy, a.xy) > 0.01)
                        || (fix_end && distance(points.last().unwrap().xy, b.xy) > 0.01))
                {
                    if self.manual {
                        return Ok(straight());
                    }
                    bail!("Routing failed. A fixed hiking waypoint is off the permitted network. Move it onto the trail or add the missing area.");
                }
                if fix_start {
                    if distance(points[0].xy, a.xy) > 0.01 {
                        points.insert(0, a.clone());
                    } else {
                        points[0] = a.clone();
                    }
                }
                if fix_end {
                    if distance(points.last().unwrap().xy, b.xy) > 0.01 {
                        points.push(b.clone());
                    } else {
                        *points.last_mut().unwrap() = b.clone();
                    }
                }
                Ok(Leg {
                    mode,
                    profile,
                    points: points.into(),
                })
            }
            Mode::Straight => Ok(straight()),
            Mode::Original => bail!("Choose a drawing tool."),
        }
    }

    fn adjust(&self, l: &Leg, a: &Point, b: &Point) -> Result<Leg> {
        if l.mode == Mode::Original {
            let mut pts = l.points.as_ref().clone();
            pts[0] = a.clone();
            *pts.last_mut().unwrap() = b.clone();
            Ok(Leg {
                points: pts.into(),
                ..l.clone()
            })
        } else {
            self.connect(a, b, l.mode, l.profile, true, true)
        }
    }

    fn reversed(&self, part: &Part, back: bool) -> Result<Part> {
        let mut out = Part {
            start: part.at(part.legs.len()).clone(),
            start_profile: part.start_profile,
            track: part.track,
            title: part.title.clone(),
            legs: vec![],
        };
        for leg in part.legs.iter().rev() {
            let reversed = if leg.mode == Mode::Follow {
                self.connect(leg.end(), &leg.points[0], leg.mode, leg.profile, true, true)?
            } else {
                let mut points = leg.points.as_ref().clone();
                points.reverse();
                if back {
                    for p in &mut points {
                        p.sensors.clear();
                        p.time = None;
                    }
                }
                Leg {
                    points: points.into(),
                    ..leg.clone()
                }
            };
            out.legs.push(reversed);
        }
        Ok(out)
    }
}

fn nearest_edge(points: &[Point], origin: Coord) -> usize {
    let mut best = f64::INFINITY;
    let mut idx = 1;
    for (i, pair) in points.windows(2).enumerate() {
        let (a, b) = (pair[0].xy, pair[1].xy);
        let scale = origin[1].to_radians().cos();
        let dx = (b[0] - a[0]) * scale;
        let dy = b[1] - a[1];
        let t = (((origin[0] - a[0]) * scale * dx + (origin[1] - a[1]) * dy) / (dx * dx + dy * dy))
            .clamp(0., 1.);
        let d = distance(origin, [a[0] + (b[0] - a[0]) * t, a[1] + dy * t]);
        if d < best {
            best = d;
            idx = i + 1;
        }
    }
    idx
}

#[cfg(test)]
pub fn apply(original: &Document, edit: Edit, router: &Router, manual: bool) -> Result<Document> {
    apply_with_limit(original, edit, router, manual, 3)
}
pub fn apply_with_limit(
    original: &Document,
    edit: Edit,
    router: &Router,
    manual: bool,
    limit: u8,
) -> Result<Document> {
    ensure!(limit <= 6, "Choose a recognised hiking difficulty.");
    let mut doc = original.clone();
    doc.edited = true;
    let build = Builder {
        router,
        manual,
        limit,
    };
    let get_part = |idx: usize| {
        original
            .parts
            .get(idx)
            .context("Select a current route segment.")
    };
    match edit {
        Edit::Add { xy, mode, profile } => {
            ensure!(valid(xy), "Coordinate outside map.");
            let new = Point::new(xy);
            if let Some(part) = doc.parts.last_mut() {
                let fix = !part.legs.is_empty() || !doc.raw.is_empty();
                let leg =
                    build.connect(part.at(part.legs.len()), &new, mode, profile, fix, false)?;
                if !fix {
                    part.start = leg.points[0].clone();
                }
                part.legs.push(leg);
            } else {
                let start_profile = (mode == Mode::Follow && !manual).then_some(profile);
                doc.parts.push(Part {
                    start: build.start(xy, start_profile)?,
                    start_profile,
                    ..Default::default()
                });
            }
        }
        Edit::Change {
            part,
            index,
            mode,
            profile,
        } => {
            let old = get_part(part)?
                .legs
                .get(index)
                .context("Select a current segment.")?;
            doc.parts[part].legs[index] =
                build.connect(&old.points[0], old.end(), mode, profile, true, true)?;
        }
        Edit::Move { part, index, xy } => {
            let old = get_part(part)?;
            ensure!(valid(xy) && index <= old.legs.len(), "Invalid waypoint.");
            let mut point = Point::new(xy);
            let target = &mut doc.parts[part];
            if old.legs.is_empty() {
                point = build.start(xy, old.start_profile)?;
                if manual {
                    target.start_profile = None;
                }
            }
            let left = index.checked_sub(1).map(|i| &old.legs[i]);
            let right = old.legs.get(index);
            // Snap the moved point once, then use that very same coordinate
            // for the adjoining leg, including a straight or imported neighbor.
            if let Some(l) = left.filter(|l| l.mode == Mode::Follow) {
                let incoming =
                    build.connect(old.at(index - 1), &point, l.mode, l.profile, true, false)?;
                point = incoming.end().clone();
                target.legs[index - 1] = incoming;
                if let Some(r) = right {
                    target.legs[index] = build.adjust(r, &point, r.end())?;
                }
            } else {
                if let Some(r) = right {
                    let outgoing = if r.mode == Mode::Follow {
                        build.connect(&point, r.end(), r.mode, r.profile, false, true)?
                    } else {
                        build.adjust(r, &point, r.end())?
                    };
                    point = outgoing.points[0].clone();
                    target.legs[index] = outgoing;
                }
                if let Some(l) = left {
                    target.legs[index - 1] = build.adjust(l, old.at(index - 1), &point)?;
                } else {
                    target.start = point;
                }
            }
        }
        Edit::Insert {
            part,
            index,
            origin,
            xy,
        } => {
            let old = get_part(part)?
                .legs
                .get(index)
                .context("Select a current segment.")?;
            ensure!(valid(xy) && valid(origin), "Invalid waypoint.");
            let mid = Point::new(xy);
            let pair = if old.mode == Mode::Original {
                let pos = nearest_edge(&old.points, origin);
                let mut left = old.points[..pos].to_vec();
                left.push(mid.clone());
                let mut right = vec![mid];
                right.extend_from_slice(&old.points[pos..]);
                [
                    Leg {
                        points: left.into(),
                        ..old.clone()
                    },
                    Leg {
                        points: right.into(),
                        ..old.clone()
                    },
                ]
            } else {
                let first =
                    build.connect(&old.points[0], &mid, old.mode, old.profile, true, false)?;
                let second = build.adjust(old, first.end(), old.end())?;
                [first, second]
            };
            doc.parts[part].legs.splice(index..=index, pair);
        }
        Edit::Delete { part, index } => {
            let old = get_part(part)?;
            ensure!(index <= old.legs.len(), "Invalid waypoint.");
            let target = &mut doc.parts[part];
            let n = old.legs.len();
            if n == 0 {
                doc.parts.remove(part);
            } else if index == 0 || index == n {
                let i = if index == 0 { 0 } else { n - 1 };
                let leg = &old.legs[i];
                if leg.mode == Mode::Original && leg.points.len() > 2 {
                    let pts = std::sync::Arc::make_mut(&mut target.legs[i].points);
                    if index == 0 {
                        pts.remove(0);
                        target.start = pts[0].clone();
                    } else {
                        pts.pop();
                    }
                } else {
                    if index == 0 {
                        target.start = leg.end().clone();
                    }
                    target.legs.remove(i);
                    if target.legs.is_empty() && original.raw.is_empty() {
                        target.start_profile = (leg.mode == Mode::Follow).then_some(leg.profile);
                    }
                }
            } else {
                let left = &old.legs[index - 1];
                let right = &old.legs[index];
                let merged = if left.mode == Mode::Original || right.mode == Mode::Original {
                    let mut pts = left.points[..left.points.len() - 1].to_vec();
                    pts.extend_from_slice(&right.points[1..]);
                    Leg {
                        mode: Mode::Original,
                        points: pts.into(),
                        profile: left.profile,
                    }
                } else {
                    build.adjust(left, &left.points[0], right.end())?
                };
                target.legs.splice(index - 1..=index, [merged]);
            }
        }
        Edit::Close { mode, profile } => {
            let part = doc.parts.last_mut().context("Add points first.")?;
            part.legs.push(build.connect(
                part.at(part.legs.len()),
                &part.start,
                mode,
                profile,
                true,
                true,
            )?);
        }
        Edit::Recalculate => {
            ensure!(!manual, "Recalculation needs a mapped path.");
            for part in &mut doc.parts {
                for leg in &mut part.legs {
                    if leg.mode == Mode::Follow && leg.profile == Profile::Hike {
                        *leg = build.adjust(leg, &leg.points[0], leg.end())?;
                    }
                }
            }
        }
        Edit::Reverse => {
            doc.parts = original
                .parts
                .iter()
                .rev()
                .map(|p| build.reversed(p, false))
                .collect::<Result<_>>()?;
        }
        Edit::Return => {
            for part in &mut doc.parts {
                part.legs.extend(build.reversed(part, true)?.legs);
            }
        }
    }
    if doc.parts.is_empty() {
        doc = Document::default();
    }
    if doc.count() > 1 {
        doc.validate()?;
    }
    Ok(doc)
}
