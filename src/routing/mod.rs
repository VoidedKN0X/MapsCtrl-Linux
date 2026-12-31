// SPDX-License-Identifier: GPL-3.0-only
//! Routes, turn instructions and speed limits (routing/*.kt).

pub mod instructions;
pub mod maxspeed;
pub mod router;
pub mod street_names;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::geo::{self, LatLon};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default, Hash)]
pub enum TravelMode {
    #[default]
    #[serde(rename = "CAR")]
    Car,
    #[serde(rename = "MOPED")]
    Moped,
    #[serde(rename = "BIKE")]
    Bike,
    #[serde(rename = "FOOT")]
    Foot,
}

impl TravelMode {
    pub const ALL: [TravelMode; 4] = [TravelMode::Car, TravelMode::Moped, TravelMode::Bike, TravelMode::Foot];
    /// The BRouter profile bundled with the app.
    pub fn profile(self) -> &'static str {
        match self {
            TravelMode::Car => "car-vario",
            TravelMode::Moped => "moped",
            TravelMode::Bike => "trekking",
            TravelMode::Foot => "hiking-mountain",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            TravelMode::Car => "CAR",
            TravelMode::Moped => "MOPED",
            TravelMode::Bike => "BIKE",
            TravelMode::Foot => "FOOT",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            TravelMode::Car => crate::i18n::t("Car"),
            TravelMode::Moped => crate::i18n::t("Moped"),
            TravelMode::Bike => crate::i18n::t("Bike"),
            TravelMode::Foot => crate::i18n::t("Foot"),
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            TravelMode::Car => "mapsctrl-car-symbolic",
            TravelMode::Moped => "mapsctrl-moped-symbolic",
            TravelMode::Bike => "mapsctrl-bike-symbolic",
            TravelMode::Foot => "mapsctrl-walk-symbolic",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Units {
    #[default]
    #[serde(rename = "METRIC")]
    Metric,
    #[serde(rename = "IMPERIAL")]
    Imperial,
}

/// What a turn instruction tells you to do (BRouter's voice hint commands).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnKind {
    Straight,
    Left,
    SlightLeft,
    SharpLeft,
    Right,
    SlightRight,
    SharpRight,
    KeepLeft,
    KeepRight,
    UTurnLeft,
    UTurnRight,
    UTurn,
    OffRoute,
    Roundabout,
    RoundaboutLeft,
    Beeline,
    ExitLeft,
    ExitRight,
    Arrive,
}

impl TurnKind {
    /// BRouter's JSON command numbers.
    pub fn from_json(cmd: i32) -> Self {
        use TurnKind::*;
        match cmd {
            1 => Straight,
            2 => Left,
            3 => SlightLeft,
            4 => SharpLeft,
            5 => Right,
            6 => SlightRight,
            7 => SharpRight,
            8 => KeepLeft,
            9 => KeepRight,
            10 => UTurnLeft,
            11 => UTurnRight,
            12 => OffRoute,
            13 => Roundabout,
            14 => RoundaboutLeft,
            15 => UTurn,
            16 => Beeline,
            17 => ExitLeft,
            18 => ExitRight,
            _ => Straight,
        }
    }
    pub fn icon(self) -> &'static str {
        use TurnKind::*;
        match self {
            Straight | Beeline | OffRoute => "mapsctrl-straight-symbolic",
            Left => "mapsctrl-turn-left-symbolic",
            SlightLeft => "mapsctrl-turn-slight-left-symbolic",
            SharpLeft => "mapsctrl-turn-sharp-left-symbolic",
            Right => "mapsctrl-turn-right-symbolic",
            SlightRight => "mapsctrl-turn-slight-right-symbolic",
            SharpRight => "mapsctrl-turn-sharp-right-symbolic",
            KeepLeft => "mapsctrl-fork-left-symbolic",
            KeepRight => "mapsctrl-fork-right-symbolic",
            UTurnLeft | UTurn => "mapsctrl-u-turn-left-symbolic",
            UTurnRight => "mapsctrl-u-turn-right-symbolic",
            Roundabout => "mapsctrl-roundabout-right-symbolic",
            RoundaboutLeft => "mapsctrl-roundabout-left-symbolic",
            ExitLeft => "mapsctrl-ramp-left-symbolic",
            ExitRight => "mapsctrl-ramp-right-symbolic",
            Arrive => "mapsctrl-flag-symbolic",
        }
    }
}

/// One turn instruction at `index` in the route's points.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnHint {
    pub index: usize,
    pub kind: TurnKind,
    pub exit: i32,
    pub angle: i32,
    pub street: Option<String>,
}

/// A stretch of road with the same OSM tags, from `start` to `end` in the route's points.
#[derive(Clone, Debug, PartialEq)]
pub struct WaySection {
    pub start: usize,
    pub end: usize,
    pub way_tags: BTreeMap<String, String>,
    pub node_tags: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct Route {
    pub mode: TravelMode,
    pub points: Vec<LatLon>,
    /// Seconds from the start to each point, or empty.
    pub times: Vec<f32>,
    pub distance_m: f64,
    pub duration_s: f64,
    pub hints: Vec<TurnHint>,
    pub sections: Vec<WaySection>,
    /// Height of each point, or empty.
    pub elevations: Vec<f32>,
    /// Distance from the start to each point.
    pub cumulative: Vec<f64>,
    /// Tells routes apart cheaply (a new one per computed route).
    pub id: u64,
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Route {
    #[allow(clippy::too_many_arguments)]
    pub fn new(mode: TravelMode, points: Vec<LatLon>, times: Vec<f32>, distance_m: f64, duration_s: f64, hints: Vec<TurnHint>, sections: Vec<WaySection>, elevations: Vec<f32>) -> Self {
        let mut cumulative = vec![0.0; points.len()];
        for i in 1..points.len() {
            cumulative[i] = cumulative[i - 1] + geo::distance(points[i - 1], points[i]);
        }
        Self { mode, points, times, distance_m, duration_s, hints, sections, elevations, cumulative, id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
    }

    /// Seconds from the start at a fractional position (falls back to the average speed).
    pub fn time_at(&self, index: usize, fraction: f64) -> f64 {
        if self.times.len() == self.points.len() && index < self.times.len() {
            let t0 = self.times[index] as f64;
            let t1 = *self.times.get(index + 1).unwrap_or(&self.times[index]) as f64;
            return t0 + (t1 - t0) * fraction;
        }
        let total = self.cumulative.last().copied().unwrap_or(0.0);
        if total <= 0.0 || index >= self.cumulative.len() {
            return 0.0;
        }
        let d = self.cumulative[index] + if index + 1 < self.points.len() { (self.cumulative[index + 1] - self.cumulative[index]) * fraction } else { 0.0 };
        self.duration_s * d / total
    }

    /// The way section containing point `index`.
    pub fn section_at(&self, index: usize) -> Option<&WaySection> {
        self.sections.iter().find(|s| index >= s.start && index < s.end).or_else(|| self.sections.iter().rev().find(|s| index >= s.start))
    }

    pub fn elevation_profile(&self) -> Option<geo::ElevationProfile> {
        if self.elevations.len() != self.points.len() {
            return None;
        }
        let h: Vec<Option<f32>> = self.elevations.iter().map(|&e| Some(e)).collect();
        geo::ElevationProfile::of(&self.points, &h)
    }
}

/// Something a route can avoid, where the travel mode's profile has a switch for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Avoid {
    Tolls,
    Motorways,
    Unpaved,
    Ferries,
}

impl Avoid {
    pub fn label(self) -> &'static str {
        match self {
            Avoid::Tolls => crate::i18n::t("Avoid toll roads"),
            Avoid::Motorways => crate::i18n::t("Avoid motorways"),
            Avoid::Unpaved => crate::i18n::t("Avoid unpaved roads"),
            Avoid::Ferries => crate::i18n::t("Avoid ferries"),
        }
    }

    /// What it is, for a list of them after "Avoiding".
    pub fn name(self) -> &'static str {
        match self {
            Avoid::Tolls => crate::i18n::t("toll roads"),
            Avoid::Motorways => crate::i18n::t("motorways"),
            Avoid::Unpaved => crate::i18n::t("unpaved roads"),
            Avoid::Ferries => crate::i18n::t("ferries"),
        }
    }
}

pub fn supported_avoid(mode: TravelMode) -> Vec<Avoid> {
    match mode {
        TravelMode::Car => vec![Avoid::Tolls, Avoid::Motorways, Avoid::Unpaved],
        TravelMode::Moped => vec![Avoid::Unpaved, Avoid::Ferries],
        TravelMode::Bike | TravelMode::Foot => vec![Avoid::Ferries],
    }
}

/// The profile parameters for `avoid` in `mode` (only switches the profile declares).
pub fn profile_params(mode: TravelMode, avoid: &[Avoid]) -> Vec<(String, String)> {
    let flag = |b: bool| if b { "1".to_string() } else { "0".to_string() };
    let has = |a: Avoid| avoid.contains(&a);
    match mode {
        TravelMode::Car => vec![
            ("avoid_toll".into(), flag(has(Avoid::Tolls))),
            ("avoid_motorways".into(), flag(has(Avoid::Motorways))),
            ("avoid_unpaved".into(), flag(has(Avoid::Unpaved))),
        ],
        TravelMode::Moped => vec![("avoid_unpaved".into(), flag(has(Avoid::Unpaved))), ("avoid_ferries".into(), flag(has(Avoid::Ferries)))],
        TravelMode::Bike | TravelMode::Foot => vec![("allow_ferries".into(), flag(!has(Avoid::Ferries)))],
    }
}

/// The choices that apply to `mode`.
pub fn active_avoid(mode: TravelMode, avoid: &[Avoid]) -> Vec<Avoid> {
    supported_avoid(mode).into_iter().filter(|a| avoid.contains(a)).collect()
}

/// "highway=primary maxspeed=50" -> map. BRouter writes spaces inside values as "_" already.
pub fn parse_tags(s: &str) -> BTreeMap<String, String> {
    s.split_whitespace()
        .filter_map(|kv| {
            let i = kv.find('=')?;
            (i > 0).then(|| (kv[..i].to_string(), kv[i + 1..].to_string()))
        })
        .collect()
}
