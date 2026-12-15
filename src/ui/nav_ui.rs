// SPDX-License-Identifier: GPL-3.0-only
//! Turn-by-turn (NavigationOverlay.kt): the next-turn card on top; arrival, time and distance left, your
//! speed and the road's limit at the bottom; following a track shows trip statistics instead.

use std::rc::Rc;

use adw::prelude::*;

use crate::data::prefs;
use crate::i18n::{f, t};
use crate::nav::{self, NavState};
use crate::routing::{instructions, TurnKind};
use crate::ui::home::Home;
use crate::ui::{hbox, lbl, square, vbox};

fn readout(label: &str, value: &str) -> gtk::Widget {
    let c = vbox(4);
    c.set_hexpand(true);
    c.append(&crate::ui::widgets::label(label));
    c.append(&lbl(value, &["readout-value"], 1));
    c.upcast()
}

fn banner(icon: &str, text: &str) -> gtk::Widget {
    let r = hbox(10);
    r.add_css_class("warn-banner");
    r.append(&gtk::Image::from_icon_name(icon));
    r.append(&lbl(text, &[], 2));
    r.upcast()
}

pub fn build(h: &Rc<Home>, s: &NavState) -> Vec<gtk::Widget> {
    let cfg = prefs::load();
    let units = cfg.units;
    let p = s.progress.as_ref();
    // ---- Top: the next turn.
    let top = vbox(8);
    top.set_valign(gtk::Align::Start);
    top.set_margin_start(20);
    top.set_margin_end(20);
    top.set_margin_top(8);
    let hero = vbox(8);
    hero.add_css_class("nav-hero");
    let hint = p.and_then(|p| p.next_hint.clone());
    let label = if s.rerouting {
        t("Rerouting")
    } else if s.waiting {
        t("Waiting for position")
    } else if s.follow && p.is_some_and(|p| p.off_route) {
        t("Off the track")
    } else if p.is_some_and(|p| p.off_route) {
        t("Off route")
    } else if s.follow {
        t("Following track")
    } else {
        t("Next")
    };
    hero.append(&crate::ui::widgets::label(label));
    let row = hbox(14);
    let icon = gtk::Image::from_icon_name(if s.rerouting { "mapsctrl-sync-symbolic" } else { hint.as_ref().map(|h| h.kind).unwrap_or(TurnKind::Straight).icon() });
    icon.set_pixel_size(56);
    row.append(&icon);
    let col = vbox(0);
    col.set_hexpand(true);
    col.append(&lbl(&p.map(|p| crate::fmt::distance(p.distance_to_next, units)).unwrap_or_else(|| "–".into()), &["readout-big"], 1));
    let title = if s.follow {
        s.destination.name.clone()
    } else {
        hint.as_ref().map(instructions::title).unwrap_or_else(|| s.destination.name.clone())
    };
    col.append(&lbl(&title, &["title-3"], 2));
    row.append(&col);
    hero.append(&row);
    if let (Some(p), Some(hint)) = (p, &hint) {
        if let Some(then) = &p.following_hint {
            if p.gap_to_following < 300.0 && hint.kind != TurnKind::Arrive {
                let r = hbox(8);
                r.append(&lbl(&t("Then").to_uppercase(), &["heading"], 1));
                r.append(&gtk::Image::from_icon_name(then.kind.icon()));
                hero.append(&r);
            }
        }
    }
    top.append(&hero);
    if s.over_speed {
        top.append(&banner("mapsctrl-speed-symbolic", t("Too fast")));
    }
    if let Some(d) = p.and_then(|p| p.camera_ahead).filter(|_| cfg.speed_cameras) {
        top.append(&banner("mapsctrl-camera-symbolic", &f("Speed camera in {distance}", &[("distance", &crate::fmt::distance(d, units))])));
    }
    // ---- Right: zoom and recenter.
    let right = vbox(10);
    right.set_halign(gtk::Align::End);
    right.set_valign(gtk::Align::Center);
    right.set_margin_end(20);
    let m = h.map.clone();
    right.append(&square("list-add-symbolic", t("Zoom in"), move || m.zoom_in()));
    let m = h.map.clone();
    right.append(&square("list-remove-symbolic", t("Zoom out"), move || m.zoom_out()));
    if h.nav_panned.get() {
        let hh = h.clone();
        let b = square("mapsctrl-my-location-symbolic", t("Back to my position"), move || {
            hh.nav_panned.set(false);
            crate::ui::home::refresh(&hh);
        });
        b.add_css_class("on");
        right.append(&b);
    }
    // ---- Bottom: speed, limit and the trip.
    let bottom = vbox(10);
    bottom.set_valign(gtk::Align::End);
    bottom.set_margin_start(20);
    bottom.set_margin_end(20);
    bottom.set_margin_bottom(12);
    let speeds = hbox(10);
    let limit = p.and_then(|p| p.speed_limit).filter(|_| cfg.speed_limit);
    if let Some(l) = limit {
        let v = l.sign_value();
        let sign = gtk::Label::builder().label(v.map(|v| v.to_string()).unwrap_or_else(|| "∞".into())).css_classes(["speed-sign"]).valign(gtk::Align::End).build();
        speeds.append(&sign);
    }
    if let Some(sp) = s.fix.and_then(|f| f.speed) {
        let over = limit.and_then(|l| l.kmh).is_some_and(|k| sp * 3.6 > (k + 3) as f32);
        let b = vbox(0);
        b.add_css_class("speed-box");
        b.set_valign(gtk::Align::End);
        let v = lbl(&crate::fmt::speed(sp, units), &["readout-big"], 1);
        v.set_xalign(0.5);
        if over {
            v.add_css_class("error-text");
        }
        b.append(&v);
        let u = crate::ui::widgets::label(crate::fmt::speed_unit(units));
        u.set_xalign(0.5);
        b.append(&u);
        speeds.append(&b);
    }
    bottom.append(&speeds);
    let card = vbox(0);
    card.add_css_class("sheet");
    card.set_margin_start(0);
    card.set_margin_end(0);
    if p.is_some_and(|p| p.arrived) {
        card.append(&crate::ui::widgets::label(t("You have arrived")));
        card.append(&lbl(&s.destination.name, &["sheet-title"], 2));
    }
    let r = hbox(0);
    r.append(&readout(t("Arrival"), &p.map(|p| crate::fmt::arrival(p.time_left_s)).unwrap_or_else(|| "–".into())));
    r.append(&readout(t("Time"), &p.map(|p| crate::fmt::duration(p.time_left_s)).unwrap_or_else(|| "–".into())));
    r.append(&readout(t("Distance"), &p.map(|p| crate::fmt::distance(p.distance_left, units)).unwrap_or_else(|| "–".into())));
    card.append(&r);
    if let Some(stop) = s.stops.first() {
        let l = lbl(&f("Next stop: {name}", &[("name", &stop.name)]), &["caption", "muted"], 1);
        l.set_margin_top(8);
        card.append(&l);
    }
    if s.follow {
        let st = &s.stats;
        let r = hbox(0);
        r.set_margin_top(12);
        r.append(&readout(t("Ridden"), &crate::fmt::distance(st.distance, units)));
        r.append(&readout(t("Moving time"), &crate::fmt::duration(st.moving_ms as f64 / 1000.0)));
        r.append(&readout(t("Average"), &if st.moving_ms > 0 { format!("{} {}", crate::fmt::speed(st.moving_average() as f32, units), crate::fmt::speed_unit(units)) } else { "–".into() }));
        card.append(&r);
        if let (Some(e), Some(p)) = (&s.elevation, p) {
            let total = s.route.cumulative.last().copied().unwrap_or(0.0);
            let along = total - p.distance_left;
            let r = hbox(0);
            r.set_margin_top(10);
            r.append(&readout(t("Climb left"), &crate::fmt::height(e.ascent_after(along), units)));
            r.append(&readout(t("Done"), &format!("{} %", ((along / total.max(1.0)) * 100.0).clamp(0.0, 100.0) as i64)));
            r.append(&readout(t("Top speed"), &format!("{} {}", crate::fmt::speed(st.max_speed, units), crate::fmt::speed_unit(units))));
            card.append(&r);
        }
    }
    let actions = hbox(10);
    actions.set_margin_top(12);
    let muted = s.muted || !cfg.voice;
    let mute = square(if muted { "mapsctrl-volume-off-symbolic" } else { "mapsctrl-volume-up-symbolic" }, if s.muted { t("Unmute voice") } else { t("Mute voice") }, nav::toggle_mute);
    mute.set_size_request(52, 52);
    actions.append(&mute);
    let end = gtk::Button::builder().css_classes(["map-button"]).hexpand(true).build();
    end.set_child(Some(&adw::ButtonContent::builder().can_shrink(true).icon_name("mapsctrl-close-symbolic").label(t("End")).build()));
    end.connect_clicked(|_| nav::stop());
    actions.append(&end);
    card.append(&actions);
    bottom.append(&card);
    vec![top.upcast(), right.upcast(), bottom.upcast()]
}
