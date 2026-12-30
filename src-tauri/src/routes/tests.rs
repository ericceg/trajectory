use super::{
    edit::{apply, Edit},
    export::{self, Options, Policy},
    fit, gpx,
    graph::Graph,
    model::*,
    routing::{DataAction, Router},
    wire,
};
use std::{fs, sync::Arc};

const GPX: &str = r#"<gpx version="1.1" creator="Personal watch" xmlns="http://www.topografix.com/GPX/1/1" xmlns:t="urn:test">
<metadata><name>Private &amp; track</name><author><name>Alice</name></author><time>2024-05-12T06:00:00Z</time><extensions><t:id>SECRET_ID</t:id></extensions></metadata>
<trk><name>Private loop</name><type>running</type><trkseg>
<trkpt lat="37" lon="-122"><ele>30</ele><time>2024-05-12T06:00:00Z</time><extensions><t:hr>137</t:hr><t:atemp>-6</t:atemp><t:cad>70</t:cad><t:power>175</t:power><t:speed>4.2</t:speed></extensions></trkpt>
<trkpt lat="37.001" lon="-122"><ele>43</ele><time>2024-05-12T06:00:10Z</time></trkpt>
<trkpt lat="37.001" lon="-122.001"><ele>38</ele></trkpt></trkseg>
<trkseg><trkpt lat="40" lon="-122"/><trkpt lat="40.001" lon="-122"/></trkseg></trk>
<trk><name>Private second</name><trkseg><trkpt lat="41" lon="-122"/><trkpt lat="41" lon="-122.001"/></trkseg></trk></gpx>"#;
const NETWORK: &str = r#"<osm version="0.6">
<node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.01"><tag k="ele" v="17"/></node>
<node id="3" lat="0.01" lon="0.01"/><node id="4" lat="0.02" lon="0.01"/>
<node id="5" lat="0.03" lon="0.01"/><node id="6" lat="0.04" lon="0.01"/>
<way id="10"><nd ref="1"/><nd ref="2"/><nd ref="3"/><tag k="highway" v="residential"/><tag k="oneway" v="yes"/></way>
<way id="11"><nd ref="1"/><nd ref="3"/><tag k="highway" v="path"/><tag k="access" v="private"/></way>
<way id="12"><nd ref="3"/><nd ref="4"/><tag k="highway" v="footway"/></way>
<way id="13"><nd ref="5"/><nd ref="6"/><tag k="highway" v="path"/></way></osm>"#;

fn fixture() -> Document {
    let mut doc = gpx::read(GPX.as_bytes()).unwrap();
    doc.raw = Arc::new(GPX.as_bytes().to_vec());
    doc
}
fn options(kind: Kind) -> Options {
    Options {
        kind,
        policy: Policy::Preserve,
        metadata: Metadata::new(),
        keep: MEASUREMENTS.map(String::from).into(),
    }
}
fn stats(doc: &Document) -> serde_json::Value {
    serde_json::to_value(doc.preview(1)).unwrap()["stats"].clone()
}

#[test]
fn gpx_geometry_statistics_and_routes() {
    let doc = fixture();
    assert_eq!(doc.parts.len(), 3);
    assert_eq!(doc.parts[1].track, 1);
    assert_eq!(doc.parts[2].track, 2);
    let s = stats(&doc);
    assert_eq!(s["gain"], 13.);
    assert_eq!(s["loss"], 5.);
    assert_eq!(s["timeCount"], 2);
    assert_eq!(s["count"], 7);
    assert!((s["distance"].as_f64().unwrap() - 395.).abs() < 3.);
    let route = gpx::read(&gpx::encode(&doc, Kind::Route).unwrap()).unwrap();
    assert_eq!(route.kind, Kind::Route);
    assert_eq!(stats(&route), s);
    let raw = export::prepare(&doc, &options(Kind::Track), false)
        .unwrap()
        .0;
    assert_eq!(raw, GPX.as_bytes());
}

#[test]
fn gpx_fit_roundtrip_and_scanner_exclusion() {
    let doc = fixture();
    let (bytes, report) = export::prepare(&doc, &options(Kind::Course), true).unwrap();
    assert!(!report.warnings.is_empty());
    assert_eq!(wire::crc(&bytes), 0);
    let course = fit::read(&bytes).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("planned.fit");
    export::save(&path, Kind::Course, &bytes).unwrap();
    assert!(export::save(&path, Kind::Course, b"replace").is_err());
    assert!(crate::parser::is_course_error(
        &crate::parser::parse_fit_file(&path).err().unwrap()
    ));
    assert_eq!(course.kind, Kind::Course);
    assert_eq!(course.parts.len(), 3);
    let first = &course.parts[0].start;
    assert_eq!(first.sensors, doc.parts[0].start.sensors);
    assert_eq!(first.elevation, Some(30.));
    assert_eq!(course.metadata["name"], "Private & track");
    assert_eq!(course.metadata["author"], "Alice");
    assert_eq!(course.metadata["sport"], "running");
    let converted = export::prepare(&course, &options(Kind::Track), false)
        .unwrap()
        .0;
    let gpx = gpx::read(&converted).unwrap();
    assert_eq!(gpx.parts.len(), 3);
    assert_eq!(gpx.count(), 7);
    assert!(
        (stats(&gpx)["distance"].as_f64().unwrap() - stats(&doc)["distance"].as_f64().unwrap())
            .abs()
            < 0.05
    );
}

#[test]
fn fresh_is_an_allowlist_and_edit_is_roundtrippable() {
    let mut doc = fixture();
    for kind in [Kind::Track, Kind::Course] {
        if kind == Kind::Course {
            let raw = fit::course(&doc).unwrap();
            doc = fit::read(&raw).unwrap();
            doc.raw = Arc::new(raw);
        }
        for policy in [Policy::Edit, Policy::Fresh] {
            let mut opts = options(kind);
            if policy == Policy::Edit {
                opts.metadata = doc.metadata.clone();
            } else {
                opts.keep.remove("time");
            }
            opts.policy = policy;
            opts.keep.remove("heartRate");
            opts.keep.remove("elevation");
            opts.metadata.insert("name".into(), "New & <safe>".into());
            opts.metadata.insert("tag.color".into(), "blue".into());
            let bytes = export::prepare(&doc, &opts, false).unwrap().0;
            let output = if kind.fit() {
                fit::read(&bytes)
            } else {
                gpx::read(&bytes)
            }
            .unwrap();
            assert_eq!(output.metadata["tag.color"], "blue");
            assert_eq!(output.metadata["name"], "New & <safe>");
            assert!(output.parts[0].start.elevation.is_none());
            assert!(!output.parts[0].start.sensors.contains_key("heartRate"));
            assert_eq!(output.parts[0].start.sensors["power"], 175.);
            if opts.policy == Policy::Fresh {
                for hidden in ["Alice", "Personal", "Private", "SECRET_ID", "2024-05"] {
                    assert!(!String::from_utf8_lossy(&bytes).contains(hidden));
                }
                assert_ne!(output.parts[0].start.time, doc.parts[0].start.time);
                assert!(!output.metadata.contains_key("author"));
            }
        }
    }
}

#[test]
fn invalid_and_missing_data() {
    for input in [
        "",
        "<gpx/>",
        "<gpx><rte><rtept/></rte></gpx>",
        "<gpx><trk>",
        "<gpx><rte><rtept lat='95' lon='0'/></rte></gpx>",
        "<gpx><broken></gpx>",
    ] {
        assert!(gpx::read(input.as_bytes()).is_err());
    }
    let track =
        gpx::read(b"<gpx><rte><rtept lat='0' lon='0'/><rtept lat='0' lon='0.001'/></rte></gpx>")
            .unwrap();
    assert!(stats(&track)["min"].is_null());
    assert!(stats(&track)["duration"].is_null());
    let mut bytes = fit::course(&track).unwrap();
    assert_eq!(fit::read(&bytes).unwrap().count(), 2);
    bytes[30] ^= 4;
    for bad in [&bytes[..], &bytes[..14], &bytes[..2], b""] {
        assert!(fit::read(bad).is_err());
    }
}

#[test]
fn actual_graph_projection_access_direction_and_disconnection() {
    let mut g = Graph::default();
    g.load(NETWORK.as_bytes()).unwrap();
    let a = [0.002, 0.0001];
    let b = [0.01, 0.009];
    let path = g.route(a, b, Profile::Bike).unwrap();
    assert_eq!(path.len(), 3);
    assert_eq!(path[1].xy, [0.01, 0.]);
    assert_eq!(path[1].elevation, Some(17.));
    assert!(g.route(b, a, Profile::Bike).is_err());
    assert!(g.route(b, a, Profile::Foot).is_ok());
    assert!(g.route(a, [0.01, 0.018], Profile::Bike).is_err());
    assert!(g.route(a, [0.01, 0.018], Profile::Hike).is_ok());
    assert!(g.route(a, [0.01, 0.035], Profile::Foot).is_err());
}

#[test]
fn mixed_edits_share_unaffected_geometry_and_cache_regions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.osm");
    fs::write(&path, NETWORK).unwrap();
    let router = Router::new(dir.path().join("regions"));
    let add = |xy, mode| Edit::Add {
        xy,
        mode,
        profile: Profile::Foot,
    };
    let first = || {
        apply(
            &Document::default(),
            add([0., 0.], Mode::Follow),
            &router,
            false,
        )
    };
    assert!(first().unwrap_err().to_string().contains("no routing data"));
    router.data(DataAction::Import { path }).unwrap();
    let a = first().unwrap();
    let router = Router::new(dir.path().join("regions"));
    let act = |d: &Document, e| apply(d, e, &router, false).unwrap();
    let b = act(&a, add([0.01, 0.01], Mode::Follow));
    let c = act(&b, add([0.0102, 0.011], Mode::Straight));
    let d = act(&c, add([0.01, 0.019], Mode::Follow));
    assert_eq!(d.parts[0].legs[1].points.len(), 2);
    assert_eq!(d.parts[0].legs[1].end().xy, [0.0102, 0.011]);
    let e = act(
        &d,
        Edit::Move {
            part: 0,
            index: 2,
            xy: [0.01, 0.012],
        },
    );
    assert!(Arc::ptr_eq(
        &b.parts[0].legs[0].points,
        &e.parts[0].legs[0].points
    ));
    let f = act(
        &e,
        Edit::Insert {
            part: 0,
            index: 1,
            origin: [0.01, 0.011],
            xy: [0.0102, 0.011],
        },
    );
    assert_eq!(f.parts[0].legs.len(), 4);
    let h = act(&f, Edit::Delete { part: 0, index: 2 });
    assert_eq!(h.count(), e.count());
    assert_eq!(
        act(&h, Edit::Reverse).parts[0].start.xy,
        h.parts[0].at(3).xy
    );
    assert_eq!(act(&h, Edit::Return).parts[0].legs.len(), 6);
    let looped = act(
        &h,
        Edit::Close {
            mode: Mode::Straight,
            profile: Profile::Bike,
        },
    );
    assert_eq!(looped.parts[0].at(4).xy, looped.parts[0].start.xy);
    let changed = act(
        &looped,
        Edit::Change {
            part: 0,
            index: 0,
            mode: Mode::Straight,
            profile: Profile::Bike,
        },
    );
    assert_eq!(changed.parts[0].legs[0].points.len(), 2);
    assert_eq!(looped.parts[0].legs[0].points.len(), 3);
}

#[test]
#[ignore = "Manual live Overpass and Nominatim integration"]
fn network() {
    let tmp = tempfile::tempdir().unwrap();
    let router = Router::new(tmp.path().to_owned());
    let regions = router
        .data(DataAction::Download {
            center: [-122.484, 37.770],
            km: 1.,
        })
        .unwrap();
    assert_eq!(regions.len(), 1);
    let result = router
        .route([-122.487, 37.770], [-122.481, 37.771], Profile::Foot)
        .unwrap();
    eprintln!("Routed {} coordinates", result.len());
    assert!(result.len() > 3);
    let places = router
        .search("Golden Gate Park, San Francisco".into())
        .unwrap();
    assert!(!places.as_array().unwrap().is_empty());
}

// The JavaScript SDK test creates an independent activity input and reads
// these exports back using Garmin's CRC and message decoder.
#[test]
#[ignore = "Invoked with a temporary directory by scripts/routeTools.test.mjs"]
fn sdk_interop() {
    let dir = std::path::PathBuf::from(std::env::var_os("TRAJECTORY_SDK_DIR").unwrap());
    let doc = export::open(&dir.join("activity.fit")).unwrap();
    assert_eq!(doc.kind, Kind::Activity);
    assert_eq!(doc.count(), 3);
    assert_eq!(doc.metadata["serial"], "7654321");
    assert_eq!(doc.parts[0].start.sensors["heartRate"], 130.);
    assert!(export::prepare(&doc, &options(Kind::Activity), true).is_err());
    assert_eq!(
        export::prepare(&doc, &options(Kind::Activity), false)
            .unwrap()
            .0,
        doc.raw.as_ref().clone()
    );
    for (name, policy) in [("edited", Policy::Edit), ("clean", Policy::Fresh)] {
        let mut opts = options(Kind::Activity);
        opts.policy = policy;
        if opts.policy == Policy::Edit {
            opts.metadata = doc.metadata.clone();
        } else {
            opts.keep.remove("time");
            opts.keep.remove("heartRate");
            opts.keep.remove("temperature");
        }
        opts.metadata
            .insert("activityName".into(), "Waterfront".into());
        opts.metadata.insert("tag.test".into(), "New tag".into());
        let output = export::prepare(&doc, &opts, false).unwrap().0;
        let result = fit::read(&output).unwrap();
        assert_eq!(result.metadata["activityName"], "Waterfront");
        assert_eq!(result.metadata["tag.test"], "New tag");
        export::save(&dir.join(format!("{name}.fit")), Kind::Activity, &output).unwrap();
    }
    for (name, kind, input) in [
        ("track.gpx", Kind::Track, &doc),
        ("course.fit", Kind::Course, &fixture()),
        ("route.gpx", Kind::Route, &fixture()),
    ] {
        let bytes = export::prepare(input, &options(kind), false).unwrap().0;
        export::save(&dir.join(name), kind, &bytes).unwrap();
    }
}

#[test]
fn walk_run_prefers_mapped_sidewalks_and_crossings_over_nearby_roads() {
    // Two sidewalks join across a crosswalk. A disconnected street centerline
    // runs six metres south, closer to both clicks at this zoom.
    let xml=br#"<osm version="0.6">
      <node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.003"/>
      <node id="3" lat="0.00006" lon="0"/><node id="4" lat="0.00006" lon="0.0014"/>
      <node id="5" lat="0.00006" lon="0.0016"/><node id="6" lat="0.00006" lon="0.003"/>
      <way id="10"><nd ref="1"/><nd ref="2"/><tag k="highway" v="residential"/><tag k="sidewalk" v="separate"/></way>
      <way id="11"><nd ref="3"/><nd ref="4"/><tag k="highway" v="footway"/><tag k="footway" v="sidewalk"/></way>
      <way id="12"><nd ref="4"/><nd ref="5"/><tag k="highway" v="footway"/><tag k="footway" v="crossing"/></way>
      <way id="13"><nd ref="5"/><nd ref="6"/><tag k="highway" v="footway"/><tag k="footway" v="sidewalk"/><tag k="oneway" v="yes"/></way>
    </osm>"#;
    let mut g = Graph::default();
    g.load(xml).unwrap();
    let a = [0.0025, 0.00002];
    let b = [0.0005, 0.00002];
    let line = g.route(a, b, Profile::Foot).unwrap();
    assert_eq!(line.len(), 4);
    assert!(line.iter().all(|p| p.xy[1] == 0.00006));
    assert_eq!(line[1].xy[0], 0.0016);
    assert_eq!(line[2].xy[0], 0.0014);
    // A later leg starting exactly on the disconnected road must not jump to a sidewalk.
    let road = [0.0025, 0.];
    assert!(distance(g.start(road, Profile::Foot).unwrap(), road) < 0.01);
    assert!(g.route(road, [0.0005, 0.00006], Profile::Foot).is_err());
    let bike = g.route(a, b, Profile::Bike).unwrap();
    assert!(bike.iter().all(|p| p.xy[1] == 0.));
}

#[test]
fn walk_run_understands_street_side_tags_without_overriding_access() {
    for key in [
        "sidewalk:left",
        "sidewalk:right",
        "sidewalk:both",
        "sidewalk",
    ] {
        let xml = format!(
            r#"<osm version="0.6">
        <node id="1" lat="0" lon="0"/><node id="2" lat="0.01" lon="0"/>
        <node id="3" lat="0.02" lon="0"/><node id="4" lat="0.03" lon="0"/>
        <way id="10"><nd ref="1"/><nd ref="2"/><tag k="highway" v="trunk"/><tag k="{key}" v="yes"/></way>
        <way id="11"><nd ref="2"/><nd ref="3"/><tag k="highway" v="footway"/><tag k="footway" v="sidewalk"/><tag k="foot" v="no"/></way>
        <way id="12"><nd ref="3"/><nd ref="4"/><tag k="highway" v="footway"/><tag k="footway" v="sidewalk"/></way>
        </osm>"#
        );
        let mut g = Graph::default();
        g.load(xml.as_bytes()).unwrap();
        assert!(g.route([0., 0.001], [0., 0.009], Profile::Foot).is_ok());
        assert!(g.route([0., 0.001], [0., 0.025], Profile::Foot).is_err());
    }
}

#[test]
#[ignore = "Manual live San Francisco sidewalk check"]
fn real_sidewalks() {
    let tmp = tempfile::tempdir().unwrap();
    let router = Router::new(tmp.path().to_owned());
    router
        .data(DataAction::Download {
            center: [-122.421, 37.779],
            km: 1.,
        })
        .unwrap();
    let a = [-122.421465, 37.7781412];
    let b = [-122.4216099, 37.7798425];
    let line = router.route(a, b, Profile::Foot).unwrap();
    eprintln!(
        "Franklin Street sidewalk: {} coordinates, endpoints {:?} and {:?}",
        line.len(),
        line.first().unwrap().xy,
        line.last().unwrap().xy
    );
    assert!(line.len() > 10);
    assert!(distance(a, line[0].xy) < 1.);
    assert!(distance(b, line.last().unwrap().xy) < 1.);
}

#[test]
fn large_track_has_a_bounded_preview_and_full_output() {
    let points = (0..120_001)
        .map(|i| Point::new([i as f64 * 0.000001, 1.]))
        .collect();
    let doc = Document {
        kind: Kind::Track,
        parts: vec![Part::imported(1, None, points).unwrap()],
        ..Default::default()
    };
    let preview = serde_json::to_value(doc.preview(7)).unwrap();
    assert_eq!(preview["stats"]["count"], 120001);
    let line = preview["parts"][0]["legs"][0]["line"].as_array().unwrap();
    assert!(line.len() <= 100_000);
    assert_eq!(line.last().unwrap()[0], 0.12);
    let encoded = gpx::encode(&doc, Kind::Track).unwrap();
    let reopened = gpx::read(&encoded).unwrap();
    assert_eq!(reopened.count(), doc.count());
    assert_eq!(stats(&reopened)["distance"], preview["stats"]["distance"]);
}

#[test]
fn editing_an_import_preserves_samples_outside_the_edit() {
    let tmp = tempfile::tempdir().unwrap();
    let router = Router::new(tmp.path().to_owned());
    let doc = fixture();
    let inserted = apply(
        &doc,
        Edit::Insert {
            part: 0,
            index: 0,
            origin: [-122., 37.0005],
            xy: [-122.001, 37.0005],
        },
        &router,
        false,
    )
    .unwrap();
    assert_eq!(inserted.count(), doc.count() + 1);
    assert_eq!(inserted.parts[0].legs[1].points[1].elevation, Some(43.));
    assert!(Arc::ptr_eq(
        &doc.parts[1].legs[0].points,
        &inserted.parts[1].legs[0].points
    ));
    let restored = apply(
        &inserted,
        Edit::Delete { part: 0, index: 1 },
        &router,
        false,
    )
    .unwrap();
    assert_eq!(restored.count(), doc.count());
    assert_eq!(stats(&restored)["distance"], stats(&doc)["distance"]);
    let edit = || Edit::Add {
        xy: [-121.9, 41.002],
        mode: Mode::Follow,
        profile: Profile::Foot,
    };
    assert!(apply(&doc, edit(), &router, false).is_err());
    let explicit = apply(&doc, edit(), &router, true).unwrap();
    assert_eq!(explicit.parts[2].legs[1].mode, Mode::Straight);
    assert_eq!(explicit.parts[2].legs[1].end().xy, [-121.9, 41.002]);
}

#[test]
fn times_and_custom_fields_survive_format_edits_without_revealing_removed_data() {
    let doc = fixture();
    let mut opts = options(Kind::Course);
    opts.policy = Policy::Fresh;
    opts.keep.remove("time");
    opts.metadata
        .insert("dateTime".into(), "2025-09-12T07:20:10-04:00".into());
    opts.metadata.insert("subSport".into(), "trail".into());
    opts.metadata.insert("tag.note".into(), "公園".repeat(100));
    let (bytes, _) = export::prepare(&doc, &opts, false).unwrap();
    let converted = fit::read(&bytes).unwrap();
    assert_eq!(converted.metadata["dateTime"], opts.metadata["dateTime"]);
    assert_eq!(converted.metadata["tag.note"], opts.metadata["tag.note"]);
    assert_eq!(
        converted.parts[0].start.time.unwrap().to_rfc3339(),
        "2025-09-12T11:20:10+00:00"
    );
    assert!(stats(&converted)["duration"].is_null());
    let mut back = options(Kind::Track);
    back.keep.remove("time");
    let clean = gpx::read(&export::prepare(&converted, &back, false).unwrap().0).unwrap();
    assert_eq!(stats(&clean)["timeCount"], 0);
    assert_eq!(clean.metadata["tag.note"], opts.metadata["tag.note"]);
}

#[test]
fn follow_checks_the_first_point_and_recovers_at_the_next_click() {
    let tmp = tempfile::tempdir().unwrap();
    let router = Router::new(tmp.path().to_owned());
    let path = tmp.path().join("network.osm");
    fs::write(&path, NETWORK).unwrap();
    router.data(DataAction::Import { path }).unwrap();
    let add = |xy| Edit::Add {
        xy,
        mode: Mode::Follow,
        profile: Profile::Foot,
    };
    let empty = Document::default();
    // The center of a saved area can be water or a park with no ways within 150 m.
    let gap = [0.004, 0.015];
    let error = apply(&empty, add(gap), &router, false).unwrap_err();
    assert!(error.to_string().contains("Start has no mapped path"));
    assert!(empty.parts.is_empty());
    let first = apply(&empty, add([0.002, 0.0002]), &router, false).unwrap();
    assert!(distance(first.parts[0].start.xy, [0.002, 0.]) < 0.01);
    let drag = |xy| Edit::Move {
        part: 0,
        index: 0,
        xy,
    };
    assert!(apply(&first, drag(gap), &router, false).is_err());
    let moved = apply(&first, drag([0.003, 0.0001]), &router, false).unwrap();
    assert!(distance(moved.parts[0].start.xy, [0.003, 0.]) < 0.01);
    for (xy, expected) in [
        (gap, "Destination has no mapped path"),
        ([1., 1.], "Destination is outside"),
    ] {
        let message = apply(&moved, add(xy), &router, false)
            .unwrap_err()
            .to_string();
        assert!(message.contains(expected), "{message}");
    }
    let valid = apply(&moved, add([0.01, 0.009]), &router, false).unwrap();
    assert_eq!(valid.parts[0].legs[0].mode, Mode::Follow);
    // An explicit straight start can be moved before trying Follow paths again.
    let manual = apply(
        &empty,
        Edit::Add {
            xy: gap,
            mode: Mode::Straight,
            profile: Profile::Foot,
        },
        &router,
        false,
    )
    .unwrap();
    assert_eq!(manual.parts[0].start.xy, gap);
    assert!(apply(&manual, add([0.01, 0.009]), &router, false).is_err());
    let fixed = apply(&manual, drag([0.002, 0.]), &router, false).unwrap();
    assert!(apply(&fixed, add([0.01, 0.009]), &router, false).is_ok());
}

#[test]
fn saved_square_survives_restart_and_graph_follows_replacement_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let osm = dir.path().join("123.osm");
    let json = dir.path().join("123.json");
    let legacy = r#"{"id":"123","name":"0.0000, 0.0000 · 3 km","bounds":[[0,0],[0.01,0.04]]}"#;
    fs::write(&osm, NETWORK).unwrap();
    fs::write(&json, legacy).unwrap();
    let router = Router::new(dir.path().to_owned());
    let areas = serde_json::to_value(router.data(DataAction::List).unwrap()).unwrap();
    let area = &areas[0];
    assert_eq!(
        area["requestedBounds"],
        serde_json::json!([[-0.013489, -0.013489], [0.013489, 0.013489]])
    );
    assert_eq!(area["bounds"][1][1], 0.04);
    assert_eq!(fs::read_to_string(&json).unwrap(), legacy);
    let a = [0.002, 0.];
    let b = [0.009, 0.];
    assert!(router.route(a, b, Profile::Foot).is_ok());
    let outside = router.route(a, [-0.01, 0.03], Profile::Foot).unwrap_err();
    assert!(outside.to_string().contains("Destination is outside"));
    fs::write(&osm, NETWORK.replace("residential", "cycleway")).unwrap();
    assert!(router
        .route(a, b, Profile::Foot)
        .unwrap_err()
        .to_string()
        .contains("Start has no accessible way"));
    assert!(router.route(a, b, Profile::Bike).is_ok());
    router
        .data(DataAction::Remove { id: "123".into() })
        .unwrap();
    assert!(router
        .start(a, Profile::Bike)
        .unwrap_err()
        .to_string()
        .contains("no routing data"));
}

#[test]
fn profile_access_barriers_one_way_and_node_turns_are_not_bypassed() {
    let xml = r#"<osm version="0.6">
    <node id="1" lon="0" lat="0"/><node id="2" lon="0.01" lat="0"/>
    <node id="3" lon="0.01" lat="0.01"/><node id="4" lon="0.02" lat="0.01"><tag k="barrier" v="wall"/></node>
    <node id="5" lon="0.03" lat="0.01"/><node id="6" lon="0.04" lat="0.01"/>
    <way id="1"><nd ref="1"/><nd ref="2"/><tag k="highway" v="residential"/><tag k="oneway" v="yes"/><tag k="oneway:bicycle" v="no"/></way>
    <way id="2"><nd ref="2"/><nd ref="3"/><tag k="highway" v="residential"/><tag k="foot:backward" v="private"/></way>
    <way id="3"><nd ref="3"/><nd ref="4"/><nd ref="5"/><tag k="highway" v="path"/></way>
    <way id="4"><nd ref="5"/><nd ref="6"/><tag k="highway" v="path"/><tag k="bicycle" v="no"/><tag k="sac_scale" v="mountain_hiking"/></way>
    <relation id="10"><member type="way" role="from" ref="1"/><member type="node" role="via" ref="2"/><member type="way" role="to" ref="2"/>
    <tag k="type" v="restriction"/><tag k="restriction" v="no_left_turn"/></relation></osm>"#;
    let mut g = Graph::default();
    g.load(xml.as_bytes()).unwrap();
    let (a, b, c) = ([0.002, 0.], [0.008, 0.], [0.01, 0.008]);
    assert!(g.route(b, a, Profile::Bike).is_ok());
    assert!(g.route(a, c, Profile::Bike).is_err());
    assert!(g.route(c, a, Profile::Bike).is_ok());
    assert!(g.route(a, c, Profile::Foot).is_ok());
    assert!(g.route(c, a, Profile::Foot).is_err());
    let trail = [0.035, 0.01];
    assert!(g.start(trail, Profile::Hike).is_ok());
    assert!(g.start(trail, Profile::Foot).is_err());
    assert!(g.start(trail, Profile::Bike).is_err());
    assert!(g
        .route(c, trail, Profile::Hike)
        .unwrap_err()
        .to_string()
        .contains("disconnected"));
    assert!(g.start([0.02, 0.01], Profile::Hike).is_err());
    assert!(g.start([0.004, 0.001348], Profile::Foot).is_ok());
    assert!(g.start([0.004, 0.001351], Profile::Foot).is_err());
}

#[test]
fn upgrading_v4_cache_rechecks_courses_and_preserves_recordings() -> anyhow::Result<()> {
    use crate::{db, models::Settings, parser, scanner, settings};
    use std::time::UNIX_EPOCH;

    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("workouts");
    fs::create_dir(&folder)?;
    let database = temp.path().join("activities.sqlite");
    let config = temp.path().join("settings.json");
    let settings = Settings {
        import_folder_path: Some(folder.to_string_lossy().into_owned()),
        dark_mode: true,
        accent_theme: "alpine-green".into(),
        chart_max_samples: 350,
        heart_rate_zone_upper_bounds_bpm: vec![110, 130, 150, 170],
        ..Default::default()
    };
    settings::save_settings(&config, &settings)?;
    db::init_db(&database)?;
    let mut conn = db::open_connection(&database)?;
    let tcx = folder.join("run.tcx");
    let activity = folder.join("recorded.FIT");
    let course = folder.join("planned.fit");
    let xml = r#"<Activity Sport="Running"><Lap><Track>
        <Trackpoint><Time>2024-03-10T09:00:00Z</Time><DistanceMeters>0</DistanceMeters></Trackpoint>
        <Trackpoint><Time>2024-03-10T09:00:05Z</Time><HeartRateBpm><Value>135</Value></HeartRateBpm></Trackpoint>
        <Trackpoint><Time>2024-03-10T09:00:10Z</Time><DistanceMeters>30</DistanceMeters></Trackpoint>
        </Track></Lap></Activity>"#;
    let mut fit = wire::Encoder::default();
    fit.push(0, vec![wire::en(0, 4)])?;
    // A course reference inside a recorded Activity must not discard the workout.
    fit.push(31, vec![wire::Field::string(5, "Morning loop")?])?;
    for i in 0..=2 {
        fit.push(
            20,
            vec![
                wire::u32f(253, 1_000_000_000 + i * 5),
                wire::u32f(5, i * 1500),
            ],
        )?;
    }
    let recording = fit.finish();
    let planned = fit::course(&fixture())?;
    fs::write(&tcx, xml)?;
    fs::write(&activity, &recording)?;
    fs::write(&course, &planned)?;

    // Reproduce v4's unchanged mtime and size for all three entries, including a
    // course incorrectly cached as an activity. Only the parser version differs.
    let parsed = parser::parse_activity_file(&tcx)?;
    for file in [&tcx, &activity, &course] {
        let stat = file.metadata()?;
        let modified = stat.modified()?.duration_since(UNIX_EPOCH)?.as_secs();
        db::upsert_activity(
            &mut conn,
            &file.canonicalize()?.to_string_lossy(),
            modified as i64,
            stat.len() as i64,
            &parsed,
        )?;
    }
    conn.execute(
        "UPDATE activities SET parser_version = 4, distance_m = 99",
        [],
    )?;
    let scan = |full| -> anyhow::Result<_> {
        let mut events = Vec::new();
        let done = scanner::scan_with_progress(&database, &config, full, |e| {
            events.push((e.parsed, e.total))
        })?;
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        assert_eq!(events, [(1, 3), (2, 3), (3, 3)]);
        Ok((done.added, done.updated, done.skipped))
    };
    assert_eq!(scan(false)?, (0, 2, 1));
    let rows = db::source_file_meta_map(&conn)?;
    assert_eq!(rows.len(), 2);
    for path in [&tcx, &activity] {
        let key = path.canonicalize()?.to_string_lossy().into_owned();
        assert_eq!(rows[&key].parser_version, db::ACTIVITY_PARSER_VERSION);
    }
    assert_eq!(db::get_activity(&conn, 1)?.summary.distance_m, 30.);
    assert_eq!(
        db::get_all_activity_samples(&conn, 1)?[1].distance_m,
        Some(15.)
    );
    assert_eq!(db::get_all_activity_samples(&conn, 2)?.len(), 3);
    assert!(db::get_all_activity_samples(&conn, 3)?.is_empty());
    assert_eq!(scan(false)?, (0, 0, 3));
    assert_eq!(scan(true)?, (2, 0, 1));
    assert_eq!(db::source_file_meta_map(&conn)?.len(), 2);
    let mut saved = settings::load_settings(&config)?;
    assert!(saved.last_scan_timestamp.take().is_some());
    assert_eq!(
        serde_json::to_value(saved)?,
        serde_json::to_value(settings)?
    );
    assert_eq!(fs::read_to_string(&tcx)?, xml);
    assert_eq!(fs::read(&activity)?, recording);
    assert_eq!(fs::read(&course)?, planned);
    Ok(())
}
