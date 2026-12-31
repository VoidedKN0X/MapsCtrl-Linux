// SPDX-License-Identifier: GPL-3.0-only
//! Route planning (RoutePanel.kt): from, stops and to at the top with the travel mode, the result with
//! Start at the bottom; route options, other routes, the elevation of the route and the routing data.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::prefs;
use crate::i18n::{f, p, t};
use crate::nav::{self, AltState, PlanState, PlanStatus, RouteStart, MAX_STOPS};
use crate::routing::{self, TravelMode};
use crate::search::{self, Place};
use crate::ui::home::Home;
use crate::ui::{hbox, lbl, square, vbox, whole};

/// "From", "Via", "To": whole in every language, and all as wide as the widest.
fn end_name(text: &str) -> gtk::Label {
    let l = crate::ui::widgets::label(text);
    l.set_ellipsize(gtk::pango::EllipsizeMode::None);
    l
}

/// With large text the place has the line to itself ("Ma po…" was left of it); the sign in front tells which end it is.
fn under(name: &gtk::Label, place: &gtk::Label) {
    name.set_visible(false);
    place.set_wrap(true);
    place.set_lines(2);
    place.update_property(&[gtk::accessible::Property::Label(&format!("{}: {}", name.label(), place.label()))]);
}

fn end_row(names: &gtk::SizeGroup, label: &str, value: &str, icon: &str, divided: bool, muted: bool, on: Option<Box<dyn Fn()>>) -> gtk::Widget {
    let r = hbox(10);
    r.add_css_class("end-row");
    if divided {
        r.add_css_class("divided");
    }
    let i = gtk::Image::from_icon_name(icon);
    i.add_css_class("accent-text");
    r.append(&i);
    let l = end_name(label);
    names.add_widget(&l);
    r.append(&l);
    let v = lbl(value, if muted { &["muted"] } else { &[] }, 1);
    v.set_hexpand(true);
    r.append(&v);
    if crate::ui::widgets::large_text() {
        under(&l, &v);
    }
    match on {
        Some(f) => {
            let b = gtk::Button::builder().css_classes(["flat"]).child(&r).build();
            b.connect_clicked(move |_| f());
            b.upcast()
        }
        None => r.upcast(),
    }
}

fn mode_chip(icon: &str, label: &str, on: bool, click: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["mode-chip"]).hexpand(true).build();
    if on {
        b.add_css_class("on");
    }
    let c = vbox(2);
    c.set_valign(gtk::Align::Center);
    c.append(&gtk::Image::from_icon_name(icon));
    // (A name too wide for its chip at large text goes on in a second line: "Bus/train" in French.)
    let l = gtk::Label::builder().label(label).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).build();
    c.append(&l);
    b.set_child(Some(&c));
    b.connect_clicked(move |_| click());
    b
}

pub fn build(h: &Rc<Home>, plan: &PlanState) -> Vec<gtk::Widget> {
    let cfg = prefs::load();
    // Transit hidden in Settings while it was picked: back to the usual mode.
    if !cfg.transit_enabled && plan.transit {
        let m = plan.mode;
        glib::idle_add_local_once(move || nav::set_mode(m));
    }
    // ---- Top: from / to / mode.
    let top = vbox(0);
    top.add_css_class("sheet");
    top.set_valign(gtk::Align::Start);
    let row = hbox(12);
    let back = square("go-previous-symbolic", t("Back"), nav::close);
    back.set_valign(gtk::Align::Start);
    row.append(&back);
    let ends = vbox(0);
    ends.set_hexpand(true);
    let start_text = match &plan.start {
        RouteStart::MyLocation => t("My location").to_string(),
        RouteStart::At(p) => p.name.clone(),
    };
    let hh = h.clone();
    let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    ends.append(&end_row(&names, t("From"), if h.pick_start.get() { t("Tap the map…") } else { &start_text }, "mapsctrl-my-location-symbolic", false, false, Some(Box::new(move || start_sheet(&hh, true)))));
    for (i, s) in plan.stops.iter().enumerate() {
        let r = hbox(6);
        r.add_css_class("end-row");
        r.add_css_class("divided");
        let ic = gtk::Image::from_icon_name("mapsctrl-dot-symbolic");
        ic.add_css_class("accent-text");
        r.append(&ic);
        let l = end_name(t("Via"));
        names.add_widget(&l);
        r.append(&l);
        let v = lbl(&s.name, &[], 1);
        v.set_hexpand(true);
        r.append(&v);
        if crate::ui::widgets::large_text() {
            under(&l, &v);
        }
        if i > 0 {
            let up = gtk::Button::builder().icon_name("mapsctrl-arrow-up-symbolic").tooltip_text(t("Move stop earlier")).css_classes(["flat"]).build();
            up.connect_clicked(move |_| nav::move_stop(i, true));
            r.append(&up);
        }
        let rm = gtk::Button::builder().icon_name("mapsctrl-close-symbolic").tooltip_text(t("Remove stop")).css_classes(["flat"]).build();
        rm.connect_clicked(move |_| nav::remove_stop(i));
        r.append(&rm);
        ends.append(&r);
    }
    if !plan.transit && (plan.stops.len() < MAX_STOPS || h.pick_stop.get()) {
        let hh = h.clone();
        ends.append(&end_row(&names, t("Via"), if h.pick_stop.get() { t("Tap the map…") } else { t("Add a stop") }, "mapsctrl-add-location-symbolic", true, !h.pick_stop.get(), Some(Box::new(move || start_sheet(&hh, false)))));
    }
    ends.append(&end_row(&names, t("To"), plan.destination.as_ref().map(|d| d.name.as_str()).unwrap_or(""), "mapsctrl-place-symbolic", true, false, None));
    row.append(&ends);
    if matches!(plan.start, RouteStart::At(_)) {
        let sw = square("mapsctrl-swap-vert-symbolic", t("Swap start and destination"), nav::swap);
        sw.set_valign(gtk::Align::Center);
        row.append(&sw);
    }
    top.append(&row);
    // (All as wide as the widest name; at a large text size they go on in a second row instead of breaking a word.)
    let modes = adw::WrapBox::builder().child_spacing(8).line_spacing(8).justify(adw::JustifyMode::Fill).justify_last_line(true).margin_top(12).build();
    let same = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    for m in TravelMode::ALL {
        let on = !plan.transit && plan.mode == m;
        let chip = mode_chip(m.icon(), m.label(), on, move || nav::set_mode(m));
        same.add_widget(&chip);
        modes.append(&chip);
    }
    if cfg.transit_enabled {
        let on = plan.transit;
        let chip = mode_chip("mapsctrl-transit-symbolic", t("Transit"), on, move || {
            if !on {
                nav::set_transit()
            }
        });
        same.add_widget(&chip);
        modes.append(&chip);
    }
    top.append(&modes);
    if plan.transit {
        top.append(&crate::ui::transit_ui::time_row(h));
    } else {
        let active = routing::active_avoid(plan.mode, &cfg.avoid());
        let b = gtk::Button::builder().css_classes(["flat"]).margin_top(6).build();
        let text = if active.is_empty() { t("Route options").to_string() } else { f("Avoiding {list}", &[("list", &active.iter().map(|a| a.name()).collect::<Vec<_>>().join(", "))]) };
        let c = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        c.append(&gtk::Image::from_icon_name("mapsctrl-tune-symbolic"));
        c.append(&gtk::Label::builder().label(text).xalign(0.0).build());
        b.set_child(Some(&c));
        crate::ui::fit::button(&b);
        if !active.is_empty() {
            b.add_css_class("accent-text");
        }
        let (hh, mode) = (h.clone(), plan.mode);
        b.connect_clicked(move |_| options_sheet(&hh, mode));
        top.append(&b);
    }
    // ---- Bottom: status and Start.
    let bottom = vbox(0);
    bottom.add_css_class("sheet");
    bottom.set_valign(gtk::Align::End);
    bottom.set_margin_bottom(12);
    if plan.transit && !matches!(plan.status, PlanStatus::NoLocation) {
        crate::ui::transit_ui::results(h, plan, &bottom);
    } else {
        status(h, plan, &bottom);
    }
    vec![crate::ui::half(&h.win, top, true), crate::ui::half(&h.win, bottom, false)]
}

fn busy_row(text: &str) -> gtk::Widget {
    let r = hbox(14);
    r.append(&adw::Spinner::builder().width_request(20).height_request(20).build());
    r.append(&lbl(text, &[], 2));
    r.upcast()
}

fn status(h: &Rc<Home>, plan: &PlanState, b: &gtk::Box) {
    let units = prefs::load().units;
    match &plan.status {
        PlanStatus::Idle | PlanStatus::Computing => b.append(&busy_row(t("Finding a route…"))),
        PlanStatus::NoLocation => {
            b.append(&lbl(t("Where do you start?"), &["heading"], 1));
            let allowed = crate::location::has_permission();
            b.append(&lbl(if allowed { t("Waiting for your position. You can also choose a start point.") } else { t("Allow location to start from where you are, or choose a start point.") }, &["muted"], 4));
            let r = hbox(10);
            r.set_margin_top(12);
            r.set_homogeneous(true);
            if !allowed {
                r.append(&crate::ui::widgets::cta(t("Allow location"), None, |_| crate::location::restart()));
            }
            let hh = h.clone();
            let c = gtk::Button::builder().label(t("Choose start")).css_classes(["map-button"]).build();
            c.connect_clicked(move |_| start_sheet(&hh, true));
            r.append(&c);
            b.append(&r);
            // Starts by itself once a position comes in.
            crate::bus::watch(b, crate::bus::Topic::Location, || {
                if matches!(nav::plan().status, PlanStatus::NoLocation) && crate::location::fix().is_some() {
                    nav::compute();
                }
            });
        }
        PlanStatus::NeedSegments { tiles, sizes, size_error } => {
            b.append(&crate::ui::widgets::label(t("Routing data")));
            b.append(&lbl(t("Download routing data first"), &["heading"], 2));
            let total: u64 = sizes.as_ref().map(|s| s.iter().map(|x| x.1).sum()).unwrap_or(0);
            let body = match sizes {
                None => f("This route needs {n} routing tile(s) from brouter.de. Checking the size…", &[("n", &tiles.len())]),
                Some(_) if *size_error => f("This route needs {n} routing tile(s) from brouter.de. The size couldn't be checked; they are usually 50 to 300 MB each.", &[("n", &tiles.len())]),
                Some(s) if s.len() < tiles.len() => t("brouter.de has no routing data for part of this route.").to_string(),
                Some(_) => f("This route needs {n} routing tile(s) from brouter.de, {size} in all. They cover large areas, so one download serves many routes.", &[("n", &tiles.len()), ("size", &crate::fmt::bytes(total))]),
            };
            b.append(&lbl(&body, &["muted"], 6));
            let mut sorted = tiles.clone();
            sorted.sort();
            b.append(&lbl(&sorted.join("  "), &["mono", "muted"], 3));
            let label = if total > 0 { f("Download {size}", &[("size", &crate::fmt::bytes(total))]) } else { t("Download").to_string() };
            let d = crate::ui::widgets::cta(&label, Some("mapsctrl-download-symbolic"), |_| nav::download_segments());
            d.set_margin_top(12);
            d.set_sensitive(sizes.as_ref().is_some_and(|s| *size_error || s.len() == tiles.len()));
            b.append(&d);
        }
        PlanStatus::DownloadingSegments => {
            let prog = crate::data::segments::progress();
            let (done, total) = prog.values().fold((0u64, 0u64), |a, p| (a.0 + p.0, a.1 + p.1.max(0) as u64));
            b.append(&lbl(t("Downloading routing data…"), &["heading"], 1));
            let pb = crate::ui::widgets::progress(if total > 0 { done as f64 / total as f64 } else { 0.0 }, "accent");
            pb.set_margin_top(10);
            b.append(&pb);
            let r = hbox(0);
            let l = lbl(&if total > 0 { format!("{} / {}", crate::fmt::bytes(done), crate::fmt::bytes(total)) } else { crate::fmt::bytes(done) }, &["mono", "muted"], 1);
            l.set_hexpand(true);
            r.append(&l);
            let c = gtk::Button::builder().label(t("Cancel")).css_classes(["flat"]).build();
            c.connect_clicked(|_| crate::data::segments::cancel());
            r.append(&c);
            b.append(&r);
            crate::bus::watch(b, crate::bus::Topic::Segments, {
                let pb = pb.clone();
                let l = l.clone();
                move || {
                    let prog = crate::data::segments::progress();
                    let (done, total) = prog.values().fold((0u64, 0u64), |a, p| (a.0 + p.0, a.1 + p.1.max(0) as u64));
                    pb.set_fraction(if total > 0 { done as f64 / total as f64 } else { 0.0 });
                    l.set_label(&if total > 0 { format!("{} / {}", crate::fmt::bytes(done), crate::fmt::bytes(total)) } else { crate::fmt::bytes(done) });
                }
            });
        }
        PlanStatus::Failed(detail) => {
            b.append(&lbl(t("No route found"), &["heading"], 1));
            b.append(&lbl(t("There may be no road or path between these points, or the routing data doesn't cover them."), &["muted"], 4));
            if !detail.trim().is_empty() {
                b.append(&lbl(detail, &["mono", "muted", "caption"], 3));
            }
            let r = gtk::Button::builder().label(t("Try again")).css_classes(["map-button"]).margin_top(12).build();
            r.connect_clicked(|_| nav::compute());
            b.append(&r);
        }
        PlanStatus::Ready(first) => {
            let r = plan.chosen().unwrap_or_else(|| first.clone());
            // (The distance goes under the time when both don't fit; the time is always whole.)
            let row = adw::WrapBox::builder().child_spacing(12).build();
            row.append(&whole(&h.win, &crate::fmt::duration(r.duration_s), &["readout-big"], 72));
            let d = lbl(&crate::fmt::distance(r.distance_m, units), &["title-3", "muted"], 1);
            d.set_valign(gtk::Align::End);
            row.append(&d);
            b.append(&row);
            b.append(&lbl(&f("Arrive at {time}", &[("time", &crate::fmt::arrival(r.duration_s))]), &["mono", "muted"], 1));
            alternatives(plan, b);
            elevation(&r, b);
            if r.mode == TravelMode::Moped {
                let m = hbox(8);
                m.set_margin_top(8);
                let i = gtk::Image::from_icon_name("mapsctrl-info-symbolic");
                i.add_css_class("dim-label");
                i.set_valign(gtk::Align::Start);
                m.append(&i);
                m.append(&lbl(t("Moped routes follow the Belgian rules for a class A moped (25 km/h): cycle paths where there are any, never motorways or motor roads, and no roads closed to mopeds. MapsCtrl can only go by the map data: check the route against the local rules and the road signs, they always come first."), &["caption", "muted"], 12));
                b.append(&m);
            }
            let hh = h.clone();
            let start = crate::ui::widgets::cta(t("Start"), Some("mapsctrl-navigation-symbolic"), move |_| {
                let pl = nav::plan();
                let (Some(r), Some(dest)) = (pl.chosen(), pl.destination.clone()) else { return };
                if crate::location::denied() {
                    crate::location::restart();
                }
                hh.selected.replace(None);
                let stops = pl.stops.clone();
                nav::close();
                nav::start(r, dest, stops, false, None);
            });
            start.set_margin_top(14);
            b.append(&start);
            if matches!(plan.start, RouteStart::At(_)) {
                b.append(&lbl(t("Navigation follows your position; the route was planned from the start point you chose."), &["caption", "muted"], 3));
            }
        }
    }
}

fn alternatives(plan: &PlanState, b: &gtk::Box) {
    let units = prefs::load().units;
    let routes = plan.routes();
    if routes.len() > 1 {
        let row = hbox(8);
        row.set_margin_top(10);
        row.set_homogeneous(true);
        for (i, r) in routes.iter().enumerate() {
            let on = i == plan.selected;
            let bt = gtk::Button::builder().css_classes(["choice"]).build();
            if on {
                bt.add_css_class("on");
            }
            let c = vbox(0);
            c.append(&lbl(&crate::fmt::duration(r.duration_s), &["heading"], 1));
            c.append(&lbl(&crate::fmt::distance(r.distance_m, units), &["caption"], 1));
            bt.set_child(Some(&c));
            bt.connect_clicked(move |_| nav::select(i));
            row.append(&bt);
        }
        b.append(&row);
    }
    match plan.alt_state {
        AltState::None => {
            let bt = gtk::Button::builder().label(t("Other routes")).css_classes(["flat", "accent-text"]).halign(gtk::Align::Start).build();
            bt.connect_clicked(|_| nav::find_alternatives());
            b.append(&bt);
        }
        AltState::Computing => {
            let r = hbox(10);
            r.set_margin_top(10);
            r.append(&adw::Spinner::builder().width_request(20).height_request(20).build());
            r.append(&lbl(t("Looking for other routes…"), &["caption", "muted"], 1));
            b.append(&r);
        }
        AltState::Done if routes.len() < 2 => b.append(&lbl(t("No other routes found."), &["caption", "muted"], 1)),
        AltState::Done => {}
    }
}

/// The route's climb and descent; tap for its elevation profile.
fn elevation(r: &routing::Route, b: &gtk::Box) {
    let Some(profile) = r.elevation_profile() else { return };
    let units = prefs::load().units;
    let exp = gtk::Expander::builder().margin_top(6).build();
    let head = hbox(10);
    let i = gtk::Image::from_icon_name("mapsctrl-terrain-symbolic");
    i.add_css_class("accent-text");
    head.append(&i);
    let (up, down) = (crate::fmt::height(profile.ascent, units), crate::fmt::height(profile.descent, units));
    let words = f("Elevation: ↑ {up} ↓ {down}", &[("up", &up), ("down", &down)]);
    // (With large text only the figures fit beside the mountain.)
    let l = lbl(&if crate::ui::widgets::large_text() { format!("↑ {up} ↓ {down}") } else { words.clone() }, &["heading"], 1);
    l.update_property(&[gtk::accessible::Property::Label(&words)]);
    head.append(&l);
    exp.set_label_widget(Some(&head));
    exp.set_child(Some(&crate::ui::chart::elevation(&profile, units)));
    b.append(&exp);
}

/// What routes avoid, for the travel mode that's picked.
fn options_sheet(h: &Rc<Home>, mode: TravelMode) {
    let body = vbox(6);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(16);
    body.append(&lbl(t("Only what this travel mode's routing can avoid is shown. The route avoids these where it can; when there's no other way, it may still use them."), &["caption", "muted"], 6));
    let g = crate::ui::widgets::Group::new(None);
    let cfg = prefs::load();
    for a in routing::supported_avoid(mode) {
        g.add(&crate::ui::widgets::switch_row(a.label(), None, None, cfg.avoid().contains(&a), move |v| {
            prefs::update(|p| p.set_avoid(a, v));
            nav::options_changed();
        }));
    }
    g.root.set_margin_top(0);
    g.list.set_margin_start(0);
    g.list.set_margin_end(0);
    body.append(&g.root);
    if mode == TravelMode::Car {
        body.append(&lbl(t("The car routing has no switch for ferries."), &["caption", "muted"], 3));
    }
    if mode == TravelMode::Moped {
        body.append(&lbl(t("Mopeds never use motorways or motor roads, so there's nothing to switch for those, or for tolls."), &["caption", "muted"], 4));
    }
    crate::ui::sheet(&h.win, t("Route options"), &body);
}

/// Where to start (or a stop): your position, a point on the map, or a place or coordinates you type.
fn start_sheet(h: &Rc<Home>, for_start: bool) {
    let body = vbox(6);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(16);
    let dialog: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let close = {
        let d = dialog.clone();
        move || {
            let d_now = d.borrow().clone();
            if let Some(d) = d_now.as_ref() {
                d.close();
            }
        }
    };
    if for_start {
        let c = close.clone();
        body.append(&crate::ui::tap_row("mapsctrl-my-location-symbolic", t("My location"), None, move || {
            c();
            if crate::location::denied() {
                crate::location::restart();
            }
            nav::set_start(RouteStart::MyLocation);
        }));
    }
    let (c, hh) = (close.clone(), h.clone());
    body.append(&crate::ui::tap_row("mapsctrl-touch-symbolic", t("Pick a point on the map"), None, move || {
        c();
        if for_start {
            hh.pick_start.set(true);
            hh.pick_stop.set(false);
        } else {
            hh.pick_stop.set(true);
            hh.pick_start.set(false);
        }
        crate::bus::emit(crate::bus::Topic::Plan);
    }));
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Place or coordinates")).margin_top(10).build();
    entry.update_property(&[gtk::accessible::Property::Label(t("Search a place or type coordinates"))]);
    crate::ui::hint::fits(&entry);
    body.append(&entry);
    let list = vbox(0);
    body.append(&list);
    let generation = Rc::new(std::cell::Cell::new(0u64));
    entry.connect_search_changed(move |e| {
        let q = e.text().to_string();
        let g = generation.get() + 1;
        generation.set(g);
        crate::ui::clear(&list);
        if q.trim().is_empty() {
            return;
        }
        let (list, generation, close) = (list.clone(), generation.clone(), close.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if generation.get() != g {
                return;
            }
            let near = crate::location::fix().map(|f| f.point);
            crate::rt::spawn_local(async move {
                let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || search::search(&q, near)).await.unwrap_or_default() }).await;
                if generation.get() != g {
                    return;
                }
                crate::ui::clear(&list);
                for res in r.into_iter().take(30) {
                    let place: Place = res.place.clone();
                    let sub = place.address().or_else(|| place.category.clone());
                    let close = close.clone();
                    let name = place.name.clone();
                    list.append(&crate::ui::tap_row("mapsctrl-place-symbolic", &name, sub.as_deref(), move || {
                        close();
                        if for_start {
                            nav::set_start(RouteStart::At(place.clone()));
                        } else {
                            nav::add_stop(place.clone());
                        }
                    }));
                }
            });
        });
    });
    let title = if for_start { t("Choose start") } else { t("Add a stop") };
    dialog.replace(Some(crate::ui::sheet(&h.win, title, &body)));
    let _ = p;
}
