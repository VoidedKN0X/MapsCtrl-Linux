//! Encodes vector tiles and decodes them again with the small decoder in `common`.

mod common;

use common::{DValue, area2, decode};
use mapsforge::mercator::{lat_to_tile_y, lon_to_tile_x, tile_to_lat, tile_to_lon};
use mapsforge::mvt::{TileBuilder, Value};
use mapsforge::{MapFile, MultiMap, MvtOptions, Tag, TileData, Way, WayUse, tile_data_to_mvt, tile_to_mvt};

const X: u32 = 8529;
const Y: u32 = 5974;
const Z: u8 = 14;

/// `(lat, lon)` of a point given in fractional tile units relative to tile X/Y.
fn ll(fx: f64, fy: f64) -> (f64, f64) {
    (tile_to_lat(Y as f64 + fy, Z), tile_to_lon(X as f64 + fx, Z))
}

#[test]
fn point_line_polygon_roundtrip() {
    let mut t = TileBuilder::new(X, Y, Z, 4096, 64);
    let (lat, lon) = ll(0.25, 0.5);
    assert!(t.layer("pois").add_point(lat, lon, &[("name", Value::Str("A")), ("n", Value::Int(-3)), ("f", Value::Float(1.5)), ("b", Value::Bool(true))]));
    // Outside the tile (even inside the buffer): dropped.
    let (lat2, lon2) = ll(1.01, 0.5);
    assert!(!t.layer("pois").add_point(lat2, lon2, &[]));
    let (lat3, lon3) = ll(-0.001, 0.5);
    assert!(!t.layer("pois").add_point(lat3, lon3, &[]));
    assert!(t.layer("pois").add_point(ll(0.75, 0.75).0, ll(0.75, 0.75).1, &[("name", Value::Str("A")), ("n", Value::Int(7))]));

    let line = [ll(0.1, 0.1), ll(0.5, 0.1), ll(0.5, 0.9)];
    assert!(t.layer("ways").add_line(&line, &[("highway", Value::Str("primary"))]));

    // Counter-clockwise outer (in tile coordinates) and a clockwise hole: both must be fixed.
    let outer = vec![ll(0.1, 0.1), ll(0.1, 0.9), ll(0.9, 0.9), ll(0.9, 0.1), ll(0.1, 0.1)];
    let hole = vec![ll(0.4, 0.4), ll(0.6, 0.4), ll(0.6, 0.6), ll(0.4, 0.6), ll(0.4, 0.4)];
    assert!(t.layer("areas").add_polygon(&[outer, hole], &[("building", Value::Str("yes"))]));
    // Degenerate polygon (zero area) and line (one point after rounding) are dropped.
    assert!(!t.layer("areas").add_polygon(&[vec![ll(0.2, 0.2), ll(0.3, 0.3), ll(0.2, 0.2)]], &[]));
    assert!(!t.layer("ways").add_line(&[ll(0.2, 0.2), ll(0.20001, 0.20001)], &[]));
    t.layer("empty");

    let layers = decode(&t.finish());
    let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["pois", "ways", "areas"]);
    for l in &layers {
        assert_eq!(l.version, 2);
        assert_eq!(l.extent, 4096);
    }
    let pois = &layers[0];
    assert_eq!(pois.features.len(), 2);
    assert_eq!(pois.features[0].geom_type, 1);
    assert_eq!(pois.features[0].parts, vec![vec![(1024, 2048)]]);
    assert_eq!(pois.features[0].str_prop("name"), Some("A"));
    assert_eq!(pois.features[0].prop("n"), Some(&DValue::SInt(-3)));
    assert_eq!(pois.features[0].prop("f"), Some(&DValue::Double(1.5)));
    assert_eq!(pois.features[0].prop("b"), Some(&DValue::Bool(true)));
    assert_eq!(pois.features[1].prop("n"), Some(&DValue::UInt(7)));
    // Keys and values deduplicated within the layer.
    assert_eq!(pois.keys, ["name", "n", "f", "b"]);
    assert_eq!(pois.values.iter().filter(|v| **v == DValue::Str("A".into())).count(), 1);

    let ways = &layers[1];
    assert_eq!(ways.features[0].geom_type, 2);
    assert_eq!(ways.features[0].parts, vec![vec![(410, 410), (2048, 410), (2048, 3686)]]);

    let areas = &layers[2];
    let f = &areas.features[0];
    assert_eq!(f.geom_type, 3);
    assert_eq!(f.parts.len(), 2);
    assert!(area2(&f.parts[0]) > 0, "exterior must have positive area");
    assert!(area2(&f.parts[1]) < 0, "interior must have negative area");
    assert_eq!(f.parts[0].len(), 4); // closing point not repeated
}

#[test]
fn clipping() {
    let mut t = TileBuilder::new(X, Y, Z, 4096, 64);
    // A line crossing the whole tile, leaving and re-entering: two parts, clipped to the buffer.
    let line = [ll(-1.0, 0.25), ll(2.0, 0.25), ll(2.0, 0.75), ll(-1.0, 0.75)];
    assert!(t.layer("ways").add_line(&line, &[]));
    // Line entirely outside the buffer: dropped.
    assert!(!t.layer("ways").add_line(&[ll(1.5, 0.0), ll(1.5, 1.0)], &[]));
    // A polygon much bigger than the tile becomes the buffered square.
    let big = vec![ll(-3.0, -3.0), ll(4.0, -3.0), ll(4.0, 4.0), ll(-3.0, 4.0)];
    assert!(t.layer("areas").add_polygon(&[big], &[]));
    // A polygon outside the tile: dropped.
    assert!(!t.layer("areas").add_polygon(&[vec![ll(2.0, 2.0), ll(3.0, 2.0), ll(3.0, 3.0)]], &[]));
    // Polygon poking out on the right: vertices clamped to 4096+64.
    assert!(t.layer("areas").add_polygon(&[vec![ll(0.5, 0.25), ll(1.5, 0.25), ll(1.5, 0.75), ll(0.5, 0.75)]], &[]));

    let layers = decode(&t.finish());
    let ways = &layers[0];
    assert_eq!(ways.features.len(), 1);
    let parts = &ways.features[0].parts;
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0], vec![(-64, 1024), (4160, 1024)]);
    assert_eq!(parts[1], vec![(4160, 3072), (-64, 3072)]);

    let areas = &layers[1];
    assert_eq!(areas.features.len(), 2);
    let sq = &areas.features[0].parts[0];
    let mut s = sq.clone();
    s.sort();
    assert_eq!(s, vec![(-64, -64), (-64, 4160), (4160, -64), (4160, 4160)]);
    assert!(area2(sq) > 0);
    let p = &areas.features[1].parts[0];
    assert!(p.iter().all(|&(x, y)| (-64..=4160).contains(&x) && (-64..=4160).contains(&y)));
    assert!(p.iter().any(|&(x, _)| x == 4160));
    assert!(area2(p) > 0);
}

fn way(layer: i8, tags: &[(&str, &str)], ring: Vec<(f64, f64)>) -> Way {
    Way { layer, tags: tags.iter().map(|(k, v)| Tag::new(k, v)).collect(), rings: vec![ring], label_position: None }
}

#[test]
fn tile_conversion_layers_and_order() {
    let closed = vec![ll(0.2, 0.2), ll(0.8, 0.2), ll(0.8, 0.8), ll(0.2, 0.2)];
    let data = TileData {
        pois: vec![mapsforge::Poi { lat: ll(0.5, 0.5).0, lon: ll(0.5, 0.5).1, layer: 0, tags: vec![Tag::new("amenity", "cafe")] }],
        ways: vec![
            way(1, &[("highway", "primary"), ("bridge", "yes")], vec![ll(0.0, 0.5), ll(1.0, 0.5)]),
            way(-1, &[("highway", "primary"), ("tunnel", "yes")], vec![ll(0.5, 0.0), ll(0.5, 1.0)]),
            way(0, &[("building", "yes"), ("name", "B")], closed),
        ],
        is_water: true,
    };
    let layers = decode(&tile_data_to_mvt(&data, X, Y, Z, &MvtOptions::default()));
    let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["water", "areas", "ways", "pois"]);
    assert_eq!(layers[0].features[0].str_prop("natural"), Some("sea"));
    assert_eq!(layers[1].features.len(), 1);
    assert_eq!(layers[1].features[0].str_prop("building"), Some("yes"));
    let order: Vec<_> = layers[2].features.iter().map(|f| f.prop("layer").cloned().unwrap()).collect();
    assert_eq!(order, [DValue::SInt(-1), DValue::UInt(0), DValue::UInt(1)]);
    assert_eq!(layers[2].features[1].prop("closed"), Some(&DValue::Bool(true)));
    assert_eq!(layers[2].features[0].prop("closed"), Some(&DValue::Bool(false)));
    assert_eq!(layers[3].features[0].str_prop("amenity"), Some("cafe"));

    // Custom: no water/pois layers, buildings only as areas.
    let only_areas = |w: &Way| WayUse { line: w.tag("building").is_none(), area: true };
    let opts = MvtOptions { water_layer: None, pois_layer: None, way_filter: Some(&only_areas), ..Default::default() };
    let layers = decode(&tile_data_to_mvt(&data, X, Y, Z, &opts));
    let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["areas", "ways"]);
    assert_eq!(layers[1].features.len(), 2);
}

#[test]
fn real_tile_to_mvt() {
    let Some(p) = common::map_path("monaco.map") else { return };
    let mm = MultiMap::new(vec![MapFile::open(&p, None).unwrap()]);
    let z = 16;
    let (x, y) = (lon_to_tile_x(7.4270, z), lat_to_tile_y(43.7396, z));
    let data = mm.read_tile(x, y, z).unwrap();
    let bytes = tile_to_mvt(&mm, x, y, z, &MvtOptions::default()).unwrap();
    let layers = decode(&bytes);
    let get = |n: &str| layers.iter().find(|l| l.name == n);
    let ways = get("ways").expect("ways layer");
    let areas = get("areas").expect("areas layer");
    let pois = get("pois").expect("pois layer");
    eprintln!(
        "z{z}: {} ways read -> {} line features, {} areas, {} pois ({} read), {} bytes",
        data.ways.len(),
        ways.features.len(),
        areas.features.len(),
        pois.features.len(),
        data.pois.len(),
        bytes.len()
    );
    assert!(ways.features.iter().any(|f| f.str_prop("highway").is_some() && f.str_prop("name").is_some()));
    assert!(areas.features.iter().any(|f| f.str_prop("building").is_some()));
    assert!(pois.features.iter().any(|f| f.str_prop("amenity").is_some()));
    for l in &layers {
        let mut last = i64::MIN;
        for f in &l.features {
            let layer = match f.prop("layer") {
                Some(DValue::SInt(v)) => *v,
                Some(DValue::UInt(v)) => *v as i64,
                other => panic!("layer prop {other:?}"),
            };
            assert!(layer >= last, "features not sorted by layer");
            last = layer;
            for part in &f.parts {
                for &(px, py) in part {
                    if f.geom_type == 1 {
                        assert!((0..=4096).contains(&px) && (0..=4096).contains(&py));
                    } else {
                        assert!((-64..=4160).contains(&px) && (-64..=4160).contains(&py));
                    }
                }
                if f.geom_type == 3 {
                    assert!(part.len() >= 3);
                }
            }
            if f.geom_type == 3 {
                assert!(area2(&f.parts[0]) > 0);
                assert!(f.parts[1..].iter().all(|r| area2(r) < 0));
            }
        }
    }
    // Every POI read inside the tile is in the tile's pois layer exactly once.
    let inside = data
        .pois
        .iter()
        .filter(|p| {
            let fx = mapsforge::mercator::lon_to_tile_xf(p.lon, z) - x as f64;
            let fy = mapsforge::mercator::lat_to_tile_yf(p.lat, z) - y as f64;
            (0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy)
        })
        .count();
    assert_eq!(inside, pois.features.len());

    // A water tile (index bit) gets the water polygon.
    let z = 14;
    let (x, y) = (lon_to_tile_x(7.502127, z), lat_to_tile_y(43.618375, z));
    assert!(mm.read_tile(x, y, z).unwrap().is_water);
    let layers = decode(&tile_to_mvt(&mm, x, y, z, &MvtOptions::default()).unwrap());
    assert_eq!(layers[0].name, "water");
    assert_eq!(layers[0].features.len(), 1);
}
