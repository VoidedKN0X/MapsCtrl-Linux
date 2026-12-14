// SPDX-License-Identifier: GPL-3.0-only
//! The vector tiles libshumate draws: read from the downloaded Mapsforge .map files on worker threads and
//! encoded as Mapbox Vector Tiles with only what the style uses.

use std::sync::{Arc, RwLock};

use gtk::glib;
use gtk::glib::subclass::prelude::*;
use mapsforge::mvt::{TileBuilder, Value};
use mapsforge::{MultiMap, Tag};
use shumate::subclass::prelude::*;

/// Tiles are made up to this zoom; libshumate draws deeper zooms from them.
pub const MAX_DATA_ZOOM: u8 = 16;

static MAPS: RwLock<Option<Arc<MultiMap>>> = RwLock::new(None);
static OPEN: std::sync::Mutex<Vec<(std::path::PathBuf, Option<std::time::SystemTime>)>> = std::sync::Mutex::new(Vec::new());
/// Changes with the maps, so tiles made from other maps aren't reused.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Opens the downloaded maps for drawing (in the phone's language), unless these files are open already.
/// Quick (only the headers are read). Returns whether the maps changed.
pub fn set_maps(files: &[std::path::PathBuf]) -> bool {
    let stamp: Vec<_> = files.iter().map(|f| (f.clone(), std::fs::metadata(f).and_then(|m| m.modified()).ok())).collect();
    let mut open = OPEN.lock().unwrap();
    if *open == stamp && (MAPS.read().unwrap().is_some() || files.is_empty()) {
        return false;
    }
    let lang = crate::i18n::language();
    let maps: Vec<mapsforge::MapFile> = files.iter().filter_map(|f| mapsforge::MapFile::open(f, Some(lang)).ok()).collect();
    *MAPS.write().unwrap() = (!maps.is_empty()).then(|| Arc::new(MultiMap::new(maps)));
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *open = stamp;
    true
}


const WAY_KEYS: [&str; 22] = ["highway", "railway", "waterway", "natural", "landuse", "leisure", "building", "amenity", "aeroway", "boundary", "admin_level", "route", "man_made", "barrier", "area", "name", "ref", "junction", "tunnel", "bridge", "addr:housenumber", "place"];
const POI_KEYS: [&str; 13] = ["amenity", "shop", "tourism", "historic", "highway", "railway", "leisure", "natural", "aeroway", "place", "name", "addr:housenumber", "ele"];

fn props<'a>(tags: &'a [Tag], keys: &[&str], layer: i8) -> Vec<(&'a str, Value<'a>)> {
    let mut v: Vec<(&str, Value)> = tags.iter().filter(|t| keys.contains(&t.key.as_str())).map(|t| (t.key.as_str(), Value::Str(t.value.as_str()))).collect();
    v.push(("layer", Value::Int(layer as i64)));
    v
}

fn has(tags: &[Tag], k: &str) -> bool {
    tags.iter().any(|t| t.key == k)
}

/// Douglas-Peucker in tile units: drops points closer than `tol` to the line through their neighbours.
fn simplify(pts: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    if pts.len() <= 2 || tol <= 0.0 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    let tol2 = tol * tol;
    while let Some((a, b)) = stack.pop() {
        if b <= a + 1 {
            continue;
        }
        let (p, q) = (pts[a], pts[b]);
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len2 = dx * dx + dy * dy;
        let (mut far, mut at) = (0.0, 0);
        for (i, r) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d2 = if len2 == 0.0 {
                (r.0 - p.0).powi(2) + (r.1 - p.1).powi(2)
            } else {
                let c = (r.0 - p.0) * dy - (r.1 - p.1) * dx;
                c * c / len2
            };
            if d2 > far {
                far = d2;
                at = i;
            }
        }
        if far > tol2 {
            keep[at] = true;
            stack.push((a, at));
            stack.push((at, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Joins lines that end where another starts (or ends) into longer lines.
fn join(parts: Vec<Vec<(f64, f64)>>) -> Vec<Vec<(f64, f64)>> {
    if parts.len() < 2 {
        return parts;
    }
    let k = |p: (f64, f64)| ((p.0 * 16.0).round() as i64, (p.1 * 16.0).round() as i64);
    let mut ends: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    for (i, l) in parts.iter().enumerate() {
        ends.entry(k(l[0])).or_default().push(i);
        ends.entry(k(l[l.len() - 1])).or_default().push(i);
    }
    let mut used = vec![false; parts.len()];
    let mut out = vec![];
    let take = |at: (f64, f64), used: &mut Vec<bool>, ends: &std::collections::HashMap<(i64, i64), Vec<usize>>| -> Option<usize> {
        let i = *ends.get(&k(at))?.iter().find(|&&i| !used[i])?;
        used[i] = true;
        Some(i)
    };
    for start in 0..parts.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut line: std::collections::VecDeque<(f64, f64)> = parts[start].iter().copied().collect();
        // Forwards, then backwards.
        while let Some(i) = take(*line.back().unwrap(), &mut used, &ends) {
            let l = &parts[i];
            if k(l[0]) == k(*line.back().unwrap()) {
                line.extend(l[1..].iter().copied());
            } else {
                line.extend(l[..l.len() - 1].iter().rev().copied());
            }
        }
        while let Some(i) = take(*line.front().unwrap(), &mut used, &ends) {
            let l = &parts[i];
            if k(l[l.len() - 1]) == k(*line.front().unwrap()) {
                for &p in l[..l.len() - 1].iter().rev() {
                    line.push_front(p);
                }
            } else {
                for &p in &l[1..] {
                    line.push_front(p);
                }
            }
        }
        out.push(line.into_iter().collect());
    }
    out
}

/// Areas the style puts a label on: park and water names, house numbers of buildings.
fn labelled(tags: &[Tag]) -> bool {
    if has(tags, "highway") {
        return false;
    }
    let v = |k: &str| tags.iter().find(|t| t.key == k).map(|t| t.value.as_str());
    match v("name") {
        Some(_) => matches!(v("leisure"), Some("park" | "garden" | "nature_reserve")) || v("natural") == Some("water"),
        None => has(tags, "addr:housenumber"),
    }
}

fn centroid(ring: &[(f64, f64)]) -> (f64, f64) {
    let n = ring.len().max(1) as f64;
    (ring.iter().map(|p| p.0).sum::<f64>() / n, ring.iter().map(|p| p.1).sum::<f64>() / n)
}

const EXTENT: u32 = 4096;

/// One tile as MVT bytes; empty when no map covers it. Below the data zoom it holds only what the style
/// draws at that zoom, with shapes simplified to a quarter pixel and areas smaller than a pixel left out.
pub fn tile(x: u32, y: u32, z: u8) -> Vec<u8> {
    let Some(maps) = MAPS.read().unwrap().clone() else { return vec![] };
    if !maps.supports_tile(x, y, z) {
        return vec![];
    }
    let Ok(data) = maps.read_tile(x, y, z) else { return vec![] };
    let mut b = TileBuilder::new(x, y, z, EXTENT, 64);
    if data.is_water {
        let n = mapsforge::mercator::tile_to_lat(y as f64 - 0.05, z);
        let s = mapsforge::mercator::tile_to_lat(y as f64 + 1.05, z);
        let w = mapsforge::mercator::tile_to_lon(x as f64 - 0.05, z);
        let e = mapsforge::mercator::tile_to_lon(x as f64 + 1.05, z);
        b.layer("water").add_polygon(&[vec![(n, w), (n, e), (s, e), (s, w), (n, w)]], &[]);
    }
    let full = z >= MAX_DATA_ZOOM;
    // One pixel of a 256 px tile is EXTENT / 256 tile units. The data tile is drawn up to 16 times larger
    // past the data zoom: a sixteenth of a pixel there.
    let px = EXTENT as f64 / 256.0;
    let tol = if full { px / 16.0 } else { px / 4.0 };
    let proj = mapsforge::mvt::Projector::new(x, y, z, EXTENT, 64);
    let shown = |m: Option<u8>| m.is_some_and(|m| full || m <= z);
    let mut ways: Vec<(&mapsforge::Way, bool, bool)> = data
        .ways
        .iter()
        .filter_map(|w| {
            let closed = w.is_closed();
            let area = closed && shown(crate::map::style::area_min_zoom(&w.tags));
            let line = shown(crate::map::style::line_min_zoom(&w.tags, closed));
            (area || line || (full && closed && labelled(&w.tags))).then_some((w, area, line))
        })
        .collect();
    ways.sort_by_key(|w| w.0.layer);
    // Lines with the same properties, in drawing order; one-piece open lines are joined end to end
    // (the map files cut roads into many short pieces, and libshumate's cost is per feature).
    let mut lines: Vec<(Vec<(&str, Value)>, Vec<Vec<(f64, f64)>>, bool)> = vec![];
    let mut groups: std::collections::HashMap<String, usize> = Default::default();
    for (w, area, line) in ways {
        let closed = w.is_closed();
        let p = props(&w.tags, &WAY_KEYS, w.layer);
        if area || line {
            let rings: Vec<Vec<(f64, f64)>> = w.rings.iter().map(|r| r.iter().map(|&(la, lo)| proj.project(la, lo)).collect()).collect();
            let simple = || rings.iter().map(|r| simplify(r, tol)).collect::<Vec<_>>();
            if area {
                // Smaller than a pixel both ways: nothing to see.
                let r = &rings[0];
                let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for &(x, y) in r {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
                if full || x1 - x0 >= px || y1 - y0 >= px {
                    b.layer("areas").add_polygon_tile(&simple(), &p);
                }
            }
            if line {
                let mut lp = p.clone();
                lp.push(("closed", Value::Bool(closed)));
                if !closed && rings.len() == 1 {
                    // Pieces of one road or river: joined below.
                    let key = format!("{lp:?}");
                    let i = *groups.entry(key).or_insert_with(|| {
                        lines.push((lp, vec![], true));
                        lines.len() - 1
                    });
                    lines[i].1.push(rings.into_iter().next().unwrap());
                } else {
                    lines.push((lp, simple(), false));
                }
            }
        }
        // Names of areas (parks, lakes) and house numbers of buildings, at the label position: from the
        // data zoom on.
        if full && closed && labelled(&w.tags) {
            let at = w.label_position.unwrap_or_else(|| centroid(&w.rings[0]));
            b.layer("labels").add_point(at.0, at.1, &p);
        }
    }
    for (lp, parts, joinable) in lines {
        if joinable {
            // Each joined line on its own, so a label can follow it.
            for l in join(parts) {
                b.layer("ways").add_line_tile(&simplify(&l, tol), &lp);
            }
        } else {
            b.layer("ways").add_multi_line_tile(&parts, &lp);
        }
    }
    let mut pois: Vec<&mapsforge::Poi> = data.pois.iter().collect();
    pois.sort_by_key(|p| p.layer);
    for p in pois {
        if p.tags.iter().any(|t| POI_KEYS.contains(&t.key.as_str())) && shown(crate::map::style::poi_min_zoom(&p.tags)) {
            b.layer("pois").add_point(p.lat, p.lon, &props(&p.tags, &POI_KEYS, p.layer));
        }
    }
    b.finish()
}

mod imp {
    use super::*;

    pub struct TileSource {
        pub requests: std::rc::Rc<crate::map::pool::Requests>,
    }

    impl Default for TileSource {
        fn default() -> Self {
            // The encoded tiles of a few screens: deeper zooms are drawn from the data zoom's tiles.
            Self { requests: crate::map::pool::Requests::new(crate::map::pool::Kind::Map, 24 << 20) }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileSource {
        const NAME: &'static str = "MapsCtrlTileSource";
        type Type = super::TileSource;
        type ParentType = shumate::DataSource;
    }

    impl ObjectImpl for TileSource {}

    impl DataSourceImpl for TileSource {
        // Unused: libshumate calls start_request.
        fn tile_data_future(&self, x: i32, y: i32, zoom_level: i32) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<glib::Bytes, glib::Error>> + 'static>> {
            Box::pin(async move {
                if x < 0 || y < 0 || zoom_level < 0 {
                    return Ok(glib::Bytes::from_static(&[]));
                }
                Ok(glib::Bytes::from_owned(crate::rt::run(async move { tokio::task::spawn_blocking(move || tile(x as u32, y as u32, zoom_level as u8)).await.unwrap_or_default() }).await))
            })
        }

        // The binding's default request goes through a GTask without a source object, which libshumate
        // refuses; the request is answered directly instead.
        fn start_request(&self, x: i32, y: i32, zoom_level: i32, c: Option<gtk::gio::Cancellable>) -> Option<shumate::DataSourceRequest> {
            let version = GENERATION.load(std::sync::atomic::Ordering::Relaxed);
            Some(self.requests.start(version, x, y, zoom_level, c, move || {
                if x < 0 || y < 0 || zoom_level < 0 {
                    return glib::Bytes::from_static(&[]);
                }
                glib::Bytes::from_owned(tile(x as u32, y as u32, zoom_level as u8))
            }))
        }
    }
}

glib::wrapper! {
    pub struct TileSource(ObjectSubclass<imp::TileSource>) @extends shumate::DataSource;
}

impl TileSource {
    pub fn new() -> Self {
        let s: Self = glib::Object::new();
        use shumate::prelude::*;
        s.set_min_zoom_level(0);
        s.set_max_zoom_level(MAX_DATA_ZOOM as u32);
        s
    }
}

impl Default for TileSource {
    fn default() -> Self {
        Self::new()
    }
}
