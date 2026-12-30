use super::*;
use std::cell::Cell;
use tempfile::TempDir;
const MAP:&[u8]=br#"<osm version="0.6"><node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.01"/><way id="42"><nd ref="1"/><nd ref="2"/><tag k="highway" v="path"/></way></osm>"#;
const REQUEST: Bounds = [[0., -0.01], [0.17, 0.01]];
fn new() -> Result<(TempDir, Storage, PathBuf, PathBuf)> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let local = root.join("local");
    let settings = root.join("settings.json");
    fs::write(
        &settings,
        br#"{"darkMode":true,"importFolderPath":"Keep this folder"}"#,
    )?;
    let storage = Storage::new(local.clone(), settings)?;
    let target = root.join("Clé USB 地図 with spaces");
    fs::create_dir(&target)?;
    Ok((tmp, storage, local.join("routing"), target))
}
fn go(s: &Storage, target: Option<PathBuf>, copy: bool) -> Result<Changed> {
    s.change(target, s.status()?.path, copy, |_| Ok(()))
}
fn can_route(s: &Storage) -> bool {
    s.read()
        .unwrap()
        .route([0.002, 0.], [0.008, 0.], Profile::Hike)
        .is_ok()
}
fn sample(dir: &Path, id: &str) -> Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(format!("{id}.osm")), MAP)?;
    fs::write(
        dir.join(format!("{id}.json")),
        serde_json::to_vec(&serde_json::json!({
            "id":id,"name":"Trail","bounds":[[0.,0.],[0.01,0.]],"requestedBounds":[[0.,-0.01],[0.085,0.01]]
        }))?,
    )?;
    Ok(())
}
#[test]
fn default_switch_to_existing_restart_and_restore() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    let initial = s.status()?;
    assert!(!initial.custom && initial.writable && initial.free_bytes.is_some());
    assert_eq!(initial.path, default);
    assert_eq!(initial.used_bytes, 0);
    sample(&target, "123")?;
    let plan = s.preview(Some(target.clone()))?;
    assert_eq!(plan.target.regions.len(), 1);
    assert!(!can_route(&s));
    let changed = go(&s, Some(target.clone()), false)?;
    assert_eq!(changed.storage.path, target);
    assert!(can_route(&s));
    assert_eq!(s.read()?.overlay(REQUEST)?.lines.len(), 1);
    let cfg = settings::load_settings(&s.settings)?;
    assert!(cfg.dark_mode);
    assert_eq!(cfg.import_folder_path.as_deref(), Some("Keep this folder"));
    let reopened = Storage::new(default.parent().unwrap().into(), s.settings.clone())?;
    assert_eq!(reopened.status()?.path, target);
    assert!(can_route(&reopened));
    go(&reopened, None, false)?;
    assert!(!can_route(&reopened));
    assert_eq!(reopened.status()?.path, default);
    assert!(settings::load_settings(&reopened.settings)?
        .map_storage_path
        .is_none());
    assert_eq!(fs::read(target.join("123.osm"))?, MAP);
    Ok(())
}

#[test]
fn move_shared_files_partial_group_quotas_and_unrelated_files() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    sample(&default, "123")?;
    let src = default.join("original file.osm");
    fs::write(&src, MAP)?;
    s.read()?.data(DataAction::Import { path: src.clone() })?;
    for name in ["Group A", "Group B"] {
        let group = s.read()?.area(AreaAction::Create {
            bounds: REQUEST,
            name: name.into(),
        })?;
        assert_eq!(group.sections[0].source.as_deref(), Some("123"));
        assert!(group.sections[1].source.is_none());
    }
    let unrelated = [
        "personal.txt",
        "4321.json",
        "4321.osm",
        "areas/abc.json",
        "overpass-usage.json",
    ];
    for name in unrelated {
        fs::write(default.join(name), b"untouched")?;
    }
    fs::write(target.join("photo.jpg"), b"photo")?;
    let files = inventory(&s.status()?.regions);
    let originals = files
        .keys()
        .map(|p| (p.clone(), fs::read(default.join(p)).unwrap()))
        .collect::<Vec<_>>();
    let expected = originals.iter().map(|(_, b)| b.len() as u64).sum::<u64>();
    assert_eq!(files.len(), 6);
    assert_eq!(s.status()?.used_bytes, expected);
    let transferred = Cell::new(0);
    let result = s.change(Some(target.clone()), default.clone(), true, |p| {
        assert_eq!(p.total, expected);
        assert!(p.transferred >= transferred.get());
        transferred.set(p.transferred);
        assert!(s.read().is_err());
        Ok(())
    })?;
    assert_eq!(transferred.get(), expected);
    assert!(result.warning.is_none());
    assert!(can_route(&s));
    for (name, expected) in originals {
        assert_eq!(fs::read(target.join(&name))?, expected);
        assert!(!default.join(name).exists());
    }
    for name in unrelated {
        assert_eq!(fs::read(default.join(name))?, b"untouched");
    }
    assert_eq!(fs::read(&src)?, MAP);
    assert_eq!(fs::read(target.join("photo.jpg"))?, b"photo");
    assert_eq!(s.read()?.usage_dir, default);
    assert!(!target.join("overpass-usage.json").exists());
    let moved = s.status()?.regions;
    let groups: Vec<_> = moved.iter().filter(|r| r.grouped).collect();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|r| r.sections[1].source.is_none()));
    s.read()?.remove(vec!["123".into(), groups[0].id.clone()])?;
    assert!(can_route(&s));
    assert!(target.join("123.osm").exists());
    let returned = go(&s, None, true)?;
    assert_eq!(returned.storage.regions.len(), 2);
    assert!(default.join("123.osm").exists());
    assert!(can_route(&s));
    assert!(target.join("photo.jpg").exists());
    Ok(())
}

#[test]
fn cancellation_and_interrupted_copy_retain_source_and_settings() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    sample(&default, "123")?;
    let before = fs::read(&s.settings)?;
    for timing in ["copying", "verifying", "committing", "lost channel"] {
        let attempt = s.change(Some(target.clone()), default.clone(), true, |p| {
            if timing == "lost channel" && p.transferred > 0 {
                anyhow::bail!("interrupted");
            }
            if timing == p.phase && p.transferred > 0 {
                s.cancel();
            }
            Ok(())
        });
        assert!(attempt.is_err());
        assert_eq!(fs::read(&s.settings)?, before);
        assert!(can_route(&s));
        assert_eq!(s.status()?.path, default);
        assert_eq!(fs::read(default.join("123.osm"))?, MAP);
        assert_eq!(fs::read_dir(&target)?.count(), 0);
    }
    let held = s.read()?;
    assert!(s
        .change(Some(target.clone()), default.clone(), true, |_| Ok(()))
        .is_err());
    drop(held);
    assert_eq!(fs::read(&s.settings)?, before);
    Ok(())
}

#[test]
fn conflicts_and_capacity_are_checked_again_at_commit() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    sample(&default, "123")?;
    assert!(check_space(10, Some(9)).is_err());
    assert!(check_space(1, None).is_err());
    assert!(check_space(10, Some(10)).is_ok());
    let mut plan = s.preview(Some(target.clone()))?;
    assert!(plan.move_error.is_none());
    plan.target.free_bytes = Some(plan.current.used_bytes - 1);
    assert!(check_move(&plan.current, &plan.target).is_err());
    let collision = target.join("123.json");
    let fail = s.change(Some(target.clone()), default.clone(), true, |p| {
        if p.phase == "verifying" {
            fs::write(&collision, b"different user file")?;
        }
        Ok(())
    });
    assert!(fail.is_err());
    assert!(!target.join("123.osm").exists());
    assert_eq!(fs::read(&collision)?, b"different user file");
    assert!(s.preview(Some(target.clone()))?.move_error.is_some());
    sample(&target, "123")?;
    assert!(go(&s, Some(target.clone()), true).is_err());
    assert!(can_route(&s));
    assert_eq!(fs::read(default.join("123.osm"))?, MAP);
    assert_eq!(fs::read(target.join("123.osm"))?, MAP);
    Ok(())
}
#[test]
fn missing_storage_never_falls_back_or_creates_a_mount() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    sample(&default, "987")?;
    sample(&target, "123")?;
    go(&s, Some(target.clone()), false)?;
    assert!(can_route(&s));
    let unplugged = target.with_file_name("offline");
    fs::rename(&target, &unplugged)?;
    let status = s.status()?;
    assert!(!status.available && !status.writable && status.warning.is_some());
    assert!(status.regions.is_empty());
    assert!(!can_route(&s));
    assert!(s
        .read()?
        .data(DataAction::Import {
            path: default.join("987.osm")
        })
        .is_err());
    assert!(s
        .read()?
        .area(AreaAction::Create {
            bounds: REQUEST,
            name: "No".into()
        })
        .is_err());
    assert!(!target.exists());
    fs::rename(&unplugged, &target)?;
    assert!(s.status()?.available);
    assert!(can_route(&s));
    fs::rename(&target, &unplugged)?;
    go(&s, None, false)?;
    assert_eq!(s.status()?.regions[0].id, "987");
    assert!(!target.exists());
    Ok(())
}
#[cfg(unix)]
#[test]
fn read_only_volume_and_unrelated_links() -> Result<()> {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let (_tmp, s, default, target) = new()?;
    sample(&target, "123")?;
    sample(&default, "321")?;
    symlink(default.join("321.osm"), target.join("321.osm"))?;
    symlink(default.join("321.json"), target.join("321.json"))?;
    symlink(&default, target.join("areas"))?;
    fs::set_permissions(&target, fs::Permissions::from_mode(0o555))?;
    let selected = go(&s, Some(target.clone()), false)?.storage;
    assert!(selected.available && !selected.writable);
    assert_eq!(selected.regions.len(), 1);
    assert!(can_route(&s));
    assert!(s.read()?.remove(vec!["123".into()]).is_err());
    assert!(s
        .read()?
        .data(DataAction::Import {
            path: default.join("321.osm")
        })
        .is_err());
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755))?;
    assert!(s.status()?.writable);
    assert!(s
        .read()?
        .area(AreaAction::Create {
            bounds: REQUEST,
            name: "Refuse link".into()
        })
        .is_err());
    assert_eq!(fs::read(default.join("321.osm"))?, MAP);
    assert!(!default.join("areas").exists());
    Ok(())
}

#[test]
fn changed_bytes_trigger_rollback_before_any_source_deletion() -> Result<()> {
    let (_tmp, s, default, target) = new()?;
    sample(&default, "123")?;
    let before = fs::read(&s.settings)?;
    let original = default.join("123.osm");
    let altered = String::from_utf8(MAP.to_vec())?.replace("0.01", "0.02");
    let error = s.change(Some(target.clone()), default.clone(), true, |event| {
        if event.phase == "verifying" {
            fs::write(&original, &altered)?;
        }
        Ok(())
    });
    assert!(error.is_err());
    assert_eq!(fs::read(&s.settings)?, before);
    assert_eq!(fs::read_to_string(&original)?, altered);
    assert_eq!(fs::read_dir(&target)?.count(), 0);
    assert_eq!(s.status()?.path, default);
    assert!(can_route(&s));
    Ok(())
}
