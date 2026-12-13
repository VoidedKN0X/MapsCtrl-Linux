// SPDX-License-Identifier: GPL-3.0-only
//! Street names for turn instructions ("turn left onto Rue Grimaldi"), StreetNames.kt and MapWayNames.kt.
//!
//! BRouter's routing data has no names, so for each turn MapsCtrl first looks at the way tags BRouter
//! reports for the stretch after the turn, and otherwise finds the named road the route follows a little
//! after the turn point in the downloaded Mapsforge maps.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use crate::geo::{self, LatLon};
use crate::routing::{Route, TurnHint, TurnKind};

/// A road from the map data with its name and/or number.
#[derive(Clone, Debug)]
pub struct NamedWay {
    pub name: Option<String>,
    pub r#ref: Option<String>,
    pub highway: Option<String>,
    pub points: Vec<LatLon>,
    pub roundabout: bool,
}

pub trait WayNameSource {
    fn ways_near(&mut self, p: LatLon, radius_m: f64) -> Vec<NamedWay>;
}

pub const MAX_DISTANCE_M: f64 = 18.0;
pub const MAX_ANGLE_DEG: f64 = 35.0;
const SAMPLE_OFFSETS: [f64; 2] = [12.0, 30.0];

pub fn wants_street(kind: TurnKind) -> bool {
    !matches!(kind, TurnKind::Arrive | TurnKind::Beeline | TurnKind::OffRoute | TurnKind::UTurn | TurnKind::UTurnLeft | TurnKind::UTurnRight)
}

const IGNORED_HIGHWAYS: [&str; 8] = ["steps", "proposed", "construction", "platform", "elevator", "corridor", "bus_stop", "raceway"];

fn clean(s: Option<&str>) -> Option<String> {
    let t = s?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!t.is_empty() && t.chars().count() <= 80).then_some(t)
}

/// The name from OSM-style tags: name, else ref. BRouter writes spaces in values as "_".
pub fn from_tags(tags: &BTreeMap<String, String>) -> Option<String> {
    clean(tags.get("name").map(|s| s.replace('_', " ")).as_deref()).or_else(|| clean(tags.get("ref").map(|s| s.replace('_', " ")).as_deref()))
}

pub fn label(name: Option<&str>, r#ref: Option<&str>) -> Option<String> {
    clean(name).or_else(|| clean(r#ref))
}

fn is_roundabout(tags: &BTreeMap<String, String>) -> bool {
    matches!(tags.get("junction").map(|s| s.as_str()), Some("roundabout") | Some("circular"))
}

/// The route with a street on every turn where one was found.
pub fn annotate(mut route: Route, mut source: Option<&mut dyn WayNameSource>) -> Route {
    if route.hints.is_empty() || route.points.len() < 2 {
        return route;
    }
    let hints = route.hints.clone();
    for (i, h) in hints.iter().enumerate() {
        if !wants_street(h.kind) || h.street.is_some() {
            continue;
        }
        let next = hints.get(i + 1).map(|n| n.index).unwrap_or(route.points.len() - 1);
        let s = street_for(&route, h, next, match source.as_mut() { Some(x) => Some(&mut **x), None => None });
        route.hints[i].street = s;
    }
    route
}

/// The street you turn onto at `hint`; `next_index` is where the next instruction is.
pub fn street_for(route: &Route, hint: &TurnHint, next_index: usize, source: Option<&mut dyn WayNameSource>) -> Option<String> {
    let start = outgoing_index(route, hint);
    if let Some(s) = route.section_at(start) {
        if !is_roundabout(&s.way_tags) {
            if let Some(n) = from_tags(&s.way_tags) {
                return Some(n);
            }
        }
    }
    let source = source?;
    let cum = &route.cumulative;
    let limit = cum[next_index.clamp(start, route.points.len() - 1)] - 3.0;
    let mut votes: Vec<(String, f64)> = vec![];
    for offset in SAMPLE_OFFSETS {
        let along = (cum[start] + offset).min(limit);
        if along < cum[start] {
            break;
        }
        if let Some((p, bearing)) = point_at(route, along) {
            if let Some((label, dist)) = best(&source.ways_near(p, 60.0), p, bearing) {
                match votes.iter_mut().find(|(l, _)| *l == label) {
                    Some(v) => v.1 += 1.0 / (1.0 + dist),
                    None => votes.push((label, 1.0 / (1.0 + dist))),
                }
            }
        }
        if along >= limit {
            break;
        }
    }
    votes.into_iter().fold(None::<(String, f64)>, |acc, v| match acc {
        Some(a) if a.1 >= v.1 => Some(a),
        _ => Some(v),
    }).map(|v| v.0)
}

/// For a roundabout, the first point after it; otherwise the turn point.
pub fn outgoing_index(route: &Route, hint: &TurnHint) -> usize {
    if hint.kind != TurnKind::Roundabout && hint.kind != TurnKind::RoundaboutLeft {
        return hint.index;
    }
    let mut i = hint.index;
    while i < route.points.len() - 1 {
        let Some(s) = route.section_at(i) else { break };
        if !is_roundabout(&s.way_tags) {
            break;
        }
        i = s.end.max(i + 1);
    }
    i.min(route.points.len() - 1)
}

fn point_at(route: &Route, along: f64) -> Option<(LatLon, f64)> {
    let (cum, pts) = (&route.cumulative, &route.points);
    let mut i = 0;
    while i < pts.len() - 2 && cum[i + 1] < along {
        i += 1;
    }
    let (a, b) = (pts[i], pts[i + 1]);
    let seg = cum[i + 1] - cum[i];
    if seg <= 0.01 {
        return None;
    }
    let f = ((along - cum[i]) / seg).clamp(0.0, 1.0);
    Some((LatLon::new(a.lat + (b.lat - a.lat) * f, a.lon + (b.lon - a.lon) * f), geo::bearing(a, b)))
}

/// The best road for `p` heading `bearing`: its label and distance.
pub fn best(ways: &[NamedWay], p: LatLon, bearing: f64) -> Option<(String, f64)> {
    let mut best: Option<(String, f64, f64)> = None;
    for w in ways {
        if w.roundabout || w.highway.as_deref().is_some_and(|h| IGNORED_HIGHWAYS.contains(&h)) || w.points.len() < 2 {
            continue;
        }
        let Some(label) = label(w.name.as_deref(), w.r#ref.as_deref()) else { continue };
        for j in 0..w.points.len() - 1 {
            let (a, b) = (w.points[j], w.points[j + 1]);
            if a == b {
                continue;
            }
            let pr = geo::project(p, a, b);
            if pr.distance > MAX_DISTANCE_M {
                continue;
            }
            let d = geo::angle_diff(geo::bearing(a, b), bearing);
            let diff = d.min(180.0 - d);
            if diff > MAX_ANGLE_DEG {
                continue;
            }
            let score = pr.distance + diff * 0.25;
            if best.as_ref().is_none_or(|b| score < b.1) {
                best = Some((label.clone(), score, pr.distance));
            }
        }
    }
    best.map(|b| (b.0, b.2))
}

/// Road names from the downloaded Mapsforge maps: the named ways of the zoom-16 tiles around a point,
/// in the phone's language when the map has it, with a few tiles kept in memory.
pub struct MapWayNames {
    maps: Option<mapsforge::MultiMap>,
    cache: HashMap<(u32, u32), Vec<NamedWay>>,
    order: Vec<(u32, u32)>,
}

const ZOOM: u8 = 16;

impl MapWayNames {
    pub fn open(files: &[PathBuf]) -> Self {
        let lang = crate::i18n::language();
        let maps: Vec<mapsforge::MapFile> = files.iter().filter_map(|f| mapsforge::MapFile::open(f, Some(lang)).ok()).collect();
        Self { maps: (!maps.is_empty()).then(|| mapsforge::MultiMap::new(maps)), cache: HashMap::new(), order: vec![] }
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_none()
    }

    fn tile(&mut self, x: u32, y: u32) -> Vec<NamedWay> {
        if let Some(v) = self.cache.get(&(x, y)) {
            return v.clone();
        }
        let Some(maps) = &self.maps else { return vec![] };
        let data = maps.read_named_items(x, y, ZOOM).unwrap_or_default();
        let ways: Vec<NamedWay> = data
            .ways
            .into_iter()
            .filter_map(|w| {
                let (mut name, mut r, mut highway, mut roundabout) = (None, None, None, false);
                for tag in &w.tags {
                    match tag.key.as_str() {
                        "name" => name = Some(tag.value.clone()),
                        "ref" => r = Some(tag.value.clone()),
                        "highway" => highway = Some(tag.value.clone()),
                        "junction" => roundabout = tag.value == "roundabout" || tag.value == "circular",
                        _ => {}
                    }
                }
                if highway.is_none() || (name.is_none() && r.is_none()) {
                    return None;
                }
                let line = w.rings.first()?.iter().map(|&(lat, lon)| LatLon::new(lat, lon)).collect();
                Some(NamedWay { name, r#ref: r, highway, points: line, roundabout })
            })
            .collect();
        self.cache.insert((x, y), ways.clone());
        self.order.push((x, y));
        if self.order.len() > 48 {
            let old = self.order.remove(0);
            self.cache.remove(&old);
        }
        ways
    }
}

impl WayNameSource for MapWayNames {
    fn ways_near(&mut self, p: LatLon, radius_m: f64) -> Vec<NamedWay> {
        if self.maps.is_none() {
            return vec![];
        }
        let dlat = radius_m / 111_320.0;
        let dlon = radius_m / (111_320.0 * p.lat.to_radians().cos().max(0.01));
        let x0 = mapsforge::mercator::lon_to_tile_x(p.lon - dlon, ZOOM);
        let x1 = mapsforge::mercator::lon_to_tile_x(p.lon + dlon, ZOOM);
        let y0 = mapsforge::mercator::lat_to_tile_y((p.lat + dlat).min(85.0), ZOOM);
        let y1 = mapsforge::mercator::lat_to_tile_y((p.lat - dlat).max(-85.0), ZOOM);
        let mut out = vec![];
        for x in x0..=x1 {
            for y in y0..=y1 {
                out.extend(self.tile(x, y));
            }
        }
        out
    }
}
