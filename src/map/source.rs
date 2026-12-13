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

/// Opens the downloaded maps for drawing (in the phone's language). Blocking.
pub fn set_maps(files: &[std::path::PathBuf]) {
    let lang = crate::i18n::language();
    let maps: Vec<mapsforge::MapFile> = files.iter().filter_map(|f| mapsforge::MapFile::open(f, Some(lang)).ok()).collect();
    *MAPS.write().unwrap() = (!maps.is_empty()).then(|| Arc::new(MultiMap::new(maps)));
}

/// The area the maps cover (south, west, north, east).
pub fn bounds() -> Option<(f64, f64, f64, f64)> {
    MAPS.read().unwrap().as_ref().and_then(|m| m.bounds())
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

/// Keeps a way only when the style draws something for it.
fn drawn(tags: &[Tag]) -> bool {
    tags.iter().any(|t| matches!(t.key.as_str(), "highway" | "railway" | "waterway" | "natural" | "landuse" | "leisure" | "building" | "aeroway" | "boundary" | "route" | "man_made" | "barrier") || (t.key == "amenity" && t.value == "grave_yard"))
}

/// Drops points closer together than `tol` degrees (keeps the ends).
fn thin(ring: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    if ring.len() <= 2 || tol <= 0.0 {
        return ring.to_vec();
    }
    let mut out = vec![ring[0]];
    for &p in &ring[1..ring.len() - 1] {
        let l = *out.last().unwrap();
        if (p.0 - l.0).abs() > tol || (p.1 - l.1).abs() > tol {
            out.push(p);
        }
    }
    out.push(ring[ring.len() - 1]);
    out
}

fn centroid(ring: &[(f64, f64)]) -> (f64, f64) {
    let n = ring.len().max(1) as f64;
    (ring.iter().map(|p| p.0).sum::<f64>() / n, ring.iter().map(|p| p.1).sum::<f64>() / n)
}

/// One tile as MVT bytes; empty when no map covers it.
pub fn tile(x: u32, y: u32, z: u8) -> Vec<u8> {
    let Some(maps) = MAPS.read().unwrap().clone() else { return vec![] };
    if !maps.supports_tile(x, y, z) {
        return vec![];
    }
    let Ok(data) = maps.read_tile(x, y, z) else { return vec![] };
    let mut b = TileBuilder::new(x, y, z, 4096, 64);
    if data.is_water {
        let n = mapsforge::mercator::tile_to_lat(y as f64 - 0.05, z);
        let s = mapsforge::mercator::tile_to_lat(y as f64 + 1.05, z);
        let w = mapsforge::mercator::tile_to_lon(x as f64 - 0.05, z);
        let e = mapsforge::mercator::tile_to_lon(x as f64 + 1.05, z);
        b.layer("water").add_polygon(&[vec![(n, w), (n, e), (s, e), (s, w), (n, w)]], &[]);
    }
    // Simplify a little at low zooms (an eighth of a pixel of 256 px tiles).
    let span = 360.0 / (1u64 << z) as f64;
    let tol = if z < 14 { span / 2048.0 } else { 0.0 };
    let mut ways: Vec<&mapsforge::Way> = data.ways.iter().filter(|w| drawn(&w.tags)).collect();
    ways.sort_by_key(|w| w.layer);
    for w in &ways {
        let closed = w.is_closed();
        let p = props(&w.tags, &WAY_KEYS, w.layer);
        let rings: Vec<Vec<(f64, f64)>> = w.rings.iter().map(|r| thin(r, tol)).collect();
        let area_like = has(&w.tags, "building") || has(&w.tags, "landuse") || (has(&w.tags, "natural") && !has(&w.tags, "highway")) || has(&w.tags, "leisure") || has(&w.tags, "amenity") || has(&w.tags, "aeroway") || has(&w.tags, "area") || has(&w.tags, "waterway");
        if closed && area_like {
            b.layer("areas").add_polygon(&rings, &p);
        }
        let line_like = has(&w.tags, "highway") || has(&w.tags, "railway") || has(&w.tags, "waterway") || has(&w.tags, "boundary") || has(&w.tags, "route") || has(&w.tags, "man_made") || has(&w.tags, "barrier") || has(&w.tags, "aeroway") || (has(&w.tags, "leisure") && closed) || (has(&w.tags, "building") && false);
        if line_like {
            let mut lp = p.clone();
            lp.push(("closed", Value::Bool(closed)));
            b.layer("ways").add_multi_line(&rings, &lp);
        }
        // Names of areas (parks, lakes) and house numbers of buildings, at the label position.
        if closed && (has(&w.tags, "name") || has(&w.tags, "addr:housenumber")) && !has(&w.tags, "highway") {
            let at = w.label_position.unwrap_or_else(|| centroid(&w.rings[0]));
            b.layer("labels").add_point(at.0, at.1, &p);
        }
    }
    let mut pois: Vec<&mapsforge::Poi> = data.pois.iter().collect();
    pois.sort_by_key(|p| p.layer);
    for p in pois {
        if p.tags.iter().any(|t| POI_KEYS.contains(&t.key.as_str())) {
            b.layer("pois").add_point(p.lat, p.lon, &props(&p.tags, &POI_KEYS, p.layer));
        }
    }
    b.finish()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TileSource;

    #[glib::object_subclass]
    impl ObjectSubclass for TileSource {
        const NAME: &'static str = "MapsCtrlTileSource";
        type Type = super::TileSource;
        type ParentType = shumate::DataSource;
    }

    impl ObjectImpl for TileSource {}

    impl DataSourceImpl for TileSource {
        fn tile_data_future(&self, x: i32, y: i32, zoom_level: i32) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<glib::Bytes, glib::Error>> + 'static>> {
            Box::pin(async move {
                if x < 0 || y < 0 || zoom_level < 0 {
                    return Ok(glib::Bytes::from_static(&[]));
                }
                let bytes = crate::rt::run(async move { tokio::task::spawn_blocking(move || tile(x as u32, y as u32, zoom_level as u8)).await.unwrap_or_default() }).await;
                Ok(glib::Bytes::from_owned(bytes))
            })
        }

        // The binding's default request goes through a GTask without a source object, which libshumate
        // refuses; the request is answered directly instead.
        fn start_request(&self, x: i32, y: i32, zoom_level: i32, _c: Option<gtk::gio::Cancellable>) -> Option<shumate::DataSourceRequest> {
            use shumate::prelude::*;
            let req = shumate::DataSourceRequest::new(x, y, zoom_level);
            let fut = self.tile_data_future(x, y, zoom_level);
            let r = req.clone();
            glib::MainContext::default().spawn_local(async move {
                match fut.await {
                    Ok(b) => r.emit_data(&b, true),
                    Err(e) => r.emit_error(&e),
                }
            });
            Some(req)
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
