// SPDX-License-Identifier: GPL-3.0-only
//! Offline routing with BRouter (Router.kt, RouteParser.kt), through the Rust port in crates/brouter.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::geo::LatLon;
use crate::routing::{parse_tags, profile_params, Avoid, Route, TravelMode, TurnHint, TurnKind, WaySection};

/// Why a route couldn't be made.
#[derive(Debug, Clone)]
pub enum RouteError {
    /// Routing data for these 5x5 degree tiles isn't on the phone yet.
    MissingSegments(Vec<String>),
    NotFound(String),
    Cancelled,
}

pub const SEGMENTS_URL: &str = "https://brouter.de/brouter/segments4/";

/// BRouter's tile name for a point: "E5_N45".
pub fn tile_name(lat: f64, lon: f64) -> String {
    let lon5 = (lon / 5.0).floor() as i32 * 5;
    let lat5 = (lat / 5.0).floor() as i32 * 5;
    let ew = if lon5 < 0 { format!("W{}", -lon5) } else { format!("E{lon5}") };
    let ns = if lat5 < 0 { format!("S{}", -lat5) } else { format!("N{lat5}") };
    format!("{ew}_{ns}")
}

/// Tiles a route between `points` will most likely cross (the box around them, widened a little).
pub fn tiles_for(points: &[LatLon], margin: f64) -> Vec<String> {
    let min_lat = points.iter().map(|p| p.lat).fold(f64::INFINITY, f64::min) - margin;
    let max_lat = points.iter().map(|p| p.lat).fold(f64::NEG_INFINITY, f64::max) + margin;
    let min_lon = points.iter().map(|p| p.lon).fold(f64::INFINITY, f64::min) - margin;
    let max_lon = points.iter().map(|p| p.lon).fold(f64::NEG_INFINITY, f64::max) + margin;
    let mut out: Vec<String> = vec![];
    let mut lat = (min_lat / 5.0).floor() * 5.0;
    while lat <= max_lat {
        let mut lon = (min_lon / 5.0).floor() * 5.0;
        while lon <= max_lon {
            let t = tile_name(lat.clamp(-90.0, 89.999) + 0.001, lon.clamp(-180.0, 179.999) + 0.001);
            if !out.contains(&t) {
                out.push(t);
            }
            lon += 5.0;
        }
        lat += 5.0;
    }
    out
}

/// Where the bundled profiles live (written out of the binary once per version).
pub fn profile_dir() -> PathBuf {
    crate::data::data_dir().join("brouter/profiles2")
}

pub fn segment_dir() -> PathBuf {
    crate::data::data_dir().join("brouter/segments4")
}

const PROFILES: [(&str, &str); 5] = [
    ("lookups.dat", include_str!("../../data/brouter/lookups.dat")),
    ("car-vario.brf", include_str!("../../data/brouter/car-vario.brf")),
    ("moped.brf", include_str!("../../data/brouter/moped.brf")),
    ("trekking.brf", include_str!("../../data/brouter/trekking.brf")),
    ("hiking-mountain.brf", include_str!("../../data/brouter/hiking-mountain.brf")),
];

/// Writes the bundled profiles when they aren't there for this version.
pub fn ensure_profiles() {
    let dir = profile_dir();
    let stamp = dir.join(".version");
    let version = env!("CARGO_PKG_VERSION");
    if std::fs::read_to_string(&stamp).ok().as_deref() == Some(version) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    for (name, text) in PROFILES {
        let _ = std::fs::write(dir.join(name), text);
    }
    let _ = std::fs::write(stamp, version);
}

/// Computes a route through `points` (start, stops, destination). Blocking: call it off the main thread.
pub fn route(points: &[LatLon], mode: TravelMode, avoid: &[Avoid], alternative: u32, timeout: Duration, cancel: Arc<AtomicBool>) -> Result<Route, RouteError> {
    ensure_profiles();
    let seg = segment_dir();
    let missing: Vec<String> = tiles_for(points, 0.05).into_iter().filter(|t| !seg.join(format!("{t}.rd5")).exists()).collect();
    if !missing.is_empty() {
        return Err(RouteError::MissingSegments(missing));
    }
    let req = brouter::RouteRequest {
        waypoints: points.iter().map(|p| (p.lat, p.lon)).collect(),
        profile: profile_dir().join(format!("{}.brf", mode.profile())),
        segment_dir: seg,
        profile_params: profile_params(mode, avoid),
        alternative_idx: alternative.min(3),
        timeout,
        cancel,
    };
    let track = brouter::route(&req).map_err(|e| match e {
        brouter::RouteError::MissingSegments(t) => RouteError::MissingSegments(t),
        brouter::RouteError::Cancelled => RouteError::Cancelled,
        brouter::RouteError::NotFound(s) => RouteError::NotFound(s),
        brouter::RouteError::Timeout => RouteError::NotFound("timeout".into()),
        brouter::RouteError::Io(s) => RouteError::NotFound(s),
    })?;
    Ok(from_track(track, mode))
}

fn from_track(t: brouter::Track, mode: TravelMode) -> Route {
    let points: Vec<LatLon> = t.points.iter().map(|p| LatLon::new(p.lat, p.lon)).collect();
    let elevations: Vec<f32> = if !t.points.is_empty() && t.points.iter().all(|p| p.ele.is_some()) { t.points.iter().map(|p| p.ele.unwrap()).collect() } else { vec![] };
    let times: Vec<f32> = t.points.iter().map(|p| p.time).collect();
    let last = points.len().saturating_sub(1);
    let mut hints: Vec<TurnHint> = t
        .voice_hints
        .iter()
        .map(|h| TurnHint { index: h.index.min(last), kind: TurnKind::from_json(h.command), exit: h.exit, angle: h.angle as i32, street: None })
        .collect();
    hints.sort_by_key(|h| h.index);
    // The messages rows end at the stretch's last point (micro-degrees).
    let mut sections = vec![];
    let (mut start, mut cursor) = (0usize, 0usize);
    for row in &t.messages {
        let mut end = None;
        let mut j = cursor;
        while j < points.len() {
            let p = points[j];
            if (p.lon * 1e6).round() as i64 == row.lon_e6 && (p.lat * 1e6).round() as i64 == row.lat_e6 {
                end = Some(j);
                break;
            }
            j += 1;
        }
        let Some(end) = end else { continue };
        sections.push(WaySection { start, end, way_tags: parse_tags(&row.way_tags), node_tags: parse_tags(&row.node_tags) });
        start = end;
        cursor = end;
    }
    let duration = if t.duration_s > 0.0 { t.duration_s } else { times.last().copied().unwrap_or(0.0) as f64 };
    Route::new(mode, points, times, t.distance_m, duration, hints, sections, elevations)
}

#[allow(dead_code)]
pub fn has_tile(dir: &Path, tile: &str) -> bool {
    dir.join(format!("{tile}.rd5")).exists()
}
