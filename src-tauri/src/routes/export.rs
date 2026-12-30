use super::{fit, gpx, model::*};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, io::Write, path::Path};

#[derive(Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Preserve,
    Edit,
    Fresh,
}

#[derive(Deserialize)]
pub struct Options {
    pub kind: Kind,
    pub policy: Policy,
    pub metadata: Metadata,
    pub keep: BTreeSet<String>,
}

#[derive(Default, Serialize)]
pub struct Report {
    pub retained: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    pub generated: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn open(path: &Path) -> Result<Document> {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_lowercase();
    ensure!(
        matches!(ext.as_str(), "gpx" | "fit"),
        "Choose a GPX or FIT file."
    );
    let stat = fs::metadata(path)?;
    ensure!(
        stat.is_file() && stat.len() > 0 && stat.len() <= 128 * 1024 * 1024,
        "Select a nonempty route file up to 128 MB."
    );
    let bytes = fs::read(path)?;
    let mut doc = if ext == "fit" {
        fit::read(&bytes)?
    } else {
        gpx::read(&bytes)?
    };
    doc.filename = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    doc.raw = bytes.into();
    Ok(doc)
}

fn cleaned(input: &Document, options: &Options) -> Result<Document> {
    let mut doc = input.clone();
    let fresh = options.policy == Policy::Fresh;
    if options.policy != Policy::Preserve {
        doc.metadata = options.metadata.clone();
    }
    doc.metadata.retain(|_, v| !v.trim().is_empty());
    for (key, val) in &doc.metadata {
        ensure!(
            !key.is_empty()
                && key.len() <= 256
                && val.len() <= 16384
                && !key
                    .chars()
                    .chain(val.chars())
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r')),
            "Invalid or oversized metadata field."
        );
    }
    if let Some(t) = doc.metadata.get("dateTime") {
        chrono::DateTime::parse_from_rfc3339(t).context("Invalid date or time zone")?;
    }
    let keep = |k: &str| options.keep.contains(k);
    ensure!(
        !fresh || !keep("time"),
        "Start fresh removes the original point times."
    );
    let filter = |p: &mut Point| {
        if !keep("time") {
            p.time = None;
        }
        if !keep("elevation") {
            p.elevation = None;
        }
        p.sensors.retain(|k, _| {
            keep(if MEASUREMENTS.contains(&k.as_str()) {
                k
            } else {
                "other"
            })
        });
    };
    for part in &mut doc.parts {
        if fresh || doc.metadata.get("name") != input.metadata.get("name") {
            part.title = None;
        }
        if !MEASUREMENTS.iter().all(|key| keep(key)) || fresh {
            filter(&mut part.start);
            for leg in &mut part.legs {
                for p in std::sync::Arc::make_mut(&mut leg.points) {
                    filter(p);
                }
            }
        }
    }
    Ok(doc)
}

fn measures(doc: &Document) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for p in doc.parts.iter().flat_map(Part::points) {
        if p.time.is_some() {
            keys.insert("Point times".to_owned());
        }
        if p.elevation.is_some() {
            keys.insert("Elevation".to_owned());
        }
        keys.extend(p.sensors.keys().cloned());
    }
    keys
}

pub fn prepare(input: &Document, opts: &Options, maker: bool) -> Result<(Vec<u8>, Report)> {
    input.validate()?;
    let kind = opts.kind;
    ensure!(kind != Kind::Draft, "Choose a file format.");
    ensure!(
        kind != Kind::Activity || (!maker && input.kind == Kind::Activity && !input.edited),
        "Only original FIT Activities may be saved as activities."
    );
    let fresh = opts.policy == Policy::Fresh;
    let all = MEASUREMENTS.iter().all(|k| opts.keep.contains(*k));
    let same = input.kind == kind && !input.edited && !input.raw.is_empty();
    let copy = same && (kind.fit() || input.gpx11) && opts.policy == Policy::Preserve && all;
    let rewrite =
        same && kind.fit() && (kind == Kind::Activity || (!fresh && opts.keep.contains("time")));
    let mut doc = cleaned(input, opts)?;
    // An input file date may be identical to its first sample. Do not reuse
    // that date as an implicit time origin when point timestamps are disabled.
    if kind.fit()
        && !opts.keep.contains("time")
        && doc.metadata.get("dateTime") == input.metadata.get("dateTime")
        && !fresh
    {
        doc.metadata.remove("dateTime");
    }
    let mut report = Report::default();
    let bytes = if copy {
        input.raw.as_ref().clone()
    } else if rewrite {
        fit::rewrite(input, &doc, &opts.keep, fresh)?
    } else if kind == Kind::Course {
        fit::course(&doc)?
    } else {
        gpx::encode(&doc, kind)?
    };
    // Verify the exact bytes presented for saving. Never derive a preview from
    // the form alone: defaults, precision and unsupported fields can differ.
    let output = if kind.fit() {
        fit::read(&bytes)?
    } else {
        gpx::read(&bytes)?
    };
    ensure!(
        output.kind == kind && output.count() == input.count(),
        "Output validation failed. GPS point count or file type changed."
    );
    let mut max_error = 0.0f64;
    for (a, b) in input
        .parts
        .iter()
        .flat_map(Part::points)
        .zip(output.parts.iter().flat_map(Part::points))
    {
        max_error = max_error.max(distance(a.xy, b.xy));
    }
    ensure!(
        max_error <= 0.02,
        "Output validation failed. GPS geometry changed."
    );
    report.retained.push(format!(
        "{} GPS coordinates · {} segment(s)",
        output.count(),
        output.parts.len()
    ));
    for (k, v) in &input.metadata {
        if fresh || !output.metadata.contains_key(k) {
            report.removed.push(format!("{k} · {v}"));
        }
    }
    for (k, v) in &output.metadata {
        match input.metadata.get(k).filter(|_| !fresh) {
            Some(old) if old == v => report.retained.push(format!("{k} · {v}")),
            Some(old) => report.modified.push(format!("{k} · {old} → {v}")),
            None if opts.policy != Policy::Preserve && opts.metadata.contains_key(k) => {
                report.modified.push(format!("{k} · {v}"))
            }
            None => report.generated.push(format!("{k} · {v}")),
        }
    }
    let before = measures(input);
    let after = measures(&output);
    for k in before.union(&after) {
        if k == "Point times" && !opts.keep.contains("time") && after.contains(k) {
            if before.contains(k) {
                report.removed.push("Original time of day and date".into());
            }
            report.generated.push(
                if kind == Kind::Activity {
                    "Required activity timeline with original intervals and a new start"
                } else {
                    "Required course timestamps at one-second intervals"
                }
                .into(),
            );
        } else if !after.contains(k) {
            report.removed.push(k.clone());
            if opts.keep.contains(k)
                || (!MEASUREMENTS.contains(&k.as_str())
                    && opts.keep.contains("other")
                    && !matches!(k.as_str(), "Elevation" | "Point times"))
            {
                report
                    .warnings
                    .push(format!("{k} is unavailable in this output."));
            }
        } else if !before.contains(k) {
            report.generated.push(k.clone());
        } else if k == "Point times"
            && rewrite
            && input.metadata.get("dateTime") != doc.metadata.get("dateTime")
        {
            report
                .modified
                .push("Point times shifted to the selected start".into());
        } else {
            report.retained.push(k.clone());
        }
    }
    if copy {
        report
            .retained
            .push("Original file bytes, including hidden fields and extensions".into());
    }
    if kind.fit() && !copy {
        report
            .generated
            .push("FIT definitions and checksums".into());
        if !rewrite || opts.policy != Policy::Preserve {
            for (key, sub) in [("sport", false), ("subSport", true)] {
                if let Some(v) = doc.metadata.get(key) {
                    if fit::sport(&doc.metadata, sub) == 0
                        && !v.eq_ignore_ascii_case("generic")
                        && (!rewrite || input.metadata.get(key) != Some(v))
                    {
                        report.warnings.push(format!("FIT has no supported {key} code for {v}. The device field is generic and the original label is in the memo."));
                    }
                }
            }
        }
        if !rewrite {
            report
                .generated
                .push("Course lap, cumulative distances and timer events".into());
            if doc
                .parts
                .iter()
                .flat_map(Part::points)
                .any(|p| p.time.is_none())
            {
                report.generated.push("Missing course times use one-second steps from the selected time or 2000-01-01 UTC".into());
            }
            report.warnings.push("FIT rounds coordinates to semicircles, times to seconds and measurements to FIT precision.".into());
        }
        report.warnings.push(
            "Additional text and tags use a Trajectory FIT memo. Other apps may ignore it.".into(),
        );
        if doc.parts.len() > 1 {
            report.warnings.push("FIT readers may join disconnected segments. Trajectory stores breaks in a memo and excludes gaps from distance.".into());
        }
    }
    if !kind.fit() && !input.kind.fit() && input.kind != Kind::Draft && !input.gpx11 {
        report
            .generated
            .push("GPX 1.1 namespace and document structure".into());
    }
    if kind == Kind::Route && doc.parts.len() > 1 {
        report
            .warnings
            .push("Each disconnected segment becomes a separate GPX route.".into());
    }
    if !copy
        && !kind.fit()
        && after
            .iter()
            .any(|k| !matches!(k.as_str(), "Elevation" | "Point times"))
    {
        report
            .warnings
            .push("GPX sensor extensions may be ignored by other readers.".into());
    }
    if doc.edited && doc.kind != Kind::Draft {
        report.warnings.push(
            "Only the geometry and measurements remaining after route edits are exported.".into(),
        );
    }
    if fresh || input.metadata.get("name") != doc.metadata.get("name") {
        for title in input
            .parts
            .iter()
            .filter_map(|p| p.title.as_ref())
            .collect::<BTreeSet<_>>()
        {
            report.removed.push(format!("Track title · {title}"));
        }
    }
    if !copy {
        let mut dropped = vec![];
        for extra in &input.extras {
            if rewrite && output.extras.contains(extra) {
                report.retained.push(extra.clone());
            } else {
                dropped.push(extra.clone());
            }
        }
        if !dropped.is_empty() {
            report
                .warnings
                .push(format!("This export omits {}.", dropped.join(", ")));
            report.removed.extend(dropped);
        }
        if fresh || (rewrite && !all) {
            report
                .removed
                .push("Hidden extensions and unsupported auxiliary data".into());
            if rewrite {
                report.warnings.push("Filtering FIT data removes developer fields, auxiliary messages and non-timer events. Numeric summaries are limited to supported fields.".into());
            }
        }
    }
    Ok((bytes, report))
}

pub fn save(path: &Path, kind: Kind, bytes: &[u8]) -> Result<()> {
    let ext = if kind.fit() { "fit" } else { "gpx" };
    ensure!(
        path.extension()
            .is_some_and(|v| v.eq_ignore_ascii_case(ext)),
        "Use a .{ext} filename."
    );
    let mut temp =
        tempfile::NamedTempFile::new_in(path.parent().context("Choose a destination folder")?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).context("Cannot save here. Choose a new filename in a writable folder. Existing files are never replaced.")?;
    Ok(())
}
