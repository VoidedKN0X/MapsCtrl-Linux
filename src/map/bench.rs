// SPDX-License-Identifier: GPL-3.0-only
//! A tile-speed benchmark for development: `MAPSCTRL_BENCH=lat,lon mapsctrl` opens the downloaded maps,
//! times the Mapsforge read and vector-tile encoding per tile, then has libshumate fill whole screens
//! of tiles (start, pan, zoom in past the data zoom, zoom out) the way the map does, and prints the
//! times. Shows no window.

use std::time::Instant;

use shumate::prelude::*;

const W: f64 = 432.0;
const H: f64 = 960.0;

fn screen(lat: f64, lon: f64, z: u8) -> Vec<(u32, u32)> {
    let fx = mapsforge::mercator::lon_to_tile_xf(lon, z);
    let fy = mapsforge::mercator::lat_to_tile_yf(lat, z);
    let (hw, hh) = (W / 2.0 / 256.0, H / 2.0 / 256.0);
    let mut v = vec![];
    for y in (fy - hh).floor() as u32..=(fy + hh).floor() as u32 {
        for x in (fx - hw).floor() as u32..=(fx + hw).floor() as u32 {
            v.push((x, y));
        }
    }
    v
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

pub fn run(arg: &str) {
    let mut it = arg.split(',').filter_map(|s| s.trim().parse::<f64>().ok());
    let (lat, lon) = (it.next().unwrap_or(50.8467), it.next().unwrap_or(4.3525));
    gtk::init().expect("gtk");
    crate::data::maps::init();
    let t = Instant::now();
    crate::map::source::set_maps(&crate::data::maps::map_files());
    println!("open maps: {:.1} ms", ms(t));

    // Per tile, one at a time.
    println!("zoom tiles  encode-ms/tile(avg,max)  kB/tile");
    let zooms: Vec<u8> = std::env::var("MAPSCTRL_BENCH_ZOOMS").ok().map(|v| v.split(',').filter_map(|s| s.parse().ok()).collect()).unwrap_or(vec![8, 10, 12, 13, 14, 15, 16]);
    for z in zooms {
        let tiles = screen(lat, lon, z);
        let (mut sum, mut max, mut bytes) = (0.0f64, 0.0f64, 0usize);
        for &(x, y) in &tiles {
            let t = Instant::now();
            let b = crate::map::source::tile(x, y, z);
            let d = ms(t);
            sum += d;
            max = max.max(d);
            bytes += b.len();
        }
        let n = tiles.len() as f64;
        println!("z{z:<3} {:>5}  {:>8.1} {:>8.1}  {:>8.1}", tiles.len(), sum / n, max, bytes as f64 / n / 1024.0);
    }

    // Hillshading, when elevation tiles are downloaded (the first tile unpacks the elevation file).
    crate::data::terrain::init();
    if !crate::data::terrain::files().is_empty() {
        for z in [10u8, 12, 14] {
            let tiles = screen(lat, lon, z);
            let t = Instant::now();
            let shaded = tiles.iter().filter(|&&(x, y)| !crate::map::hillshade::tile(x, y, z).is_empty()).count();
            println!("hillshade z{z}: {shaded}/{} tiles shaded, {:.1} ms/tile", tiles.len(), ms(t) / tiles.len() as f64);
        }
    }

    // Whole screens through libshumate (data + render), all tiles of a screen at once, as the map asks.
    let mut style = crate::map::style::style(false);
    // MAPSCTRL_BENCH_KEEP=fill,line,symbol,background: only these style layer types.
    if let Ok(keep) = std::env::var("MAPSCTRL_BENCH_KEEP") {
        let mut v: serde_json::Value = serde_json::from_str(&style).unwrap();
        let keep: Vec<&str> = keep.split(',').collect();
        v["layers"].as_array_mut().unwrap().retain(|l| keep.contains(&l["type"].as_str().unwrap_or("")));
        style = v.to_string();
    }
    let scale: i32 = std::env::var("MAPSCTRL_BENCH_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    let t = Instant::now();
    let r = shumate::VectorRenderer::new("bench", &style).expect("style");
    println!("style parse: {:.1} ms", ms(t));
    let src = crate::map::source::TileSource::new();
    r.set_data_source(crate::map::style::SOURCE, &src);
    r.set_sprite_sheet(&crate::map::symbols::sprite_sheet(&crate::map::style::DAY));
    r.set_tile_size(256);
    let ctx = gtk::glib::MainContext::default();
    let n = 256.0 * 1.0;
    let mut steps: Vec<(String, f64, f64, u8)> = vec![("start z14".into(), lat, lon, 14)];
    steps.push(("pan 1 screen z14".into(), lat, lon + W / n * 360.0 / (1u64 << 14) as f64, 14));
    steps.push(("pan back z14".into(), lat, lon, 14));
    for z in [15u8, 16, 17, 18] {
        steps.push((format!("zoom in z{z}"), lat, lon, z));
    }
    steps.push(("pan 1 screen z18".into(), lat, lon + W / n * 360.0 / (1u64 << 18) as f64, 18));
    for z in [13u8, 12, 10, 8] {
        steps.push((format!("zoom out z{z}"), lat, lon, z));
    }
    steps.push(("start again z14".into(), lat, lon, 14));
    if let Ok(only) = std::env::var("MAPSCTRL_BENCH_ONLY") {
        steps.retain(|s| s.0.contains(&only));
    }
    println!("step                 tiles  first-ms  all-ms");
    let total = Instant::now();
    for (name, la, lo, z) in steps {
        let tiles = screen(la, lo, z);
        let t = Instant::now();
        let first = std::rc::Rc::new(std::cell::Cell::new(0.0f64));
        let futs: Vec<_> = tiles
            .iter()
            .map(|&(x, y)| {
                let tile = shumate::Tile::new_full(x, y, 256, z as u32);
                tile.set_scale_factor(scale as f64);
                let r = r.clone();
                let first = first.clone();
                async move {
                    let res = r.fill_tile_future(&tile).await;
                    if first.get() == 0.0 {
                        first.set(ms(t));
                    }
                    if std::env::var("MAPSCTRL_BENCH_TILES").is_ok() {
                        println!("  {z}/{x}/{y} done at {:.1} ms", ms(t));
                    }
                    if let Err(e) = res {
                        eprintln!("tile {z}/{x}/{y}: {e}");
                    }
                }
            })
            .collect();
        ctx.block_on(futures_util::future::join_all(futs));
        println!("{name:<20} {:>5}  {:>8.1}  {:>6.1}", tiles.len(), first.get(), ms(t));
    }
    println!("all steps: {:.1} ms", ms(total));
}
