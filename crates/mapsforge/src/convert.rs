//! Map tile -> vector tile conversion.

use std::io;

use crate::multi::MultiMap;
use crate::mvt::{TileBuilder, Value};
use crate::reader::{Poi, TileData, Way};

/// Where a way goes in the vector tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WayUse {
    /// As a linestring (all rings) in the ways layer.
    pub line: bool,
    /// As a polygon in the areas layer (only honoured for closed ways).
    pub area: bool,
}

/// Options for [`tile_to_mvt`]. A layer name of `None` leaves that layer out.
pub struct MvtOptions<'a> {
    pub extent: u32,
    /// Buffer for lines and polygons, in extent units.
    pub buffer: u32,
    pub water_layer: Option<&'a str>,
    pub ways_layer: Option<&'a str>,
    pub areas_layer: Option<&'a str>,
    pub pois_layer: Option<&'a str>,
    /// Decides per way; default: every way is a line, closed ways are also areas.
    pub way_filter: Option<&'a (dyn Fn(&Way) -> WayUse + Sync)>,
    /// Decides per POI; default: all.
    pub poi_filter: Option<&'a (dyn Fn(&Poi) -> bool + Sync)>,
}

impl Default for MvtOptions<'_> {
    fn default() -> Self {
        MvtOptions {
            extent: 4096,
            buffer: 64,
            water_layer: Some("water"),
            ways_layer: Some("ways"),
            areas_layer: Some("areas"),
            pois_layer: Some("pois"),
            way_filter: None,
            poi_filter: None,
        }
    }
}

/// Reads a tile from the maps and encodes it as a Mapbox Vector Tile with the layers
/// `water` (one full-tile polygon with `natural=sea` when the index marks the tile as water),
/// `ways` (linestrings), `areas` (polygons of closed ways) and `pois` (points). Features carry all
/// map tags, `layer` (OSM layer, int) and for ways `closed` (bool); within a layer they are sorted
/// by `layer` (stable). Tiles outside every map give an empty vector.
pub fn tile_to_mvt(map: &MultiMap, x: u32, y: u32, z: u8, opts: &MvtOptions) -> io::Result<Vec<u8>> {
    if !map.supports_tile(x, y, z) {
        return Ok(Vec::new());
    }
    let data = map.read_tile(x, y, z)?;
    Ok(tile_data_to_mvt(&data, x, y, z, opts))
}

/// Encodes already read tile data (see [`tile_to_mvt`]).
pub fn tile_data_to_mvt(data: &TileData, x: u32, y: u32, z: u8, opts: &MvtOptions) -> Vec<u8> {
    let mut t = TileBuilder::new(x, y, z, opts.extent, opts.buffer);
    let mut props: Vec<(&str, Value)> = Vec::with_capacity(16);

    if let Some(name) = opts.water_layer {
        if data.is_water {
            let (e, b) = (opts.extent as f64, opts.buffer as f64);
            let ring = vec![(-b, -b), (e + b, -b), (e + b, e + b), (-b, e + b)];
            t.layer(name).add_polygon_tile(&[ring], &[("natural", Value::Str("sea"))]);
        }
    }

    let mut order: Vec<usize> = (0..data.ways.len()).collect();
    order.sort_by_key(|&i| data.ways[i].layer);
    let uses: Vec<WayUse> = data
        .ways
        .iter()
        .map(|w| {
            let closed = w.is_closed();
            let u = match opts.way_filter {
                Some(f) => f(w),
                None => WayUse { line: true, area: closed },
            };
            WayUse { line: u.line, area: u.area && closed }
        })
        .collect();

    if let Some(name) = opts.areas_layer {
        for &i in &order {
            if !uses[i].area {
                continue;
            }
            let w = &data.ways[i];
            fill_props(&mut props, &w.tags, w.layer);
            t.layer(name).add_polygon(&w.rings, &props);
        }
    }
    if let Some(name) = opts.ways_layer {
        for &i in &order {
            if !uses[i].line {
                continue;
            }
            let w = &data.ways[i];
            fill_props(&mut props, &w.tags, w.layer);
            props.push(("closed", Value::Bool(w.is_closed())));
            t.layer(name).add_multi_line(&w.rings, &props);
        }
    }
    if let Some(name) = opts.pois_layer {
        let mut porder: Vec<usize> = (0..data.pois.len()).collect();
        porder.sort_by_key(|&i| data.pois[i].layer);
        for i in porder {
            let p = &data.pois[i];
            if let Some(f) = opts.poi_filter {
                if !f(p) {
                    continue;
                }
            }
            fill_props(&mut props, &p.tags, p.layer);
            t.layer(name).add_point(p.lat, p.lon, &props);
        }
    }
    t.finish()
}

fn fill_props<'a>(props: &mut Vec<(&'a str, Value<'a>)>, tags: &'a [crate::Tag], layer: i8) {
    props.clear();
    for tg in tags {
        if tg.key != "layer" && tg.key != "closed" {
            props.push((tg.key.as_str(), Value::Str(tg.value.as_str())));
        }
    }
    props.push(("layer", Value::Int(layer as i64)));
}
