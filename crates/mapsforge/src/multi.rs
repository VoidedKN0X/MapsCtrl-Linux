//! Several map files read as one, like Mapsforge's `MultiMapDataStore`.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::Path;

use crate::mercator::BBox;
use crate::reader::{MapFile, Poi, TileData, Way};

/// How results of overlapping maps are combined (Mapsforge `MultiMapDataStore.DataPolicy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DataPolicy {
    /// Concatenate the results of all maps that cover the tile (what MapsCtrl on Android uses).
    /// Mapsforge does not deduplicate in this mode, so neither do we.
    #[default]
    ReturnAll,
    /// Like `ReturnAll`, then drop exact duplicates (same layer, tags and coordinates), keeping
    /// the first occurrence.
    Deduplicate,
    /// Only the first map that covers the tile.
    ReturnFirst,
}

/// A set of map files read together.
pub struct MultiMap {
    maps: Vec<MapFile>,
    policy: DataPolicy,
    bbox: Option<BBox>,
}

impl MultiMap {
    pub fn new(maps: Vec<MapFile>) -> MultiMap {
        Self::with_policy(maps, DataPolicy::ReturnAll)
    }

    pub fn with_policy(maps: Vec<MapFile>, policy: DataPolicy) -> MultiMap {
        let bbox = maps.iter().map(|m| m.bbox()).reduce(|a, b| a.union(&b));
        MultiMap { maps, policy, bbox }
    }

    /// Opens every path; files that fail to open are returned as errors next to the map.
    pub fn open_all<P: AsRef<Path>>(paths: &[P], language: Option<&str>) -> (MultiMap, Vec<(String, io::Error)>) {
        let mut maps = Vec::new();
        let mut errors = Vec::new();
        for p in paths {
            match MapFile::open(p.as_ref(), language) {
                Ok(m) => maps.push(m),
                Err(e) => errors.push((p.as_ref().display().to_string(), e)),
            }
        }
        (MultiMap::new(maps), errors)
    }

    pub fn add(&mut self, map: MapFile) {
        let b = map.bbox();
        self.bbox = Some(match self.bbox {
            Some(a) => a.union(&b),
            None => b,
        });
        self.maps.push(map);
    }

    pub fn maps(&self) -> &[MapFile] {
        &self.maps
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }

    /// Union of all maps' bounding boxes, `(min_lat, min_lon, max_lat, max_lon)`.
    pub fn bounds(&self) -> Option<(f64, f64, f64, f64)> {
        self.bbox.map(|b| (b.min_lat, b.min_lon, b.max_lat, b.max_lon))
    }

    pub fn bbox(&self) -> Option<BBox> {
        self.bbox
    }

    /// First map's start position, else the center of the union bbox.
    pub fn start_position(&self) -> Option<(f64, f64)> {
        self.maps.iter().find_map(|m| m.start_position()).or_else(|| self.bbox.map(|b| b.center()))
    }

    pub fn start_zoom(&self) -> Option<u8> {
        self.maps.iter().find_map(|m| m.start_zoom())
    }

    pub fn supports_tile(&self, x: u32, y: u32, z: u8) -> bool {
        self.maps.iter().any(|m| m.supports_tile(x, y, z))
    }

    pub fn read_tile(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read_with(x, y, z, |m| m.read_tile(x, y, z))
    }

    pub fn read_named_items(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read_with(x, y, z, |m| m.read_named_items(x, y, z))
    }

    pub fn read_poi_data(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read_with(x, y, z, |m| m.read_poi_data(x, y, z))
    }

    /// Water when every map that covers the tile says so. Maps that fail to read are skipped
    /// (like Mapsforge); the error is returned only when all covering maps failed.
    fn read_with(&self, x: u32, y: u32, z: u8, f: impl Fn(&MapFile) -> io::Result<TileData>) -> io::Result<TileData> {
        let mut out = TileData::default();
        let mut any = false;
        let mut water = true;
        let mut last_err = None;
        for m in self.maps.iter().filter(|m| m.supports_tile(x, y, z)) {
            match f(m) {
                Ok(r) => {
                    any = true;
                    water &= r.is_water;
                    out.pois.extend(r.pois);
                    out.ways.extend(r.ways);
                    if self.policy == DataPolicy::ReturnFirst {
                        break;
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        if !any {
            if let Some(e) = last_err {
                return Err(e);
            }
        }
        out.is_water = any && water;
        if self.policy == DataPolicy::Deduplicate && self.maps.len() > 1 {
            dedup(&mut out.ways, hash_way);
            dedup(&mut out.pois, hash_poi);
        }
        Ok(out)
    }
}

fn hash_way(w: &Way) -> u64 {
    let mut h = DefaultHasher::new();
    w.layer.hash(&mut h);
    w.tags.hash(&mut h);
    for r in &w.rings {
        r.len().hash(&mut h);
        for &(a, b) in r {
            a.to_bits().hash(&mut h);
            b.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

fn hash_poi(p: &Poi) -> u64 {
    let mut h = DefaultHasher::new();
    p.layer.hash(&mut h);
    p.tags.hash(&mut h);
    p.lat.to_bits().hash(&mut h);
    p.lon.to_bits().hash(&mut h);
    h.finish()
}

fn dedup<T: PartialEq>(v: &mut Vec<T>, hash: fn(&T) -> u64) {
    let mut seen: HashMap<u64, Vec<usize>> = HashMap::new();
    let mut keep = vec![true; v.len()];
    for i in 0..v.len() {
        let bucket = seen.entry(hash(&v[i])).or_default();
        if bucket.iter().any(|&j| v[j] == v[i]) {
            keep[i] = false;
        } else {
            bucket.push(i);
        }
    }
    let mut i = 0;
    v.retain(|_| {
        let k = keep[i];
        i += 1;
        k
    });
}
