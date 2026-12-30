mod edit;
mod export;
mod fit;
mod gpx;
mod graph;
mod model;
mod routing;
#[cfg(test)]
mod tests;
mod wire;

use anyhow::{Context, Result};
pub(crate) use fit::is_course;
use model::{Document, Kind, Preview};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tauri::State;

struct Prepared {
    kind: Kind,
    bytes: Vec<u8>,
}
pub struct Library {
    next: AtomicU64,
    docs: Mutex<HashMap<u64, Arc<Document>>>,
    exports: Mutex<HashMap<u64, Prepared>>,
    router: routing::Storage,
}

impl Library {
    pub fn new(local: PathBuf, settings: PathBuf) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            next: AtomicU64::new(1),
            docs: Mutex::default(),
            exports: Mutex::default(),
            router: routing::Storage::new(local, settings)?,
        }))
    }
    fn get(&self, id: u64) -> Result<Arc<Document>> {
        self.docs
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .context("Route unavailable. Reopen the source file.")
    }
    fn add(&self, doc: Document) -> Preview {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let preview = doc.preview(id);
        self.docs.lock().unwrap().insert(id, Arc::new(doc));
        preview
    }
}

async fn background<T: Send + 'static>(
    task: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|_| "Unable to process this file or region.".to_string())?
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn route_import(
    path: PathBuf,
    library: State<'_, Arc<Library>>,
) -> Result<Preview, String> {
    let lib = library.inner().clone();
    background(move || Ok(lib.add(export::open(&path)?))).await
}
#[tauri::command]
pub async fn route_edit(
    id: Option<u64>,
    edit: edit::Edit,
    manual: bool,
    hike_limit: Option<u8>,
    library: State<'_, Arc<Library>>,
) -> Result<Preview, String> {
    let lib = library.inner().clone();
    background(move || {
        let doc = id.map(|id| lib.get(id)).transpose()?.unwrap_or_default();
        let router = lib.router.read()?;
        Ok(lib.add(edit::apply_with_limit(
            &doc,
            edit,
            &router,
            manual,
            hike_limit.unwrap_or(3),
        )?))
    })
    .await
}

#[tauri::command]
pub async fn route_release(ids: Vec<u64>, library: State<'_, Arc<Library>>) -> Result<(), String> {
    let lib = library.inner().clone();
    background(move || {
        for id in ids {
            lib.docs.lock().unwrap().remove(&id);
            lib.exports.lock().unwrap().remove(&id);
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn route_prepare(
    id: u64,
    options: export::Options,
    maker: bool,
    library: State<'_, Arc<Library>>,
) -> Result<(u64, export::Report), String> {
    let lib = library.inner().clone();
    background(move || {
        let doc = lib.get(id)?;
        let (bytes, report) = export::prepare(&doc, &options, maker)?;
        let token = lib.next.fetch_add(1, Ordering::Relaxed);
        lib.exports.lock().unwrap().insert(
            token,
            Prepared {
                bytes,
                kind: options.kind,
            },
        );
        Ok((token, report))
    })
    .await
}

#[tauri::command]
pub async fn route_save(
    token: u64,
    path: PathBuf,
    library: State<'_, Arc<Library>>,
) -> Result<(), String> {
    let lib = library.inner().clone();
    background(move || {
        let mut exports = lib.exports.lock().unwrap();
        let item = exports.get(&token).context("Review your export again.")?;
        export::save(&path, item.kind, &item.bytes)?;
        exports.remove(&token);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn route_regions(
    request: routing::DataAction,
    library: State<'_, Arc<Library>>,
) -> Result<Vec<routing::Region>, String> {
    let lib = library.inner().clone();
    background(move || lib.router.read()?.data(request)).await
}

#[tauri::command]
pub async fn route_search(
    query: String,
    library: State<'_, Arc<Library>>,
) -> Result<serde_json::Value, String> {
    let lib = library.inner().clone();
    background(move || lib.router.read()?.search(query)).await
}

#[tauri::command]
pub async fn route_area(
    request: routing::AreaAction,
    library: State<'_, Arc<Library>>,
) -> Result<routing::Region, String> {
    let lib = library.inner().clone();
    background(move || lib.router.read()?.area(request)).await
}

#[tauri::command]
pub async fn route_remove_regions(
    ids: Vec<String>,
    library: State<'_, Arc<Library>>,
) -> Result<routing::Removal, String> {
    let lib = library.inner().clone();
    background(move || lib.router.read()?.remove(ids)).await
}

#[tauri::command]
pub async fn route_overlay(
    bounds: [model::Coord; 2],
    library: State<'_, Arc<Library>>,
) -> Result<graph::Overlay, String> {
    let lib = library.inner().clone();
    background(move || lib.router.read()?.overlay(bounds)).await
}

#[cfg(test)]
mod alpine_tests;

#[tauri::command]
pub async fn map_storage_status(
    library: State<'_, Arc<Library>>,
) -> Result<routing::StorageInfo, String> {
    let lib = library.inner().clone();
    background(move || lib.router.status()).await
}
#[tauri::command]
pub async fn map_storage_preview(
    path: Option<PathBuf>,
    library: State<'_, Arc<Library>>,
) -> Result<routing::StoragePlan, String> {
    let lib = library.inner().clone();
    background(move || lib.router.preview(path)).await
}
#[tauri::command]
pub async fn map_storage_change(
    path: Option<PathBuf>,
    previous: PathBuf,
    transfer: bool,
    progress: tauri::ipc::Channel<routing::Progress>,
    library: State<'_, Arc<Library>>,
) -> Result<routing::Changed, String> {
    let lib = library.inner().clone();
    background(move || {
        lib.router.change(path, previous, transfer, |event| {
            progress
                .send(event)
                .map_err(|_| anyhow::anyhow!("The transfer window closed."))
        })
    })
    .await
}
#[tauri::command]
pub fn map_storage_cancel(library: State<'_, Arc<Library>>) {
    library.router.cancel();
}
#[tauri::command]
pub async fn map_storage_open(library: State<'_, Arc<Library>>) -> Result<(), String> {
    let lib = library.inner().clone();
    background(move || lib.router.open()).await
}
