use super::model::*;
use anyhow::{bail, ensure, Context, Result};
use quick_xml::{
    escape::escape,
    events::{BytesStart, Event},
    Reader,
};
use std::fmt::Write;

pub(super) fn attr(e: &BytesStart<'_>, key: &[u8]) -> Result<Option<String>> {
    Ok(e.try_get_attribute(key)?
        .map(|a| a.unescape_value().map(|v| v.into_owned()))
        .transpose()?)
}
pub(super) fn required(e: &BytesStart<'_>, key: &[u8]) -> Result<String> {
    attr(e, key)?.with_context(|| format!("Missing {} attribute", String::from_utf8_lossy(key)))
}
pub(super) fn coord(e: &BytesStart<'_>) -> Result<Coord> {
    let xy = [required(e, b"lon")?.parse()?, required(e, b"lat")?.parse()?];
    ensure!(valid(xy), "Invalid GPS coordinate.");
    Ok(xy)
}

#[derive(Default)]
struct Element {
    name: String,
    key: Option<String>,
    text: String,
}

fn sensor(name: &str) -> Option<&'static str> {
    Some(match name {
        "hr" | "heartrate" | "heartRate" => "heartRate",
        "cad" | "cadence" => "cadence",
        "power" | "watts" | "PowerInWatts" => "power",
        "atemp" | "temp" | "temperature" => "temperature",
        "speed" | "Speed" => "speed",
        "wtemp" | "waterTemperature" => "waterTemperature",
        "verticalSpeed" => "verticalSpeed",
        "verticalOscillation" => "verticalOscillation",
        "stanceTime" => "stanceTime",
        "respirationRate" => "respirationRate",
        "depth" => "depth",
        "grade" => "grade",
        "distance" => "distance",
        "accuracy" => "accuracy",
        _ => return None,
    })
}

pub fn read(bytes: &[u8]) -> Result<Document> {
    let mut xml = Reader::from_reader(bytes);
    xml.config_mut().expand_empty_elements = true;
    let mut doc = Document::default();
    let mut stack: Vec<Element> = vec![];
    let mut seen_root = false;
    let mut track = 0;
    let mut title = None;
    let mut point: Option<Point> = None;
    let mut points = vec![];
    let mut kinds = (false, false);
    loop {
        match xml.read_event().context("Malformed GPX XML")? {
            Event::Start(e) => {
                ensure!(stack.len() < 64, "GPX structure is too deeply nested.");
                let name = std::str::from_utf8(e.local_name().as_ref())?.to_owned();
                let parent = stack.last().map(|s| s.name.as_str()).unwrap_or("");
                if stack.is_empty() {
                    ensure!(
                        name == "gpx" && !seen_root,
                        "Expected a single GPX document."
                    );
                    seen_root = true;
                    if let Some(value) = attr(&e, b"creator")? {
                        doc.gpx11 = attr(&e, b"version")?.as_deref() == Some("1.1")
                            && attr(&e, b"xmlns")?.as_deref()
                                == Some("http://www.topografix.com/GPX/1/1");
                        doc.metadata.insert("creator".into(), value);
                    }
                }
                match (parent, name.as_str()) {
                    ("gpx", "trk" | "rte") => {
                        track += 1;
                        title = None;
                        if name == "trk" {
                            kinds.0 = true;
                        } else {
                            kinds.1 = true;
                        }
                    }
                    ("trkseg", "trkpt") | ("rte", "rtept") => {
                        ensure!(point.is_none(), "Nested GPX points.");
                        point = Some(Point::new(coord(&e)?));
                    }
                    ("gpx", "wpt") => {
                        doc.extras.insert("standalone waypoints".into());
                    }
                    ("extensions", child)
                        if !matches!(child, "field" | "TrackPointExtension" | "sensor")
                            && sensor(child).is_none() =>
                    {
                        doc.extras.insert(format!("extension {child}"));
                    }
                    (_, "email" | "link" | "copyright" | "bounds") => {
                        doc.extras.insert(name.clone());
                    }
                    _ => {}
                }
                for a in e.attributes() {
                    a?;
                }
                stack.push(Element {
                    key: attr(&e, b"key")?,
                    name,
                    ..Default::default()
                });
            }
            Event::Text(text) => {
                let v = text.unescape()?;
                if let Some(last) = stack.last_mut() {
                    last.text.push_str(&v);
                } else {
                    ensure!(v.trim().is_empty(), "Text outside GPX document.");
                }
            }
            Event::CData(data) => stack
                .last_mut()
                .context("Unexpected GPX data")?
                .text
                .push_str(&data.decode()?),
            Event::End(_) => {
                let elem = stack.pop().context("Unexpected GPX closing tag")?;
                let name = elem.name.as_str();
                let parent = stack.last().map(|s| s.name.as_str()).unwrap_or("");
                let text = elem.text.trim();
                if matches!((parent, name), ("trkseg", "trkpt") | ("rte", "rtept")) {
                    points.push(point.take().context("Invalid GPX point")?);
                    ensure!(points.len() <= 1_000_000, "Too many points.");
                } else if matches!((parent, name), ("trk", "trkseg") | ("gpx", "rte")) {
                    if !points.is_empty() {
                        doc.parts.push(Part::imported(
                            track,
                            title.clone(),
                            std::mem::take(&mut points),
                        )?);
                    } else {
                        doc.extras.insert("empty segments".into());
                    }
                } else if !text.is_empty() {
                    if let Some(p) = &mut point {
                        match name {
                            "ele" if matches!(parent, "trkpt" | "rtept") => {
                                p.elevation = Some(text.parse().context("Invalid GPX elevation")?)
                            }
                            "time" if matches!(parent, "trkpt" | "rtept") => {
                                p.time = Some(text.parse().context(
                                    "Invalid point time. Use an ISO timestamp with a time zone.",
                                )?)
                            }
                            _ => {
                                let key = if name == "sensor" {
                                    elem.key.as_deref().and_then(sensor)
                                } else {
                                    sensor(name)
                                };
                                if let Some(key) = key {
                                    p.sensors.insert(
                                        key.to_owned(),
                                        text.parse().context("Invalid sensor measurement")?,
                                    );
                                } else {
                                    doc.extras.insert(format!("point {name}"));
                                }
                            }
                        }
                    } else {
                        let key = match (parent, name) {
                            ("metadata" | "gpx" | "trk" | "rte", "name") => {
                                if parent == "trk" || parent == "rte" {
                                    title = Some(text.to_owned());
                                }
                                Some("name")
                            }
                            ("metadata" | "gpx" | "trk" | "rte", "desc") => Some("description"),
                            ("author", "name") | ("gpx", "author") => Some("author"),
                            ("metadata" | "gpx", "time") => {
                                chrono::DateTime::parse_from_rfc3339(text)
                                    .context("Invalid GPX metadata time")?;
                                Some("dateTime")
                            }
                            ("metadata" | "gpx", "keywords") => Some("keywords"),
                            ("trk" | "rte", "type") => Some("sport"),
                            ("trk" | "rte", "src") => Some("source"),
                            ("trk" | "rte", "cmt") => Some("comment"),
                            ("extensions", "field") => elem.key.as_deref(),
                            _ => None,
                        };
                        if let Some(k) = key {
                            if let Some(old) = doc.metadata.get(k) {
                                if old != text && k != "name" {
                                    doc.extras.insert(format!("additional {k}"));
                                }
                            } else {
                                doc.metadata.insert(k.to_owned(), text.to_owned());
                            }
                        } else {
                            doc.extras.insert(name.to_owned());
                        }
                    }
                }
            }
            Event::Comment(_) | Event::PI(_) => {
                doc.extras
                    .insert("XML comments or processing instructions".into());
            }
            Event::DocType(_) => bail!("GPX with a document type is unsupported."),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(
        seen_root && stack.is_empty(),
        "Empty or incomplete GPX document."
    );
    if kinds.0 && kinds.1 {
        doc.extras.insert("mixed track and route types".into());
    }
    doc.kind = if kinds.0 { Kind::Track } else { Kind::Route };
    doc.validate()?;
    Ok(doc)
}

fn tag(out: &mut String, name: &str, value: Option<&String>) {
    if let Some(value) = value {
        write!(out, "<{name}>{}</{name}>", escape(value.as_str())).unwrap();
    }
}

pub fn encode(doc: &Document, kind: Kind) -> Result<Vec<u8>> {
    let meta = &doc.metadata;
    let creator = meta
        .get("creator")
        .map(String::as_str)
        .unwrap_or("Trajectory");
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="{}" xmlns="http://www.topografix.com/GPX/1/1" xmlns:t="urn:trajectory:route:1" xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1"><metadata>"#,
        escape(creator)
    );
    tag(&mut out, "name", meta.get("name"));
    tag(&mut out, "desc", meta.get("description"));
    if meta.contains_key("author") {
        out.push_str("<author>");
        tag(&mut out, "name", meta.get("author"));
        out.push_str("</author>");
    }
    tag(&mut out, "time", meta.get("dateTime"));
    tag(&mut out, "keywords", meta.get("keywords"));
    out.push_str("<extensions>");
    for (k, v) in meta {
        if !matches!(
            k.as_str(),
            "name"
                | "description"
                | "author"
                | "dateTime"
                | "keywords"
                | "sport"
                | "comment"
                | "source"
                | "creator"
        ) {
            write!(
                out,
                r#"<t:field key="{}">{}</t:field>"#,
                escape(k.as_str()),
                escape(v.as_str())
            )?;
        }
    }
    out.push_str("</extensions></metadata>\n");
    let track = kind == Kind::Track;
    let (el, pt) = if track {
        ("trk", "trkpt")
    } else {
        ("rte", "rtept")
    };
    for (index, part) in doc.parts.iter().enumerate() {
        if !track || index == 0 || doc.parts[index - 1].track != part.track {
            write!(out, "<{el}>")?;
            tag(&mut out, "name", part.title.as_ref().or(meta.get("name")));
            tag(&mut out, "cmt", meta.get("comment"));
            tag(&mut out, "desc", meta.get("description"));
            tag(&mut out, "src", meta.get("source"));
            tag(&mut out, "type", meta.get("sport"));
        }
        if track {
            out.push_str("<trkseg>");
        }
        for p in part.points() {
            let lon = if p.xy[0] == 180.0 { -180.0 } else { p.xy[0] };
            write!(out, r#"<{pt} lat="{}" lon="{lon}">"#, p.xy[1])?;
            if let Some(h) = p.elevation {
                write!(out, "<ele>{h}</ele>")?;
            }
            if let Some(t) = p.time {
                write!(out, "<time>{}</time>", t.to_rfc3339())?;
            }
            if !p.sensors.is_empty() {
                out.push_str("<extensions>");
                let mut ext = String::new();
                for (key, val) in &p.sensors {
                    let short = match key.as_str() {
                        "temperature" => Some("atemp"),
                        "heartRate" => Some("hr"),
                        "cadence" => Some("cad"),
                        _ => None,
                    };
                    if let Some(short) = short {
                        write!(ext, "<gpxtpx:{short}>{val}</gpxtpx:{short}>")?;
                    } else {
                        write!(
                            out,
                            r#"<t:sensor key="{}">{val}</t:sensor>"#,
                            escape(key.as_str())
                        )?;
                    }
                }
                if !ext.is_empty() {
                    write!(
                        out,
                        "<gpxtpx:TrackPointExtension>{ext}</gpxtpx:TrackPointExtension>"
                    )?;
                }
                out.push_str("</extensions>");
            }
            writeln!(out, "</{pt}>")?;
        }
        if track {
            out.push_str("</trkseg>");
        }
        if !track
            || doc
                .parts
                .get(index + 1)
                .is_none_or(|part2| part2.track != part.track)
        {
            writeln!(out, "</{el}>")?;
        }
    }
    out.push_str("</gpx>");
    Ok(out.into_bytes())
}
