//! Mapbox Vector Tile (spec 2.1) encoder with clipping, protobuf written by hand.
//!
//! ```
//! use mapsforge::mvt::{TileBuilder, Value};
//! let mut t = TileBuilder::new(8529, 5974, 14, 4096, 64);
//! t.layer("pois").add_point(43.7384, 7.4246, &[("name", Value::Str("x"))]);
//! let bytes = t.finish();
//! ```

use std::collections::HashMap;

use crate::mercator::{LATITUDE_MAX, lat_to_tile_yf, lon_to_tile_xf};

/// A property value. Strings are `string_value`, floats `double_value`, bools `bool_value`;
/// integers are written as `uint_value` when >= 0 and `sint_value` when negative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Str(&'a str),
    Int(i64),
    Float(f64),
    Bool(bool),
}

impl<'a> From<&'a str> for Value<'a> {
    fn from(s: &'a str) -> Self {
        Value::Str(s)
    }
}
impl From<i64> for Value<'_> {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}
impl From<i32> for Value<'_> {
    fn from(v: i32) -> Self {
        Value::Int(v as i64)
    }
}
impl From<f64> for Value<'_> {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<bool> for Value<'_> {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

/// MVT geometry types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeomType {
    Point = 1,
    LineString = 2,
    Polygon = 3,
}

/// Builds one vector tile. Coordinates are `(lat, lon)` in degrees, projected to Web Mercator.
pub struct TileBuilder {
    x: u32,
    y: u32,
    z: u8,
    extent: u32,
    buffer: u32,
    layers: Vec<LayerBuilder>,
}

impl TileBuilder {
    /// `extent` is the tile's coordinate range (4096 is usual); lines and polygons are kept up to
    /// `buffer` units outside the tile so strokes and labels have no seams. Points are always
    /// clipped to the tile itself (`0 <= x < extent`), so each point belongs to exactly one tile.
    pub fn new(x: u32, y: u32, z: u8, extent: u32, buffer: u32) -> TileBuilder {
        TileBuilder { x, y, z, extent, buffer, layers: Vec::new() }
    }

    pub fn extent(&self) -> u32 {
        self.extent
    }

    /// The layer with that name, created on first use (layers are written in creation order).
    pub fn layer(&mut self, name: &str) -> &mut LayerBuilder {
        let i = match self.layers.iter().position(|l| l.name == name) {
            Some(i) => i,
            None => {
                let p = Projector::new(self.x, self.y, self.z, self.extent, self.buffer);
                self.layers.push(LayerBuilder::new(name, p));
                self.layers.len() - 1
            }
        };
        &mut self.layers[i]
    }

    /// Encodes the tile. Layers without features are left out.
    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        for l in self.layers {
            if l.features.is_empty() {
                continue;
            }
            let bytes = l.encode();
            write_len_field(&mut out, 3, &bytes);
        }
        out
    }
}

/// Converts geographic coordinates to tile coordinates and knows the clip boxes.
#[derive(Clone, Copy, Debug)]
pub struct Projector {
    x: f64,
    y: f64,
    z: u8,
    extent: f64,
    buffer: f64,
}

impl Projector {
    pub fn new(x: u32, y: u32, z: u8, extent: u32, buffer: u32) -> Self {
        Projector { x: x as f64, y: y as f64, z, extent: extent as f64, buffer: buffer as f64 }
    }

    /// Tile coordinates (unrounded) of a `(lat, lon)`.
    #[inline]
    pub fn project(&self, lat: f64, lon: f64) -> (f64, f64) {
        let lat = lat.clamp(-LATITUDE_MAX - 1.0, LATITUDE_MAX + 1.0);
        ((lon_to_tile_xf(lon, self.z) - self.x) * self.extent, (lat_to_tile_yf(lat, self.z) - self.y) * self.extent)
    }

    fn clip_box(&self) -> ClipBox {
        ClipBox { min: -self.buffer, max: self.extent + self.buffer }
    }
}

#[derive(Clone, Copy, Debug)]
struct ClipBox {
    min: f64,
    max: f64,
}

impl ClipBox {
    #[inline]
    fn inside(&self, p: (f64, f64)) -> bool {
        p.0 >= self.min && p.0 <= self.max && p.1 >= self.min && p.1 <= self.max
    }
}

struct Feature {
    tags: Vec<u32>,
    geom_type: GeomType,
    geometry: Vec<u32>,
}

/// One layer of a tile; keys and values are deduplicated.
pub struct LayerBuilder {
    name: String,
    proj: Projector,
    keys: Vec<String>,
    key_index: HashMap<String, u32>,
    values: Vec<u8>,
    value_count: u32,
    str_index: HashMap<String, u32>,
    num_index: HashMap<(u8, u64), u32>,
    features: Vec<Feature>,
}

impl LayerBuilder {
    fn new(name: &str, proj: Projector) -> Self {
        LayerBuilder {
            name: name.to_owned(),
            proj,
            keys: Vec::new(),
            key_index: HashMap::new(),
            values: Vec::new(),
            value_count: 0,
            str_index: HashMap::new(),
            num_index: HashMap::new(),
            features: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn len(&self) -> usize {
        self.features.len()
    }

    pub fn is_empty(&self) -> bool {
        self.features.is_empty()
    }

    pub fn projector(&self) -> Projector {
        self.proj
    }

    /// Adds a point; returns false (and adds nothing) when it lies outside the tile.
    pub fn add_point(&mut self, lat: f64, lon: f64, props: &[(&str, Value)]) -> bool {
        let p = self.proj.project(lat, lon);
        self.add_point_tile(p, props)
    }

    /// Adds a point in tile coordinates.
    pub fn add_point_tile(&mut self, p: (f64, f64), props: &[(&str, Value)]) -> bool {
        let e = self.proj.extent;
        if !(p.0 >= 0.0 && p.0 < e && p.1 >= 0.0 && p.1 < e) {
            return false;
        }
        let (x, y) = (p.0.round() as i32, p.1.round() as i32);
        let geometry = vec![command(1, 1), zigzag(x), zigzag(y)];
        self.push(GeomType::Point, geometry, props);
        true
    }

    /// Adds a line, clipped to the buffered tile (split where it leaves and re-enters).
    /// Returns false when nothing remains.
    pub fn add_line(&mut self, points: &[(f64, f64)], props: &[(&str, Value)]) -> bool {
        self.add_multi_line(std::slice::from_ref(&points), props)
    }

    /// Adds several lines as one (multi-)linestring feature.
    pub fn add_multi_line<L: AsRef<[(f64, f64)]>>(&mut self, lines: &[L], props: &[(&str, Value)]) -> bool {
        let projected: Vec<Vec<(f64, f64)>> = lines
            .iter()
            .map(|l| l.as_ref().iter().map(|&(lat, lon)| self.proj.project(lat, lon)).collect())
            .collect();
        self.add_multi_line_tile(&projected, props)
    }

    /// Adds a line given in tile coordinates.
    pub fn add_line_tile(&mut self, points: &[(f64, f64)], props: &[(&str, Value)]) -> bool {
        self.add_multi_line_tile(std::slice::from_ref(&points), props)
    }

    /// Adds lines given in tile coordinates as one feature.
    pub fn add_multi_line_tile<L: AsRef<[(f64, f64)]>>(&mut self, lines: &[L], props: &[(&str, Value)]) -> bool {
        let cb = self.proj.clip_box();
        let mut geometry = Vec::new();
        let mut cursor = (0i32, 0i32);
        let mut q: Vec<(i32, i32)> = Vec::new();
        for line in lines {
            for part in &clip_line(line.as_ref(), cb) {
                quantize(part, &mut q);
                if q.len() < 2 {
                    continue;
                }
                encode_path(&mut geometry, &q, &mut cursor, false);
            }
        }
        if geometry.is_empty() {
            return false;
        }
        self.push(GeomType::LineString, geometry, props);
        true
    }

    /// Adds a polygon: `rings[0]` is the outer ring, the rest holes; `(lat, lon)` points, closed or
    /// not. Clipped to the buffered tile; winding is fixed to the MVT rules (exterior positive area
    /// in tile coordinates, holes negative). Returns false when the outer ring vanished.
    pub fn add_polygon(&mut self, rings: &[Vec<(f64, f64)>], props: &[(&str, Value)]) -> bool {
        let projected: Vec<Vec<(f64, f64)>> = rings
            .iter()
            .map(|r| r.iter().map(|&(lat, lon)| self.proj.project(lat, lon)).collect())
            .collect();
        self.add_polygon_tile(&projected, props)
    }

    /// Adds a polygon given in tile coordinates.
    pub fn add_polygon_tile(&mut self, rings: &[Vec<(f64, f64)>], props: &[(&str, Value)]) -> bool {
        let cb = self.proj.clip_box();
        let mut geometry = Vec::new();
        let mut cursor = (0i32, 0i32);
        let mut q: Vec<(i32, i32)> = Vec::new();
        for (i, ring) in rings.iter().enumerate() {
            let clipped = clip_polygon(ring, cb);
            quantize(&clipped, &mut q);
            if q.len() > 1 && q.first() == q.last() {
                q.pop();
            }
            if q.len() < 3 {
                if i == 0 {
                    return false;
                }
                continue;
            }
            let area = signed_area2(&q);
            if area == 0 {
                if i == 0 {
                    return false;
                }
                continue;
            }
            let want_positive = i == 0;
            if (area > 0) != want_positive {
                q.reverse();
            }
            encode_path(&mut geometry, &q, &mut cursor, true);
        }
        if geometry.is_empty() {
            return false;
        }
        self.push(GeomType::Polygon, geometry, props);
        true
    }

    fn push(&mut self, geom_type: GeomType, geometry: Vec<u32>, props: &[(&str, Value)]) {
        let mut tags = Vec::with_capacity(props.len() * 2);
        for (k, v) in props {
            let ki = self.key(k);
            let vi = self.value(*v);
            tags.push(ki);
            tags.push(vi);
        }
        self.features.push(Feature { tags, geom_type, geometry });
    }

    fn key(&mut self, k: &str) -> u32 {
        if let Some(&i) = self.key_index.get(k) {
            return i;
        }
        let i = self.keys.len() as u32;
        self.keys.push(k.to_owned());
        self.key_index.insert(k.to_owned(), i);
        i
    }

    fn value(&mut self, v: Value) -> u32 {
        let existing = match v {
            Value::Str(s) => self.str_index.get(s).copied(),
            Value::Int(i) => self.num_index.get(&(0, i as u64)).copied(),
            Value::Float(f) => self.num_index.get(&(1, f.to_bits())).copied(),
            Value::Bool(b) => self.num_index.get(&(2, b as u64)).copied(),
        };
        if let Some(i) = existing {
            return i;
        }
        let i = self.value_count;
        self.value_count += 1;
        let mut msg = Vec::new();
        match v {
            Value::Str(s) => {
                write_len_field(&mut msg, 1, s.as_bytes());
                self.str_index.insert(s.to_owned(), i);
            }
            Value::Int(n) => {
                if n < 0 {
                    write_key(&mut msg, 6, 0);
                    write_varint(&mut msg, ((n << 1) ^ (n >> 63)) as u64);
                } else {
                    write_key(&mut msg, 5, 0);
                    write_varint(&mut msg, n as u64);
                }
                self.num_index.insert((0, n as u64), i);
            }
            Value::Float(f) => {
                write_key(&mut msg, 3, 1);
                msg.extend_from_slice(&f.to_le_bytes());
                self.num_index.insert((1, f.to_bits()), i);
            }
            Value::Bool(b) => {
                write_key(&mut msg, 7, 0);
                write_varint(&mut msg, b as u64);
                self.num_index.insert((2, b as u64), i);
            }
        }
        write_len_field(&mut self.values, 4, &msg);
        i
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_key(&mut out, 15, 0);
        write_varint(&mut out, 2);
        write_len_field(&mut out, 1, self.name.as_bytes());
        let mut buf = Vec::new();
        for f in &self.features {
            buf.clear();
            if !f.tags.is_empty() {
                write_packed(&mut buf, 2, &f.tags);
            }
            write_key(&mut buf, 3, 0);
            write_varint(&mut buf, f.geom_type as u64);
            write_packed(&mut buf, 4, &f.geometry);
            write_len_field(&mut out, 2, &buf);
        }
        for k in &self.keys {
            write_len_field(&mut out, 3, k.as_bytes());
        }
        out.extend_from_slice(&self.values);
        write_key(&mut out, 5, 0);
        write_varint(&mut out, self.proj.extent as u64);
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------------------------------

#[inline]
fn command(id: u32, count: u32) -> u32 {
    (id & 7) | (count << 3)
}

#[inline]
fn zigzag(n: i32) -> u32 {
    ((n << 1) ^ (n >> 31)) as u32
}

fn encode_path(out: &mut Vec<u32>, pts: &[(i32, i32)], cursor: &mut (i32, i32), close: bool) {
    let emit = |out: &mut Vec<u32>, p: (i32, i32), cursor: &mut (i32, i32)| {
        out.push(zigzag(p.0.wrapping_sub(cursor.0)));
        out.push(zigzag(p.1.wrapping_sub(cursor.1)));
        *cursor = p;
    };
    out.push(command(1, 1));
    emit(out, pts[0], cursor);
    out.push(command(2, (pts.len() - 1) as u32));
    for &p in &pts[1..] {
        emit(out, p, cursor);
    }
    if close {
        out.push(command(7, 1));
    }
}

/// Rounds to integers and drops consecutive duplicates.
fn quantize(pts: &[(f64, f64)], out: &mut Vec<(i32, i32)>) {
    out.clear();
    for &(x, y) in pts {
        let p = (x.round() as i32, y.round() as i32);
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
}

/// Twice the signed area (shoelace); positive = clockwise on screen (y down) = MVT exterior.
fn signed_area2(pts: &[(i32, i32)]) -> i64 {
    let n = pts.len();
    let mut a: i64 = 0;
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        a += x1 as i64 * y2 as i64 - x2 as i64 * y1 as i64;
    }
    a
}

/// Liang-Barsky segment clipping; `None` when the segment misses the box.
fn clip_segment(a: (f64, f64), b: (f64, f64), cb: ClipBox) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - cb.min), (dx, cb.max - a.0), (-dy, a.1 - cb.min), (dy, cb.max - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    let pa = if t0 > 0.0 { (a.0 + t0 * dx, a.1 + t0 * dy) } else { a };
    let pb = if t1 < 1.0 { (a.0 + t1 * dx, a.1 + t1 * dy) } else { b };
    Some((pa, pb))
}

/// Clips a polyline; it is split into several lines where it leaves the box and comes back.
fn clip_line(pts: &[(f64, f64)], cb: ClipBox) -> Vec<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    if pts.len() < 2 {
        return out;
    }
    if pts.iter().all(|&p| cb.inside(p)) {
        out.push(pts.to_vec());
        return out;
    }
    let mut cur: Vec<(f64, f64)> = Vec::new();
    for w in pts.windows(2) {
        match clip_segment(w[0], w[1], cb) {
            None => {
                if cur.len() >= 2 {
                    out.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
            Some((ca, cbp)) => {
                if cur.last() != Some(&ca) {
                    if cur.len() >= 2 {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    cur.push(ca);
                }
                cur.push(cbp);
                if cbp != w[1] {
                    // Left the box.
                    out.push(std::mem::take(&mut cur));
                }
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

/// Sutherland-Hodgman polygon clipping against the box. Input may be closed or open; output is open.
fn clip_polygon(ring: &[(f64, f64)], cb: ClipBox) -> Vec<(f64, f64)> {
    let mut pts: Vec<(f64, f64)> = ring.to_vec();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    let (mut minx, mut miny, mut maxx, mut maxy) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in &pts {
        minx = minx.min(x);
        miny = miny.min(y);
        maxx = maxx.max(x);
        maxy = maxy.max(y);
    }
    if minx >= cb.min && maxx <= cb.max && miny >= cb.min && maxy <= cb.max {
        return pts;
    }
    if maxx < cb.min || minx > cb.max || maxy < cb.min || miny > cb.max {
        return Vec::new();
    }
    // edge: 0 = x >= min, 1 = x <= max, 2 = y >= min, 3 = y <= max
    let mut next = Vec::with_capacity(pts.len() + 8);
    for edge in 0..4 {
        if pts.is_empty() {
            break;
        }
        let inside = |p: (f64, f64)| match edge {
            0 => p.0 >= cb.min,
            1 => p.0 <= cb.max,
            2 => p.1 >= cb.min,
            _ => p.1 <= cb.max,
        };
        let intersect = |a: (f64, f64), b: (f64, f64)| -> (f64, f64) {
            match edge {
                0 | 1 => {
                    let x = if edge == 0 { cb.min } else { cb.max };
                    let t = (x - a.0) / (b.0 - a.0);
                    (x, a.1 + t * (b.1 - a.1))
                }
                _ => {
                    let y = if edge == 2 { cb.min } else { cb.max };
                    let t = (y - a.1) / (b.1 - a.1);
                    (a.0 + t * (b.0 - a.0), y)
                }
            }
        };
        next.clear();
        let mut prev = *pts.last().unwrap();
        let mut prev_in = inside(prev);
        for &p in &pts {
            let p_in = inside(p);
            if p_in {
                if !prev_in {
                    next.push(intersect(prev, p));
                }
                next.push(p);
            } else if prev_in {
                next.push(intersect(prev, p));
            }
            prev = p;
            prev_in = p_in;
        }
        std::mem::swap(&mut pts, &mut next);
    }
    pts
}

// ---------------------------------------------------------------------------------------------
// Protobuf
// ---------------------------------------------------------------------------------------------

#[inline]
fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn write_key(out: &mut Vec<u8>, field: u32, wire: u32) {
    write_varint(out, ((field << 3) | wire) as u64);
}

fn write_len_field(out: &mut Vec<u8>, field: u32, data: &[u8]) {
    write_key(out, field, 2);
    write_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn write_packed(out: &mut Vec<u8>, field: u32, vals: &[u32]) {
    let len: usize = vals.iter().map(|&v| varint_len(v as u64)).sum();
    write_key(out, field, 2);
    write_varint(out, len as u64);
    for &v in vals {
        write_varint(out, v as u64);
    }
}

fn varint_len(v: u64) -> usize {
    ((64 - (v | 1).leading_zeros() as usize) + 6) / 7
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_clip_splits() {
        let cb = ClipBox { min: 0.0, max: 10.0 };
        // In, out to the right, back in.
        let l = clip_line(&[(5.0, 5.0), (15.0, 5.0), (15.0, 7.0), (5.0, 7.0)], cb);
        assert_eq!(l, vec![vec![(5.0, 5.0), (10.0, 5.0)], vec![(10.0, 7.0), (5.0, 7.0)]]);
        // Passes through without a vertex inside.
        let l = clip_line(&[(-5.0, 5.0), (15.0, 5.0)], cb);
        assert_eq!(l, vec![vec![(0.0, 5.0), (10.0, 5.0)]]);
        assert!(clip_line(&[(-5.0, -5.0), (-1.0, 20.0)], cb).is_empty());
    }

    #[test]
    fn polygon_clip() {
        let cb = ClipBox { min: 0.0, max: 10.0 };
        let p = clip_polygon(&[(-5.0, -5.0), (15.0, -5.0), (15.0, 15.0), (-5.0, 15.0), (-5.0, -5.0)], cb);
        assert_eq!(p.len(), 4);
        for q in &p {
            assert!(q.0 == 0.0 || q.0 == 10.0);
            assert!(q.1 == 0.0 || q.1 == 10.0);
        }
    }

    #[test]
    fn varint_lengths() {
        for v in [0u64, 1, 127, 128, 16383, 16384, u32::MAX as u64] {
            let mut b = Vec::new();
            write_varint(&mut b, v);
            assert_eq!(b.len(), varint_len(v));
        }
    }
}
