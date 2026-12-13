//! A hand-built version-3 debug map file: signatures, all optional header fields, double-delta
//! coordinates, inner rings, label position, house number / ref / elevation, multilingual names.

use mapsforge::MapFile;
use mapsforge::mercator::{tile_to_lat, tile_to_lon};

fn var_u(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn var_s(out: &mut Vec<u8>, v: i32) {
    let neg = v < 0;
    let mut m = v.unsigned_abs();
    while m >= 0x40 {
        out.push((m as u8 & 0x7f) | 0x80);
        m >>= 7;
    }
    out.push(m as u8 | if neg { 0x40 } else { 0 });
}

fn string(out: &mut Vec<u8>, s: &str) {
    var_u(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn sig(out: &mut Vec<u8>, s: &str) {
    let mut b = s.as_bytes().to_vec();
    b.resize(32, b' ');
    out.extend_from_slice(&b);
}

const TX: u32 = 8529;
const TY: u32 = 5974;

fn build() -> Vec<u8> {
    let tile_lat = tile_to_lat(TY as f64, 14);
    let tile_lon = tile_to_lon(TX as f64, 14);
    let (s_lat, s_lon) = (tile_to_lat(TY as f64 + 1.0, 14), tile_to_lon(TX as f64 + 1.0, 14));
    let micro = |d: f64| (d * 1e6).round() as i32;

    let mut h = Vec::new();
    h.extend_from_slice(&3i32.to_be_bytes()); // version
    h.extend_from_slice(&0i64.to_be_bytes()); // file size, patched below
    h.extend_from_slice(&1_500_000_000_000i64.to_be_bytes());
    for v in [micro(s_lat) + 10, micro(tile_lon) + 10, micro(tile_lat) - 10, micro(s_lon) - 10] {
        h.extend_from_slice(&v.to_be_bytes());
    }
    h.extend_from_slice(&256i16.to_be_bytes());
    string(&mut h, "Mercator");
    h.push(0x80 | 0x40 | 0x20 | 0x10 | 0x08 | 0x04);
    h.extend_from_slice(&43_740_000i32.to_be_bytes());
    h.extend_from_slice(&7_425_000i32.to_be_bytes());
    h.push(15);
    string(&mut h, "en,de");
    string(&mut h, "test comment");
    string(&mut h, "synthetic");
    h.extend_from_slice(&1i16.to_be_bytes());
    string(&mut h, "amenity=cafe");
    h.extend_from_slice(&1i16.to_be_bytes());
    string(&mut h, "highway=primary");
    h.push(1); // sub-files
    h.extend_from_slice(&[14, 12, 16]);
    let sub_start_pos = h.len();
    h.extend_from_slice(&0i64.to_be_bytes()); // start, patched
    h.extend_from_slice(&0i64.to_be_bytes()); // size, patched

    // Tile block
    let mut ways = Vec::new();
    sig(&mut ways, "---WayStart1---");
    let mut w = Vec::new();
    w.extend_from_slice(&0x8000u16.to_be_bytes()); // only the top-left sub-tile at z16
    w.push((2 + 5) << 4 | 1);
    var_u(&mut w, 0);
    w.push(0x80 | 0x20 | 0x10 | 0x08 | 0x04);
    string(&mut w, "Weg\ren\x08Way\rde\x08Weg DE");
    string(&mut w, "A1");
    var_s(&mut w, 5); // label lat offset
    var_s(&mut w, -6); // label lon offset
    var_u(&mut w, 1); // data blocks
    var_u(&mut w, 2); // rings
    // Outer ring, double-delta: points (100,100) (100,1000) (1000,1000) (100,100) in microdegrees
    let outer = [(-100, 100), (-100, 1000), (-1000, 1000), (-100, 100)];
    let inner = [(-300, 300), (-300, 400), (-400, 400)];
    for ring in [&outer[..], &inner[..]] {
        var_u(&mut w, ring.len() as u32);
        var_s(&mut w, ring[0].0);
        var_s(&mut w, ring[0].1);
        let mut prev_d = (0, 0);
        for i in 1..ring.len() {
            let d = (ring[i].0 - ring[i - 1].0, ring[i].1 - ring[i - 1].1);
            var_s(&mut w, d.0 - prev_d.0);
            var_s(&mut w, d.1 - prev_d.1);
            prev_d = d;
        }
    }
    var_u(&mut ways, w.len() as u32);
    ways.extend_from_slice(&w);

    let mut pois = Vec::new();
    sig(&mut pois, "***POIStart7***");
    var_s(&mut pois, -2000);
    var_s(&mut pois, 3000);
    pois.push(4 << 4 | 1); // layer -1
    var_u(&mut pois, 0);
    pois.push(0x80 | 0x40 | 0x20);
    string(&mut pois, "Café\rde\x08Kaffee");
    string(&mut pois, "12a");
    var_s(&mut pois, -7);

    let mut block = Vec::new();
    sig(&mut block, &format!("###TileStart{TX},{TY}###"));
    // zoom table rows 12..16: z12 nothing, z13 the POI, z14+ POI and way (cumulative)
    for (p, wy) in [(0, 0), (1, 0), (0, 1), (0, 0), (0, 0)] {
        var_u(&mut block, p);
        var_u(&mut block, wy);
    }
    var_u(&mut block, pois.len() as u32);
    block.extend_from_slice(&pois);
    block.extend_from_slice(&ways);

    let mut sub = Vec::new();
    sub.extend_from_slice(b"+++IndexStart+++");
    let ptr: u64 = 16 + 5;
    sub.extend_from_slice(&(ptr | 0x80_0000_0000).to_be_bytes()[3..]);
    sub.extend_from_slice(&block);

    let mut file = Vec::new();
    file.extend_from_slice(b"mapsforge binary OSM");
    file.extend_from_slice(&(h.len() as i32).to_be_bytes());
    let header_start = file.len();
    file.extend_from_slice(&h);
    let sub_start = file.len() as i64;
    file.extend_from_slice(&sub);
    let total = file.len() as i64;
    file[header_start + 4..header_start + 12].copy_from_slice(&total.to_be_bytes());
    let p = header_start + sub_start_pos;
    file[p..p + 8].copy_from_slice(&sub_start.to_be_bytes());
    file[p + 8..p + 16].copy_from_slice(&(sub.len() as i64).to_be_bytes());
    file
}

#[test]
fn synthetic_v3_debug_file() {
    let dir = std::env::temp_dir().join(format!("mapsforge-synthetic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.map");
    std::fs::write(&path, build()).unwrap();

    let m = MapFile::open(&path, Some("en")).unwrap();
    let h = m.header();
    assert_eq!(h.file_version, 3);
    assert!(h.debug);
    assert_eq!(h.start_position, Some((43.74, 7.425)));
    assert_eq!(h.start_zoom, Some(15));
    assert_eq!(h.language_list(), ["en", "de"]);
    assert_eq!(h.comment.as_deref(), Some("test comment"));
    assert_eq!(h.created_by.as_deref(), Some("synthetic"));
    assert_eq!((h.zoom_min, h.zoom_max), (12, 16));
    assert_eq!(h.sub_files[0].base_zoom, 14);

    let tile_lat = mapsforge::mercator::tile_y_to_latitude(TY as i64, 14);
    let tile_lon = mapsforge::mercator::tile_x_to_longitude(TX as i64, 14);
    let t = m.read_tile(TX, TY, 14).unwrap();
    assert!(t.is_water);
    assert_eq!(t.pois.len(), 1);
    let p = &t.pois[0];
    assert_eq!(p.layer, -1);
    assert!((p.lat - (tile_lat - 0.002)).abs() < 1e-12 && (p.lon - (tile_lon + 0.003)).abs() < 1e-12);
    let tags: Vec<(&str, &str)> = p.tags.iter().map(|t| (t.key.as_str(), t.value.as_str())).collect();
    assert_eq!(tags, [("amenity", "cafe"), ("name", "Café"), ("addr:housenumber", "12a"), ("ele", "-7")]);

    assert_eq!(t.ways.len(), 1);
    let w = &t.ways[0];
    assert_eq!(w.layer, 2);
    assert_eq!(w.tag("name"), Some("Way"));
    assert_eq!(w.tag("ref"), Some("A1"));
    assert_eq!(w.rings.len(), 2);
    assert_eq!(w.rings[0].len(), 4);
    assert!(w.is_closed());
    let (lat3, lon3) = w.rings[0][2];
    assert!((lat3 - (tile_lat - 0.001)).abs() < 1e-12 && (lon3 - (tile_lon + 0.001)).abs() < 1e-12);
    let (llat, llon) = w.label_position.unwrap();
    assert!((llat - (w.rings[0][0].0 + 5e-6)).abs() < 1e-12 && (llon - (w.rings[0][0].1 - 6e-6)).abs() < 1e-12);

    // z13 (below the base zoom, query zoom 13): only the POI.
    let t13 = m.read_tile(TX / 2, TY / 2, 13).unwrap();
    assert_eq!((t13.pois.len(), t13.ways.len()), (1, 0));
    // z12: nothing.
    let t12 = m.read_tile(TX / 4, TY / 4, 12).unwrap();
    assert_eq!((t12.pois.len(), t12.ways.len()), (0, 0));
    // z16: the top-left sub-tile has the way; the POI lies outside it and is filtered.
    let t16 = m.read_tile(TX * 4, TY * 4, 16).unwrap();
    assert_eq!(t16.ways.len(), 1);
    let t16b = m.read_tile(TX * 4 + 3, TY * 4 + 3, 16).unwrap();
    assert_eq!(t16b.ways.len(), 0);
    // Default-language names.
    let d = MapFile::open(&path, None).unwrap();
    assert_eq!(d.read_tile(TX, TY, 14).unwrap().ways[0].tag("name"), Some("Weg"));
    let de = MapFile::open(&path, Some("de")).unwrap();
    let t = de.read_tile(TX, TY, 14).unwrap();
    assert_eq!(t.ways[0].tag("name"), Some("Weg DE"));
    assert_eq!(t.pois[0].tag("name"), Some("Kaffee"));
    // Named items keep the named way.
    assert_eq!(m.read_named_items(TX, TY, 14).unwrap().ways.len(), 1);

    // Corrupt files are rejected, not panicking.
    let mut bad = build();
    bad[0] = b'X';
    std::fs::write(&path, &bad).unwrap();
    assert!(MapFile::open(&path, None).is_err());
    let good = build();
    for cut in [10, 40, 100, good.len() - 5] {
        std::fs::write(&path, &good[..cut]).unwrap();
        assert!(MapFile::open(&path, None).is_err());
    }
    // Garbage in the tile data: reading must not panic.
    let mut g = good.clone();
    let n = g.len();
    for i in (n - 60)..n {
        g[i] = g[i].wrapping_mul(31).wrapping_add(7);
    }
    std::fs::write(&path, &g).unwrap();
    if let Ok(m) = MapFile::open(&path, None) {
        for z in 10..=18 {
            let _ = m.read_tile(TX >> 14u8.saturating_sub(z).min(14), TY >> 14u8.saturating_sub(z).min(14), z.min(14));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
