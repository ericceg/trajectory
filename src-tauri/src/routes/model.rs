use anyhow::{ensure, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub type Coord = [f64; 2]; // GeoJSON order
pub type Metadata = BTreeMap<String, String>;
pub const MEASUREMENTS: [&str; 8] = [
    "elevation",
    "time",
    "heartRate",
    "cadence",
    "power",
    "speed",
    "temperature",
    "other",
];

pub fn distance(a: Coord, b: Coord) -> f64 {
    crate::parser::haversine_m(a[1], a[0], b[1], b[0])
}

pub fn valid(c: Coord) -> bool {
    (-180.0..=180.0).contains(&c[0]) && (-90.0..=90.0).contains(&c[1])
}

#[derive(Default, Clone, Debug)]
pub struct Point {
    pub xy: Coord,
    pub elevation: Option<f64>,
    pub time: Option<DateTime<Utc>>,
    pub sensors: BTreeMap<String, f64>,
}

impl Point {
    pub fn new(xy: Coord) -> Self {
        Self {
            xy,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Follow,
    Straight,
    Original,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    #[default]
    Foot,
    Hike,
    Bike,
}

#[derive(Clone, Debug)]
pub struct Leg {
    pub mode: Mode,
    pub profile: Profile,
    // Adjacent legs share their endpoint. A history snapshot only clones arc handles.
    pub points: Arc<Vec<Point>>,
}

impl Leg {
    pub fn end(&self) -> &Point {
        self.points.last().unwrap()
    }
}

#[derive(Clone, Default, Debug)]
pub struct Part {
    pub track: usize,
    pub title: Option<String>,
    pub start: Point,
    // A lone draft waypoint has no adjoining leg to supply its snapping profile.
    pub start_profile: Option<Profile>,
    pub legs: Vec<Leg>,
}

impl Part {
    pub fn imported(track: usize, title: Option<String>, points: Vec<Point>) -> Result<Self> {
        ensure!(!points.is_empty(), "Empty track segment");
        let mut part = Self {
            track,
            title,
            start: points[0].clone(),
            start_profile: None,
            legs: vec![],
        };
        if points.len() > 1 {
            part.legs.push(Leg {
                mode: Mode::Original,
                profile: Profile::Foot,
                points: Arc::new(points),
            });
        }
        Ok(part)
    }
    pub fn at(&self, index: usize) -> &Point {
        if index == 0 {
            &self.start
        } else {
            self.legs[index - 1].end()
        }
    }
    pub fn points(&self) -> impl Iterator<Item = &Point> {
        std::iter::once(&self.start).chain(self.legs.iter().flat_map(|l| l.points.iter().skip(1)))
    }
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Draft,
    Track,
    Route,
    Course,
    Activity,
}
impl Kind {
    pub fn fit(self) -> bool {
        matches!(self, Self::Course | Self::Activity)
    }
}

#[derive(Debug, Default, Clone)]
pub struct Document {
    pub kind: Kind,
    pub filename: String,
    pub parts: Vec<Part>,
    pub metadata: Metadata,
    pub extras: BTreeSet<String>,
    pub raw: Arc<Vec<u8>>,
    pub gpx11: bool,
    pub edited: bool,
    pub duration: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    count: usize,
    distance: f64,
    gain: f64,
    loss: f64,
    min: Option<f64>,
    max: Option<f64>,
    elevation_count: usize,
    time_count: usize,
    duration: Option<f64>,
    sensors: BTreeSet<String>,
    profile: Vec<[f64; 5]>, // distance, height, lng, lat, contiguous series index
}

#[derive(Serialize)]
pub struct PreviewLeg {
    mode: Mode,
    profile: Profile,
    line: Vec<Coord>,
}
#[derive(Serialize)]
pub struct PreviewPart {
    start: Coord,
    title: Option<String>,
    track: usize,
    legs: Vec<PreviewLeg>,
}
#[derive(Serialize)]
pub struct Preview {
    pub id: u64,
    filename: String,
    kind: Kind,
    metadata: Metadata,
    extras: BTreeSet<String>,
    edited: bool,
    parts: Vec<PreviewPart>,
    stats: Stats,
    bounds: Option<[Coord; 2]>,
}

impl Document {
    pub fn count(&self) -> usize {
        self.parts
            .iter()
            .map(|part| 1 + part.legs.iter().map(|l| l.points.len() - 1).sum::<usize>())
            .sum()
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.count() >= 2,
            "A route needs at least two GPS coordinates."
        );
        ensure!(
            self.count() <= 1_000_000 && self.parts.len() <= 10_000,
            "File too large. Split the route into smaller files."
        );
        for p in self.parts.iter().flat_map(Part::points) {
            ensure!(valid(p.xy), "Invalid longitude or latitude.");
            ensure!(
                p.elevation.is_none_or(f64::is_finite) && p.sensors.values().all(|v| v.is_finite()),
                "Invalid elevation or measurement."
            );
        }
        Ok(())
    }

    pub fn preview(&self, id: u64) -> Preview {
        let mut stats = Stats::default();
        let mut bounds: Option<[Coord; 2]> = None;
        let mut first = None;
        let mut last = None;
        let mut series = 0;
        let profile_stride = self.count().div_ceil(1800).max(1);
        let map_stride = self.count().div_ceil(100_000).max(1);
        let mut parts = vec![];
        for part in &self.parts {
            series += 1;
            let mut prev: Option<&Point> = None;
            for p in part.points() {
                let b = bounds.get_or_insert([p.xy, p.xy]);
                for (i, x) in p.xy.iter().enumerate() {
                    b[0][i] = b[0][i].min(*x);
                    b[1][i] = b[1][i].max(*x);
                }
                stats.count += 1;
                if let Some(a) = prev {
                    stats.distance += distance(a.xy, p.xy);
                    if let (Some(h), Some(k)) = (a.elevation, p.elevation) {
                        stats.gain += (k - h).max(0.);
                        stats.loss += (h - k).max(0.);
                    }
                }
                if let Some(h) = p.elevation {
                    stats.min = Some(stats.min.unwrap_or(h).min(h));
                    stats.max = Some(stats.max.unwrap_or(h).max(h));
                    stats.elevation_count += 1;
                    if stats.count % profile_stride == 0
                        || prev.and_then(|x| x.elevation).is_none()
                        || std::ptr::eq(p, part.at(part.legs.len()))
                    {
                        stats
                            .profile
                            .push([stats.distance, h, p.xy[0], p.xy[1], series as f64]);
                    }
                } else {
                    series += 1;
                }
                if let Some(t) = p.time {
                    stats.time_count += 1;
                    first.get_or_insert(t);
                    last = Some(t);
                }
                for name in p.sensors.keys() {
                    if !stats.sensors.contains(name) {
                        stats.sensors.insert(name.clone());
                    }
                }
                prev = Some(p);
            }
            parts.push(PreviewPart {
                start: part.start.xy,
                title: part.title.clone(),
                track: part.track,
                legs: part
                    .legs
                    .iter()
                    .map(|l| PreviewLeg {
                        mode: l.mode,
                        profile: l.profile,
                        line: l
                            .points
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| {
                                l.mode != Mode::Original
                                    || i % map_stride == 0
                                    || i + 1 == l.points.len()
                            })
                            .map(|(_, p)| p.xy)
                            .collect(),
                    })
                    .collect(),
            });
        }
        if !self.edited && self.kind != Kind::Course {
            stats.duration = self.duration.or_else(|| {
                first
                    .zip(last)
                    .filter(|(a, b)| b > a)
                    .map(|(a, b)| (b - a).num_milliseconds() as f64 / 1000.0)
            });
        }
        Preview {
            id,
            filename: self.filename.clone(),
            kind: self.kind,
            metadata: self.metadata.clone(),
            extras: self.extras.clone(),
            edited: self.edited,
            parts,
            stats,
            bounds,
        }
    }
}
