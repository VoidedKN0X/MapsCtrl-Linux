//! Waypoint matching: `MatchedWaypoint`, `WaypointMatcherImpl`, `OsmNodePairSet`.

use crate::util::{get_difference_from_direction, get_direction, lon_lat_to_meter_scales};
use std::collections::HashMap;

pub const WAYPOINT_TYPE_SHAPING: u8 = 1;
pub const WAYPOINT_TYPE_DIRECT: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pos {
    pub ilon: i32,
    pub ilat: i32,
}

impl Pos {
    pub fn new(ilon: i32, ilat: i32) -> Self {
        Pos { ilon, ilat }
    }
    pub fn id(&self) -> i64 {
        crate::graph::pos_id(self.ilon, self.ilat)
    }
}

#[derive(Clone, Debug)]
pub struct WayNearest {
    pub crosspoint: Pos,
    pub node1: Pos,
    pub node2: Pos,
    pub radius: f64,
    pub direction_diff: f64,
}

#[derive(Clone, Debug)]
pub struct MatchedWaypoint {
    pub node1: Option<Pos>,
    pub node2: Option<Pos>,
    pub crosspoint: Option<Pos>,
    pub waypoint: Pos,
    pub name: String,
    pub radius: f64,
    pub wpttype: u8,
    pub index_in_track: i32,
    pub direction_to_next: f64,
    pub direction_diff: f64,
    pub way_nearest: Vec<WayNearest>,
    pub has_update: bool,
}

impl MatchedWaypoint {
    pub fn new(waypoint: Pos, name: &str, wpttype: u8) -> Self {
        MatchedWaypoint {
            node1: None,
            node2: None,
            crosspoint: None,
            waypoint,
            name: name.to_string(),
            radius: 0.0,
            wpttype,
            index_in_track: 0,
            direction_to_next: -1.0,
            direction_diff: 361.0,
            way_nearest: Vec::new(),
            has_update: false,
        }
    }
}

/// `OsmNodePairSet`
pub struct NodePairSet {
    n1a: Vec<i64>,
    n2a: Vec<i64>,
    max_temp_nodes: usize,
    npairs: usize,
    freezecount: i32,
    map: Option<HashMap<i64, Vec<i64>>>,
}

impl NodePairSet {
    pub fn new(max_temp: usize) -> Self {
        NodePairSet { n1a: Vec::new(), n2a: Vec::new(), max_temp_nodes: max_temp, npairs: 0, freezecount: 0, map: None }
    }
    pub fn add_temp_pair(&mut self, n1: i64, n2: i64) {
        if self.n1a.len() < self.max_temp_nodes {
            self.n1a.push(n1);
            self.n2a.push(n2);
        }
    }
    pub fn freeze_temp_pairs(&mut self) {
        self.freezecount += 1;
        let a = std::mem::take(&mut self.n1a);
        let b = std::mem::take(&mut self.n2a);
        for (x, y) in a.into_iter().zip(b) {
            self.add_pair(x, y);
        }
    }
    pub fn clear_temp_pairs(&mut self) {
        self.n1a.clear();
        self.n2a.clear();
    }
    fn add_pair(&mut self, n1: i64, n2: i64) {
        let map = self.map.get_or_insert_with(HashMap::new);
        self.npairs += 1;
        let list = map.entry(n1).or_default();
        if !list.contains(&n2) {
            list.push(n2);
        }
    }
    pub fn size(&self) -> usize {
        self.npairs
    }
    pub fn freeze_count(&self) -> i32 {
        self.freezecount
    }
    pub fn has_pair(&self, n1: i64, n2: i64) -> bool {
        match &self.map {
            None => false,
            Some(m) => m.get(&n1).is_some_and(|l| l.contains(&n2)) || m.get(&n2).is_some_and(|l| l.contains(&n1)),
        }
    }
    pub fn snapshot(&self) -> NodePairSet {
        NodePairSet { n1a: Vec::new(), n2a: Vec::new(), max_temp_nodes: 0, npairs: self.npairs, freezecount: self.freezecount, map: self.map.clone() }
    }
}

const MAX_POINTS: usize = 5;

/// `WaypointMatcherImpl`
pub struct WaypointMatcher {
    pub waypoints: Vec<MatchedWaypoint>,
    island_pairs: NodePairSet,
    lon_start: i32,
    lat_start: i32,
    lon_target: i32,
    lat_target: i32,
    any_update: bool,
    lon_last: i32,
    lat_last: i32,
    use_as_start_way: bool,
    max_distance: f64,
    pub use_dynamic_range: bool,
}

impl WaypointMatcher {
    pub fn new(mut waypoints: Vec<MatchedWaypoint>, max_distance: f64, island_pairs: NodePairSet) -> Self {
        let mut md = max_distance;
        let mut use_dynamic_range = false;
        if md < 0.0 {
            md = -md;
            use_dynamic_range = true;
        }
        let n = waypoints.len();
        for i in 0..n {
            waypoints[i].radius = md;
            if i > 0 && waypoints[i].direction_to_next == -1.0 {
                let (a, b) = (waypoints[i - 1].waypoint, waypoints[i].waypoint);
                waypoints[i - 1].direction_to_next = get_direction(a.ilon, a.ilat, b.ilon, b.ilat);
            }
        }
        if n >= 2 {
            let (a, b) = (waypoints[n - 1].waypoint, waypoints[n - 2].waypoint);
            waypoints[n - 1].direction_to_next = get_direction(a.ilon, a.ilat, b.ilon, b.ilat);
        } else if n == 1 {
            waypoints[0].direction_to_next = -1.0;
        }
        WaypointMatcher {
            waypoints,
            island_pairs,
            lon_start: 0,
            lat_start: 0,
            lon_target: 0,
            lat_target: 0,
            any_update: false,
            lon_last: 0,
            lat_last: 0,
            use_as_start_way: true,
            max_distance: md,
            use_dynamic_range,
        }
    }

    fn check_segment(&mut self, lon1: i32, lat1: i32, lon2: i32, lat2: i32) {
        let s = lon_lat_to_meter_scales(lat1.wrapping_add(lat2) >> 1);
        let (dlon2m, dlat2m) = (s[0], s[1]);
        let dx = (lon2 - lon1) as f64 * dlon2m;
        let dy = (lat2 - lat1) as f64 * dlat2m;
        let d = (dy * dy + dx * dx).sqrt();
        if d == 0.0 {
            return;
        }
        for i in 0..self.waypoints.len() {
            if !self.use_as_start_way && i == 0 {
                continue;
            }
            if self.waypoints[i].wpttype == WAYPOINT_TYPE_DIRECT && (i == 0 || self.waypoints[i - 1].wpttype == WAYPOINT_TYPE_DIRECT) {
                let mwp = &mut self.waypoints[i];
                if mwp.crosspoint.is_none() {
                    mwp.crosspoint = Some(mwp.waypoint);
                    mwp.has_update = true;
                    self.any_update = true;
                }
                continue;
            }
            let mwp = &mut self.waypoints[i];
            let wp = mwp.waypoint;
            let x1 = (lon1 - wp.ilon) as f64 * dlon2m;
            let y1 = (lat1 - wp.ilat) as f64 * dlat2m;
            let x2 = (lon2 - wp.ilon) as f64 * dlon2m;
            let y2 = (lat2 - wp.ilat) as f64 * dlat2m;
            let r12 = x1 * x1 + y1 * y1;
            let r22 = x2 * x2 + y2 * y2;
            let mut radius = (if r12 < r22 { y1 * dx - x1 * dy } else { y2 * dx - x2 * dy }).abs() / d;
            if radius <= mwp.radius {
                let mut s1 = x1 * dx + y1 * dy;
                let mut s2 = x2 * dx + y2 * dy;
                if s1 < 0.0 {
                    s1 = -s1;
                    s2 = -s2;
                }
                if s2 > 0.0 {
                    radius = (if s1 < s2 { r12 } else { r22 }).sqrt();
                    if radius > mwp.radius {
                        continue;
                    }
                }
                mwp.radius = radius;
                mwp.has_update = true;
                self.any_update = true;
                let cp = if s2 < 0.0 {
                    let wayfraction = -s2 / (d * d);
                    let xm = x2 - wayfraction * dx;
                    let ym = y2 - wayfraction * dy;
                    Pos::new((xm / dlon2m + wp.ilon as f64) as i32, (ym / dlat2m + wp.ilat as f64) as i32)
                } else if s1 > s2 {
                    Pos::new(lon2, lat2)
                } else {
                    Pos::new(lon1, lat1)
                };
                mwp.crosspoint = Some(cp);
            }
        }
    }

    pub fn start(&mut self, ilon_start: i32, ilat_start: i32, ilon_target: i32, ilat_target: i32, use_as_start_way: bool) -> bool {
        if self.island_pairs.size() > 0 {
            let n1 = crate::graph::pos_id(ilon_start, ilat_start);
            let n2 = crate::graph::pos_id(ilon_target, ilat_target);
            if self.island_pairs.has_pair(n1, n2) {
                return false;
            }
        }
        self.lon_last = ilon_start;
        self.lon_start = ilon_start;
        self.lat_last = ilat_start;
        self.lat_start = ilat_start;
        self.lon_target = ilon_target;
        self.lat_target = ilat_target;
        self.any_update = false;
        self.use_as_start_way = use_as_start_way;
        true
    }

    pub fn transfer_node(&mut self, ilon: i32, ilat: i32) {
        self.check_segment(self.lon_last, self.lat_last, ilon, ilat);
        self.lon_last = ilon;
        self.lat_last = ilat;
    }

    pub fn end(&mut self) {
        self.check_segment(self.lon_last, self.lat_last, self.lon_target, self.lat_target);
        if !self.any_update {
            return;
        }
        let (ls, las, lt, lat) = (self.lon_start, self.lat_start, self.lon_target, self.lat_target);
        for mwp in self.waypoints.iter_mut() {
            if !mwp.has_update {
                continue;
            }
            let cp = mwp.crosspoint.unwrap_or_default();
            let angle = get_direction(ls, las, lt, lat);
            let diff = get_difference_from_direction(mwp.direction_to_next, angle);
            mwp.has_update = false;
            update_way_list(&mut mwp.way_nearest, WayNearest { crosspoint: cp, node1: Pos::new(ls, las), node2: Pos::new(lt, lat), radius: mwp.radius, direction_diff: diff });
            let angle = get_direction(lt, lat, ls, las);
            let diff = get_difference_from_direction(mwp.direction_to_next, angle);
            update_way_list(&mut mwp.way_nearest, WayNearest { crosspoint: cp, node1: Pos::new(lt, lat), node2: Pos::new(ls, las), radius: mwp.radius, direction_diff: diff });
            let way = mwp.way_nearest[0].clone();
            mwp.crosspoint = Some(way.crosspoint);
            mwp.node1 = Some(way.node1);
            mwp.node2 = Some(way.node2);
            mwp.direction_diff = way.direction_diff;
            mwp.radius = way.radius;
        }
    }

    pub fn has_match(&self, lon: i32, lat: i32) -> bool {
        self.waypoints
            .iter()
            .any(|m| m.waypoint.ilon == lon && m.waypoint.ilat == lat && (m.radius < self.max_distance || m.crosspoint.is_some()))
    }
}

fn update_way_list(ways: &mut Vec<WayNearest>, mw: WayNearest) {
    ways.push(mw);
    // Collections.sort is stable, like sort_by
    ways.sort_by(|a, b| {
        let c = java_double_compare(a.radius, b.radius);
        if c != std::cmp::Ordering::Equal { c } else { java_double_compare(a.direction_diff, b.direction_diff) }
    });
    if ways.len() > MAX_POINTS {
        ways.remove(MAX_POINTS);
    }
}

fn java_double_compare(a: f64, b: f64) -> std::cmp::Ordering {
    a.total_cmp(&b)
}
