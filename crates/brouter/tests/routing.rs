//! Integration tests against the Java BRouter 1.7.11 engine.
//!
//! They need the rd5 tiles E5_N40 (Nice/Monaco) and E0_N50 (Brussels) from
//! <https://brouter.de/brouter/segments4/> in the folder named by `BROUTER_SEGMENTS`
//! (default: the development scratch folder). Tests skip cleanly when a tile is missing.
//! The golden files were produced by the unmodified Java engine (`RoutingEngine` +
//! `FormatJson`, timode=1, processUnusedTags=1) on the same tiles.

use brouter::{RouteError, RouteRequest, Track, route, to_geojson};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn segments() -> PathBuf {
    std::env::var_os("BROUTER_SEGMENTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/claude-1000/s/844160031733/scratchpad/brouter-data"))
}

fn has_tile(name: &str) -> bool {
    let ok = segments().join(format!("{name}.rd5")).exists();
    if !ok {
        eprintln!("skipping: {name}.rd5 not in {} (set BROUTER_SEGMENTS)", segments().display());
    }
    ok
}

fn profile(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/profiles").join(format!("{name}.brf"))
}

/// (lon, lat) pairs like the BRouter web API, converted to the crate's (lat, lon).
fn request(prof: &str, lonlats: &[(f64, f64)], alt: u32, params: &[(&str, &str)]) -> RouteRequest {
    RouteRequest {
        waypoints: lonlats.iter().map(|&(lon, lat)| (lat, lon)).collect(),
        profile: profile(prof),
        segment_dir: segments(),
        profile_params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        alternative_idx: alt,
        timeout: Duration::from_secs(120),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

const CAR: &[(&str, &str)] = &[("avoid_toll", "0"), ("avoid_motorways", "0"), ("avoid_unpaved", "0")];
const NICE: (f64, f64) = (7.27, 43.70);
const MONACO: (f64, f64) = (7.42, 43.73);
const CANNES: (f64, f64) = (7.01, 43.55);
const BRUSSELS: (f64, f64) = (4.35, 50.85);

fn golden(name: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"))).unwrap()
}

fn summary(t: &Track) -> (f64, f64, usize, usize, usize) {
    (t.distance_m, t.duration_s, t.points.len(), t.voice_hints.len(), t.messages.len())
}

#[test]
fn car_monaco_nice_matches_java_exactly() {
    if !has_tile("E5_N40") {
        return;
    }
    let t = route(&request("car-vario", &[MONACO, NICE], 0, CAR)).unwrap();
    assert_eq!(t.distance_m, 21436.0);
    assert_eq!(t.duration_s, 2355.0);
    let h = &t.voice_hints[0];
    assert_eq!((h.index, h.command, h.exit, h.distance, h.angle), (16, 5, 0, 105.0, 91.0));
    assert_eq!(to_geojson(&t), golden("car1"));
}

#[test]
fn hiking_matches_java_exactly() {
    if !has_tile("E5_N40") || !has_tile("E0_N50") {
        return;
    }
    let p = [("allow_ferries", "1")];
    let t = route(&request("hiking-mountain", &[(7.50, 43.78), (7.45, 43.88)], 0, &p)).unwrap();
    assert_eq!(to_geojson(&t), golden("hik1"));
    let t = route(&request("hiking-mountain", &[BRUSSELS, (4.37, 50.84)], 0, &p)).unwrap();
    assert_eq!(to_geojson(&t), golden("hik2"));
}

#[test]
fn trekking_and_moped_match_java() {
    if !has_tile("E5_N40") {
        return;
    }
    let t = route(&request("trekking", &[NICE, MONACO], 0, &[("allow_ferries", "1")])).unwrap();
    assert_eq!(summary(&t), (19962.0, 4351.0, 1046, 37, 430));
    assert_eq!(t.points.last().unwrap().time, 4351.08);
    let t = route(&request("moped", &[NICE, (7.12, 43.58)], 0, &[("avoid_unpaved", "1"), ("avoid_ferries", "0")])).unwrap();
    assert_eq!(summary(&t), (25994.0, 4859.0, 1128, 100, 572));
    // a class A moped never uses motorways
    assert!(t.messages.iter().all(|m| !m.way_tags.contains("highway=motorway")));
}

#[test]
fn alternatives_differ_and_match_java() {
    if !has_tile("E5_N40") {
        return;
    }
    let t0 = route(&request("car-vario", &[NICE, CANNES], 0, CAR)).unwrap();
    let t1 = route(&request("car-vario", &[NICE, CANNES], 1, CAR)).unwrap();
    let t2 = route(&request("car-vario", &[NICE, CANNES], 2, CAR)).unwrap();
    assert_eq!(summary(&t1), (33225.0, 3969.0, 1207, 38, 739));
    assert_eq!(summary(&t2), (36363.0, 3365.0, 1200, 47, 450));
    assert_eq!(t0.distance_m, 34722.0);
    assert_ne!(t0.points, t1.points);
    assert_ne!(t1.points, t2.points);
    assert_eq!(t1.name, "brouter_car-vario_1");
}

#[test]
fn via_point_works() {
    if !has_tile("E0_N50") {
        return;
    }
    let via = (4.48, 51.03);
    let t = route(&request("car-vario", &[BRUSSELS, via, (4.70, 50.88)], 0, CAR)).unwrap();
    assert_eq!(summary(&t).0, 53258.0);
    assert_eq!(t.duration_s, 5648.0);
    // the route passes within 300 m of the via point
    let near = t.points.iter().any(|p| (p.lat - via.1).abs() < 0.003 && (p.lon - via.0).abs() < 0.004);
    assert!(near, "route does not pass the via point");
    // times grow monotonically
    assert!(t.points.windows(2).all(|w| w[1].time >= w[0].time));
}

#[test]
fn missing_tiles_are_named() {
    // Turin is in E5_N45, which the test data does not have
    let r = route(&request("car-vario", &[(7.68, 45.07), (7.70, 45.05)], 0, CAR));
    let segs = segments();
    if segs.join("E5_N45.rd5").exists() {
        return;
    }
    assert_eq!(r, Err(RouteError::MissingSegments(vec!["E5_N45".to_string()])));
    // Brussels -> Liege needs E0_N50 and E5_N50
    let r = route(&request("car-vario", &[BRUSSELS, (5.57, 50.63)], 0, CAR));
    let mut want = Vec::new();
    for t in ["E0_N50", "E5_N50"] {
        if !segs.join(format!("{t}.rd5")).exists() {
            want.push(t.to_string());
        }
    }
    if !want.is_empty() {
        assert_eq!(r, Err(RouteError::MissingSegments(want)));
    }
}

#[test]
fn cancel_stops_a_long_route() {
    if !has_tile("E0_N50") {
        return;
    }
    // Amsterdam -> Brussels takes seconds; cancel after 150 ms
    let req = request("car-vario", &[(4.90, 52.37), BRUSSELS], 0, CAR);
    let flag = req.cancel.clone();
    let h = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        flag.store(true, Ordering::Relaxed);
    });
    let t0 = std::time::Instant::now();
    let r = route(&req);
    h.join().unwrap();
    assert_eq!(r, Err(RouteError::Cancelled));
    assert!(t0.elapsed() < Duration::from_secs(5));
}

#[test]
fn timeout_is_reported() {
    if !has_tile("E0_N50") {
        return;
    }
    let mut req = request("car-vario", &[(4.90, 52.37), BRUSSELS], 0, CAR);
    req.timeout = Duration::from_millis(100);
    assert_eq!(route(&req), Err(RouteError::Timeout));
}

#[test]
fn bad_profile_is_io_error() {
    let mut req = request("car-vario", &[MONACO, NICE], 0, CAR);
    req.profile = PathBuf::from("/nonexistent/x.brf");
    if !has_tile("E5_N40") {
        return;
    }
    assert!(matches!(route(&req), Err(RouteError::Io(_))));
}
