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
use crate::ui::{hbox, lbl, square, vbox, whole};

/// A figure under its name. With large text both on one line, and the figure under it only where the line is too short.
fn readout(label: &str, value: &str) -> gtk::Widget {
    let l = crate::ui::widgets::label(label);
    let v = lbl(value, &["readout-value"], 1);
    if crate::ui::widgets::large_text() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        v.set_ellipsize(gtk::pango::EllipsizeMode::None);
        let c = adw::WrapBox::builder().child_spacing(12).build();
        c.append(&l);
        c.append(&v);
        return c.upcast();
    }
    let c = vbox(4);
    c.set_hexpand(true);
    c.append(&l);
    c.append(&v);
    c.upcast()
}

/// Three of them beside each other, with large text under each other: "12 m…" was all that showed of the time that is left.
fn readouts(all: [gtk::Widget; 3]) -> gtk::Widget {
    let r = if crate::ui::widgets::large_text() { vbox(4) } else { hbox(0) };
    all.iter().for_each(|w| r.append(w));
    r.upcast()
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
    // (Beside it: the margins, the sign of the turn and the gap.)
    col.append(&whole(&h.win, &p.map(|p| crate::fmt::distance(p.distance_to_next, units)).unwrap_or_else(|| "–".into()), &["readout-big"], 122));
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
    if crate::ui::low(&h.win) {
        // (Above the trip, which has this half then.)
        right.set_orientation(gtk::Orientation::Horizontal);
        right.set_valign(gtk::Align::Start);
        right.set_margin_top(8);
    }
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
        // (At large text on an upright phone the unit stands beside it: under it, the two would reach your position on the map.)
        let beside = crate::ui::widgets::large_text() && !crate::ui::low(&h.win);
        let b = if beside { hbox(6) } else { vbox(0) };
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
        if beside {
            u.set_ellipsize(gtk::pango::EllipsizeMode::None);
            v.set_valign(gtk::Align::Baseline);
            u.set_valign(gtk::Align::Baseline);
        }
        b.append(&u);
        speeds.append(&b);
    }
    bottom.append(&speeds);
    let card = vbox(0);
    card.add_css_class("sheet");
    card.set_margin_start(0);
    card.set_margin_end(0);
    let figures = vbox(0);
    if p.is_some_and(|p| p.arrived) {
        figures.append(&crate::ui::widgets::label(t("You have arrived")));
        figures.append(&lbl(&s.destination.name, &["sheet-title"], 2));
    }
    let r = readouts([
        readout(t("Arrival"), &p.map(|p| crate::fmt::arrival(p.time_left_s)).unwrap_or_else(|| "–".into())),
        readout(t("Time"), &p.map(|p| crate::fmt::duration(p.time_left_s)).unwrap_or_else(|| "–".into())),
        readout(t("Distance"), &p.map(|p| crate::fmt::distance(p.distance_left, units)).unwrap_or_else(|| "–".into())),
    ]);
    figures.append(&r);
    if let Some(stop) = s.stops.first() {
        let l = lbl(&f("Next stop: {name}", &[("name", &stop.name)]), &["caption", "muted"], 1);
        l.set_margin_top(8);
        figures.append(&l);
    }
    if s.follow {
        let st = &s.stats;
        let r = readouts([
            readout(t("Ridden"), &crate::fmt::distance(st.distance, units)),
            readout(t("Moving time"), &crate::fmt::duration(st.moving_ms as f64 / 1000.0)),
            readout(t("Average"), &if st.moving_ms > 0 { format!("{} {}", crate::fmt::speed(st.moving_average() as f32, units), crate::fmt::speed_unit(units)) } else { "–".into() }),
        ]);
        r.set_margin_top(12);
        figures.append(&r);
        if let (Some(e), Some(p)) = (&s.elevation, p) {
            let total = s.route.cumulative.last().copied().unwrap_or(0.0);
            let along = total - p.distance_left;
            let r = readouts([
                readout(t("Climb left"), &crate::fmt::height(e.ascent_after(along), units)),
                readout(t("Done"), &format!("{} %", ((along / total.max(1.0)) * 100.0).clamp(0.0, 100.0) as i64)),
                readout(t("Top speed"), &format!("{} {}", crate::fmt::speed(st.max_speed, units), crate::fmt::speed_unit(units))),
            ]);
            r.set_margin_top(10);
            figures.append(&r);
        }
    }
    // (On its side beside the speed: under the trip there is no room for them at large text.)
    let low = crate::ui::low(&h.win);
    let actions = hbox(10);
    if !low {
        actions.set_margin_top(12);
    }
    let muted = s.muted || !cfg.voice;
    let mute = square(if muted { "mapsctrl-volume-off-symbolic" } else { "mapsctrl-volume-up-symbolic" }, if s.muted { t("Unmute voice") } else { t("Mute voice") }, nav::toggle_mute);
    mute.set_size_request(52, 52);
    actions.append(&mute);
    let end = gtk::Button::builder().css_classes(["map-button"]).hexpand(!low).build();
    end.set_child(Some(&adw::ButtonContent::builder().can_shrink(true).icon_name("mapsctrl-close-symbolic").label(t("End")).build()));
    end.connect_clicked(|_| nav::stop());
    actions.append(&end);
    if low {
        end.add_css_class("end-side");
        // Its word stays where there is room for it beside the speed: a cross alone looks like "close this panel".
        let wide = |w: &gtk::Widget| w.measure(gtk::Orientation::Horizontal, -1).1;
        if wide(speeds.upcast_ref()) + 10 + wide(actions.upcast_ref()) > crate::ui::panel_width(&h.win) - 40 {
            end.set_child(Some(&gtk::Image::from_icon_name("mapsctrl-close-symbolic")));
            end.set_tooltip_text(Some(t("End")));
            end.update_property(&[gtk::accessible::Property::Label(t("End"))]);
        }
        end.set_size_request(52, 52);
        actions.set_hexpand(true);
        actions.set_halign(gtk::Align::End);
        actions.set_valign(gtk::Align::End);
        speeds.append(&actions);
        card.append(&figures);
    } else {
        if crate::ui::widgets::large_text() {
            let tall = |w: &gtk::Widget| w.measure(gtk::Orientation::Vertical, -1).1;
            // (And the gap, the card's own edges and the margin under it.)
            let others = tall(speeds.upcast_ref()) + tall(actions.upcast_ref()) + 10 + 32 + 12;
            card.append(&crate::ui::below_position(&h.win, figures, others));
        } else {
            card.append(&figures);
        }
        card.append(&actions);
    }
    bottom.append(&card);
    // (The zoom buttons on top: the row of the speed is as wide as the window and would take their taps.)
    vec![crate::ui::half(&h.win, top, true), crate::ui::half(&h.win, bottom, false), right.upcast()]
}
