// SPDX-License-Identifier: GPL-3.0-only
//! Following your position along a route (NavigationTracker.kt), the over-speed alert (OverSpeed.kt),
//! stops on the way (Stops.kt) and trip statistics (TripStats.kt). Pure logic.

use std::collections::HashMap;

use crate::geo::{self, LatLon};
use crate::routing::maxspeed::{self, SpeedLimit};
use crate::routing::{Route, TravelMode, TurnHint, TurnKind};

/// Where you are on the route right now.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Progress {
    pub snapped: LatLon,
    pub index: usize,
    pub distance_from_route: f64,
    pub distance_left: f64,
    pub time_left_s: f64,
    pub next_hint: Option<TurnHint>,
    pub distance_to_next: f64,
    pub following_hint: Option<TurnHint>,
    pub gap_to_following: f64,
    pub off_route: bool,
    pub arrived: bool,
    pub speed_limit: Option<SpeedLimit>,
    /// Metres to the next speed camera when one is close.
    pub camera_ahead: Option<f64>,
}

/// Something the voice should say now.
pub struct Announcement {
    pub hint: TurnHint,
    pub distance: f64,
    pub following: Option<TurnHint>,
    pub gap: f64,
}

pub struct Tracker {
    pub route: Route,
    pub hints: Vec<TurnHint>,
    pub cameras: Vec<f64>,
    last_index: usize,
    off_count: u32,
    spoken: HashMap<usize, i32>,
    off_route_limit: f64,
    stages: [f64; 3],
}

impl Tracker {
    pub fn new(route: Route, extra_cameras: &[LatLon]) -> Self {
        let points = &route.points;
        let cum = &route.cumulative;
        let mut hints: Vec<TurnHint> = route.hints.iter().filter(|h| h.kind != TurnKind::Beeline || h.index > 0).cloned().collect();
        hints.push(TurnHint { index: points.len().saturating_sub(1), kind: TurnKind::Arrive, exit: 0, angle: 0, street: None });
        let mut cameras: Vec<f64> = route
            .sections
            .iter()
            .filter(|s| s.node_tags.get("highway").map(|h| h == "speed_camera").unwrap_or(false))
            .map(|s| cum[s.end.min(cum.len().saturating_sub(1))])
            .collect();
        for &c in extra_cameras {
            let (mut best, mut along) = (f64::MAX, 0.0);
            for i in 0..points.len().saturating_sub(1) {
                let p = geo::project(c, points[i], points[i + 1]);
                if p.distance < best {
                    best = p.distance;
                    along = cum[i] + (cum[i + 1] - cum[i]) * p.fraction;
                }
            }
            if best < 25.0 {
                cameras.push(along);
            }
        }
        cameras.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cameras.dedup();
        let (off_route_limit, stages) = match route.mode {
            TravelMode::Car => (45.0, [1500.0, 400.0, 70.0]),
            TravelMode::Moped => (35.0, [600.0, 150.0, 35.0]),
            TravelMode::Bike => (35.0, [400.0, 120.0, 30.0]),
            TravelMode::Foot => (30.0, [200.0, 60.0, 15.0]),
        };
        Self { route, hints, cameras, last_index: 0, off_count: 0, spoken: HashMap::new(), off_route_limit, stages }
    }

    fn camera_warn_distance(&self) -> f64 {
        match self.route.mode {
            TravelMode::Car => 500.0,
            TravelMode::Moped => 250.0,
            _ => 150.0,
        }
    }

    fn nearest(&self, p: LatLon, from: usize, to: usize) -> (usize, geo::Projection) {
        let pts = &self.route.points;
        let mut best_i = from;
        let mut best: Option<geo::Projection> = None;
        for i in from..=to {
            let pr = geo::project(p, pts[i], pts[i + 1]);
            if best.as_ref().is_none_or(|b| pr.distance < b.distance) {
                best = Some(pr);
                best_i = i;
            }
        }
        (best_i, best.unwrap())
    }

    pub fn update(&mut self, pos: LatLon, accuracy: f32) -> Progress {
        let pts = &self.route.points;
        if pts.len() < 2 {
            return Progress { snapped: pos, index: 0, distance_from_route: 0.0, distance_left: 0.0, time_left_s: 0.0, next_hint: None, distance_to_next: 0.0, following_hint: None, gap_to_following: 0.0, off_route: false, arrived: true, speed_limit: None, camera_ahead: None };
        }
        let n2 = pts.len() - 2;
        let (mut idx, mut proj) = self.nearest(pos, self.last_index.saturating_sub(3), (self.last_index + 80).min(n2));
        if proj.distance > self.off_route_limit {
            let (i2, p2) = self.nearest(pos, 0, n2);
            if p2.distance < proj.distance {
                idx = i2;
                proj = p2;
            }
        }
        self.last_index = idx;
        let cum = &self.route.cumulative;
        let total = *cum.last().unwrap();
        let along = cum[idx] + (cum[idx + 1] - cum[idx]) * proj.fraction;
        let distance_left = (total - along).max(0.0);
        let time_left = (self.route.time_at(pts.len() - 1, 0.0) - self.route.time_at(idx, proj.fraction)).max(0.0);
        let tolerance = self.off_route_limit + accuracy.clamp(0.0, 50.0) as f64;
        self.off_count = if proj.distance > tolerance { self.off_count + 1 } else { 0 };
        let off_route = self.off_count >= 3;
        let next_pos = self.hints.iter().position(|h| cum[h.index] > along + 1.0 || h.kind == TurnKind::Arrive);
        let next = next_pos.and_then(|i| self.hints.get(i)).cloned();
        let following = next_pos.and_then(|i| self.hints.get(i + 1)).cloned();
        let to_next = next.as_ref().map(|h| cum[h.index] - along).unwrap_or(distance_left);
        let gap = match (&next, &following) {
            (Some(n), Some(f)) => cum[f.index] - cum[n.index],
            _ => f64::MAX,
        };
        let limit = self.route.section_at(idx).and_then(|s| maxspeed::for_way(&s.way_tags));
        let warn = self.camera_warn_distance();
        let camera = self.cameras.iter().find(|&&c| c > along - 5.0).map(|c| c - along).filter(|&d| d < warn);
        Progress {
            snapped: proj.point,
            index: idx,
            distance_from_route: proj.distance,
            distance_left,
            time_left_s: time_left,
            next_hint: next,
            distance_to_next: to_next.max(0.0),
            following_hint: following,
            gap_to_following: gap,
            off_route,
            arrived: distance_left < 20.0,
            speed_limit: limit,
            camera_ahead: camera.map(|c| c.max(0.0)),
        }
    }

    /// What to say for this position: each turn at most once per stage (far, near, now).
    pub fn announcement(&mut self, p: &Progress) -> Option<Announcement> {
        let hint = p.next_hint.clone()?;
        if p.off_route {
            return None;
        }
        let stage = if p.distance_to_next <= self.stages[2] {
            2
        } else if p.distance_to_next <= self.stages[1] {
            1
        } else if p.distance_to_next <= self.stages[0] {
            0
        } else {
            return None;
        };
        if stage == 0 && p.distance_to_next < self.stages[1] * 1.5 {
            return None;
        }
        let said = *self.spoken.get(&hint.index).unwrap_or(&-1);
        if stage <= said {
            return None;
        }
        self.spoken.insert(hint.index, stage);
        if hint.kind == TurnKind::Straight && stage < 2 {
            return None;
        }
        Some(Announcement { hint, distance: p.distance_to_next, following: p.following_hint.clone(), gap: p.gap_to_following })
    }
}

/// When to warn that you're going faster than allowed.
pub struct OverSpeed {
    margin: i32,
    needed: u32,
    repeat_ms: i64,
    over_count: u32,
    under_count: u32,
    armed: bool,
    last_warn: i64,
    pub over: bool,
}

pub const MOPED_KMH: i32 = 25;

impl OverSpeed {
    pub fn new(margin: i32) -> Self {
        Self { margin, needed: 3, repeat_ms: 30_000, over_count: 0, under_count: 0, armed: true, last_warn: i64::MIN / 2, over: false }
    }
    pub fn effective_limit(limit: Option<i32>, moped: bool) -> Option<i32> {
        if moped { Some(limit.unwrap_or(MOPED_KMH).min(MOPED_KMH)) } else { limit }
    }
    /// Feed one fix; true when a warning should be given now.
    pub fn update(&mut self, speed_kmh: Option<f32>, limit_kmh: Option<i32>, moped: bool, now_ms: i64) -> bool {
        let limit = Self::effective_limit(limit_kmh, moped);
        let (Some(speed), Some(limit)) = (speed_kmh, limit) else {
            self.over_count = 0;
            self.over = false;
            return false;
        };
        if speed > (limit + self.margin) as f32 {
            self.over_count += 1;
            self.under_count = 0;
        } else {
            self.over_count = 0;
            self.under_count += 1;
            if self.under_count >= 5 {
                self.armed = true;
            }
        }
        self.over = self.over_count >= self.needed;
        if self.over && self.armed && now_ms - self.last_warn >= self.repeat_ms {
            self.armed = false;
            self.last_warn = now_ms;
            return true;
        }
        false
    }
}

/// The distance from the route's start to each stop, searching on from the previous one.
pub fn stop_alongs(route: &Route, stops: &[LatLon]) -> Vec<f64> {
    let pts = &route.points;
    if pts.len() < 2 {
        return stops.iter().map(|_| 0.0).collect();
    }
    let cum = &route.cumulative;
    let mut from = 0;
    stops
        .iter()
        .map(|&s| {
            let (mut best, mut bi, mut bf) = (f64::MAX, from, 0.0);
            for i in from..pts.len() - 1 {
                let p = geo::project(s, pts[i], pts[i + 1]);
                if p.distance < best {
                    best = p.distance;
                    bi = i;
                    bf = p.fraction;
                }
            }
            from = bi;
            cum[bi] + (cum[bi + 1] - cum[bi]) * bf
        })
        .collect()
}

/// The stops not passed yet at `along`.
pub fn stops_remaining(alongs: &[f64], along: f64) -> Vec<usize> {
    (0..alongs.len()).filter(|&i| alongs[i] > along + 30.0).collect()
}

/// Statistics of a trip so far.
#[derive(Clone, Debug, Default)]
pub struct TripStats {
    pub started_at: i64,
    pub distance: f64,
    pub elapsed_ms: i64,
    pub moving_ms: i64,
    pub max_speed: f32,
    pub last: Option<LatLon>,
    pub last_time: i64,
}

impl TripStats {
    pub fn new(started_at: i64) -> Self {
        Self { started_at, ..Default::default() }
    }
    pub fn moving_average(&self) -> f64 {
        if self.moving_ms > 0 { self.distance / (self.moving_ms as f64 / 1000.0) } else { 0.0 }
    }
    pub fn add(&mut self, point: LatLon, accuracy: f32, speed: Option<f32>, time: i64) {
        self.elapsed_ms = (time - self.started_at).max(0);
        if accuracy > 40.0 {
            return;
        }
        let Some(prev) = self.last else {
            self.last = Some(point);
            self.last_time = time;
            return;
        };
        let step = geo::distance(prev, point);
        if step < 3.0 {
            return;
        }
        let dt = (time - self.last_time).max(0);
        let moving = dt > 0 && step / (dt as f64 / 1000.0) > 0.28;
        self.distance += step;
        if moving && dt < 60_000 {
            self.moving_ms += dt;
        }
        self.max_speed = self.max_speed.max(speed.unwrap_or(0.0));
        self.last = Some(point);
        self.last_time = time;
    }
}
