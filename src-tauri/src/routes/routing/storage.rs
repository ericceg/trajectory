//! All map operations hold a shared location lock. Switching folders takes
//! the exclusive lock, never the activity database or document-history locks.
use super::*;
use crate::settings;
use anyhow::anyhow;
use std::{
    collections::BTreeMap,
    io::Read,
    path::Path,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        RwLock, RwLockReadGuard,
    },
};

pub struct Storage {
    current: RwLock<Router>,
    settings: PathBuf,
    cancelled: AtomicBool,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    path: PathBuf,
    custom: bool,
    available: bool,
    writable: bool,
    free_bytes: Option<u64>,
    used_bytes: u64,
    regions: Vec<Region>,
    warning: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoragePlan {
    current: StorageInfo,
    target: StorageInfo,
    move_error: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    transferred: u64,
    total: u64,
    phase: &'static str,
}

#[derive(Serialize)]
pub struct Changed {
    storage: StorageInfo,
    warning: Option<String>,
}

type Files = BTreeMap<PathBuf, u64>;

fn inventory(regions: &[Region]) -> Files {
    let mut files = Files::new();
    for r in regions {
        let json = PathBuf::from(format!("{}.json", r.id));
        files.insert(
            if r.grouped {
                Path::new("areas").join(json)
            } else {
                json
            },
            r.descriptor_bytes,
        );
        for part in &r.sections {
            if let Some(id) = &part.source {
                files.insert(PathBuf::from(format!("{id}.osm")), part.bytes);
            }
        }
    }
    files
}

fn id_of(path: &Path) -> Result<Option<String>> {
    // A bare mount point can remain as a directory when a Unix volume is
    // unmounted. Pin the selected directory, not the transient device number.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Some(fs::metadata(path)?.ino().to_string()))
    }
    #[cfg(not(unix))]
    {
        ensure!(path.is_dir(), "Storage is unavailable.");
        Ok(None)
    }
}

fn real_dir(path: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path)?.is_dir(),
        "Expected a directory, not a link."
    );
    Ok(())
}

fn writable(dir: &Path) -> bool {
    if cfg!(unix) && fs::metadata(dir).is_ok_and(|m| m.permissions().readonly()) {
        return false;
    }
    // A file system can be mounted read-only despite ordinary mode bits.
    tempfile::Builder::new()
        .prefix(".trajectory-check-")
        .tempfile_in(dir)
        .and_then(|file| file.close())
        .is_ok()
}

impl Router {
    fn at(&self, dir: PathBuf, identity: Option<String>) -> Self {
        let mut next = Self::new(dir);
        next.usage_dir = self.usage_dir.clone();
        next.download = self.download.clone();
        next.identity = identity;
        next
    }
    fn custom(&self) -> bool {
        self.dir != self.usage_dir
    }
    pub(super) fn ready(&self) -> Result<()> {
        if !self.custom() {
            fs::create_dir_all(&self.dir)?;
        }
        ensure!(
            self.dir.is_absolute(),
            "Select an absolute map storage folder."
        );
        real_dir(&self.dir).context(
            "Map storage unavailable. Reconnect the drive or choose a folder in Map Storage",
        )?;
        if let Some(expected) = &self.identity {
            ensure!(id_of(&self.dir)?.as_ref()==Some(expected),"The selected drive or folder has changed. Reconnect it or choose the folder again in Map Storage.");
        }
        Ok(())
    }
    pub(super) fn ensure_writable(&self) -> Result<()> {
        self.ready()?;
        ensure!(
            writable(&self.dir),
            "Map storage is read-only. Choose another folder to make changes."
        );
        Ok(())
    }
    pub(super) fn area_dir(&self) -> Result<()> {
        let dir = self.dir.join("areas");
        if !dir.try_exists()? {
            fs::create_dir(&dir)?;
        }
        real_dir(&dir)
    }
    fn info(&self) -> StorageInfo {
        let mut info = StorageInfo {
            path: self.dir.clone(),
            custom: self.custom(),
            available: false,
            writable: false,
            free_bytes: None,
            used_bytes: 0,
            regions: vec![],
            warning: None,
        };
        let _guard = self.files.lock().unwrap();
        match self.list() {
            Ok(regions) => {
                info.available = true;
                info.writable = writable(&self.dir);
                info.free_bytes = fs2::available_space(&self.dir).ok();
                info.used_bytes = inventory(&regions).values().sum();
                info.regions = regions;
                if !info.writable {
                    info.warning=Some("Read-only storage. Saved maps can still be used. Unlock the drive or choose another folder to make changes.".into());
                }
            }
            Err(e) => {
                *self.graph.lock().unwrap() = None;
                info.warning=Some(format!("Map storage unavailable. Reconnect the drive, check permissions or choose another folder. {e}"));
            }
        }
        info
    }
}

fn check_space(bytes: u64, available: Option<u64>) -> Result<()> {
    let available = available.context("Cannot determine the destination's available space.")?;
    ensure!(
        available >= bytes,
        "Not enough free space to move the maps. Choose a larger drive."
    );
    Ok(())
}

fn check_move(current: &StorageInfo, target: &StorageInfo) -> Result<()> {
    ensure!(
        current.available && current.writable,
        "Reconnect the original drive and enable writing to move its maps."
    );
    ensure!(current.used_bytes > 0, "There are no maps to move.");
    ensure!(
        target.writable,
        "The selected folder must be writable to move files."
    );
    check_space(current.used_bytes, target.free_bytes)?;
    // Reject even byte-identical conflicts. The folder can instead be used
    // directly, with neither collection overwritten or merged implicitly.
    let to = inventory(&target.regions);
    for key in inventory(&current.regions).keys() {
        let path = target.path.join(key);
        ensure!(!to.contains_key(key) && !path.try_exists()?,"A file named {} already exists. Choose a different folder to move maps without overwriting files.",key.display());
    }
    for src in &current.regions {
        ensure!(
            !target.regions.iter().any(|a| a.id == src.id),
            "Another saved area already has ID {}.",
            src.id
        );
    }
    Ok(())
}

impl Storage {
    pub fn new(local: PathBuf, settings: PathBuf) -> Result<Self> {
        let prefs = settings::load_settings(&settings)?;
        let mut current = Router::new(local.join("routing"));
        if let Some(path) = prefs.map_storage_path {
            current = current.at(path.into(), prefs.map_storage_identity);
        }
        Ok(Self {
            current: RwLock::new(current),
            settings,
            cancelled: AtomicBool::new(false),
        })
    }
    pub fn read(&self) -> Result<RwLockReadGuard<'_, Router>> {
        self.current
            .try_read()
            .map_err(|_| anyhow!("Map storage is changing. Try again when the transfer finishes."))
    }
    pub fn status(&self) -> Result<StorageInfo> {
        Ok(self.read()?.info())
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    fn checkpoint(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Acquire),
            "Transfer cancelled. The original location is unchanged."
        );
        Ok(())
    }
    fn target(current: &Router, path: Option<PathBuf>) -> Result<Router> {
        let dir = if let Some(path) = path {
            ensure!(path.is_absolute(), "Choose an existing map storage folder.");
            let chosen = fs::canonicalize(path)
                .context("Cannot access the selected folder. Check the drive and permissions")?;
            real_dir(&chosen)?;
            if fs::canonicalize(&current.usage_dir).ok().as_ref() == Some(&chosen) {
                current.usage_dir.clone()
            } else {
                chosen
            }
        } else {
            current.usage_dir.clone()
        };
        let identity = if dir == current.usage_dir {
            None
        } else {
            id_of(&dir)?
        };
        ensure!(
            dir != current.dir || identity != current.identity,
            "This is already your map storage folder."
        );
        ensure!(
            dir != current.dir.join("areas") && current.dir != dir.join("areas"),
            "Choose a folder outside the internal areas directory."
        );
        let target = current.at(dir, identity);
        target.ready()?;
        Ok(target)
    }
    pub fn preview(&self, path: Option<PathBuf>) -> Result<StoragePlan> {
        let r = self.read()?;
        let target = Self::target(&r, path)?.info();
        let current = r.info();
        let move_error = check_move(&current, &target).err().map(|e| e.to_string());
        Ok(StoragePlan {
            current,
            target,
            move_error,
        })
    }
    pub fn open(&self) -> Result<()> {
        let r = self.read()?;
        r.ready()?;
        #[cfg(target_os = "macos")]
        let mut cmd = Command::new("/usr/bin/open");
        #[cfg(target_os = "windows")]
        let mut cmd = Command::new("explorer.exe");
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let mut cmd = Command::new("xdg-open");
        let mut child = cmd
            .arg(&r.dir)
            .spawn()
            .context("Unable to open the map folder")?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    pub fn change(
        &self,
        path: Option<PathBuf>,
        previous: PathBuf,
        transfer: bool,
        send: impl Fn(Progress) -> Result<()>,
    ) -> Result<Changed> {
        let mut current = self.current.try_write().map_err(|_| {
            anyhow!(
                "Map storage is busy. Finish the current download or route calculation and retry."
            )
        })?;
        self.cancelled.store(false, Ordering::Release);
        ensure!(
            current.dir == previous,
            "The storage folder changed. Review the new location first."
        );
        let target = Self::target(&current, path)?;
        let before = target.info();
        ensure!(
            before.available,
            "Cannot read the selected folder. Check its permissions."
        );
        let mut rollback = Published::new(&target);
        let mut moved = vec![];
        if transfer {
            let source = current.info();
            check_move(&source, &before)?;
            let files = inventory(&source.regions);
            let total = source.used_bytes;
            let mut copied = 0;
            let mut staged = vec![];
            let mut data = vec![0u8; 256 * 1024];

            send(Progress {
                transferred: 0,
                total,
                phase: "copying",
            })?;
            let mut last = Instant::now();
            for (name, len) in &files {
                self.checkpoint()?;
                current.ready()?;
                target.ready()?;
                let src = current.dir.join(name);
                ensure!(
                    fs::symlink_metadata(&src)?.is_file(),
                    "A map file changed during the move."
                );
                let mut input = fs::File::open(&src)?;
                let mut tmp = tempfile::Builder::new()
                    .prefix(".trajectory-transfer-")
                    .tempfile_in(&target.dir)?;
                let mut left = *len;
                while left > 0 {
                    self.checkpoint()?;
                    let size = left.min(data.len() as u64) as usize;
                    input.read_exact(&mut data[..size])?;
                    tmp.write_all(&data[..size])?;
                    left -= size as u64;
                    copied += size as u64;
                    if last.elapsed() >= Duration::from_millis(80) || copied == total {
                        send(Progress {
                            transferred: copied,
                            total,
                            phase: "copying",
                        })?;
                        last = Instant::now();
                    }
                }
                ensure!(
                    input.read(&mut data[..1])? == 0,
                    "A map changed during the move."
                );
                tmp.as_file().sync_all()?;
                staged.push((name.clone(), tmp.into_temp_path()));
            }
            self.checkpoint()?;
            send(Progress {
                transferred: total,
                total,
                phase: "verifying",
            })?;
            ensure!(
                inventory(&current.list()?) == files,
                "The original map inventory changed. Retry."
            );
            staged.sort_by_key(|(p, _)| p.extension().is_some_and(|x| x == "json"));
            if source.regions.iter().any(|a| a.grouped) {
                target.area_dir()?;
            }
            for (key, temp) in staged {
                self.checkpoint()?;
                target.ready()?;
                let path = target.dir.join(key);
                temp.persist_noclobber(&path).with_context(|| {
                    format!(
                        "Could not create {} without overwriting another file",
                        path.display()
                    )
                })?;
                rollback.paths.push(path);
            }
            // Reopen the published names on both volumes. Verify every byte
            // before committing settings or retiring any previous maps.
            let mut verified = vec![0u8; data.len()];
            for (name, len) in &files {
                current.ready()?;
                target.ready()?;
                let src = current.dir.join(name);
                let dst = target.dir.join(name);
                ensure!(
                    fs::symlink_metadata(&src)?.is_file() && fs::symlink_metadata(&dst)?.is_file(),
                    "A file changed during migration."
                );
                let mut input = fs::File::open(src)?;
                let mut output = fs::File::open(dst)?;
                let mut left = *len;
                while left > 0 {
                    self.checkpoint()?;
                    let size = left.min(data.len() as u64) as usize;
                    input.read_exact(&mut data[..size])?;
                    output.read_exact(&mut verified[..size])?;
                    ensure!(
                        data[..size] == verified[..size],
                        "Map verification failed. No originals were removed."
                    );
                    left -= size as u64;
                }
                ensure!(
                    input.read(&mut data[..1])? == 0 && output.read(&mut verified[..1])? == 0,
                    "Map size changed during verification."
                );
            }
            moved = source.regions;
        }
        let storage = target.info();
        ensure!(
            storage.available && storage.regions.len() == before.regions.len() + moved.len(),
            "Could not verify the destination map inventory."
        );
        let dest_files = inventory(&storage.regions);
        ensure!(
            inventory(&moved)
                .iter()
                .all(|(p, n)| dest_files.get(p) == Some(n)),
            "One or more map files failed verification."
        );
        self.checkpoint()?;
        if transfer {
            current.ready()?;
            let total = inventory(&moved).values().sum();
            send(Progress {
                transferred: total,
                total,
                phase: "committing",
            })?;
        }
        self.checkpoint()?;
        target.ready()?;
        settings::update(&self.settings, |cfg| {
            cfg.map_storage_path = if target.custom() {
                Some(
                    target
                        .dir
                        .to_str()
                        .context("Unsupported folder name")?
                        .to_owned(),
                )
            } else {
                None
            };
            cfg.map_storage_identity = target.identity.clone();
            Ok(())
        })?;
        rollback.paths.clear();
        drop(rollback);
        let old = std::mem::replace(&mut *current, target);
        // Settings and destination are durable before any source is removed.
        // An interruption here can leave an extra copy, never a missing map.
        let mut warning = None;
        if transfer {
            let result = (|| -> Result<Removal> {
                let original = old.list()?;
                ensure!(
                    original == moved,
                    "Original maps changed after verification. Original files retained."
                );
                old.remove(moved.into_iter().map(|r| r.id).collect())
            })();
            let detail = match result {
                Ok(r) => r.failed.join(", "),
                Err(e) => e.to_string(),
            };
            if !detail.is_empty() {
                warning=Some(format!("Maps are active in the new folder. Some originals could not be removed. {detail}"));
            }
        }
        Ok(Changed { storage, warning })
    }
}

// Until settings publication, errors and cancellation remove only the files
// this transaction published. TempPath handles unpublished staging files.
struct Published<'a> {
    target: &'a Router,
    paths: Vec<PathBuf>,
}
impl<'a> Published<'a> {
    fn new(target: &'a Router) -> Self {
        Self {
            target,
            paths: vec![],
        }
    }
}
impl Drop for Published<'_> {
    fn drop(&mut self) {
        if !self.paths.is_empty() && self.target.ready().is_ok() {
            for path in self.paths.iter().rev() {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests;
