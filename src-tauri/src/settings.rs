use std::{fs, io::Write, path::Path, sync::Mutex};

static SETTINGS_WRITE: Mutex<()> = Mutex::new(());

use anyhow::{Context, Result};

use crate::models::Settings;

pub fn load_settings(path: &Path) -> Result<Settings> {
    if !path.exists() {
        return Ok(Settings::default());
    }

    let text = fs::read_to_string(path)
        .with_context(|| format!("failed reading settings file {}", path.display()))?;
    let settings = serde_json::from_str(&text)
        .with_context(|| format!("failed parsing settings file {}", path.display()))?;
    Ok(settings)
}

// Serialize read-modify-write transactions, including the scanner finishing
// while a preference changes. Never truncate the last working configuration.
pub fn update(path: &Path, edit: impl FnOnce(&mut Settings) -> Result<()>) -> Result<Settings> {
    let _lock = SETTINGS_WRITE.lock().unwrap();
    let mut value = load_settings(path)?;
    edit(&mut value)?;
    replace(path, &value)?;
    Ok(value)
}

pub fn save_settings(path: &Path, settings: &Settings) -> Result<()> {
    let _lock = SETTINGS_WRITE.lock().unwrap();
    replace(path, settings)
}

fn replace(path: &Path, settings: &Settings) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed creating settings directory {}", parent.display()))?;
    }

    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().context("Missing settings folder")?)?;
    temp.write_all(&serde_json::to_vec_pretty(settings)?)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .with_context(|| format!("failed saving settings file {}", path.display()))?;
    Ok(())
}
