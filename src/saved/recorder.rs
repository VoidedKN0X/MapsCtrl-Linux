// SPDX-License-Identifier: GPL-3.0-only
//! Track recording (TrackRecorder.kt): a point every 5 m at most, from fixes better than 40 m. Keeps
//! going with the screen off (the app keeps the phone from suspending while it records).

use std::cell::RefCell;

use crate::bus::{emit, Topic};
use crate::geo::{self, LatLon};
use crate::location::{self, Fix};

#[derive(Default)]
struct Rec {
    on: bool,
    points: Vec<LatLon>,
    times: Vec<Option<i64>>,
    distance: f64,
    started: i64,
}

thread_local! {
    static REC: RefCell<Rec> = RefCell::new(Rec::default());
}

pub fn init() {
    location::subscribe(on_fix);
}

pub fn recording() -> bool {
    REC.with(|r| r.borrow().on)
}
pub fn points() -> Vec<LatLon> {
    REC.with(|r| r.borrow().points.clone())
}
pub fn count() -> usize {
    REC.with(|r| r.borrow().points.len())
}
pub fn distance() -> f64 {
    REC.with(|r| r.borrow().distance)
}

pub fn start() -> bool {
    if recording() {
        return true;
    }
    if !location::has_permission() {
        return false;
    }
    REC.with(|r| *r.borrow_mut() = Rec { on: true, started: crate::fmt::now_ms(), ..Default::default() });
    location::start("track");
    crate::ui::background::update();
    emit(Topic::Recorder);
    true
}

fn on_fix(f: Fix) {
    let changed = REC.with(|r| {
        let mut r = r.borrow_mut();
        if !r.on || f.accuracy > 40.0 {
            return false;
        }
        let step = r.points.last().map(|&l| geo::distance(l, f.point));
        if step.is_none_or(|s| s >= 5.0) {
            r.distance += step.unwrap_or(0.0);
            r.points.push(f.point);
            r.times.push(Some(f.time));
            true
        } else {
            false
        }
    });
    if changed {
        emit(Topic::Recorder);
    }
}

/// Stops recording and saves the track (with at least two points).
pub fn stop(save: bool) {
    let rec = REC.with(|r| std::mem::take(&mut *r.borrow_mut()));
    location::stop("track");
    crate::ui::background::update();
    if save && rec.points.len() >= 2 {
        let name = crate::i18n::f("Track {date}", &[("date", &crate::fmt::date_time(rec.started))]);
        crate::saved::add_track(crate::saved::SavedTrack { id: uuid::Uuid::new_v4().to_string(), name, segments: vec![rec.points], times: vec![rec.times], created: crate::fmt::now_ms(), visible: true, elevations: vec![] });
    }
    emit(Topic::Recorder);
}
