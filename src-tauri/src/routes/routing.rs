use super::{graph::Graph, model::*};
mod areas;
mod storage;
use anyhow::{ensure, Context, Result};
pub use areas::{AreaAction, Removal};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
pub use storage::{Changed, Progress, Storage, StorageInfo, StoragePlan};

type Bounds = [Coord; 2];

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
struct Section {
    bounds: Bounds,
    source: Option<String>,
    #[serde(default)]
    bytes: u64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Region {
    id: String,
    name: String,
    // Complete OSM ways can extend well beyond the download square.
    bounds: [Coord; 2],
    #[serde(default)]
    requested_bounds: Option<Bounds>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sections: Vec<Section>,
    #[serde(default, skip_deserializing)]
    descriptor_bytes: u64,
    #[serde(default, skip_deserializing)]
    grouped: bool,
}

fn download_bounds([x, y]: Coord, km: f64) -> Result<[Coord; 2]> {
    ensure!(
        valid([x, y]) && y.abs() <= 85. && (0.5..=10.).contains(&km),
        "Choose a smaller area inside the map."
    );
    let dy = km / 222.4;
    let dx = dy / y.to_radians().cos();
    ensure!(
        x.abs() + dx <= 180.,
        "Download either side of the date line separately."
    );
    let round = |v: f64| (v * 1e6).round() / 1e6;
    Ok([
        [round(x - dx), round(y - dy)],
        [round(x + dx), round(y + dy)],
    ])
}

fn legacy_bounds(name: &str) -> Option<[Coord; 2]> {
    // Old downloads have a generated label. Imported files retain their XML filename.
    let (center, km) = name.strip_suffix(" km")?.split_once(" · ")?;
    let (y, x) = center.split_once(", ")?;
    download_bounds([x.parse().ok()?, y.parse().ok()?], km.parse().ok()?).ok()
}

#[derive(PartialEq)]
struct Source {
    id: String,
    requested: Option<Bounds>,
    size: u64,
    modified: Option<SystemTime>,
}
struct ActiveGraph {
    sources: Vec<Source>,
    graph: Arc<Graph>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum DataAction {
    List,
    Import { path: PathBuf },
    Download { center: Coord, km: f64 },
    Remove { id: String },
}

#[derive(Default)]
struct Search {
    cache: HashMap<String, serde_json::Value>,
    next: Option<Instant>,
}

pub struct Router {
    dir: PathBuf,
    usage_dir: PathBuf,
    identity: Option<String>,
    graph: Mutex<Option<ActiveGraph>>,
    search: Mutex<Search>,
    files: Mutex<()>,
    download: Arc<Mutex<Option<Instant>>>,
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(concat!(
            "Trajectory/",
            env!("CARGO_PKG_VERSION"),
            " (com.trajectory.desktop; route planner)"
        ))
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}
const LIMIT: u64 = 128 * 1024 * 1024;

impl Router {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            usage_dir: dir.clone(),
            identity: None,
            dir,
            graph: Mutex::default(),
            search: Mutex::default(),
            files: Mutex::default(),
            download: Arc::default(),
        }
    }
    fn store(
        &self,
        name: String,
        bytes: Vec<u8>,
        requested_bounds: Option<[Coord; 2]>,
    ) -> Result<()> {
        let bounds = Graph::default().load_region(&bytes, requested_bounds, true)?;
        let id = chrono::Utc::now()
            .timestamp_nanos_opt()
            .context("Clock error")?
            .to_string();
        let region = Region {
            id: id.clone(),
            name,
            bounds,
            requested_bounds,
            sections: vec![],
            descriptor_bytes: 0,
            grouped: false,
        };
        self.ensure_writable()?;
        let _guard = self.files.lock().unwrap();
        // Publish the descriptor last. A concurrent list or interrupted write
        // must never expose a partial region, or overwrite an earlier download.
        let mut osm = tempfile::NamedTempFile::new_in(&self.dir)?;
        let mut descriptor = tempfile::NamedTempFile::new_in(&self.dir)?;
        osm.write_all(&bytes)?;
        serde_json::to_writer(&mut descriptor, &region)?;
        let path = self.dir.join(format!("{id}.osm"));
        osm.persist_noclobber(&path)?;
        if let Err(err) = descriptor.persist_noclobber(self.dir.join(format!("{id}.json"))) {
            let _ = fs::remove_file(path);
            return Err(err.into());
        }
        *self.graph.lock().unwrap() = None;
        Ok(())
    }
    pub fn data(&self, request: DataAction) -> Result<Vec<Region>> {
        if !matches!(request, DataAction::List) {
            self.ensure_writable()?;
        }
        match request {
            DataAction::List => {}
            DataAction::Import { path } => {
                ensure!(
                    path.extension().is_some_and(
                        |s| s.eq_ignore_ascii_case("osm") || s.eq_ignore_ascii_case("xml")
                    ) && path.is_file(),
                    "Choose an .osm or .xml file."
                );
                ensure!(
                    fs::metadata(&path)?.len() <= LIMIT,
                    "Use an OSM XML extract up to 128 MB."
                );
                self.store(
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                    fs::read(path)?,
                    None,
                )?;
            }
            DataAction::Download { center: [x, y], km } => {
                let bounds = download_bounds([x, y], km)?;
                let bytes = self.fetch(bounds)?;
                self.store(format!("{y:.4}, {x:.4} · {km} km"), bytes, Some(bounds))?;
            }
            DataAction::Remove { id } => {
                let result = self.remove(vec![id])?;
                ensure!(result.failed.is_empty(), "{}", result.failed.join(", "));
                return Ok(result.regions);
            }
        }
        let _guard = self.files.lock().unwrap();
        self.list()
    }
    fn active(&self) -> Result<Arc<Graph>> {
        let _guard = self.files.lock().unwrap();
        let mut cache = self.graph.lock().unwrap();
        let sources = self.sources()?;
        if let Some(active) = cache.as_ref().filter(|a| a.sources == sources) {
            return Ok(active.graph.clone());
        }
        *cache = None;
        let mut graph = Graph::default();
        if super::graph::diagnostics() {
            eprintln!("Routing: loading {} local regions", sources.len());
        }
        for source in &sources {
            let bytes = fs::read(self.dir.join(format!("{}.osm", source.id)))?;
            graph.load_region(&bytes, source.requested, false)?;
        }
        let graph = Arc::new(graph);
        *cache = Some(ActiveGraph {
            sources,
            graph: graph.clone(),
        });
        Ok(graph)
    }
    pub fn overlay(&self, bounds: Bounds) -> Result<super::graph::Overlay> {
        self.active()?.overlay(bounds)
    }
    #[cfg(test)]
    pub fn start(&self, xy: Coord, profile: Profile) -> Result<Coord> {
        self.start_with_limit(xy, profile, 3)
    }
    pub fn start_with_limit(&self, xy: Coord, profile: Profile, limit: u8) -> Result<Coord> {
        self.active()?.start_with_limit(xy, profile, limit)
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
        self.active()?.route_with_limit(a, b, profile, limit)
    }
    pub fn search(&self, query: String) -> Result<serde_json::Value> {
        ensure!(
            (2..=250).contains(&query.len()),
            "Enter a place name or address."
        );
        let mut search = self.search.lock().unwrap();
        if let Some(value) = search.cache.get(&query) {
            return Ok(value.clone());
        }
        if let Some(next) = search.next {
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        search.next = Some(Instant::now() + Duration::from_millis(1100));
        let endpoint = std::env::var("TRAJECTORY_NOMINATIM_URL")
            .unwrap_or_else(|_| "https://nominatim.openstreetmap.org/search".into());
        ensure!(endpoint.starts_with("https://"), "Search requires HTTPS.");
        let bytes = client()
            .get(endpoint.as_str())
            .query("q", &query)
            .query("format", "jsonv2")
            .query("limit", "5")
            .call()
            .context("Place search failed. Check your connection or use latitude, longitude")?
            .body_mut()
            .with_config()
            .limit(512000)
            .read_to_vec()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)?;
        ensure!(value.is_array(), "Unexpected search response.");
        if search.cache.len() >= 128 {
            search.cache.clear();
        }
        search.cache.insert(query, value.clone());
        Ok(value)
    }
}
