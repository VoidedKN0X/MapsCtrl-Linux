// SPDX-License-Identifier: GPL-3.0-only
//! Hillshading: shaded relief worked out on the phone from the downloaded elevation tiles, drawn as a
//! semi-transparent raster layer over the map (stronger at night, on the dark map).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use gtk::glib;
use gtk::glib::subclass::prelude::*;
use shumate::subclass::prelude::*;

const SIZE: usize = 256;
pub const MIN_ZOOM: u32 = 7;
pub const MAX_ZOOM: u32 = 18;

struct Dem {
    n: usize,
    data: Vec<i16>,
}

static CACHE: Mutex<Option<(HashMap<String, Option<Arc<Dem>>>, Vec<String>)>> = Mutex::new(None);
static MAGNITUDE: Mutex<u8> = Mutex::new(90);

pub fn set_magnitude(m: u8) {
    *MAGNITUDE.lock().unwrap() = m;
}

/// Changes when the elevation tiles do, so shaded tiles made before aren't reused.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Forgets cached tiles (some were added or deleted).
pub fn reset() {
    CACHE.lock().unwrap().take();
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn dem(name: &str) -> Option<Arc<Dem>> {
    {
        let g = CACHE.lock().unwrap();
        if let Some((m, _)) = g.as_ref() {
            if let Some(d) = m.get(name) {
                return d.clone();
            }
        }
    }
    // One load at a time, so the workers shading neighbouring tiles don't each unpack the same file.
    static LOADING: Mutex<()> = Mutex::new(());
    let _one = LOADING.lock().unwrap();
    if let Some((m, _)) = CACHE.lock().unwrap().as_ref() {
        if let Some(d) = m.get(name) {
            return d.clone();
        }
    }
    let loaded = (|| {
        let f = std::fs::File::open(crate::data::terrain::tile_path(name)).ok()?;
        let mut raw = vec![];
        flate2::read::GzDecoder::new(f).read_to_end(&mut raw).ok()?;
        let n = match raw.len() {
            l if l == 3601 * 3601 * 2 => 3601,
            l if l == 1201 * 1201 * 2 => 1201,
            _ => return None,
        };
        let data = raw.chunks_exact(2).map(|c| i16::from_be_bytes([c[0], c[1]])).collect();
        Some(Arc::new(Dem { n, data }))
    })();
    let mut g = CACHE.lock().unwrap();
    let (m, order) = g.get_or_insert_with(|| (HashMap::new(), vec![]));
    m.insert(name.to_string(), loaded.clone());
    order.push(name.to_string());
    // At most three tiles in memory (a 1" tile is 26 MB).
    while order.iter().filter(|k| m.get(*k).is_some_and(|d| d.is_some())).count() > 3 {
        let old = order.remove(0);
        m.remove(&old);
    }
    loaded
}

/// Height in metres at a point, None without data.
fn height(lat: f64, lon: f64, cache: &mut HashMap<(i32, i32), Option<Arc<Dem>>>) -> Option<f64> {
    let (la, lo) = (lat.floor() as i32, lon.floor() as i32);
    let d = cache.entry((la, lo)).or_insert_with(|| dem(&crate::data::terrain::name(la, lo))).clone()?;
    let n = d.n;
    let fx = (lon - lo as f64) * (n - 1) as f64;
    let fy = (1.0 - (lat - la as f64)) * (n - 1) as f64;
    let (x0, y0) = ((fx.floor() as usize).min(n - 2), (fy.floor() as usize).min(n - 2));
    let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
    let at = |x: usize, y: usize| {
        let v = d.data[y * n + x];
        if v == i16::MIN { 0.0 } else { v as f64 }
    };
    let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
    let bot = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
    Some(top * (1.0 - ty) + bot * ty)
}

/// One shaded tile as PNG; an empty answer where there's no elevation data.
pub fn tile(x: u32, y: u32, z: u8) -> Vec<u8> {
    let tiles = crate::data::terrain::files();
    if tiles.is_empty() {
        return vec![];
    }
    let m = mapsforge::mercator::tile_to_lat;
    let lonf = mapsforge::mercator::tile_to_lon;
    let (north, south) = (m(y as f64, z), m(y as f64 + 1.0, z));
    let (west, east) = (lonf(x as f64, z), lonf(x as f64 + 1.0, z));
    // Skip tiles without any elevation data under them.
    let any = (south.floor() as i32..=north.floor() as i32).any(|la| (west.floor() as i32..=east.floor() as i32).any(|lo| tiles.contains_key(&crate::data::terrain::name(la, lo))));
    if !any {
        return vec![];
    }
    let mut cache = HashMap::new();
    let g = SIZE + 2;
    let mut h = vec![f64::NAN; g * g];
    for py in 0..g {
        let lat = m(y as f64 + (py as f64 - 1.0 + 0.5) / SIZE as f64, z);
        for px in 0..g {
            let lon = lonf(x as f64 + (px as f64 - 1.0 + 0.5) / SIZE as f64, z);
            if let Some(v) = height(lat, lon, &mut cache) {
                h[py * g + px] = v;
            }
        }
    }
    // Metres per pixel along the tile.
    let mid = (north + south) / 2.0;
    let mpp = 40_075_016.7 * mid.to_radians().cos() / (SIZE as f64 * (1u64 << z) as f64);
    let magnitude = *MAGNITUDE.lock().unwrap() as f64;
    // Light from the north-west, 45 degrees up; exaggerated a little at low zooms so hills show.
    let exaggerate = if z < 11 { 2.0 } else { 1.3 };
    let (az, alt) = (315f64.to_radians(), 45f64.to_radians());
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let mut any_data = false;
    for py in 0..SIZE {
        for px in 0..SIZE {
            let at = |dx: isize, dy: isize| h[((py as isize + 1 + dy) as usize) * g + (px as isize + 1 + dx) as usize];
            let c = at(0, 0);
            if c.is_nan() {
                continue;
            }
            any_data = true;
            let v = |dx, dy| {
                let v = at(dx, dy);
                if v.is_nan() { c } else { v }
            };
            let dzdx = ((v(1, -1) + 2.0 * v(1, 0) + v(1, 1)) - (v(-1, -1) + 2.0 * v(-1, 0) + v(-1, 1))) / (8.0 * mpp) * exaggerate;
            let dzdy = ((v(-1, 1) + 2.0 * v(0, 1) + v(1, 1)) - (v(-1, -1) + 2.0 * v(0, -1) + v(1, -1))) / (8.0 * mpp) * exaggerate;
            let slope = (dzdx * dzdx + dzdy * dzdy).sqrt().atan();
            let aspect = dzdy.atan2(-dzdx);
            let illum = alt.sin() * slope.cos() + alt.cos() * slope.sin() * (az - std::f64::consts::FRAC_PI_2 - aspect).cos();
            // Flat ground (illum = sin 45°) stays clear; slopes away from the light darken.
            let flat = alt.sin();
            let shade = ((flat - illum) / flat).clamp(0.0, 1.0);
            let i = (py * SIZE + px) * 4;
            rgba[i + 3] = (shade * magnitude).round().clamp(0.0, 255.0) as u8;
        }
    }
    if !any_data {
        return vec![];
    }
    png(&rgba, SIZE as u32, SIZE as u32)
}

/// A minimal PNG encoder (RGBA, no filtering).
fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut c = flate2::Crc::new();
        c.update(kind);
        c.update(data);
        out.extend(kind);
        out.extend(data);
        out.extend(c.sum().to_be_bytes());
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = vec![];
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for row in rgba.chunks(w as usize * 4) {
        raw.push(0);
        raw.extend(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
    let _ = z.write_all(&raw);
    chunk(&mut out, b"IDAT", &z.finish().unwrap_or_default());
    chunk(&mut out, b"IEND", &[]);
    out
}

mod imp {
    use super::*;

    pub struct ShadeSource {
        requests: std::rc::Rc<crate::map::pool::Requests>,
    }

    impl Default for ShadeSource {
        fn default() -> Self {
            // Made after the map's own tiles, on the same few threads.
            Self { requests: crate::map::pool::Requests::new(crate::map::pool::Kind::Shade, 8 << 20) }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ShadeSource {
        const NAME: &'static str = "MapsCtrlShadeSource";
        type Type = super::ShadeSource;
        type ParentType = shumate::DataSource;
    }

    impl ObjectImpl for ShadeSource {}

    fn shade(x: i32, y: i32, zoom: i32) -> glib::Bytes {
        let bytes = if x < 0 || y < 0 || (zoom as u32) < MIN_ZOOM { vec![] } else { tile(x as u32, y as u32, zoom as u8) };
        if bytes.is_empty() {
            // A fully transparent tile.
            return glib::Bytes::from_owned(png(&[0u8; 4], 1, 1));
        }
        glib::Bytes::from_owned(bytes)
    }

    impl DataSourceImpl for ShadeSource {
        // Unused: libshumate calls start_request.
        fn tile_data_future(&self, x: i32, y: i32, zoom: i32) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<glib::Bytes, glib::Error>> + 'static>> {
            Box::pin(async move { Ok(crate::rt::run(async move { tokio::task::spawn_blocking(move || shade(x, y, zoom)).await.unwrap_or_else(|_| shade(-1, -1, 0)) }).await) })
        }

        fn start_request(&self, x: i32, y: i32, zoom: i32, c: Option<gtk::gio::Cancellable>) -> Option<shumate::DataSourceRequest> {
            // Shaded differently by day and night.
            let version = (GENERATION.load(std::sync::atomic::Ordering::Relaxed) << 8) | *MAGNITUDE.lock().unwrap() as u64;
            Some(self.requests.start(version, x, y, zoom, c, move || shade(x, y, zoom)))
        }
    }
}

glib::wrapper! {
    pub struct ShadeSource(ObjectSubclass<imp::ShadeSource>) @extends shumate::DataSource;
}

impl ShadeSource {
    pub fn new() -> Self {
        glib::Object::new()
    }
}

impl Default for ShadeSource {
    fn default() -> Self {
        Self::new()
    }
}
