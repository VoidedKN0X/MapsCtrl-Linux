// SPDX-License-Identifier: GPL-3.0-only
//! Route planning (RoutePlanner.kt) and turn-by-turn navigation (NavigationSession.kt).

pub mod tracker;
mod feedback;
pub mod voice;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::bus::{emit, Topic};
use crate::data::prefs;
use crate::geo::{ElevationProfile, LatLon};
use crate::i18n::{f, t};
use crate::location::{self, Fix};
use crate::routing::router::{self, RouteError};
use crate::routing::street_names::{self, MapWayNames};
use crate::routing::{instructions, Avoid, Route, TravelMode, TurnKind};
use crate::saved::SavedTrack;
use crate::search::Place;
use crate::transit;
use tracker::{OverSpeed, Progress, Tracker, TripStats};

pub const MAX_STOPS: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum RouteStart {
    MyLocation,
    At(Place),
}

#[derive(Clone, Debug)]
pub enum PlanStatus {
    Idle,
    Computing,
    /// Routing data must be downloaded first; sizes per tile (None while asking the server).
    NeedSegments { tiles: Vec<String>, sizes: Option<Vec<(String, u64)>>, size_error: bool },
    DownloadingSegments,
    NoLocation,
    Failed(String),
    Ready(Route),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltState {
    None,
    Computing,
    Done,
}

#[derive(Clone, Debug)]
pub struct PlanState {
    pub start: RouteStart,
    pub destination: Option<Place>,
    pub mode: TravelMode,
    pub status: PlanStatus,
    pub transit: bool,
    pub stops: Vec<Place>,
    pub alternatives: Vec<Route>,
    pub alt_state: AltState,
    pub selected: usize,
}

impl PlanState {
    pub fn routes(&self) -> Vec<Route> {
        let mut v = vec![];
        if let PlanStatus::Ready(r) = &self.status {
            v.push(r.clone());
        }
        v.extend(self.alternatives.iter().cloned());
        v
    }
    pub fn chosen(&self) -> Option<Route> {
        self.routes().get(self.selected).cloned().or_else(|| match &self.status {
            PlanStatus::Ready(r) => Some(r.clone()),
            _ => None,
        })
    }
}

thread_local! {
    static PLAN: RefCell<PlanState> = RefCell::new(PlanState { start: RouteStart::MyLocation, destination: None, mode: TravelMode::Car, status: PlanStatus::Idle, transit: false, stops: vec![], alternatives: vec![], alt_state: AltState::None, selected: 0 });
    static JOB: RefCell<(u64, Arc<AtomicBool>)> = RefCell::new((0, Arc::new(AtomicBool::new(false))));
}

pub fn plan() -> PlanState {
    PLAN.with(|p| p.borrow().clone())
}

fn update(f: impl FnOnce(&mut PlanState)) {
    PLAN.with(|p| f(&mut p.borrow_mut()));
    emit(Topic::Plan);
}

/// A new job: the previous one is cancelled and its result ignored.
fn new_job() -> (u64, Arc<AtomicBool>) {
    JOB.with(|j| {
        let mut j = j.borrow_mut();
        j.1.store(true, Ordering::Relaxed);
        j.0 += 1;
        j.1 = Arc::new(AtomicBool::new(false));
        (j.0, j.1.clone())
    })
}
fn current_job() -> u64 {
    JOB.with(|j| j.borrow().0)
}

/// BRouter's route with street names on its turns (from the maps on the phone). Blocking.
fn named(route: Route) -> Route {
    let files = crate::data::maps::map_files();
    if files.is_empty() {
        return route;
    }
    let mut names = MapWayNames::open(&files);
    if names.is_empty() {
        return route;
    }
    street_names::annotate(route, Some(&mut names))
}

pub fn active() -> bool {
    plan().destination.is_some()
}

pub fn open(destination: Place, mode: TravelMode, start: Option<RouteStart>) {
    transit::clear();
    update(|p| {
        p.destination = Some(destination);
        p.mode = mode;
        if let Some(s) = start {
            p.start = s;
        }
        p.status = PlanStatus::Idle;
        p.transit = false;
        p.stops.clear();
    });
    compute();
}

pub fn set_start(s: RouteStart) {
    update(|p| p.start = s);
    compute();
}

pub fn set_mode(mode: TravelMode) {
    transit::clear();
    update(|p| {
        p.mode = mode;
        p.transit = false;
    });
    prefs::update(|s| s.travel_mode = mode);
    compute();
}

pub fn set_transit() {
    new_job();
    update(|p| {
        p.transit = true;
        p.status = PlanStatus::Idle;
    });
    compute();
}

pub fn set_transit_time(t: transit::TransitTime) {
    transit::set_time(t);
    if plan().transit {
        compute();
    }
}

pub fn swap() {
    let p = plan();
    let (Some(dest), RouteStart::At(start)) = (p.destination, p.start) else { return };
    update(|p| {
        p.start = RouteStart::At(dest);
        p.destination = Some(start);
        p.stops.reverse();
    });
    compute();
}

pub fn add_stop(place: Place) {
    if plan().stops.len() >= MAX_STOPS {
        return;
    }
    update(|p| p.stops.push(place));
    compute();
}

pub fn remove_stop(i: usize) {
    update(|p| {
        if i < p.stops.len() {
            p.stops.remove(i);
        }
    });
    compute();
}

pub fn move_stop(i: usize, up: bool) {
    update(|p| {
        let to = if up { i.wrapping_sub(1) } else { i + 1 };
        if i < p.stops.len() && to < p.stops.len() {
            p.stops.swap(i, to);
        }
    });
    compute();
}

pub fn options_changed() {
    let p = plan();
    if p.destination.is_some() && !p.transit {
        compute();
    }
}

pub fn select(i: usize) {
    update(|p| {
        if i < p.routes().len() {
            p.selected = i;
        }
    });
}

fn start_point() -> Option<LatLon> {
    match plan().start {
        RouteStart::MyLocation => location::fix().map(|f| f.point),
        RouteStart::At(p) => Some(p.point),
    }
}

fn same(a: &Route, b: &Route) -> bool {
    (a.distance_m - b.distance_m).abs() < 1.0 && a.points.len() == b.points.len()
}

/// Asks BRouter for up to two other routes.
pub fn find_alternatives() {
    let p = plan();
    let PlanStatus::Ready(first) = p.status.clone() else { return };
    if p.alt_state != AltState::None {
        return;
    }
    let (Some(from), Some(dest)) = (start_point(), p.destination.clone()) else { return };
    let mut points = vec![from];
    points.extend(p.stops.iter().map(|s| s.point));
    points.push(dest.point);
    let avoid = prefs::load().avoid();
    let mode = p.mode;
    update(|p| p.alt_state = AltState::Computing);
    let (job, cancel) = JOB.with(|j| j.borrow().clone());
    crate::rt::spawn_local(async move {
        let mut found: Vec<Route> = vec![];
        for i in 1..=2 {
            let (pts, av, c) = (points.clone(), avoid.clone(), cancel.clone());
            let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || router::route(&pts, mode, &av, i, Duration::from_secs(60), c).map(named)).await.ok() }).await;
            if current_job() != job {
                return;
            }
            let Some(Ok(r)) = r else { break };
            if !same(&first, &r) && !found.iter().any(|f| same(f, &r)) {
                found.push(r);
                let list = found.clone();
                update(|p| p.alternatives = list);
            }
        }
        update(|p| p.alt_state = AltState::Done);
    });
}

pub fn close() {
    new_job();
    transit::clear();
    update(|p| {
        p.destination = None;
        p.status = PlanStatus::Idle;
        p.start = RouteStart::MyLocation;
        p.transit = false;
        p.stops.clear();
        p.alternatives.clear();
        p.alt_state = AltState::None;
        p.selected = 0;
    });
}

pub fn compute() {
    let p = plan();
    let Some(dest) = p.destination.clone() else { return };
    let Some(from) = start_point() else {
        update(|p| p.status = PlanStatus::NoLocation);
        return;
    };
    let (job, cancel) = new_job();
    update(|p| {
        p.alternatives.clear();
        p.alt_state = AltState::None;
        p.selected = 0;
    });
    if p.transit {
        update(|p| p.status = PlanStatus::Idle);
        transit::search(from, dest.point);
        return;
    }
    update(|p| p.status = PlanStatus::Computing);
    let mut points = vec![from];
    points.extend(p.stops.iter().map(|s| s.point));
    points.push(dest.point);
    let avoid = prefs::load().avoid();
    let mode = p.mode;
    crate::rt::spawn_local(async move {
        let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || router::route(&points, mode, &avoid, 0, Duration::from_secs(60), cancel).map(named)).await }).await;
        if current_job() != job {
            return;
        }
        let status = match r {
            Ok(Ok(route)) => PlanStatus::Ready(route),
            Ok(Err(RouteError::MissingSegments(tiles))) => PlanStatus::NeedSegments { tiles, sizes: None, size_error: false },
            Ok(Err(RouteError::NotFound(d))) => PlanStatus::Failed(d),
            Ok(Err(RouteError::Cancelled)) => return,
            Err(e) => PlanStatus::Failed(e.to_string()),
        };
        let need = if let PlanStatus::NeedSegments { tiles, .. } = &status { Some(tiles.clone()) } else { None };
        update(|p| p.status = status);
        if let Some(tiles) = need {
            let sizes = crate::rt::run(crate::data::segments::sizes(tiles.clone())).await;
            if current_job() != job {
                return;
            }
            update(|p| {
                if let PlanStatus::NeedSegments { size_error, sizes: s, .. } = &mut p.status {
                    match &sizes {
                        Ok(m) => *s = Some(m.iter().map(|(k, v)| (k.clone(), *v)).collect()),
                        Err(_) => {
                            *s = Some(vec![]);
                            *size_error = true;
                        }
                    }
                }
            });
        }
    });
}

/// You agreed to download the routing data: fetch it, then try again.
pub fn download_segments() {
    let PlanStatus::NeedSegments { tiles, .. } = plan().status else { return };
    update(|p| p.status = PlanStatus::DownloadingSegments);
    crate::data::segments::download(tiles, |ok| {
        if ok {
            compute();
        } else {
            let e = crate::data::segments::error().unwrap_or_default();
            update(|p| p.status = PlanStatus::Failed(e));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Navigation.

#[derive(Clone)]
pub struct NavState {
    pub route: Route,
    pub destination: Place,
    pub progress: Option<Progress>,
    pub fix: Option<Fix>,
    pub rerouting: bool,
    pub muted: bool,
    pub waiting: bool,
    pub stops: Vec<Place>,
    pub follow: bool,
    pub stats: TripStats,
    pub elevation: Option<ElevationProfile>,
    pub over_speed: bool,
}

struct Session {
    state: Option<NavState>,
    tracker: Option<Tracker>,
    warned: HashSet<i64>,
    stop_alongs: Vec<f64>,
    over: Option<OverSpeed>,
    over_margin: i32,
    off_track: bool,
    last_reroute: i64,
    ntfy: Option<gtk::glib::SourceId>,
    generation: u64,
}

thread_local! {
    static NAV: RefCell<Session> = RefCell::new(Session { state: None, tracker: None, warned: HashSet::new(), stop_alongs: vec![], over: None, over_margin: -1, off_track: false, last_reroute: 0, ntfy: None, generation: 0 });
}

pub fn nav() -> Option<NavState> {
    NAV.with(|n| n.borrow().state.clone())
}

pub fn navigating() -> bool {
    NAV.with(|n| n.borrow().state.is_some())
}

fn nav_update(f: impl FnOnce(&mut NavState)) {
    NAV.with(|n| {
        if let Some(s) = n.borrow_mut().state.as_mut() {
            f(s);
        }
    });
    emit(Topic::Nav);
}

/// Hooks navigation to the position updates. Call once at start.
pub fn init() {
    location::subscribe(on_fix);
}

pub fn start(route: Route, destination: Place, stops: Vec<Place>, follow: bool, elevation: Option<ElevationProfile>) {
    end();
    let alongs = tracker::stop_alongs(&route, &stops.iter().map(|s| s.point).collect::<Vec<_>>());
    let elevation = elevation.or_else(|| route.elevation_profile());
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.tracker = Some(Tracker::new(route.clone(), &[]));
        n.warned.clear();
        n.stop_alongs = alongs;
        n.over = None;
        n.off_track = false;
        n.generation += 1;
        n.state = Some(NavState { route: route.clone(), destination, progress: None, fix: None, rerouting: false, muted: false, waiting: true, stops, follow, stats: TripStats::new(crate::fmt::now_ms()), elevation, over_speed: false });
    });
    location::start("nav");
    load_cameras(route);
    crate::ui::background::update();
    emit(Topic::Nav);
    start_ntfy();
    if let Some(f) = location::fix() {
        on_fix(f);
    }
}

/// Follows a saved track like a route: no turn directions and no rerouting.
pub fn follow_track(track: &SavedTrack, mode: TravelMode) {
    let points = track.points();
    if points.len() < 2 {
        return;
    }
    let heights = track.flat_elevations();
    let len = track.length_m();
    let speed = match mode {
        TravelMode::Car => 13.9,
        TravelMode::Moped => 6.9,
        TravelMode::Bike => 4.4,
        TravelMode::Foot => 1.25,
    };
    let elevations = if !heights.is_empty() && heights.iter().all(|h| h.is_some()) { heights.iter().map(|h| h.unwrap()).collect() } else { vec![] };
    let route = Route::new(mode, points.clone(), vec![], len, len / speed, vec![], vec![], elevations);
    let profile = ElevationProfile::of(&points, &heights);
    start(route, Place::at(track.name.clone(), *points.last().unwrap()), vec![], true, profile);
}

fn end() {
    let was = NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.tracker = None;
        n.generation += 1;
        if let Some(id) = n.ntfy.take() {
            id.remove();
        }
        n.state.take().is_some()
    });
    if was {
        location::stop("nav");
        crate::ui::background::update();
    }
    emit(Topic::Nav);
}

pub fn stop() {
    end();
}

pub fn toggle_mute() {
    nav_update(|s| s.muted = !s.muted);
}

/// Says a test sentence (Settings).
pub fn test_voice() {
    voice::speak(t("In 300 metres, turn right. Then keep left."));
}

fn speak(text: &str) {
    let muted = nav().map(|s| s.muted).unwrap_or(true);
    if muted || !prefs::load().voice {
        return;
    }
    voice::speak(text);
}

fn on_fix(fix: Fix) {
    let cfg = prefs::load();
    let (p, before) = {
        let r = NAV.with(|n| {
            let mut n = n.borrow_mut();
            let before = n.state.clone()?;
            let p = n.tracker.as_mut()?.update(fix.point, fix.accuracy);
            Some((p, before))
        });
        let Some(r) = r else { return };
        r
    };
    // Over-speed.
    let over = if cfg.over_speed_alert {
        let warn = NAV.with(|n| {
            let mut n = n.borrow_mut();
            if n.over.is_none() || n.over_margin != cfg.over_speed_margin {
                n.over = Some(OverSpeed::new(cfg.over_speed_margin));
                n.over_margin = cfg.over_speed_margin;
            }
            let o = n.over.as_mut().unwrap();
            let w = o.update(fix.speed.map(|s| s * 3.6), p.speed_limit.and_then(|l| l.kmh), before.route.mode == TravelMode::Moped, fix.time);
            (w, o.over)
        });
        if warn.0 && !before.muted {
            voice::beep();
            speak(t("You're going too fast"));
        }
        warn.1
    } else {
        NAV.with(|n| n.borrow_mut().over = None);
        false
    };
    nav_update(|s| {
        s.progress = Some(p.clone());
        s.fix = Some(fix);
        s.waiting = false;
        s.stats.add(fix.point, fix.accuracy, fix.speed, fix.time);
        s.over_speed = over;
    });
    if p.arrived {
        if !before.progress.as_ref().is_some_and(|b| b.arrived) {
            let a = instructions::action(TurnKind::Arrive, 0);
            let mut c = a.chars();
            speak(&c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default());
            send_ntfy(true);
        }
        return;
    }
    // Stops reached are said once and dropped.
    let stops_now = nav().map(|s| s.stops).unwrap_or_default();
    let alongs = NAV.with(|n| n.borrow().stop_alongs.clone());
    if !stops_now.is_empty() && alongs.len() == stops_now.len() {
        let total = before.route.cumulative.last().copied().unwrap_or(0.0);
        let along = total - p.distance_left;
        let ahead = tracker::stops_remaining(&alongs, along);
        if ahead.len() < stops_now.len() {
            if let Some(reached) = stops_now.iter().enumerate().filter(|(i, _)| !ahead.contains(i)).map(|(_, s)| s).last() {
                speak(&f("Stop reached: {name}", &[("name", &reached.name)]));
            }
            let left: Vec<Place> = stops_now.iter().enumerate().filter(|(i, _)| ahead.contains(i)).map(|(_, s)| s.clone()).collect();
            let la: Vec<f64> = alongs.iter().enumerate().filter(|(i, _)| ahead.contains(i)).map(|(_, a)| *a).collect();
            NAV.with(|n| n.borrow_mut().stop_alongs = la);
            nav_update(|s| s.stops = left);
        }
    }
    if before.follow {
        let off = NAV.with(|n| n.borrow().off_track);
        if p.off_route && !off {
            NAV.with(|n| n.borrow_mut().off_track = true);
            speak(t("You've left the track"));
        }
        if !p.off_route && off && p.distance_from_route < 20.0 {
            NAV.with(|n| n.borrow_mut().off_track = false);
            speak(t("Back on the track"));
        }
    } else if p.off_route && !before.rerouting && crate::fmt::now_ms() - NAV.with(|n| n.borrow().last_reroute) > 8_000 {
        reroute(fix.point);
        return;
    }
    if let Some(a) = NAV.with(|n| n.borrow_mut().tracker.as_mut().and_then(|t| t.announcement(&p))) {
        speak(&instructions::spoken(&a.hint, a.distance, cfg.units, a.following.as_ref(), a.gap));
    }
    if cfg.speed_cameras {
        if let Some(cam) = p.camera_ahead {
            let key = ((p.distance_left - cam) / 10.0) as i64;
            if NAV.with(|n| n.borrow_mut().warned.insert(key)) {
                speak(t("Speed camera ahead"));
            }
        }
    }
}

fn reroute(from: LatLon) {
    let Some(s) = nav() else { return };
    NAV.with(|n| n.borrow_mut().last_reroute = crate::fmt::now_ms());
    nav_update(|s| s.rerouting = true);
    speak(t("Finding a new route"));
    let generation = NAV.with(|n| n.borrow().generation);
    let stops = s.stops.clone();
    let mut points = vec![from];
    points.extend(stops.iter().map(|p| p.point));
    points.push(s.destination.point);
    let mode = s.route.mode;
    let avoid: Vec<Avoid> = prefs::load().avoid();
    crate::rt::spawn_local(async move {
        let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || router::route(&points, mode, &avoid, 0, Duration::from_secs(30), Arc::new(AtomicBool::new(false))).map(named).ok()).await.ok().flatten() }).await;
        if NAV.with(|n| n.borrow().generation) != generation {
            return;
        }
        match r {
            Some(route) => {
                let left: Vec<Place> = nav().map(|c| c.stops.into_iter().filter(|x| stops.contains(x)).collect()).unwrap_or_default();
                let alongs = tracker::stop_alongs(&route, &left.iter().map(|s| s.point).collect::<Vec<_>>());
                NAV.with(|n| {
                    let mut n = n.borrow_mut();
                    n.tracker = Some(Tracker::new(route.clone(), &[]));
                    n.stop_alongs = alongs;
                });
                load_cameras(route.clone());
                nav_update(|s| {
                    s.route = route;
                    s.rerouting = false;
                    s.progress = None;
                    s.stops = left;
                });
            }
            None => nav_update(|s| s.rerouting = false),
        }
        NAV.with(|n| n.borrow_mut().last_reroute = crate::fmt::now_ms());
    });
}

/// Adds speed cameras from the search data along the route.
fn load_cameras(route: Route) {
    if route.points.is_empty() {
        return;
    }
    let id = route.id;
    crate::rt::spawn_local(async move {
        let r2 = route.clone();
        let tracker = crate::rt::run(async move {
            tokio::task::spawn_blocking(move || {
                let pad = 0.01;
                let (mut s, mut w, mut n, mut e) = (90.0f64, 180.0f64, -90.0f64, -180.0f64);
                for p in &r2.points {
                    s = s.min(p.lat);
                    n = n.max(p.lat);
                    w = w.min(p.lon);
                    e = e.max(p.lon);
                }
                let cams = crate::search::speed_cameras(s - pad, w - pad, n + pad, e + pad);
                (!cams.is_empty()).then(|| Tracker::new(r2, &cams))
            })
            .await
            .ok()
            .flatten()
        })
        .await;
        if let Some(mut t) = tracker {
            if nav().is_some_and(|s| s.route.id == id) {
                NAV.with(|n| {
                    let mut n = n.borrow_mut();
                    // Keep where the old tracker was in the route.
                    if let Some(old) = n.tracker.take() {
                        if let Some(fix) = location::fix() {
                            let _ = old;
                            t.update(fix.point, fix.accuracy);
                        }
                    }
                    n.tracker = Some(t);
                });
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// ETA sharing to ntfy.

/// "https://ntfy.example.org" + "my-topic" -> the topic URL, or None when unusable.
pub fn ntfy_topic_url(server: &str, topic: &str) -> Option<String> {
    let s = server.trim().trim_end_matches('/');
    let tp = topic.trim().trim_matches('/');
    if !s.starts_with("https://") || s.len() < 10 || tp.is_empty() || tp.len() > 64 || !tp.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    Some(format!("{s}/{tp}"))
}

/// Sends one message (the title as ntfy's `title` query parameter). True when accepted.
pub async fn ntfy_send(server: String, topic: String, title: String, message: String) -> bool {
    let Some(base) = ntfy_topic_url(&server, &topic) else { return false };
    let clean = title.replace(['\r', '\n'], " ");
    let url = if clean.trim().is_empty() { base } else { format!("{base}?title={}", gtk::glib::Uri::escape_string(clean.trim(), None, false)) };
    matches!(crate::data::http::post_text(&url, &message, &[("Tags", "round_pushpin")]).await, Ok(c) if (200..300).contains(&c))
}

fn start_ntfy() {
    let cfg = prefs::load();
    if !cfg.ntfy_enabled || ntfy_topic_url(&cfg.ntfy_server, &cfg.ntfy_topic).is_none() {
        return;
    }
    // Once after the first position, then every 5 minutes.
    let first = gtk::glib::timeout_add_seconds_local(1, {
        let mut waited = 0;
        move || {
            waited += 1;
            if nav().is_none() {
                return gtk::glib::ControlFlow::Break;
            }
            if nav().and_then(|s| s.progress).is_some() || waited >= 60 {
                send_ntfy(false);
                let id = gtk::glib::timeout_add_seconds_local(300, || {
                    if nav().and_then(|s| s.progress).is_some_and(|p| !p.arrived) {
                        send_ntfy(false);
                        gtk::glib::ControlFlow::Continue
                    } else {
                        gtk::glib::ControlFlow::Break
                    }
                });
                NAV.with(|n| n.borrow_mut().ntfy = Some(id));
                return gtk::glib::ControlFlow::Break;
            }
            gtk::glib::ControlFlow::Continue
        }
    });
    NAV.with(|n| n.borrow_mut().ntfy = Some(first));
}

fn send_ntfy(arrived: bool) {
    let cfg = prefs::load();
    if !cfg.ntfy_enabled {
        return;
    }
    let Some(s) = nav() else { return };
    let Some(p) = s.progress else { return };
    let title = f("On the way to {name}", &[("name", &s.destination.name)]);
    let msg = if arrived {
        f("Arrived at {name}", &[("name", &s.destination.name)])
    } else {
        f("Arriving around {time}, {distance} to go", &[("time", &crate::fmt::arrival(p.time_left_s)), ("distance", &crate::fmt::distance(p.distance_left, cfg.units))])
    };
    crate::rt::rt().spawn(ntfy_send(cfg.ntfy_server, cfg.ntfy_topic, title, msg));
}
