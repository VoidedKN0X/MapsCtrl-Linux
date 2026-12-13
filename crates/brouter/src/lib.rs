//! Pure-Rust port of the [BRouter](https://github.com/abrensch/brouter) offline routing
//! engine (Java original by Arndt Brenschede and contributors, MIT licence), version
//! 1.7.11-beta as vendored by MapsCtrl.
//!
//! It reads BRouter's `.rd5` segment files (5x5 degree tiles from
//! <https://brouter.de/brouter/segments4/>), the profile language (`.brf` + `lookups.dat`)
//! and computes routes exactly like `RoutingEngine` does, including alternatives, turn
//! restrictions, elevation handling, per-point times, voice hints (turnInstructionMode 1)
//! and the "messages" table of FormatJson. No dependencies besides `std`.
//!
//! # Usage
//! ```no_run
//! use std::sync::{Arc, atomic::AtomicBool};
//! let req = brouter::RouteRequest {
//!     waypoints: vec![(43.73, 7.42), (43.70, 7.27)],
//!     profile: "/path/to/car-vario.brf".into(),
//!     segment_dir: "/path/to/segments4".into(),
//!     profile_params: vec![("avoid_toll".into(), "1".into())],
//!     alternative_idx: 0,
//!     timeout: std::time::Duration::from_secs(60),
//!     cancel: Arc::new(AtomicBool::new(false)),
//! };
//! match brouter::route(&req) {
//!     Ok(track) => println!("{} m, {} s", track.distance_m, track.duration_s),
//!     Err(brouter::RouteError::MissingSegments(tiles)) => println!("download {tiles:?}"),
//!     Err(e) => println!("{e}"),
//! }
//! ```
//!
//! The request is run on the calling thread; set `cancel` from another thread to stop it.
//! `processUnusedTags` is always on (like the Android app), so message rows carry every
//! tag BRouter knows. [`to_geojson`] renders a track in the same structure as Java's
//! `FormatJson`. Before routing, [`route`] checks the tiles of the waypoints' bounding box
//! (plus 0.05 degrees, like the app's `Segments.tilesFor`) and returns
//! [`RouteError::MissingSegments`] for absent ones; a "datafile X.rd5 not found" error of
//! the engine is mapped the same way.
//!
//! Results are identical to the Java engine (same tie-breaking in `SortedHeap`, same
//! float/int arithmetic, same Java `HashMap` iteration order for the memory clean-up).
//! Two deliberate differences: Java's recursive `cleanupPeninsulas` silently gives up on
//! a `StackOverflowError` (which makes Java's own results vary with stack size and JIT
//! state on long routes); the port does that clean-up iteratively, i.e. like Java with an
//! unlimited stack. And the routing graph lives in index arenas that are swept for
//! unreachable nodes when they grow, which stands in for the JVM garbage collector.
//!
//! Not ported (the app never uses them): GPX/KML/CSV output, nogo areas/polygons,
//! round trips, beeline ("direct") waypoints and `add_beeline`, `correctMisplacedViaPoints`,
//! `continueStraight`, raw-track reuse (`rawTrackPath`), `heading`/start direction input,
//! rd5 diff tools and the server. `inverseRouting` is ported but no bundled profile uses it.

mod engine;
mod expr;
mod graph;
mod json;
mod nodes_cache;
mod path;
mod track;
mod util;
mod waypoint;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub use json::to_geojson;

/// A routing request.
#[derive(Clone, Debug)]
pub struct RouteRequest {
    /// (lat, lon) in degrees: start, optional vias, destination.
    pub waypoints: Vec<(f64, f64)>,
    /// The `.brf` profile; `lookups.dat` must be in the same folder.
    pub profile: PathBuf,
    /// Folder with the `.rd5` segment files (`E5_N45.rd5` ...).
    pub segment_dir: PathBuf,
    /// Profile parameter overrides, e.g. `("avoid_toll", "1")`. Values must be numbers.
    pub profile_params: Vec<(String, String)>,
    /// 0 = best route, 1..=3 = BRouter's 2nd to 4th choice (computed after the ones before).
    pub alternative_idx: u32,
    /// Like `RoutingEngine.doRun(maxRunningTime)`; zero means no limit.
    pub timeout: Duration,
    /// Set to true to stop a running request ([`RouteError::Cancelled`]).
    pub cancel: Arc<AtomicBool>,
}

/// One point of the route line.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackPoint {
    pub lat: f64,
    pub lon: f64,
    /// Elevation in meters (BRouter stores quarter meters); `None` where the data has none.
    pub ele: Option<f32>,
    /// Seconds from the start ("times" in FormatJson).
    pub time: f32,
}

/// A turn instruction: `[index, command, exit, distance, angle]` of FormatJson's "voicehints".
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceHintOut {
    /// Index into [`Track::points`].
    pub index: usize,
    /// FormatJson's json command index 1..=18 (1 = straight, 2 = left, 5 = right, 13 = roundabout ...).
    pub command: i32,
    /// Roundabout exit number (0 if none; negative for left-turning roundabouts).
    pub exit: i32,
    /// Distance to the next hint in meters.
    pub distance: f64,
    /// Turn angle in degrees, truncated to an integer like FormatJson does.
    pub angle: f64,
}

/// One row of FormatJson's "messages" table: a stretch of road ending at (lon, lat).
#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    /// Longitude in micro-degrees (the "Longitude" column).
    pub lon_e6: i64,
    /// Latitude in micro-degrees (the "Latitude" column).
    pub lat_e6: i64,
    /// "highway=primary maxspeed=50 ..." (BRouter's own encoding of the OSM tags).
    pub way_tags: String,
    /// Node tags of the end point, empty if none.
    pub node_tags: String,
    pub elevation: i32,
    pub distance: i32,
    pub cost_per_km: i32,
    pub elev_cost: i32,
    pub turn_cost: i32,
    pub node_cost: i32,
    pub initial_cost: i32,
    pub time: i32,
    pub energy: i32,
}

/// A computed route.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub points: Vec<TrackPoint>,
    /// "track-length"
    pub distance_m: f64,
    /// "total-time" (whole seconds)
    pub duration_s: f64,
    pub voice_hints: Vec<VoiceHintOut>,
    pub messages: Vec<MessageRow>,
    /// "filtered ascend"
    pub ascend: i32,
    /// "plain-ascend"
    pub plain_ascend: i32,
    /// "total-energy"
    pub energy: i32,
    /// "cost"
    pub cost: i32,
    /// "name", e.g. "brouter_car-vario_0"
    pub name: String,
}

/// Why no route was made.
#[derive(Clone, Debug, PartialEq)]
pub enum RouteError {
    /// Routing data for these 5x5 degree tiles is missing (names like "E5_N45").
    MissingSegments(Vec<String>),
    /// BRouter's error message (no route, position not mapped, island ...).
    NotFound(String),
    Cancelled,
    Timeout,
    /// Profile/lookups could not be read or parsed, or an rd5 file is unreadable.
    Io(String),
}

impl std::fmt::Display for RouteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RouteError::MissingSegments(t) => write!(f, "missing routing data: {}", t.join(", ")),
            RouteError::NotFound(m) => write!(f, "no route: {m}"),
            RouteError::Cancelled => write!(f, "cancelled"),
            RouteError::Timeout => write!(f, "timeout"),
            RouteError::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for RouteError {}

/// Internal error flow of the engine (Java exceptions).
#[derive(Debug)]
pub(crate) enum EngineError {
    Msg(String),
    Island,
    Cancelled,
    Timeout(#[allow(dead_code)] String),
}

/// BRouter tile name for a position: 5x5 degree tiles named after their south-west corner.
pub fn tile_name(lat: f64, lon: f64) -> String {
    let lon5 = (lon / 5.0).floor() as i32 * 5;
    let lat5 = (lat / 5.0).floor() as i32 * 5;
    let ew = if lon5 < 0 { format!("W{}", -lon5) } else { format!("E{lon5}") };
    let ns = if lat5 < 0 { format!("S{}", -lat5) } else { format!("N{lat5}") };
    format!("{ew}_{ns}")
}

/// Tiles a route between `waypoints` (lat, lon) will most likely need: every tile touched
/// by their bounding box widened by `margin_deg` (the Android app uses 0.05).
pub fn tiles_for(waypoints: &[(f64, f64)], margin_deg: f64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if waypoints.is_empty() {
        return out;
    }
    let min_lat = waypoints.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) - margin_deg;
    let max_lat = waypoints.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) + margin_deg;
    let min_lon = waypoints.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) - margin_deg;
    let max_lon = waypoints.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max) + margin_deg;
    let mut lat = (min_lat / 5.0).floor() * 5.0;
    while lat <= max_lat {
        let mut lon = (min_lon / 5.0).floor() * 5.0;
        while lon <= max_lon {
            let n = tile_name(lat.clamp(-90.0, 89.999) + 0.001, lon.clamp(-180.0, 179.999) + 0.001);
            if !out.contains(&n) {
                out.push(n);
            }
            lon += 5.0;
        }
        lat += 5.0;
    }
    out
}

fn missing_tiles_in(msg: &str) -> Vec<String> {
    // "datafile E5_N45.rd5 not found"
    let mut out = Vec::new();
    for (i, _) in msg.match_indices(".rd5") {
        let head = &msg[..i];
        let start = head.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(|p| p + 1).unwrap_or(0);
        let name = &head[start..];
        let ok = name.len() >= 5 && matches!(name.as_bytes()[0], b'E' | b'W') && name.contains('_');
        if ok && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// Builds the routing context like `ProfileCache.parseProfile` + `RoutingParamCollector`.
fn load_profile(req: &RouteRequest) -> Result<path::RoutingContext, RouteError> {
    let profile_text = std::fs::read_to_string(&req.profile).map_err(|e| RouteError::Io(format!("profile {}: {e}", req.profile.display())))?;
    let lookups_path = req.profile.parent().map(|p| p.join("lookups.dat")).unwrap_or_else(|| PathBuf::from("lookups.dat"));
    let lookups_text = std::fs::read_to_string(&lookups_path).map_err(|e| RouteError::Io(format!("{}: {e}", lookups_path.display())))?;
    let file_name = req.profile.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();

    let mut way = expr::ExprContext::new(true, 64 * 512);
    let mut node = expr::ExprContext::new(false, 0);
    let meta = expr::read_meta_data(&lookups_text, &mut way, &mut node).map_err(RouteError::Io)?;

    let mut key_values: Vec<(String, String)> = vec![("processUnusedTags".into(), "1".into())];
    for (k, v) in &req.profile_params {
        if let Some(e) = key_values.iter_mut().find(|(kk, _)| kk == k) {
            e.1 = v.clone();
        } else {
            key_values.push((k.clone(), v.clone()));
        }
    }
    way.parse_file(&profile_text, &file_name, Some("global"), Some(&key_values), None).map_err(RouteError::Io)?;
    node.parse_file(&profile_text, &file_name, Some("global"), Some(&key_values), Some(&mut way)).map_err(RouteError::Io)?;

    let mut rc = path::RoutingContext::new(way, node, meta.lookup_version);
    rc.key_values = key_values;
    rc.turn_instruction_mode = 1; // timode=1
    rc.alternative_idx = req.alternative_idx.min(3) as i32;
    rc.read_global_config().map_err(RouteError::Io)?;
    if rc.process_unused_tags {
        rc.way.set_all_tags_used();
    }
    Ok(rc)
}

/// Computes a route. Runs on the calling thread.
pub fn route(req: &RouteRequest) -> Result<Track, RouteError> {
    if req.waypoints.len() < 2 {
        return Err(RouteError::NotFound("we need two lat/lon points at least!".into()));
    }
    let missing: Vec<String> = tiles_for(&req.waypoints, 0.05).into_iter().filter(|t| !req.segment_dir.join(format!("{t}.rd5")).exists()).collect();
    if !missing.is_empty() {
        return Err(RouteError::MissingSegments(missing));
    }
    let rc = load_profile(req)?;
    let n = req.waypoints.len();
    let waypoints: Vec<engine::WaypointIn> = req
        .waypoints
        .iter()
        .enumerate()
        .map(|(i, &(lat, lon))| engine::WaypointIn {
            pos: waypoint::Pos::new(((lon + 180.0) * 1_000_000.0 + 0.5) as i32, ((lat + 90.0) * 1_000_000.0 + 0.5) as i32),
            name: if i == 0 {
                "from".into()
            } else if i == n - 1 {
                "to".into()
            } else {
                format!("via{i}")
            },
            wpttype: waypoint::WAYPOINT_TYPE_SHAPING,
        })
        .collect();
    let mut eng = engine::Engine::new(req.segment_dir.clone(), waypoints, rc, req.timeout.as_millis() as u64, req.cancel.clone());
    eng.profile_name = req.profile.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match eng.do_routing() {
        Ok(t) => Ok(json::to_api_track(&t, &eng.rc)),
        Err(EngineError::Cancelled) => Err(RouteError::Cancelled),
        Err(EngineError::Timeout(_)) => Err(RouteError::Timeout),
        Err(EngineError::Island) => Err(RouteError::NotFound("routing island".into())),
        Err(EngineError::Msg(m)) => {
            let tiles = missing_tiles_in(&m);
            if !tiles.is_empty() && m.to_lowercase().contains("not found") {
                Err(RouteError::MissingSegments(tiles))
            } else {
                Err(RouteError::NotFound(m))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_names() {
        assert_eq!(tile_name(43.73, 7.42), "E5_N40");
        assert_eq!(tile_name(50.85, 4.35), "E0_N50");
        assert_eq!(tile_name(-33.9, -70.6), "W75_S35");
        assert_eq!(tiles_for(&[(43.73, 7.42), (43.70, 7.27)], 0.05), vec!["E5_N40".to_string()]);
        assert_eq!(tiles_for(&[(49.99, 4.99)], 0.05).len(), 4);
        assert_eq!(missing_tiles_in("datafile E5_N45.rd5 not found"), vec!["E5_N45".to_string()]);
    }
}
