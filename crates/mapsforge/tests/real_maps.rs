//! Reads real maps from download.mapsforge.org (skips when they are not downloaded).

mod common;

use std::time::Instant;

use mapsforge::mercator::{lat_to_tile_y, lon_to_tile_x};
use mapsforge::{DataPolicy, MapFile, MultiMap, MvtOptions, tile_to_mvt};

fn open(name: &str, lang: Option<&str>) -> Option<MapFile> {
    common::map_path(name).map(|p| MapFile::open(&p, lang).expect("open map"))
}

#[test]
fn monaco_header() {
    let Some(m) = open("monaco.map", None) else { return };
    let h = m.header();
    eprintln!("{h:#?}");
    assert_eq!(h.file_version, 5);
    assert_eq!(h.projection, "Mercator");
    assert_eq!(h.tile_size, 256);
    assert!(!h.debug);
    let (min_lat, min_lon, max_lat, max_lon) = m.bounds();
    assert!(min_lat < 43.73 && max_lat > 43.75 && min_lon < 7.41 && max_lon > 7.43, "{:?}", m.bounds());
    assert!(!h.poi_tags.is_empty() && !h.way_tags.is_empty());
    assert!(h.sub_files.len() >= 2);
    assert_eq!(h.zoom_min, 0);
    assert!(h.zoom_max >= 17);
    let (lat, lon) = m.start_position_or_center();
    assert!(m.bbox().contains(lat, lon));
    eprintln!("languages {:?}, created_by {:?}, start {:?} z{:?}", h.language_list(), h.created_by, m.start_position(), m.start_zoom());
}

#[test]
fn monaco_tiles_at_many_zooms() {
    let Some(m) = open("monaco.map", None) else { return };
    let (lat, lon) = m.start_position_or_center();
    for z in [5u8, 8, 12, 14, 16, 18] {
        let (x, y) = (lon_to_tile_x(lon, z), lat_to_tile_y(lat, z));
        assert!(m.supports_tile(x, y, z));
        let t = m.read_tile(x, y, z).unwrap();
        eprintln!("z{z} {x}/{y}: {} pois, {} ways, water {}", t.pois.len(), t.ways.len(), t.is_water);
        assert!(!t.ways.is_empty(), "no ways at z{z}");
        for w in &t.ways {
            assert!(!w.rings.is_empty());
            assert!(w.rings.iter().all(|r| r.len() >= 2));
            assert!((-5..=10).contains(&w.layer));
        }
    }
}

#[test]
fn monaco_known_features() {
    let Some(m) = open("monaco.map", None) else { return };
    let (lat, lon) = (43.7396, 7.4270); // Monte-Carlo
    let z = 16;
    let (x, y) = (lon_to_tile_x(lon, z), lat_to_tile_y(lat, z));
    let mut named_highways = Vec::new();
    let mut amenities = Vec::new();
    for dx in -1i32..=1 {
        for dy in -1i32..=1 {
            let t = m.read_tile((x as i32 + dx) as u32, (y as i32 + dy) as u32, z).unwrap();
            for w in &t.ways {
                if let (Some(_), Some(n)) = (w.tag("highway"), w.tag("name")) {
                    named_highways.push(n.to_owned());
                }
            }
            for p in &t.pois {
                if let Some(a) = p.tag("amenity") {
                    amenities.push(format!("{a} {}", p.tag("name").unwrap_or("")));
                }
            }
        }
    }
    named_highways.sort();
    named_highways.dedup();
    eprintln!("{} named highways, e.g. {:?}", named_highways.len(), &named_highways[..named_highways.len().min(10)]);
    eprintln!("{} amenities, e.g. {:?}", amenities.len(), &amenities[..amenities.len().min(10)]);
    assert!(named_highways.len() > 10);
    assert!(named_highways.iter().any(|n| n.contains("Boulevard") || n.contains("Avenue")));
    assert!(!amenities.is_empty());

    // Named items only bring ways with a name, house number or ref.
    let named = m.read_named_items(x, y, z).unwrap();
    assert!(named.ways.iter().all(|w| w.tag("name").is_some() || w.tag("addr:housenumber").is_some() || w.tag("ref").is_some()));
    let pois = m.read_poi_data(x, y, z).unwrap();
    assert!(pois.ways.is_empty());
}

#[test]
fn multilingual_names() {
    let Some(def) = open("monaco.map", None) else { return };
    let en = open("monaco.map", Some("en")).unwrap();
    let mut differ = 0;
    for z in [8u8, 12, 14] {
        let (lat, lon) = def.start_position_or_center();
        let (x, y) = (lon_to_tile_x(lon, z), lat_to_tile_y(lat, z));
        let a = def.read_tile(x, y, z).unwrap();
        let b = en.read_tile(x, y, z).unwrap();
        assert_eq!(a.ways.len(), b.ways.len());
        differ += a.ways.iter().zip(&b.ways).filter(|(p, q)| p.tag("name") != q.tag("name")).count();
    }
    eprintln!("{differ} way names differ between default and English");
    assert!(differ > 0);
}

#[test]
fn multimap_union_and_policies() {
    let (Some(a), Some(b)) = (open("monaco.map", None), open("liechtenstein.map", None)) else { return };
    let (ba, bb) = (a.bounds(), b.bounds());
    let mm = MultiMap::new(vec![a, b]);
    let u = mm.bounds().unwrap();
    assert_eq!(u, (ba.0.min(bb.0), ba.1.min(bb.1), ba.2.max(bb.2), ba.3.max(bb.3)));
    // A z5 tile covering both? No, but each map's own tile works through the union.
    let z = 14;
    let (x, y) = (lon_to_tile_x(9.52, z), lat_to_tile_y(47.14, z)); // Vaduz
    assert!(mm.supports_tile(x, y, z));
    assert!(!mm.read_tile(x, y, z).unwrap().ways.is_empty());

    // The same file twice: ReturnAll doubles, Deduplicate does not.
    let p = common::map_path("monaco.map").unwrap();
    let twice = MultiMap::new(vec![MapFile::open(&p, None).unwrap(), MapFile::open(&p, None).unwrap()]);
    let dedup = MultiMap::with_policy(vec![MapFile::open(&p, None).unwrap(), MapFile::open(&p, None).unwrap()], DataPolicy::Deduplicate);
    let single = MapFile::open(&p, None).unwrap();
    let (x, y) = (lon_to_tile_x(7.4270, 15), lat_to_tile_y(43.7396, 15));
    let n1 = single.read_tile(x, y, 15).unwrap();
    let n2 = twice.read_tile(x, y, 15).unwrap();
    let n3 = dedup.read_tile(x, y, 15).unwrap();
    assert_eq!(n2.ways.len(), 2 * n1.ways.len());
    assert_eq!(n2.pois.len(), 2 * n1.pois.len());
    assert_eq!(n3.ways.len(), n1.ways.len());
    assert_eq!(n3.pois.len(), n1.pois.len());
    // Outside every map.
    assert!(!mm.supports_tile(0, 0, 10));
    assert!(tile_to_mvt(&mm, 0, 0, 10, &MvtOptions::default()).unwrap().is_empty());
}

#[test]
fn water_tiles() {
    let Some(m) = open("monaco.map", None) else { return };
    // Search the sea south-east of Monaco for a z14 tile flagged as water in the index.
    let z = 14;
    let b = m.bbox();
    let (x0, x1) = (lon_to_tile_x(b.min_lon, z), lon_to_tile_x(b.max_lon, z));
    let (y0, y1) = (lat_to_tile_y(b.max_lat, z), lat_to_tile_y(b.min_lat, z));
    let mut water = 0;
    let mut land = 0;
    for x in x0..=x1 {
        for y in y0..=y1 {
            let t = m.read_tile(x, y, z).unwrap();
            if t.is_water {
                water += 1;
            } else {
                land += 1;
            }
        }
    }
    eprintln!("z14: {water} water tiles, {land} others");
    assert!(land > 0 && water > 0);
}

#[test]
fn concurrent_reads() {
    let Some(p) = common::map_path("liechtenstein.map") else { return };
    let mm = std::sync::Arc::new(MultiMap::new(vec![MapFile::open(&p, None).unwrap()]));
    let (lat, lon) = (47.14, 9.52);
    let z = 15;
    let (x, y) = (lon_to_tile_x(lon, z), lat_to_tile_y(lat, z));
    let expected = mm.read_tile(x, y, z).unwrap().ways.len();
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let mm = mm.clone();
            std::thread::spawn(move || {
                for i in 0..50u32 {
                    let t = mm.read_tile(x + i % 3, y + i % 2, z).unwrap();
                    if i % 6 == 0 {
                        assert_eq!(t.ways.len(), expected);
                    }
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}

#[test]
fn timing_read_and_encode() {
    let Some(p) = common::map_path("liechtenstein.map") else { return };
    let mm = MultiMap::new(vec![MapFile::open(&p, None).unwrap()]);
    let mon = common::map_path("monaco.map").map(|p| MultiMap::new(vec![MapFile::open(&p, None).unwrap()]));
    let opts = MvtOptions::default();
    let mut cases = vec![("vaduz", &mm, 47.141, 9.521)];
    if let Some(m) = &mon {
        cases.push(("monaco", m, 43.7396, 7.4270));
    }
    for (name, map, lat, lon) in cases {
        for z in [12u8, 14, 15, 16] {
            let (x, y) = (lon_to_tile_x(lon, z), lat_to_tile_y(lat, z));
            // Warm up (OS page cache + index cache).
            let _ = tile_to_mvt(map, x, y, z, &opts).unwrap();
            let n = 20;
            let t0 = Instant::now();
            let mut read_only = std::time::Duration::ZERO;
            let mut bytes = 0;
            let mut ways = 0;
            for _ in 0..n {
                let t1 = Instant::now();
                let d = map.read_tile(x, y, z).unwrap();
                read_only += t1.elapsed();
                ways = d.ways.len();
                bytes = mapsforge::tile_data_to_mvt(&d, x, y, z, &opts).len();
            }
            let per = t0.elapsed() / n;
            eprintln!(
                "TIMING {name} z{z}: {ways} ways, mvt {bytes} bytes, read {:.2} ms, read+encode {:.2} ms",
                read_only.as_secs_f64() * 1000.0 / n as f64,
                per.as_secs_f64() * 1000.0
            );
        }
    }
}
