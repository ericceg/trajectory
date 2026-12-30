use super::{model::*, wire::*};
use crate::parser::{fit_value_as_f64, fit_value_as_time, normalize_fit_position};
use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, Utc};
use fitparser::{
    profile::{
        field_types::{Sport, SubSport},
        MesgNum,
    },
    FitDataRecord, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const EPOCH: i64 = 631065600;
const DEFAULT_TIME: u32 = (946684800 - EPOCH) as u32;
const PREFIX: &[u8] = b"Trajectory/1 ";
const SENSORS: &[(&str, u8, u8, f64)] = &[
    ("heartRate", 3, 2, 1.),
    ("cadence", 4, 2, 1.),
    ("power", 7, 0x84, 1.),
    ("speed", 73, 0x86, 1000.),
    ("temperature", 13, 1, 1.),
    ("grade", 9, 0x83, 100.),
    ("accuracy", 31, 2, 1.),
    ("verticalSpeed", 32, 0x83, 1000.),
    ("verticalOscillation", 39, 0x84, 10.),
    ("stanceTime", 41, 0x84, 10.),
    ("respirationRate", 108, 0x84, 100.),
    ("depth", 92, 0x86, 1000.),
];

pub fn is_course(records: &[FitDataRecord]) -> bool {
    // Navigation metadata may be embedded in a recording. Prefer the file
    // type, matching the converter, before falling back to course messages.
    if let Some(field) = records
        .iter()
        .find(|r| r.kind() == MesgNum::FileId)
        .and_then(|r| r.fields().iter().find(|f| f.name() == "type"))
    {
        let value = field.value();
        match (value.to_string().as_str(), fit_value_as_f64(value)) {
            ("activity", _) | (_, Some(4.)) => return false,
            ("course", _) | (_, Some(6.)) => return true,
            _ => {}
        }
    }
    records.iter().any(|r| r.kind() == MesgNum::Course)
}

// FIT Memo Glob carries UTF-8 text. This namespaced payload is supplementary:
// device navigation never needs it, only Trajectory uses the tag and break table.
#[derive(Default, Serialize, Deserialize)]
struct Notes {
    metadata: Metadata,
    parts: Vec<(usize, usize, Option<String>)>,
}

fn notes(doc: &Document, enc: &mut Encoder, activity: bool) -> Result<()> {
    let mut notes = Notes::default();
    for (key, value) in &doc.metadata {
        if !matches!(
            key.as_str(),
            "manufacturer" | "product" | "serial" | "device"
        ) {
            notes.metadata.insert(key.clone(), value.clone());
        }
    }
    if doc.parts.len() > 1 {
        notes.parts = doc
            .parts
            .iter()
            .map(|part| (part.track, part.points().count(), part.title.clone()))
            .collect();
    }
    if notes.metadata.is_empty() && notes.parts.is_empty() {
        return Ok(());
    }
    for (i, chunk) in serde_json::to_vec(&notes)?.chunks(230).enumerate() {
        enc.push(
            145,
            vec![
                u32f(250, i as u32),
                u16f(1, if activity { 18 } else { 31 }),
                u16f(2, 0),
                Field::int(3, 2, if activity { 110 } else { 5 }),
                Field::new(4, 10, [PREFIX, chunk].concat()),
            ],
        )?;
    }
    Ok(())
}

pub fn read(bytes: &[u8]) -> Result<Document> {
    let mut doc = Document::default();
    let mut text = vec![];
    let mut first = true;
    let mut record_count = 0;
    visit(bytes, |msg| {
        if first {
            ensure!(msg.num == 0, "FIT File ID must be the first message.");
            doc.kind = match msg.number(0) {
                Some(4) => Kind::Activity,
                Some(6) => Kind::Course,
                _ => bail!("Choose a FIT Course or GPS Activity."),
            };
            for (id, key) in [(1, "manufacturer"), (2, "product"), (3, "serial")] {
                if let Some(n) = msg
                    .number(id)
                    .filter(|n| if id == 3 { *n != 0 } else { *n != 65535 })
                {
                    doc.metadata.insert(key.into(), n.to_string());
                }
            }
            first = false;
        } else if msg.num == 0 {
            bail!("Multiple FIT files are unsupported.");
        }
        if msg.num == 20 {
            record_count += 1;
            ensure!(
                record_count <= 1_000_000,
                "Split this FIT file into smaller recordings before importing."
            );
        }
        if msg.num == 145 {
            if let Some(chunk) = msg.get(4).and_then(|v| v.strip_prefix(PREFIX)) {
                text.extend_from_slice(chunk);
            } else {
                doc.extras.insert("memo".into());
            }
        }
        if msg.fields.iter().any(|f| f.dev) {
            doc.extras.insert("developer fields".into());
        }
        Ok(())
    })?;
    let records = fitparser::from_bytes(bytes).context("Unable to decode FIT records")?;
    let mut points = vec![];
    let mut breaks = vec![];
    let mut pause = false;
    let mut timer = 0.;
    for record in &records {
        let kind = record.kind();
        let get = |s: &str| {
            record
                .fields()
                .iter()
                .find(|f| f.name() == s)
                .map(|f| f.value())
        };
        match kind {
            MesgNum::Record => {
                let mut pos = [None, None];
                let mut p = Point::default();
                for f in record.fields() {
                    let n = f.name();
                    if let Some(v) = fit_value_as_f64(f.value()) {
                        match n {
                            "position_long" | "position_lat" => {
                                pos[(n == "position_lat") as usize] =
                                    Some(normalize_fit_position(n, f.units(), v))
                            }
                            "enhanced_altitude" => p.elevation = Some(v),
                            "altitude" if p.elevation.is_none() => p.elevation = Some(v),
                            "altitude" | "distance" => {}
                            _ => {
                                let key = match n {
                                    "enhanced_speed" | "speed" => "speed",
                                    "heart_rate" => "heartRate",
                                    "gps_accuracy" => "accuracy",
                                    "vertical_speed" => "verticalSpeed",
                                    "vertical_oscillation" => "verticalOscillation",
                                    "stance_time" => "stanceTime",
                                    "enhanced_respiration_rate" => "respirationRate",
                                    _ => n,
                                };
                                if SENSORS.iter().any(|s| s.0 == key) {
                                    if n != "speed" || !p.sensors.contains_key("speed") {
                                        p.sensors.insert(key.into(), v);
                                    }
                                } else {
                                    doc.extras.insert(format!("record {n}"));
                                }
                            }
                        }
                    } else if n == "timestamp" {
                        p.time = fit_value_as_time(f.value());
                    } else if !matches!(f.value(), Value::Invalid) {
                        doc.extras.insert(format!("record {n}"));
                    }
                }
                if let [Some(x), Some(y)] = pos {
                    if pause && !points.is_empty() {
                        breaks.push(points.len());
                    }
                    pause = false;
                    p.xy = [x, y];
                    points.push(p);
                } else {
                    doc.extras.insert("records without GPS".into());
                }
            }
            MesgNum::Event => {
                if get("event").is_some_and(|v| v.to_string() == "timer") {
                    if get("event_type").is_some_and(|v| v.to_string().starts_with("stop")) {
                        pause = true;
                    }
                } else {
                    doc.extras.insert("non-timer events".into());
                }
            }
            MesgNum::FileId
            | MesgNum::DeviceInfo
            | MesgNum::Session
            | MesgNum::Course
            | MesgNum::Sport => {
                if kind == MesgNum::DeviceInfo {
                    doc.extras.insert("device details".into());
                }
                if kind == MesgNum::Session {
                    timer += get("total_timer_time")
                        .and_then(fit_value_as_f64)
                        .unwrap_or(0.);
                    doc.extras.insert("session summaries".into());
                }
                for f in record.fields() {
                    let name = match f.name() {
                        "product_name" => "device",
                        "sport" => "sport",
                        "sub_sport" => "subSport",
                        "name" if kind == MesgNum::Course => "name",
                        "sport_profile_name" | "name" => "activityName",
                        "time_created" | "start_time" => "dateTime",
                        _ => continue,
                    };
                    if let Value::String(v) = f.value() {
                        if !v.is_empty() {
                            doc.metadata.entry(name.into()).or_insert_with(|| v.clone());
                        }
                    } else if let Some(t) = fit_value_as_time(f.value()) {
                        doc.metadata
                            .entry(name.into())
                            .or_insert_with(|| t.to_rfc3339());
                    }
                }
            }
            MesgNum::Lap => {
                if doc.kind == Kind::Activity {
                    doc.extras.insert("lap summaries".into());
                }
            }
            MesgNum::MemoGlob | MesgNum::Activity => {}
            _ => {
                doc.extras.insert(kind.to_string());
            }
        }
    }
    if timer > 0. {
        doc.duration = Some(timer);
    }
    let mut notes = Notes::default();
    if !text.is_empty() {
        notes = serde_json::from_slice(&text).context("Invalid Trajectory FIT memo")?;
        doc.metadata.extend(notes.metadata);
    }
    if notes.parts.is_empty() {
        let mut start = 0;
        for end in breaks.into_iter().chain(std::iter::once(points.len())) {
            if end > start {
                notes.parts.push((1, end - start, None));
            }
            start = end;
        }
    }
    let mut iter = points.into_iter();
    for (track, n, title) in notes.parts {
        ensure!(n > 0 && n <= iter.len(), "Invalid FIT segment length.");
        doc.parts.push(Part::imported(
            track,
            title,
            iter.by_ref().take(n).collect(),
        )?);
    }
    ensure!(iter.len() == 0, "Incomplete FIT segment table.");
    doc.validate()?;
    Ok(doc)
}

fn date(t: DateTime<Utc>) -> Result<u32> {
    let sec = t.timestamp() - EPOCH;
    ensure!(
        (0x10000000..u32::MAX as i64).contains(&sec),
        "Date outside the FIT timestamp range."
    );
    Ok(sec as u32)
}

fn start(meta: &Metadata) -> Result<Option<u32>> {
    meta.get("dateTime").map(|t| date(t.parse()?)).transpose()
}

pub(super) fn sport(meta: &Metadata, sub: bool) -> u8 {
    let value = meta
        .get(if sub { "subSport" } else { "sport" })
        .map(|s| s.to_lowercase().replace([' ', '-'], "_"))
        .unwrap_or_default();
    if sub {
        SubSport::from(value.as_str()).as_u8()
    } else {
        match value.as_str() {
            "run" => 1,
            "ride" | "bike" => 2,
            "walk" => 11,
            "hike" => 17,
            _ => Sport::from(value.as_str()).as_u8(),
        }
    }
}

fn file_id(meta: &Metadata, activity: bool, created: u32) -> Result<Vec<Field>> {
    let get = |k: &str, d: u32| -> Result<u32> {
        Ok(meta.get(k).map(|s| s.parse()).transpose()?.unwrap_or(d))
    };
    let serial = get(
        "serial",
        (Utc::now().timestamp_nanos_opt().unwrap_or(1) as u32).max(1),
    )?;
    let maker = get("manufacturer", 255)?;
    let product = get("product", 1)?;
    ensure!(
        serial > 0 && maker < 65535 && product < 65535,
        "Invalid FIT serial or manufacturer/product number."
    );
    let mut fields = vec![
        en(0, if activity { 4 } else { 6 }),
        u16f(1, maker as u16),
        u16f(2, product as u16),
        Field::int(3, 0x8c, serial as i64),
        u32f(4, created),
    ];
    if let Some(s) = meta.get("device") {
        fields.push(Field::string(8, s)?);
    }
    Ok(fields)
}

fn pos(id: u8, v: f64) -> Field {
    let x = (v * (2147483648.0 / 180.)).round() as i64;
    Field::int(id, 0x85, if x >= 2147483647 { -2147483648 } else { x })
}

fn scaled(id: u8, ty: u8, value: f64, key: &str) -> Result<Field> {
    let (min, max) = match ty {
        1 => (-128, 126),
        2 => (0, 254),
        0x83 => (-32768, 32766),
        0x84 => (0, 65534),
        _ => (0, 4294967294i64),
    };
    let n = value.round() as i64;
    ensure!(
        (min..=max).contains(&n),
        "{key} exceeds FIT limits. Exclude it or choose GPX."
    );
    Ok(Field::int(id, ty, n))
}

pub fn course(doc: &Document) -> Result<Vec<u8>> {
    let mut enc = Encoder::default();
    let meta = &doc.metadata;
    let mut records = vec![];
    let mut meters = 0.;
    let mut previous_time = None;
    let requested_time = start(meta)?;
    let mut last = None;
    for part in &doc.parts {
        let mut prev = None;
        for p in part.points() {
            if let Some(a) = prev {
                meters += distance(a, p.xy);
            }
            prev = Some(p.xy);
            let t = if let Some(t) = p.time {
                date(t)?
            } else {
                previous_time
                    .map(|v: u32| v.saturating_add(1))
                    .or(requested_time)
                    .unwrap_or(DEFAULT_TIME)
            };
            ensure!(previous_time.is_none_or(|prev| t>=prev) && t!=u32::MAX,"Point times are out of order. Turn off point timestamps to generate course timing.");
            previous_time = Some(t);
            records.push((p, meters, t));
            last = Some(p.xy);
        }
    }
    let (a, _, begin) = records[0];
    let b = last.context("Empty course")?;
    let end = previous_time.unwrap();
    enc.push(0, file_id(meta, false, requested_time.unwrap_or(begin))?)?;
    let name = meta
        .get("name")
        .or_else(|| meta.get("activityName"))
        .map(String::as_str)
        .unwrap_or("Course");
    enc.push(
        31,
        vec![
            en(4, sport(meta, false)),
            Field::string(5, name)?,
            en(7, sport(meta, true)),
        ],
    )?;
    enc.push(
        19,
        vec![
            u32f(253, end),
            u32f(2, begin),
            pos(3, a.xy[1]),
            pos(4, a.xy[0]),
            pos(5, b[1]),
            pos(6, b[0]),
            scaled(9, 0x86, meters * 100., "Distance")?,
        ],
    )?;
    enc.push(21, vec![u32f(253, begin), en(0, 0), en(1, 0)])?;
    for (p, m, t) in records {
        let mut fields = vec![
            u32f(253, t),
            pos(0, p.xy[1]),
            pos(1, p.xy[0]),
            scaled(5, 0x86, m * 100., "Distance")?,
        ];
        if let Some(h) = p.elevation {
            let v = (h + 500.) * 5.;
            fields.push(scaled(
                if v <= 65534. { 2 } else { 78 },
                if v <= 65534. { 0x84 } else { 0x86 },
                v,
                "Elevation",
            )?);
        }
        for &(key, id, ty, scale) in SENSORS {
            if let Some(v) = p.sensors.get(key) {
                if key == "speed" && v * scale <= 65534. {
                    fields.push(scaled(6, 0x84, v * scale, key)?);
                } else {
                    fields.push(scaled(id, ty, v * scale, key)?);
                }
            }
        }
        enc.push(20, fields)?;
    }
    enc.push(21, vec![u32f(253, end), en(0, 0), en(1, 9)])?;
    notes(doc, &mut enc, false)?;
    Ok(enc.finish())
}

fn group(msg: u16, id: u8) -> Option<&'static str> {
    Some(match (msg, id) {
        (20, 2 | 78)
        | (18, 22 | 23 | 49 | 50 | 71 | 126..=128 | 199 | 200)
        | (19, 21 | 22 | 42 | 43 | 62 | 112..=114 | 156 | 157) => "elevation",
        (20, 3) | (18, 16 | 17 | 64 | 65) | (19, 15 | 16 | 57 | 63) => "heartRate",
        (20, 4 | 18 | 19 | 52 | 53)
        | (18, 10 | 18 | 19 | 67 | 92..=94)
        | (19, 10 | 17 | 18 | 59 | 80..=82) => "cadence",
        (20, 7 | 28 | 29) | (18, 20 | 21 | 34 | 45 | 48 | 68) | (19, 19 | 20 | 33 | 41 | 60) => {
            "power"
        }
        (20, 6 | 8 | 17 | 73)
        | (18, 14 | 15 | 66 | 124 | 125 | 211)
        | (19, 13 | 14 | 58 | 110 | 111 | 161) => "speed",
        (20, 13 | 139) | (18, 57 | 58 | 150 | 208..=210) | (19, 50 | 51 | 124 | 158..=160) => {
            "temperature"
        }
        (20, 0 | 1 | 5 | 253)
        | (18 | 19, 0..=9 | 253 | 254)
        | (18, 25 | 26 | 38 | 39 | 110)
        | (19, 24 | 25 | 39) => return None,
        (20 | 18 | 19, _) => "other",
        _ => return None,
    })
}

// Raw rewrites retain all laps, sessions, timer pauses, and non-GPS samples.
// A fresh activity uses a strict field allowlist. No vendor blobs are copied.
pub fn rewrite(
    original: &Document,
    doc: &Document,
    keep: &BTreeSet<String>,
    fresh: bool,
) -> Result<Vec<u8>> {
    let meta = &doc.metadata;
    let mut enc = Encoder::default();
    let activity = doc.kind == Kind::Activity;
    let changes = |k: &str| fresh || meta.get(k) != original.metadata.get(k);
    let offset_time = !keep.contains("time");
    let filter = MEASUREMENTS.iter().any(|k| !keep.contains(*k));
    let strict = fresh || filter;
    let mut base = u32::MAX;
    if offset_time || changes("dateTime") {
        visit(&original.raw, |msg| {
            if matches!(msg.num, 18..=21) {
                if let Some(t) = msg.number(if matches!(msg.num, 18 | 19) { 2 } else { 253 }) {
                    base = base.min(t);
                }
            }
            Ok(())
        })?;
        ensure!(
            base != u32::MAX,
            "Cannot change the time on a FIT file without a timeline."
        );
    }
    let anchor = start(meta)?.unwrap_or(DEFAULT_TIME);
    let shift = if offset_time || (changes("dateTime") && meta.contains_key("dateTime")) {
        anchor as i64 - base as i64
    } else {
        0
    };
    visit(&original.raw, |mut msg| {
        let num = msg.num;
        if num == 145 && msg.get(4).is_some_and(|v| v.starts_with(PREFIX)) {
            return Ok(());
        }
        if num == 0 {
            if fresh {
                return enc.push(0, file_id(meta, activity, anchor)?);
            }
            for f in file_id(meta, activity, anchor)? {
                if changes(match f.id {
                    1 => "manufacturer",
                    2 => "product",
                    3 => "serial",
                    4 => "dateTime",
                    8 => "device",
                    _ => continue,
                }) {
                    msg.set(f);
                }
            }
            if changes("device") && !meta.contains_key("device") {
                msg.drop_field(8);
            }
        }
        if num == 23
            && ["device", "manufacturer", "product", "serial"]
                .iter()
                .any(|k| changes(k))
        {
            return Ok(());
        }
        if strict {
            if !matches!(num, 0 | 18 | 19 | 20 | 21 | 23 | 31 | 32 | 34 | 12) {
                return Ok(());
            }
            if fresh && !matches!(num, 18..=21 | 34) {
                return Ok(());
            }
            if num == 21 && msg.number(0) != Some(0) {
                return Ok(());
            }
            if offset_time && matches!(num, 23 | 32) {
                return Ok(());
            }
            msg.fields.retain(|f| {
                if f.dev {
                    return false;
                }
                if fresh {
                    if f.ty == 7 || f.ty == 13 {
                        return false;
                    }
                    let safe = match num {
                        20 => matches!(f.id,0..=9|13|29..=32|39..=41|52|53|73|78|92|108|253),
                        18 | 19 => {
                            matches!(f.id, 0..=23 | 25 | 26 | 253 | 254)
                                || (num == 18 && matches!(f.id, 38 | 39))
                                || (num == 19 && matches!(f.id, 24 | 39))
                        }
                        21 => matches!(f.id, 0 | 1 | 253),
                        34 => matches!(f.id, 0..=5 | 253),
                        _ => false,
                    };
                    if !safe {
                        return false;
                    }
                }
                group(num, f.id).is_none_or(|g| keep.contains(g))
            });
        }
        if shift != 0 || offset_time {
            for &id in match num {
                18 | 19 => &[253, 2][..],
                32 => &[1],
                34 => &[253, 5],
                21 => &[253, 15],
                _ => &[253],
            } {
                if let Some(mut t) = msg.number(id).filter(|t| *t != u32::MAX) {
                    if num == 34 && id == 5 && offset_time {
                        t = msg.number(253).unwrap_or(t);
                        msg.set(u32f(id, t));
                        continue;
                    }
                    let new = t as i64 + shift;
                    ensure!(
                        (0x10000000..u32::MAX as i64).contains(&new),
                        "Adjusted time is outside the FIT date range."
                    );
                    msg.set(u32f(id, new as u32));
                }
            }
        }
        if let Some((s, sub)) = match num {
            31 => Some((4, 7)),
            18 => Some((5, 6)),
            19 => Some((25, 39)),
            12 => Some((0, 1)),
            _ => None,
        } {
            if changes("sport") {
                msg.set(en(s, sport(meta, false)));
            }
            if changes("subSport") {
                msg.set(en(sub, sport(meta, true)));
            }
        }
        if num == 31 && changes("name") {
            msg.set(Field::string(
                5,
                meta.get("name").map(String::as_str).unwrap_or("Course"),
            )?);
        }
        if matches!(num, 12 | 18) && changes("activityName") {
            let id = if num == 18 { 110 } else { 3 };
            msg.drop_field(id);
            if let Some(name) = meta.get("activityName") {
                msg.set(Field::string(id, name)?);
            }
        }
        enc.write(msg)
    })?;
    notes(doc, &mut enc, activity)?;
    Ok(enc.finish())
}
