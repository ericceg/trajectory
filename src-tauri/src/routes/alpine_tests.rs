use super::{
    edit::{apply_with_limit, Edit},
    graph::Graph,
    model::*,
    routing::{DataAction, Router},
};
use anyhow::Result;
use std::{fs, path::Path};

#[derive(serde::Deserialize)]
struct Case {
    site: String,
    way: i64,
    level: u8,
    meters: f64,
    geometry: Vec<Coord>,
    blocked: bool,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("../../fixtures/alps/expected.json")).unwrap()
}
fn length(line: &[Point]) -> f64 {
    line.windows(2).map(|p| distance(p[0].xy, p[1].xy)).sum()
}
fn fixture(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/alps")
            .join(format!("{name}.osm")),
    )
    .unwrap()
}

#[test]
fn alpine_way_geometry_both_directions_and_lower_limits() -> Result<()> {
    for case in cases() {
        let mut graph = Graph::default();
        let xy = &case.geometry;
        let (a, b) = (xy[0], *xy.last().unwrap());
        let mid = xy[xy.len() / 2];
        eprintln!("{} way {} T{}", case.site, case.way, case.level);
        graph.load_region(
            &fixture(&case.way.to_string()),
            Some([[-180., -90.], [180., 90.]]),
            true,
        )?;
        if case.blocked {
            for p in [Profile::Foot, Profile::Bike, Profile::Hike] {
                assert!(graph
                    .start_with_limit(mid, p, 6)
                    .unwrap_err()
                    .to_string()
                    .contains("accessible"));
            }
            continue;
        }
        assert!(distance(mid, graph.start_with_limit(mid, Profile::Hike, case.level)?) < 0.01);
        let denied = graph
            .route_with_limit(a, b, Profile::Hike, case.level - 1)
            .unwrap_err();
        assert!(denied
            .to_string()
            .contains(&format!("requires T{}", case.level)));
        for (start, end, reverse) in [(a, b, false), (b, a, true)] {
            let line = graph.route_with_limit(start, end, Profile::Hike, case.level)?;
            let d = length(&line);
            eprintln!("{} nodes {d:.3} m", line.len());
            assert_eq!(line.len(), xy.len());
            for (i, p) in line.iter().enumerate() {
                assert!(distance(p.xy, xy[if reverse { xy.len() - 1 - i } else { i }]) < 0.01);
            }
            assert!((d - case.meters).abs() < 0.002);
        }
        if case.level > 1 {
            assert!(graph.start(mid, Profile::Foot).is_err());
        }
        if case.level >= 4 {
            assert!(graph.start(mid, Profile::Bike).is_err());
        }
    }
    Ok(())
}
#[test]
fn roselette_saved_legacy_square_and_edits() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let osm = fixture("Roselette");
    fs::write(dir.join("107.osm"), &osm)?;
    let descriptor =
        r#"{"id":"107","name":"45.7629, 6.6918 · 3 km","bounds":[[6.64,45.71],[6.75,45.80]]}"#;
    fs::write(dir.join("107.json"), descriptor)?;
    let router = Router::new(dir.into());
    let way = cases().remove(0);
    let (col, top, reported, mid) = (
        way.geometry[0],
        way.geometry[84],
        [6.690697, 45.7707248],
        way.geometry[40],
    );
    for (a, b) in [(col, top), (top, col), (reported, col), (col, reported)] {
        for limit in [3, 4] {
            let result = router.route_with_limit(a, b, Profile::Hike, limit);
            if a == top || b == top {
                // The shared junction is also reachable by the T4 approach.
                if limit == 4 {
                    let detour = result?;
                    assert!((length(&detour) - 2133.178).abs() < 0.002);
                    assert!(!detour.iter().any(|p| distance(p.xy, mid) < 0.01));
                } else {
                    assert!(result.unwrap_err().to_string().contains("requires T4"));
                }
            } else {
                assert!(result.unwrap_err().to_string().contains("requires T5"));
            }
        }
        let line = router.route_with_limit(a, b, Profile::Hike, 5)?;
        assert_eq!(line.len(), 85);
        assert!(
            (length(&line)
                - if a == reported || b == reported {
                    978.181
                } else {
                    979.784
                })
            .abs()
                < 0.002
        );
        for (i, p) in line.iter().enumerate().skip(1).take(83) {
            assert!(distance(p.xy, way.geometry[if a == col { i } else { 84 - i }]) < 0.01);
        }
    }
    let follow = |xy| Edit::Add {
        xy,
        mode: Mode::Follow,
        profile: Profile::Hike,
    };
    let apply = |d: &Document, e: Edit, limit| apply_with_limit(d, e, &router, false, limit);
    let start = apply(&Document::default(), follow(reported), 5)?;
    let full = apply(&start, follow(col), 5)?;
    let split = apply(
        &full,
        Edit::Insert {
            part: 0,
            index: 0,
            origin: mid,
            xy: mid,
        },
        5,
    )?;
    assert!(distance(split.parts[0].at(1).xy, mid) < 0.01);
    let moved = apply(
        &split,
        Edit::Move {
            part: 0,
            index: 1,
            xy: way.geometry[20],
        },
        5,
    )?;
    for op in [
        Edit::Reverse,
        Edit::Return,
        Edit::Recalculate,
        Edit::Close {
            profile: Profile::Hike,
            mode: Mode::Follow,
        },
        Edit::Move {
            part: 0,
            index: 1,
            xy: mid,
        },
        Edit::Delete { part: 0, index: 1 },
    ] {
        assert!(apply(&moved, op, 3).unwrap_err().to_string().contains("T5"));
    }
    for op in [
        Edit::Reverse,
        Edit::Recalculate,
        Edit::Return,
        Edit::Close {
            profile: Profile::Hike,
            mode: Mode::Follow,
        },
    ] {
        let edited = apply(&moved, op, 5)?;
        let d = edited.parts[0]
            .legs
            .iter()
            .map(|l| length(&l.points))
            .sum::<f64>();
        assert!((d - 978.181).abs() < 0.01 || (d - 1956.362).abs() < 0.01);
        assert!(edited.parts[0].legs.iter().all(|l| l.mode == Mode::Follow));
    }
    assert_eq!(fs::read(dir.join("107.osm"))?, osm);
    assert_eq!(fs::read_to_string(dir.join("107.json"))?, descriptor);
    Ok(())
}
#[test]
fn adjacent_alpine_ways_across_imports() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let r = Router::new(tmp.path().join("cached"));
    for name in ["970192900", "192742584"] {
        let path = tmp.path().join(format!("{name}.osm"));
        fs::write(&path, fixture(name))?;
        r.data(DataAction::Import { path })?;
    }
    let (a, b) = ([6.6892359, 45.7634275], [6.6862105, 45.7726531]);
    for (x, y) in [(a, b), (b, a)] {
        let path = r.route_with_limit(x, y, Profile::Hike, 5)?;
        assert_eq!(path.len(), 126);
        assert!((length(&path) - 1583.028).abs() < 0.002);
        assert!(r.route_with_limit(x, y, Profile::Hike, 4).is_err());
    }
    Ok(())
}

#[test]
fn grades_access_and_oneway_are_independent() -> Result<()> {
    for (idx, scale) in [
        "strolling",
        "hiking",
        "mountain_hiking",
        "demanding_mountain_hiking",
        "alpine_hiking",
        "demanding_alpine_hiking",
        "difficult_alpine_hiking",
        "unknown",
    ]
    .iter()
    .enumerate()
    {
        for denied in [false, true] {
            let access = if denied { "private" } else { "yes" };
            let xml = format!(
                r#"<osm><node id="1" lon="0" lat="0"/><node id="2" lon="0.01" lat="0"/>
            <node id="3" lon="0" lat="0.00009"/><node id="4" lon="0.01" lat="0.00009"/>
            <way id="5"><nd ref="1"/><nd ref="2"/><tag k="highway" v="path"/><tag k="sac_scale" v="{scale}"/><tag k="access" v="{access}"/><tag k="oneway:foot" v="yes"/></way>
            <way id="6"><nd ref="3"/><nd ref="4"/><tag k="highway" v="residential"/></way></osm>"#
            );
            let mut graph = Graph::default();
            graph.load(xml.as_bytes())?;
            let (a, b) = ([0.001, 0.], [0.009, 0.]);
            for level in 0..=6 {
                assert_eq!(
                    graph.route_with_limit(a, b, Profile::Hike, level).is_ok(),
                    !denied && idx <= level as usize
                );
                assert!(graph.route_with_limit(b, a, Profile::Hike, level).is_err());
            }
            assert_eq!(
                graph.route(a, b, Profile::Foot).is_ok(),
                !denied && idx <= 1
            );
            assert_eq!(
                graph.route(a, b, Profile::Bike).is_ok(),
                !denied && idx <= 3
            );
            assert!(graph.route_with_limit(a, b, Profile::Hike, 7).is_err());
        }
    }
    Ok(())
}

#[test]
fn grade_in_the_middle_and_easier_detour() -> Result<()> {
    let xml = r#"<osm>
    <node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.005"/><node id="3" lat="0" lon="0.01"/>
    <node id="4" lat="0" lon="0.015"/><node id="5" lat="0.001" lon="0.0075"/>
    <way id="1"><nd ref="1"/><nd ref="2"/><tag k="highway" v="path"/></way>
    <way id="2"><nd ref="2"/><nd ref="3"/><tag k="highway" v="path"/><tag k="sac_scale" v="demanding_alpine_hiking"/></way>
    <way id="3"><nd ref="3"/><nd ref="4"/><tag k="highway" v="path"/></way></osm>"#;
    let mut g = Graph::default();
    g.load(xml.as_bytes())?;
    let (a, b) = ([0., 0.], [0.015, 0.]);
    assert!(g
        .route(a, b, Profile::Hike)
        .unwrap_err()
        .to_string()
        .contains("requires T5"));
    assert_eq!(g.route_with_limit(a, b, Profile::Hike, 5)?.len(), 4);
    let easy=xml.replace("</osm>",r#"<way id="4"><nd ref="2"/><nd ref="5"/><nd ref="3"/><tag k="highway" v="path"/></way></osm>"#);
    g.load(easy.as_bytes())?;
    assert_eq!(
        g.route_with_limit(a, b, Profile::Hike, 6)?[2].xy,
        [0.0075, 0.001]
    );
    assert_eq!(
        g.route_with_limit(a, [0.0075, 0.], Profile::Hike, 6)?
            .last()
            .unwrap()
            .xy,
        [0.0075, 0.]
    );
    Ok(())
}

#[test]
fn a_mapped_private_link_is_different_from_a_geometry_gap() -> Result<()> {
    let xml = r#"<osm><node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.01"/><node id="3" lat="0" lon="0.02"/><node id="4" lat="0" lon="0.03"/>
    <way id="100"><nd ref="1"/><nd ref="2"/><tag k="highway" v="path"/></way>
    <way id="200"><nd ref="3"/><nd ref="4"/><tag k="highway" v="path"/></way>"#;
    let closed = r#"<way id="300"><nd ref="2"/><nd ref="3"/><tag k="highway" v="path"/><tag k="access" v="private"/></way>"#;
    for (connector, message) in [("", "saved geometry"), (closed, "access limits")] {
        let mut graph = Graph::default();
        graph.load(format!("{xml}{connector}</osm>").as_bytes())?;
        assert!(graph
            .route_with_limit([0., 0.], [0.03, 0.], Profile::Hike, 6)
            .unwrap_err()
            .to_string()
            .contains(message));
    }
    Ok(())
}

#[test]
fn hike_does_not_splice_a_fixed_offtrail_endpoint() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let router = Router::new(tmp.path().join("cache"));
    let path = tmp.path().join("trail.osm");
    fs::write(
        &path,
        r#"<osm><node id="1" lat="0" lon="0"/><node id="2" lat="0" lon="0.01"/>
    <way id="100"><nd ref="1"/><nd ref="2"/><tag k="highway" v="path"/></way></osm>"#,
    )?;
    router.data(DataAction::Import { path })?;
    let add = |doc: &Document, xy, mode| {
        apply_with_limit(
            doc,
            Edit::Add {
                xy,
                profile: Profile::Hike,
                mode,
            },
            &router,
            false,
            6,
        )
    };
    let start = add(&Document::default(), [0., 0.], Mode::Straight)?;
    let manual = add(&start, [0.001, 0.0001], Mode::Straight)?;
    let error = add(&manual, [0.008, 0.], Mode::Follow).unwrap_err();
    assert!(error.to_string().contains("fixed hiking waypoint"));
    assert_eq!(manual.parts[0].legs.len(), 1);
    Ok(())
}

#[test]
fn real_branches_and_precise_intermediate_points() -> Result<()> {
    // The public ways contain intervening junctions. A shortest legal path
    // between sparse waypoints need not follow every bend of the same OSM way.
    for (id, sparse, explicit, shortcut, count) in [
        (
            119831918,
            vec![0, 76, 153, 230, 306, 382, 459],
            vec![0, 76, 99, 153, 230, 306, 382, 411, 459],
            4279.036,
            428,
        ),
        (
            47930523,
            vec![0, 19, 38, 57, 76, 95, 114],
            vec![0, 19, 38, 57, 74, 76, 95, 114],
            1426.259,
            118,
        ),
    ] {
        let case = cases().into_iter().find(|c| c.way == id).unwrap();
        let mut graph = Graph::default();
        graph.load(&fixture(&id.to_string()))?;
        graph.load(&fixture(&format!("{}-branches", case.site)))?;
        for reverse in [false, true] {
            for (mut indices, meters, points, exact) in [
                (sparse.clone(), shortcut, count, false),
                (explicit.clone(), case.meters, case.geometry.len(), true),
            ] {
                if reverse {
                    indices.reverse();
                }
                let mut joined = Vec::new();
                for pair in indices.windows(2) {
                    let leg = graph.route_with_limit(
                        case.geometry[pair[0]],
                        case.geometry[pair[1]],
                        Profile::Hike,
                        case.level,
                    )?;
                    let skip = usize::from(!joined.is_empty());
                    joined.extend(leg.into_iter().skip(skip));
                }
                if reverse {
                    joined.reverse();
                }
                assert_eq!(joined.len(), points);
                assert!((length(&joined) - meters).abs() < 0.002);
                if exact {
                    assert!(joined
                        .iter()
                        .zip(&case.geometry)
                        .all(|(p, xy)| distance(p.xy, *xy) < 0.01));
                }
            }
        }
    }
    Ok(())
}
