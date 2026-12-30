// SPDX-License-Identifier: GPL-3.0-only
//! Points on the earth, distances and bearings (Geo.kt), typed coordinates and geo: links
//! (Coordinates.kt) and elevation profiles (Elevation.kt). Pure logic.

use serde::{Deserialize, Serialize};

/// A point in WGS84 degrees.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

impl LatLon {
    pub fn new(lat: f64, lon: f64) -> Self {
        Self { lat, lon }
    }
    pub fn is_valid(&self) -> bool {
        (-90.0..=90.0).contains(&self.lat) && (-180.0..=180.0).contains(&self.lon) && !self.lat.is_nan() && !self.lon.is_nan()
    }
    /// "50.85045, 4.34878": the form MapsCtrl shows and copies.
    pub fn format(&self) -> String {
        format!("{:.5}, {:.5}", self.lat, self.lon)
    }
}

pub const EARTH_RADIUS_M: f64 = 6_371_008.8;

fn rad(d: f64) -> f64 {
    d.to_radians()
}

/// Great-circle distance in metres.
pub fn distance(a: LatLon, b: LatLon) -> f64 {
    let dlat = rad(b.lat - a.lat);
    let dlon = rad(b.lon - a.lon);
    let h = (dlat / 2.0).sin().powi(2) + rad(a.lat).cos() * rad(b.lat).cos() * (dlon / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_M * h.sqrt().atan2((1.0 - h).sqrt())
}

/// Initial bearing from `a` to `b`, 0..360, 0 = north.
pub fn bearing(a: LatLon, b: LatLon) -> f64 {
    let y = rad(b.lon - a.lon).sin() * rad(b.lat).cos();
    let x = rad(a.lat).cos() * rad(b.lat).sin() - rad(a.lat).sin() * rad(b.lat).cos() * rad(b.lon - a.lon).cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

/// Where `p` falls on the segment a-b: fraction 0..1 along it, distance to it, and the point.
#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub fraction: f64,
    pub distance: f64,
    pub point: LatLon,
}

/// Projects on a local flat approximation (exact enough for the short segments of a route).
pub fn project(p: LatLon, a: LatLon, b: LatLon) -> Projection {
    let k = rad(p.lat).cos();
    let (ax, ay, bx, by, px, py) = (a.lon * k, a.lat, b.lon * k, b.lat, p.lon * k, p.lat);
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0) };
    let q = LatLon::new(a.lat + (b.lat - a.lat) * t, a.lon + (b.lon - a.lon) * t);
    Projection { fraction: t, distance: distance(p, q), point: q }
}

/// Smallest difference between two bearings, 0..180.
pub fn angle_diff(a: f64, b: f64) -> f64 {
    let d = ((a - b) % 360.0 + 360.0) % 360.0;
    if d > 180.0 { 360.0 - d } else { d }
}

// ---------------------------------------------------------------------------------------------
// Coordinates typed into search and geo: links.

fn make(lat: f64, lon: f64) -> Option<LatLon> {
    let p = LatLon::new(lat, lon);
    p.is_valid().then_some(p)
}

/// Reads "50.8466, 4.3528", "N 50.8466 E 4.3528", "50°50'47.8\"N 4°21'10.1\"E", "N 50° 50.797' E 4° 21.168'"
/// and geo: URIs. None when the text isn't a coordinate.
pub fn parse_coordinates(input: &str) -> Option<LatLon> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if s.len() >= 4 && s[..4].eq_ignore_ascii_case("geo:") {
        return parse_geo_uri(s);
    }
    let s = s.replace('′', "'").replace('″', "\"").replace("''", "\"").replace('’', "'").replace('”', "\"").replace('º', "°");
    let plain = regex_lite::Regex::new(r"^\s*([-+]?\d{1,2}(?:\.\d+)?)\s*[,;\s]\s*([-+]?\d{1,3}(?:\.\d+)?)\s*$").unwrap();
    if let Some(m) = plain.captures(&s) {
        return make(m[1].parse().ok()?, m[2].parse().ok()?);
    }
    let comma = regex_lite::Regex::new(r"^\s*([-+]?\d{1,2},\d+)\s*[;\s]\s*([-+]?\d{1,3},\d+)\s*$").unwrap();
    if let Some(m) = comma.captures(&s) {
        return make(m[1].replace(',', ".").parse().ok()?, m[2].replace(',', ".").parse().ok()?);
    }
    let upper = s.to_uppercase();
    let num = r#"(\d{1,3}(?:[.,]\d+)?)\s*°?\s*(?:(\d{1,2}(?:[.,]\d+)?)\s*'\s*)?(?:(\d{1,2}(?:[.,]\d+)?)\s*"\s*)?"#;
    let sep = r"\s*[,;/]?\s*";
    let pre = regex_lite::Regex::new(&format!(r"^\s*([NSEWO])\s*{num}{sep}([NSEWO])\s*{num}\s*$")).unwrap();
    let post = regex_lite::Regex::new(&format!(r"^\s*{num}\s*([NSEWO]){sep}{num}\s*([NSEWO])\s*$")).unwrap();
    let bare = regex_lite::Regex::new(&format!(r"^\s*{num}{sep}{num}\s*$")).unwrap();
    let g = |c: &regex_lite::Captures, i: usize| c.get(i).map(|m| m.as_str().to_string()).unwrap_or_default();
    let (first, second) = if let Some(c) = pre.captures(&upper) {
        (component(&g(&c, 1), &g(&c, 2), &g(&c, 3), &g(&c, 4), ""), component(&g(&c, 5), &g(&c, 6), &g(&c, 7), &g(&c, 8), ""))
    } else if let Some(c) = post.captures(&upper) {
        (component("", &g(&c, 1), &g(&c, 2), &g(&c, 3), &g(&c, 4)), component("", &g(&c, 5), &g(&c, 6), &g(&c, 7), &g(&c, 8)))
    } else if let Some(c) = bare.captures(&upper) {
        (component("", &g(&c, 1), &g(&c, 2), &g(&c, 3), ""), component("", &g(&c, 4), &g(&c, 5), &g(&c, 6), ""))
    } else {
        return None;
    };
    let (first, second) = (first?, second?);
    let (lat, lon) = if "EWO".contains(first.1.as_str()) && !first.1.is_empty() || ("NS".contains(second.1.as_str()) && !second.1.is_empty()) {
        (second.0, first.0)
    } else {
        (first.0, second.0)
    };
    if first.1.is_empty() && second.1.is_empty() && !s.contains('°') {
        return None;
    }
    make(lat, lon)
}

fn component(pre: &str, deg: &str, min: &str, sec: &str, post: &str) -> Option<(f64, String)> {
    let hemi = if pre.is_empty() { post } else { pre };
    if !pre.is_empty() && !post.is_empty() {
        return None;
    }
    let mut v: f64 = deg.replace(',', ".").parse().ok()?;
    if !min.is_empty() {
        let mm: f64 = min.replace(',', ".").parse().ok()?;
        if mm >= 60.0 || v % 1.0 != 0.0 {
            return None;
        }
        v += mm / 60.0;
    }
    if !sec.is_empty() {
        let ss: f64 = sec.replace(',', ".").parse().ok()?;
        if ss >= 60.0 {
            return None;
        }
        v += ss / 3600.0;
    }
    if hemi == "S" || hemi == "W" {
        v = -v;
    }
    Some((v, hemi.to_string()))
}

fn after<'a>(s: &'a str, pat: &str) -> &'a str {
    s.find(pat).map(|i| &s[i + pat.len()..]).unwrap_or("")
}

fn before<'a>(s: &'a str, c: char) -> &'a str {
    s.find(c).map(|i| &s[..i]).unwrap_or(s)
}

fn geo_q(uri: &str) -> String {
    before(before(after(uri, "q="), '('), '&').to_string()
}

fn parse_geo_uri(uri: &str) -> Option<LatLon> {
    // (A link opened by another app comes through GIO, which makes "geo:///50.8,4.3" of it.)
    let body = before(before(after(uri, ":").trim_start_matches('/'), '?'), ';');
    let parts: Vec<&str> = body.split(',').collect();
    if parts.len() < 2 {
        let q = geo_q(uri);
        return if q.is_empty() { None } else { parse_coordinates(&percent_decode(&q, true)) };
    }
    let lat: f64 = parts[0].trim().parse().ok()?;
    let lon: f64 = parts[1].trim().parse().ok()?;
    if lat == 0.0 && lon == 0.0 {
        let q = geo_q(uri);
        if !q.is_empty() {
            return parse_coordinates(&percent_decode(&q, true));
        }
    }
    make(lat, lon)
}

/// The search text of a geo: URI ("geo:0,0?q=Grand Place") when it names a place instead of coordinates.
pub fn geo_uri_query(uri: &str) -> Option<String> {
    if !(uri.len() >= 4 && uri[..4].eq_ignore_ascii_case("geo:")) {
        return None;
    }
    let q = before(after(uri, "q="), '&');
    if q.is_empty() {
        return None;
    }
    let text = percent_decode(q, true).trim().to_string();
    (parse_coordinates(&text).is_none() && !text.is_empty()).then_some(text)
}

/// The place name in brackets at the end of a geo: URI, decoded.
pub fn geo_uri_label(uri: &str) -> Option<String> {
    if !(uri.len() >= 4 && uri[..4].eq_ignore_ascii_case("geo:")) {
        return None;
    }
    let inner = uri.find('(').map(|i| &uri[i + 1..])?;
    if inner.is_empty() {
        return None;
    }
    let raw = inner.rfind(')').map(|i| &inner[..i]).unwrap_or(inner);
    let t = percent_decode(raw, false).trim().to_string();
    (!t.is_empty()).then_some(t)
}

/// Percent-decoding that never fails: invalid sequences are kept as they are.
pub fn percent_decode(s: &str, plus_as_space: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hex = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' && plus_as_space {
            out.push(b' ');
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------------------------------------
// Elevation profiles.

/// Height against distance, with climb and descent.
#[derive(Clone, Debug)]
pub struct ElevationProfile {
    pub distances: Vec<f64>,
    pub heights: Vec<f32>,
    pub ascent: f64,
    pub descent: f64,
}

/// Height changes smaller than this (metres) are noise, not climbing.
pub const ELEVATION_THRESHOLD: f64 = 5.0;

impl ElevationProfile {
    pub fn min(&self) -> f32 {
        self.heights.iter().copied().fold(f32::INFINITY, f32::min)
    }
    pub fn max(&self) -> f32 {
        self.heights.iter().copied().fold(f32::NEG_INFINITY, f32::max)
    }
    pub fn length(&self) -> f64 {
        self.distances.last().copied().unwrap_or(0.0)
    }

    /// The profile of `points` with a height for each one; None without enough heights.
    pub fn of(points: &[LatLon], heights: &[Option<f32>]) -> Option<Self> {
        if points.len() < 2 || heights.len() != points.len() {
            return None;
        }
        let (mut d, mut h) = (vec![], vec![]);
        let mut along = 0.0;
        for i in 0..points.len() {
            if i > 0 {
                along += distance(points[i - 1], points[i]);
            }
            if let Some(e) = heights[i] {
                d.push(along);
                h.push(e);
            }
        }
        if h.len() < 2 {
            return None;
        }
        let (up, down) = climb(&h);
        Some(Self { distances: d, heights: h, ascent: up, descent: down })
    }

    /// Climb still ahead after `along` metres.
    pub fn ascent_after(&self, along: f64) -> f64 {
        match self.distances.iter().position(|&d| d >= along) {
            Some(i) => climb(&self.heights[i..]).0,
            None => 0.0,
        }
    }

    /// At most `n` samples for drawing, keeping each stretch's highest and lowest point.
    pub fn downsample(&self, n: usize) -> Self {
        if self.heights.len() <= n || n < 4 {
            return self.clone();
        }
        let buckets = n / 2;
        let per = self.heights.len() as f64 / buckets as f64;
        let (mut d, mut h) = (vec![], vec![]);
        for b in 0..buckets {
            let from = (b as f64 * per) as usize;
            let to = (((b + 1) as f64 * per) as usize).min(self.heights.len()).max(from + 1);
            let (mut lo, mut hi) = (from, from);
            for i in from..to {
                if self.heights[i] < self.heights[lo] {
                    lo = i;
                }
                if self.heights[i] > self.heights[hi] {
                    hi = i;
                }
            }
            let mut idx = vec![lo, hi];
            idx.sort();
            idx.dedup();
            for i in idx {
                d.push(self.distances[i]);
                h.push(self.heights[i]);
            }
        }
        Self { distances: d, heights: h, ascent: self.ascent, descent: self.descent }
    }
}

/// Climb and descent with the threshold filter.
pub fn climb(h: &[f32]) -> (f64, f64) {
    let Some(&first) = h.first() else { return (0.0, 0.0) };
    let mut r = first as f64;
    let (mut up, mut down) = (0.0, 0.0);
    for &x in h {
        let v = x as f64;
        if v - r >= ELEVATION_THRESHOLD {
            up += v - r;
            r = v;
        } else if r - v >= ELEVATION_THRESHOLD {
            down += r - v;
            r = v;
        }
    }
    (up, down)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates() {
        let p = parse_coordinates("50.8466, 4.3528").unwrap();
        assert!((p.lat - 50.8466).abs() < 1e-9 && (p.lon - 4.3528).abs() < 1e-9);
        let p = parse_coordinates("50°50'47.8\"N 4°21'10.1\"E").unwrap();
        assert!((p.lat - 50.84661).abs() < 1e-4 && (p.lon - 4.35281).abs() < 1e-4);
        let p = parse_coordinates("N 50° 50.797' E 4° 21.168'").unwrap();
        assert!((p.lat - 50.84662).abs() < 1e-4);
        let p = parse_coordinates("4.3528E, 50.8466N").unwrap();
        assert!((p.lat - 50.8466).abs() < 1e-9);
        assert!(parse_coordinates("geo:50.8466,4.3528?z=15").is_some());
        assert_eq!(parse_coordinates("geo:///50.8466,4.3528?z=15"), parse_coordinates("geo:50.8466,4.3528"));
        assert!(parse_coordinates("geo:0,0?q=50.8,4.3(Gent)").is_some());
        assert!(parse_coordinates("hello").is_none());
        assert!(parse_coordinates("12 34").is_some());
        assert_eq!(geo_uri_query("geo:0,0?q=Grand+Place").as_deref(), Some("Grand Place"));
        assert_eq!(geo_uri_label("geo:50.8,4.3?q=50.8,4.3(Gent%20Sint-Pieters)").as_deref(), Some("Gent Sint-Pieters"));
        assert_eq!(percent_decode("100%", true), "100%");
    }

    #[test]
    fn distances() {
        let d = distance(LatLon::new(50.0, 4.0), LatLon::new(51.0, 4.0));
        assert!((d - 111_195.0).abs() < 100.0);
        assert!((bearing(LatLon::new(50.0, 4.0), LatLon::new(51.0, 4.0))).abs() < 1e-6);
    }
}
