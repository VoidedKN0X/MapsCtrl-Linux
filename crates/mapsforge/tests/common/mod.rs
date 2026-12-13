#![allow(dead_code)]
//! Shared test helpers: locating the downloaded maps, and a tiny MVT decoder.

use std::path::PathBuf;

/// Directory with test maps: `$MAPSFORGE_TEST_DATA`, else the scratchpad download directory.
pub fn data_dir() -> PathBuf {
    std::env::var_os("MAPSFORGE_TEST_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/claude-1000/s/844160031733/scratchpad/mapsforge-data"))
}

/// Path of a test map, or `None` (test skips) when it is not downloaded.
pub fn map_path(name: &str) -> Option<PathBuf> {
    let p = data_dir().join(name);
    if p.is_file() {
        Some(p)
    } else {
        eprintln!("skipping: {} not found (set MAPSFORGE_TEST_DATA)", p.display());
        None
    }
}

// ----------------------------------------------------------------------------------------------
// Minimal MVT decoder
// ----------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum DValue {
    Str(String),
    Float(f32),
    Double(f64),
    Int(i64),
    UInt(u64),
    SInt(i64),
    Bool(bool),
}

#[derive(Debug, Clone)]
pub struct DFeature {
    pub geom_type: u32,
    pub props: Vec<(String, DValue)>,
    /// Parts: points for type 1 (each part one point), lines for 2, rings (open) for 3.
    pub parts: Vec<Vec<(i32, i32)>>,
}

impl DFeature {
    pub fn prop(&self, k: &str) -> Option<&DValue> {
        self.props.iter().find(|(kk, _)| kk == k).map(|(_, v)| v)
    }
    pub fn str_prop(&self, k: &str) -> Option<&str> {
        match self.prop(k) {
            Some(DValue::Str(s)) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DLayer {
    pub name: String,
    pub version: u32,
    pub extent: u32,
    pub keys: Vec<String>,
    pub values: Vec<DValue>,
    pub features: Vec<DFeature>,
}

struct R<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn varint(&mut self) -> u64 {
        let mut v = 0u64;
        let mut s = 0;
        loop {
            let b = self.d[self.p];
            self.p += 1;
            v |= ((b & 0x7f) as u64) << s;
            if b & 0x80 == 0 {
                return v;
            }
            s += 7;
        }
    }
    fn done(&self) -> bool {
        self.p >= self.d.len()
    }
    fn bytes(&mut self) -> &'a [u8] {
        let n = self.varint() as usize;
        let s = &self.d[self.p..self.p + n];
        self.p += n;
        s
    }
    fn skip(&mut self, wire: u64) {
        match wire {
            0 => {
                self.varint();
            }
            1 => self.p += 8,
            2 => {
                self.bytes();
            }
            5 => self.p += 4,
            _ => panic!("bad wire type {wire}"),
        }
    }
}

fn packed(d: &[u8]) -> Vec<u32> {
    let mut r = R { d, p: 0 };
    let mut v = Vec::new();
    while !r.done() {
        v.push(r.varint() as u32);
    }
    v
}

fn unzig(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}

pub fn decode(tile: &[u8]) -> Vec<DLayer> {
    let mut r = R { d: tile, p: 0 };
    let mut layers = Vec::new();
    while !r.done() {
        let k = r.varint();
        if k >> 3 == 3 && k & 7 == 2 {
            layers.push(decode_layer(r.bytes()));
        } else {
            r.skip(k & 7);
        }
    }
    layers
}

fn decode_layer(d: &[u8]) -> DLayer {
    let mut r = R { d, p: 0 };
    let mut l = DLayer { name: String::new(), version: 1, extent: 4096, keys: vec![], values: vec![], features: vec![] };
    let mut raw_features = Vec::new();
    while !r.done() {
        let k = r.varint();
        match (k >> 3, k & 7) {
            (1, 2) => l.name = String::from_utf8(r.bytes().to_vec()).unwrap(),
            (2, 2) => raw_features.push(r.bytes()),
            (3, 2) => l.keys.push(String::from_utf8(r.bytes().to_vec()).unwrap()),
            (4, 2) => l.values.push(decode_value(r.bytes())),
            (5, 0) => l.extent = r.varint() as u32,
            (15, 0) => l.version = r.varint() as u32,
            (_, w) => r.skip(w),
        }
    }
    for f in raw_features {
        l.features.push(decode_feature(f, &l.keys, &l.values));
    }
    l
}

fn decode_value(d: &[u8]) -> DValue {
    let mut r = R { d, p: 0 };
    let mut out = None;
    while !r.done() {
        let k = r.varint();
        out = Some(match (k >> 3, k & 7) {
            (1, 2) => DValue::Str(String::from_utf8(r.bytes().to_vec()).unwrap()),
            (2, 5) => {
                let v = f32::from_le_bytes(d[r.p..r.p + 4].try_into().unwrap());
                r.p += 4;
                DValue::Float(v)
            }
            (3, 1) => {
                let v = f64::from_le_bytes(d[r.p..r.p + 8].try_into().unwrap());
                r.p += 8;
                DValue::Double(v)
            }
            (4, 0) => DValue::Int(r.varint() as i64),
            (5, 0) => DValue::UInt(r.varint()),
            (6, 0) => {
                let v = r.varint();
                DValue::SInt(((v >> 1) as i64) ^ -((v & 1) as i64))
            }
            (7, 0) => DValue::Bool(r.varint() != 0),
            (f, w) => panic!("bad value field {f}/{w}"),
        });
    }
    out.expect("empty value")
}

fn decode_feature(d: &[u8], keys: &[String], values: &[DValue]) -> DFeature {
    let mut r = R { d, p: 0 };
    let mut f = DFeature { geom_type: 0, props: vec![], parts: vec![] };
    let mut geom = Vec::new();
    while !r.done() {
        let k = r.varint();
        match (k >> 3, k & 7) {
            (2, 2) => {
                let t = packed(r.bytes());
                assert!(t.len() % 2 == 0);
                for c in t.chunks(2) {
                    f.props.push((keys[c[0] as usize].clone(), values[c[1] as usize].clone()));
                }
            }
            (3, 0) => f.geom_type = r.varint() as u32,
            (4, 2) => geom = packed(r.bytes()),
            (_, w) => r.skip(w),
        }
    }
    let (mut x, mut y) = (0i32, 0i32);
    let mut i = 0;
    let mut cur: Vec<(i32, i32)> = Vec::new();
    while i < geom.len() {
        let cmd = geom[i] & 7;
        let n = geom[i] >> 3;
        i += 1;
        match cmd {
            1 | 2 => {
                if cmd == 1 && !cur.is_empty() {
                    f.parts.push(std::mem::take(&mut cur));
                }
                for _ in 0..n {
                    x += unzig(geom[i]);
                    y += unzig(geom[i + 1]);
                    i += 2;
                    cur.push((x, y));
                    if cmd == 1 && f.geom_type == 1 {
                        f.parts.push(std::mem::take(&mut cur));
                    }
                }
            }
            7 => {
                assert_eq!(n, 1);
                f.parts.push(std::mem::take(&mut cur));
            }
            c => panic!("bad command {c}"),
        }
    }
    if !cur.is_empty() {
        f.parts.push(cur);
    }
    f
}

/// Twice the signed area of an open ring (positive = MVT exterior).
pub fn area2(r: &[(i32, i32)]) -> i64 {
    let n = r.len();
    (0..n)
        .map(|i| {
            let (a, b) = (r[i], r[(i + 1) % n]);
            a.0 as i64 * b.1 as i64 - b.0 as i64 * a.1 as i64
        })
        .sum()
}
