// SPDX-License-Identifier: GPL-3.0-only
//! Public transport journeys from Transitous, the MOTIS 2 API (Motis.kt, Transit.kt, TransitPlanner.kt).
//! api.transitous.org is contacted only when you pick Transit, and gets the two points and the time.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use crate::bus::{emit, Topic};
use crate::geo::LatLon;

pub const BASE_URL: &str = "https://api.transitous.org";
pub const PLAN_PATH: &str = "/api/v6/plan";
const MAX_ITINERARIES: usize = 12;
const MAX_LEGS: usize = 40;
const MAX_POINTS_PER_LEG: usize = 20_000;
const MAX_INTERMEDIATE: usize = 500;
const MAX_BYTES: usize = 3 * 1024 * 1024;

pub fn user_agent() -> String {
    format!("MapsCtrl/{} (+https://github.com/VoidedKN0X/MapsCtrl-Linux)", env!("CARGO_PKG_VERSION"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegKind {
    Walk,
    Bike,
    Car,
    Bus,
    Coach,
    Tram,
    Subway,
    Rail,
    Ferry,
    Airplane,
    Cable,
    Other,
}

impl LegKind {
    pub fn is_transit(self) -> bool {
        !matches!(self, LegKind::Walk | LegKind::Bike | LegKind::Car)
    }
    pub fn from_motis(m: Option<&str>) -> Self {
        match m.unwrap_or("") {
            "WALK" => Self::Walk,
            "BIKE" | "RENTAL" => Self::Bike,
            "CAR" | "CAR_PARKING" | "CAR_DROPOFF" | "ODM" | "RIDE_SHARING" => Self::Car,
            "BUS" | "FLEX" => Self::Bus,
            "COACH" => Self::Coach,
            "TRAM" => Self::Tram,
            "SUBWAY" | "METRO" => Self::Subway,
            "RAIL" | "HIGHSPEED_RAIL" | "LONG_DISTANCE" | "NIGHT_RAIL" | "REGIONAL_FAST_RAIL" | "REGIONAL_RAIL" | "SUBURBAN" => Self::Rail,
            "FERRY" => Self::Ferry,
            "AIRPLANE" => Self::Airplane,
            "FUNICULAR" | "AERIAL_LIFT" | "AREAL_LIFT" | "CABLE_CAR" => Self::Cable,
            _ => Self::Other,
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Walk => "mapsctrl-walk-symbolic",
            Self::Bike => "mapsctrl-bike-symbolic",
            Self::Car => "mapsctrl-car-symbolic",
            Self::Bus | Self::Coach => "mapsctrl-bus-symbolic",
            Self::Tram => "mapsctrl-tram-symbolic",
            Self::Subway => "mapsctrl-subway-symbolic",
            Self::Rail => "mapsctrl-train-symbolic",
            Self::Ferry => "mapsctrl-boat-symbolic",
            Self::Airplane => "mapsctrl-flight-symbolic",
            Self::Cable | Self::Other => "mapsctrl-transit-symbolic",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stop {
    pub name: String,
    pub point: LatLon,
    pub track: Option<String>,
    pub scheduled_track: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Leg {
    pub kind: LegKind,
    pub from: Stop,
    pub to: Stop,
    /// Unix seconds.
    pub start: i64,
    pub end: i64,
    pub scheduled_start: Option<i64>,
    pub real_time: bool,
    pub line: Option<String>,
    pub line_long_name: Option<String>,
    pub headsign: Option<String>,
    pub agency: Option<String>,
    /// RGB.
    pub color: Option<u32>,
    pub text_color: Option<u32>,
    pub distance_m: Option<f64>,
    pub intermediate_stops: usize,
    pub cancelled: bool,
    pub stay_on_board: bool,
    pub geometry: Vec<LatLon>,
}

impl Leg {
    pub fn duration_s(&self) -> i64 {
        (self.end - self.start).max(0)
    }
    pub fn delayed_minutes(&self) -> Option<i64> {
        self.scheduled_start.map(|s| (self.start - s) / 60).filter(|&m| self.real_time && m != 0)
    }
}

#[derive(Clone, Debug)]
pub struct Itinerary {
    pub start: i64,
    pub end: i64,
    pub transfers: i64,
    pub legs: Vec<Leg>,
}

impl Itinerary {
    pub fn duration_s(&self) -> i64 {
        (self.end - self.start).max(0)
    }
    pub fn transit_legs(&self) -> Vec<&Leg> {
        self.legs.iter().filter(|l| l.kind.is_transit()).collect()
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub itineraries: Vec<Itinerary>,
    pub direct: Vec<Itinerary>,
}

impl Plan {
    pub fn journeys(&self) -> Vec<Itinerary> {
        self.itineraries.iter().chain(&self.direct).cloned().collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitTime {
    Now,
    /// Unix seconds.
    DepartAt(i64),
    ArriveBy(i64),
}

fn iso_utc(secs: i64) -> String {
    gtk::glib::DateTime::from_unix_utc(secs).ok().and_then(|d| d.format("%Y-%m-%dT%H:%M:%SZ").ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn enc(s: &str) -> String {
    gtk::glib::Uri::escape_string(s, None, false).to_string()
}

/// The request: only the two points (5 decimals) and the time (UTC).
pub fn plan_url(from: LatLon, to: LatLon, time: TransitTime) -> String {
    let mut p = vec![("fromPlace", format!("{:.5},{:.5}", from.lat, from.lon)), ("toPlace", format!("{:.5},{:.5}", to.lat, to.lon))];
    match time {
        TransitTime::Now => {}
        TransitTime::DepartAt(t) => p.push(("time", iso_utc(t))),
        TransitTime::ArriveBy(t) => {
            p.push(("time", iso_utc(t)));
            p.push(("arriveBy", "true".into()));
        }
    }
    p.push(("numItineraries", "5".into()));
    format!("{BASE_URL}{PLAN_PATH}?{}", p.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&"))
}

fn s(o: &Value, k: &str) -> Option<String> {
    o.get(k)?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}
fn clip(v: Option<String>, n: usize) -> Option<String> {
    v.map(|s| s.chars().take(n).collect())
}
fn time(o: &Value, k: &str) -> Option<i64> {
    gtk::glib::DateTime::from_iso8601(o.get(k)?.as_str()?, None).ok().map(|d| d.to_unix())
}
fn num(o: &Value, k: &str) -> Option<f64> {
    o.get(k)?.as_f64().filter(|v| v.is_finite())
}
fn boolean(o: &Value, k: &str) -> Option<bool> {
    o.get(k)?.as_bool()
}

pub fn color(hex: Option<&str>) -> Option<u32> {
    let h = hex?.trim().trim_start_matches('#');
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

/// Google's encoded polyline with `precision` decimals.
pub fn decode_polyline(s: &str, precision: u32) -> Option<Vec<LatLon>> {
    if !(1..=8).contains(&precision) {
        return None;
    }
    let factor = 10f64.powi(precision as i32);
    let b = s.as_bytes();
    let (mut i, mut lat, mut lon) = (0usize, 0i64, 0i64);
    let mut out = vec![];
    let next = |i: &mut usize| -> Option<i64> {
        let (mut result, mut shift) = (0i64, 0);
        loop {
            if *i >= b.len() || shift > 60 {
                return None;
            }
            let c = b[*i] as i64 - 63;
            *i += 1;
            if !(0..=63).contains(&c) {
                return None;
            }
            result |= (c & 0x1f) << shift;
            shift += 5;
            if c < 0x20 {
                break;
            }
        }
        Some(if result & 1 != 0 { !(result >> 1) } else { result >> 1 })
    };
    while i < b.len() {
        if out.len() >= MAX_POINTS_PER_LEG {
            break;
        }
        lat += next(&mut i)?;
        lon += next(&mut i)?;
        let p = LatLon::new(lat as f64 / factor, lon as f64 / factor);
        if !p.is_valid() {
            return None;
        }
        out.push(p);
    }
    Some(out)
}

fn stop(o: Option<&Value>) -> Option<Stop> {
    let o = o?;
    let p = LatLon::new(num(o, "lat")?, num(o, "lon")?);
    if !p.is_valid() {
        return None;
    }
    Some(Stop { name: clip(s(o, "name"), 120).unwrap_or_default(), point: p, track: clip(s(o, "track"), 12), scheduled_track: clip(s(o, "scheduledTrack"), 12) })
}

fn leg(o: &Value) -> Option<Leg> {
    let kind = LegKind::from_motis(o.get("mode").and_then(|m| m.as_str()));
    let from = stop(o.get("from"))?;
    let to = stop(o.get("to"))?;
    let start = time(o, "startTime")?;
    let end = time(o, "endTime")?;
    if end < start {
        return None;
    }
    let geometry = o
        .get("legGeometry")
        .and_then(|g| decode_polyline(g.get("points")?.as_str()?, g.get("precision").and_then(|p| p.as_u64()).unwrap_or(6) as u32))
        .filter(|g| g.len() >= 2)
        .unwrap_or_else(|| vec![from.point, to.point]);
    Some(Leg {
        kind,
        start,
        end,
        scheduled_start: time(o, "scheduledStartTime"),
        real_time: boolean(o, "realTime").unwrap_or(false),
        line: if kind.is_transit() { clip(s(o, "routeShortName").or_else(|| s(o, "displayName")).or_else(|| s(o, "tripShortName")), 40) } else { None },
        line_long_name: clip(s(o, "routeLongName"), 120),
        headsign: clip(s(o, "headsign"), 120),
        agency: clip(s(o, "agencyName"), 80),
        color: color(s(o, "routeColor").as_deref()),
        text_color: color(s(o, "routeTextColor").as_deref()),
        distance_m: num(o, "distance").filter(|d| *d >= 0.0 && *d < 1e8),
        intermediate_stops: o.get("intermediateStops").and_then(|a| a.as_array()).map(|a| a.len().min(MAX_INTERMEDIATE)).unwrap_or(0),
        cancelled: boolean(o, "cancelled").unwrap_or(false),
        stay_on_board: boolean(o, "interlineWithPreviousLeg").unwrap_or(false),
        geometry,
        from,
        to,
    })
}

fn itineraries(v: Option<&Value>) -> Vec<Itinerary> {
    v.and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .take(MAX_ITINERARIES)
                .filter_map(|o| {
                    let legs: Vec<Leg> = o.get("legs")?.as_array()?.iter().take(MAX_LEGS).filter_map(leg).collect();
                    if legs.is_empty() {
                        return None;
                    }
                    let count = legs.iter().filter(|l| l.kind.is_transit() && !l.stay_on_board).count() as i64;
                    Some(Itinerary {
                        start: time(o, "startTime").unwrap_or(legs[0].start),
                        end: time(o, "endTime").unwrap_or(legs[legs.len() - 1].end),
                        transfers: o.get("transfers").and_then(|t| t.as_i64()).unwrap_or((count - 1).max(0)),
                        legs,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_plan(body: &str) -> Option<Plan> {
    let root: Value = serde_json::from_str(body).ok()?;
    let obj = root.as_object()?;
    if !obj.get("itineraries").is_some_and(|v| v.is_array()) && !obj.get("direct").is_some_and(|v| v.is_array()) {
        return None;
    }
    Some(Plan { itineraries: itineraries(obj.get("itineraries")), direct: itineraries(obj.get("direct")) })
}

#[derive(Clone, Debug)]
pub enum Status {
    Idle,
    Loading,
    Ready(Plan),
    Failed { offline: bool, busy: bool },
}

#[derive(Clone, Debug)]
pub struct State {
    pub time: TransitTime,
    pub status: Status,
    pub selected: usize,
    pub expanded: bool,
    generation: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(|| State { time: TransitTime::Now, status: Status::Idle, selected: 0, expanded: false, generation: 0 }))
}

pub fn state() -> State {
    with(|s| s.clone())
}

pub fn set_time(t: TransitTime) {
    with(|s| s.time = t);
    emit(Topic::Transit);
}

pub fn select(i: usize) {
    with(|s| {
        s.expanded = if s.selected == i { !s.expanded } else { true };
        s.selected = i;
    });
    emit(Topic::Transit);
}

pub fn clear() {
    with(|s| {
        s.generation += 1;
        s.status = Status::Idle;
        s.selected = 0;
        s.expanded = false;
    });
    emit(Topic::Transit);
}

pub fn search(from: LatLon, to: LatLon) {
    let (time, generation) = with(|s| {
        s.generation += 1;
        s.status = Status::Loading;
        s.selected = 0;
        s.expanded = false;
        (s.time, s.generation)
    });
    emit(Topic::Transit);
    crate::rt::rt().spawn(async move {
        let url = plan_url(from, to, time);
        let r = tokio::time::timeout(Duration::from_secs(35), crate::data::http::get_json_capped(&url, &user_agent(), MAX_BYTES, Duration::from_secs(30))).await;
        let status = match r {
            Err(_) => Status::Failed { offline: true, busy: false },
            Ok(Ok(body)) => match parse_plan(&body) {
                Some(p) => Status::Ready(p),
                None => Status::Failed { offline: false, busy: false },
            },
            Ok(Err(e)) => match e.downcast_ref::<crate::data::http::StatusError>() {
                Some(st) => Status::Failed { offline: false, busy: st.0 == 429 || st.0 == 503 },
                None if e.downcast_ref::<reqwest::Error>().is_some() || e.to_string().contains("Timed out") => Status::Failed { offline: true, busy: false },
                None => Status::Failed { offline: false, busy: false },
            },
        };
        with(|s| {
            if s.generation == generation {
                s.status = status;
            }
        });
        emit(Topic::Transit);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn polyline() {
        let p = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@", 5).unwrap();
        assert_eq!(p.len(), 3);
        assert!((p[0].lat - 38.5).abs() < 1e-9 && (p[0].lon + 120.2).abs() < 1e-9);
    }
}
