// SPDX-License-Identifier: GPL-3.0-only
//! Public transport in route planning (TransitPanel.kt): when to travel, and the journeys from Transitous
//! with their walks, lines, platforms, changes and delays.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::data::prefs;
use crate::i18n::{f, p, t};
use crate::nav::{self, PlanState, RouteStart};
use crate::transit::{self, Itinerary, Leg, Status, TransitTime};
use crate::ui::home::Home;
use crate::ui::number;
use crate::ui::{hbox, lbl, vbox};

const SOURCES_URL: &str = "https://transitous.org/sources/";

/// "Leave now", "Depart 14:30", "Arrive by 9:00 Tue": tap to change.
pub fn time_row(h: &Rc<Home>) -> gtk::Widget {
    let st = transit::state();
    let text = match st.time {
        TransitTime::Now => t("Leave now").to_string(),
        TransitTime::DepartAt(s) => f("Depart {time}", &[("time", &crate::fmt::day_time(s))]),
        TransitTime::ArriveBy(s) => f("Arrive by {time}", &[("time", &crate::fmt::day_time(s))]),
    };
    let b = gtk::Button::builder().css_classes(["map-button"]).margin_top(10).build();
    let r = hbox(10);
    r.set_margin_start(12);
    r.set_margin_end(12);
    let i = gtk::Image::from_icon_name("mapsctrl-schedule-symbolic");
    i.add_css_class("accent-text");
    r.append(&i);
    let l = lbl(&text, &[], 1);
    l.set_hexpand(true);
    r.append(&l);
    r.append(&lbl(t("Change"), &["accent-text", "heading"], 1));
    b.set_child(Some(&r));
    let hh = h.clone();
    b.connect_clicked(move |_| time_sheet(&hh, st.time));
    b.upcast()
}

fn choice(text: &str, on: bool, click: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().label(text).css_classes(["choice"]).build();
    if on {
        b.add_css_class("on");
    }
    b.connect_clicked(move |_| click());
    b
}

/// Leave now / depart at / arrive by, a day and a time.
fn time_sheet(h: &Rc<Home>, current: TransitTime) {
    let now = gtk::glib::DateTime::now_local().unwrap();
    let initial = match current {
        TransitTime::Now => now.clone(),
        TransitTime::DepartAt(s) | TransitTime::ArriveBy(s) => gtk::glib::DateTime::from_unix_local(s).unwrap_or(now.clone()),
    };
    let kind = Rc::new(Cell::new(match current {
        TransitTime::Now => 0,
        TransitTime::DepartAt(_) => 1,
        TransitTime::ArriveBy(_) => 2,
    }));
    let today = gtk::glib::DateTime::from_local(now.year(), now.month(), now.day_of_month(), 0, 0, 0.0).unwrap();
    let day0 = gtk::glib::DateTime::from_local(initial.year(), initial.month(), initial.day_of_month(), 0, 0, 0.0).unwrap();
    let offset = Rc::new(Cell::new(((day0.to_unix() - today.to_unix()) / 86400).clamp(0, 6)));
    let body = vbox(12);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(16);
    let kinds = hbox(8);
    kinds.set_homogeneous(true);
    let days = hbox(8);
    let days_sc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&days).build();
    let clock = hbox(6);
    clock.set_halign(gtk::Align::Center);
    let (hour, hh) = number::clock(0.0, 23.0, initial.hour() as f64);
    let (minute, mm) = number::clock(0.0, 59.0, initial.minute() as f64);
    [&hour, &minute].into_iter().for_each(crate::ui::passing::by);
    clock.append(&hour);
    clock.append(&lbl(":", &["title-2"], 1));
    clock.append(&minute);
    let time = vbox(6);
    time.append(&clock);
    time.append(&says_time(&hh, &mm, |_| {}));
    let render: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let r = {
        let (kinds, days, days_sc, time, kind, offset, render2) = (kinds.clone(), days.clone(), days_sc.clone(), time.clone(), kind.clone(), offset.clone(), render.clone());
        let today = today.clone();
        Rc::new(move || {
            crate::ui::clear(&kinds);
            for (i, l) in [t("Now"), t("Depart at"), t("Arrive by")].iter().enumerate() {
                let (k, rr) = (kind.clone(), render2.clone());
                kinds.append(&choice(l, kind.get() == i, move || {
                    k.set(i);
                    let f_now = rr.borrow().clone();
                    if let Some(f) = f_now.as_ref() {
                        f()
                    }
                }));
            }
            crate::ui::clear(&days);
            for d in 0..7i64 {
                let label = match d {
                    0 => t("Today").to_string(),
                    1 => t("Tomorrow").to_string(),
                    _ => today.add_days(d as i32).ok().map(|x| crate::i18n::format_date(&x, "%a %e")).unwrap_or_default(),
                };
                let (o, rr) = (offset.clone(), render2.clone());
                days.append(&choice(&label, offset.get() == d, move || {
                    o.set(d);
                    let f_now = rr.borrow().clone();
                    if let Some(f) = f_now.as_ref() {
                        f()
                    }
                }));
            }
            days_sc.set_visible(kind.get() != 0);
            time.set_visible(kind.get() != 0);
        }) as Rc<dyn Fn()>
    };
    render.replace(Some(r.clone()));
    r();
    body.append(&kinds);
    body.append(&days_sc);
    body.append(&time);
    let dialog: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let d2 = dialog.clone();
    let search = crate::ui::widgets::cta(t("Find journeys"), None, move |_| {
        let (hour, minute) = match number::time(&hh, &mm) {
            Ok(time) => time,
            Err(_) if kind.get() == 0 => (0, 0),
            Err(_) => return if hh.number().is_none() { hh.correct() } else { mm.correct() },
        };
        let at = today.add_days(offset.get() as i32).ok().and_then(|d| gtk::glib::DateTime::from_local(d.year(), d.month(), d.day_of_month(), hour as i32, minute as i32, 0.0).ok()).map(|d| d.to_unix()).unwrap_or(0);
        let tt = match kind.get() {
            1 => TransitTime::DepartAt(at),
            2 => TransitTime::ArriveBy(at),
            _ => TransitTime::Now,
        };
        let d_now = d2.borrow().clone();
        if let Some(d) = d_now.as_ref() {
            d.close();
        }
        nav::set_transit_time(tt);
    });
    body.append(&search);
    dialog.replace(Some(crate::ui::sheet(&h.win, t("When do you travel?"), &body)));
}

/// Below the hour and the minute: why what stands there is no time. `ok` hears whether it is one.
fn says_time(hour: &number::Field<gtk::SpinButton>, minute: &number::Field<gtk::SpinButton>, ok: impl Fn(bool) + 'static) -> gtk::Label {
    let below = gtk::Label::builder().css_classes(["error"]).wrap(true).justify(gtk::Justification::Center).build();
    let (h, m, l) = (hour.clone(), minute.clone(), below.clone());
    let look = std::rc::Rc::new(move || {
        let wrong = number::time(&h, &m).err();
        l.set_visible(wrong.is_some());
        l.set_label(&wrong.as_ref().map(|typed| crate::i18n::f("There is no time {time}.", &[("time", typed)])).unwrap_or_default());
        ok(wrong.is_none());
    });
    look();
    for field in [hour, minute] {
        let look = look.clone();
        field.on_change(move || look());
    }
    below
}

fn credit(h: &Rc<Home>) -> gtk::Widget {
    let b = gtk::Button::builder().label(t("Timetables: Transitous and its data sources ›")).css_classes(["flat", "caption", "muted"]).halign(gtk::Align::Start).margin_top(6).build();
    crate::ui::fit::button(&b);
    let w = h.win.clone();
    b.connect_clicked(move |_| crate::ui::open_url(&w, SOURCES_URL));
    b.upcast()
}

/// The bottom card in Transit mode.
pub fn results(h: &Rc<Home>, plan: &PlanState, b: &gtk::Box) {
    let st = transit::state();
    match &st.status {
        Status::Idle | Status::Loading => {
            let r = hbox(14);
            r.append(&adw::Spinner::builder().width_request(20).height_request(20).build());
            r.append(&lbl(t("Asking Transitous for journeys…"), &[], 2));
            b.append(&r);
            b.append(&credit(h));
        }
        Status::Failed { offline, busy } => {
            let r = hbox(10);
            let i = gtk::Image::from_icon_name("mapsctrl-cloud-off-symbolic");
            i.add_css_class("dim-label");
            r.append(&i);
            r.append(&lbl(if *busy { t("Transitous is busy") } else if *offline { t("No connection to Transitous") } else { t("Couldn't get journeys") }, &["heading"], 2));
            b.append(&r);
            b.append(&lbl(if *offline { t("Public transport journeys come from Transitous online. Check your connection and try again; car, bike and foot routes work offline.") } else { t("Transitous didn't send a usable answer. Try again in a moment.") }, &["muted"], 5));
            let tr = gtk::Button::builder().label(t("Try again")).css_classes(["map-button"]).margin_top(12).build();
            tr.connect_clicked(|_| nav::compute());
            b.append(&tr);
        }
        Status::Ready(p) => {
            let journeys = p.journeys();
            if journeys.is_empty() {
                b.append(&lbl(t("No public transport found"), &["heading"], 1));
                b.append(&lbl(t("Transitous found no journey for this time. Try another time, or check on transitous.org that the area's timetables are included."), &["muted"], 5));
                b.append(&credit(h));
                return;
            }
            let start_name = match &plan.start {
                RouteStart::MyLocation => t("My location").to_string(),
                RouteStart::At(p) => p.name.clone(),
            };
            let end_name = plan.destination.as_ref().map(|d| d.name.clone()).unwrap_or_default();
            let list = vbox(8);
            for (i, j) in journeys.iter().enumerate() {
                list.append(&journey(j, i == st.selected, i == st.selected && st.expanded, &start_name, &end_name, i));
            }
            list.append(&credit(h));
            let max = (h.win.widget().height().max(700) as f64 * 0.45) as i32;
            let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(max).child(&list).build();
            b.append(&sc);
        }
    }
}

fn hexcss(c: u32) -> String {
    format!("#{c:06X}")
}

/// The line's name on its own colour, like the signs at the stop.
fn line_badge(leg: &Leg) -> gtk::Widget {
    let r = hbox(4);
    r.add_css_class("line-badge");
    let bg = leg.color;
    let fg = leg.text_color.or_else(|| {
        bg.map(|c| {
            let (rr, g, bb) = (((c >> 16) & 0xff) as f64 / 255.0, ((c >> 8) & 0xff) as f64 / 255.0, (c & 0xff) as f64 / 255.0);
            if 0.2126 * rr + 0.7152 * g + 0.0722 * bb > 0.55 { 0x0B0B0D } else { 0xFFFFFF }
        })
    });
    let css = gtk::CssProvider::new();
    let rule = match (bg, fg) {
        (Some(b), Some(f)) => format!("box {{ background: {}; color: {}; }}", hexcss(b), hexcss(f)),
        _ => "box { background: var(--window-fg-color); color: var(--window-bg-color); }".to_string(),
    };
    css.load_from_string(&rule);
    #[allow(deprecated)]
    r.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    r.append(&gtk::Image::from_icon_name(leg.kind.icon()));
    if let Some(l) = &leg.line {
        r.append(&gtk::Label::new(Some(l)));
    }
    r.upcast()
}

fn journey(j: &Itinerary, selected: bool, expanded: bool, start_name: &str, end_name: &str, index: usize) -> gtk::Widget {
    let units = prefs::load().units;
    let card = vbox(6);
    card.add_css_class("journey");
    if selected {
        card.add_css_class("selected");
    }
    let top = hbox(10);
    let left = vbox(6);
    left.set_hexpand(true);
    left.append(&lbl(&format!("{} – {}", crate::fmt::clock(j.start), crate::fmt::clock(j.end)), &["readout-value"], 1));
    let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(12).row_spacing(4).column_spacing(4).can_target(false).build();
    for (i, leg) in j.legs.iter().filter(|l| !l.stay_on_board).enumerate() {
        if i > 0 {
            flow.append(&gtk::Image::from_icon_name("mapsctrl-chevron-right-symbolic"));
        }
        if leg.kind.is_transit() {
            flow.append(&line_badge(leg));
        } else {
            let im = gtk::Image::from_icon_name(leg.kind.icon());
            im.add_css_class("dim-label");
            flow.append(&im);
        }
    }
    left.append(&flow);
    top.append(&left);
    let right = vbox(0);
    right.set_halign(gtk::Align::End);
    right.append(&lbl(&crate::fmt::duration(j.duration_s() as f64), &["heading"], 1));
    let sub = if j.transit_legs().is_empty() {
        t("Walk only").to_string()
    } else if j.transfers == 0 {
        t("Direct").to_string()
    } else {
        p("{n} change", "{n} changes", j.transfers, &[])
    };
    right.append(&lbl(&sub, &["caption", "muted"], 1));
    top.append(&right);
    card.append(&top);
    if let Some(first) = j.transit_legs().first() {
        if !expanded {
            let platform = first.from.track.clone().or_else(|| first.from.scheduled_track.clone());
            let text = match platform {
                Some(pf) => f("{time} from {stop}, platform {platform}", &[("time", &crate::fmt::clock(first.start)), ("stop", &first.from.name), ("platform", &pf)]),
                None => f("{time} from {stop}", &[("time", &crate::fmt::clock(first.start)), ("stop", &first.from.name)]),
            };
            card.append(&lbl(&text, &["caption", "muted"], 2));
        }
    }
    if expanded {
        let n = j.legs.len();
        for (i, leg) in j.legs.iter().enumerate() {
            leg_rows(&card, leg, if i == 0 { Some(start_name) } else { None }, if i == n - 1 { Some(end_name) } else { None }, units);
        }
    }
    let b = gtk::Button::builder().css_classes(["flat"]).child(&card).build();
    b.connect_clicked(move |_| transit::select(index));
    b.upcast()
}

fn leg_rows(card: &gtk::Box, leg: &Leg, start_name: Option<&str>, end_name: Option<&str>, units: crate::routing::Units) {
    let to_name = end_name.map(str::to_string).unwrap_or_else(|| leg.to.name.clone());
    let row = hbox(8);
    let tl = lbl(&crate::fmt::clock(leg.start), &["mono"], 1);
    tl.set_width_chars(6);
    tl.set_valign(gtk::Align::Start);
    row.append(&tl);
    let col = vbox(2);
    col.set_hexpand(true);
    if !leg.kind.is_transit() {
        let r = hbox(6);
        let im = gtk::Image::from_icon_name(leg.kind.icon());
        im.add_css_class("dim-label");
        r.append(&im);
        let dur = crate::fmt::duration(leg.duration_s() as f64);
        let text = match leg.distance_m {
            Some(d) => f("Walk {time} ({distance}) to {place}", &[("time", &dur), ("distance", &crate::fmt::distance(d, units)), ("place", &to_name)]),
            None => f("Walk {time} to {place}", &[("time", &dur), ("place", &to_name)]),
        };
        r.append(&lbl(&text, &[], 3));
        col.append(&r);
    } else {
        if leg.stay_on_board {
            col.append(&lbl(t("Stay on board"), &["caption", "muted"], 1));
        }
        col.append(&lbl(start_name.unwrap_or(&leg.from.name), &["heading"], 2));
        if let Some(pf) = leg.from.track.clone().or_else(|| leg.from.scheduled_track.clone()) {
            let changed = matches!((&leg.from.track, &leg.from.scheduled_track), (Some(a), Some(b)) if a != b);
            let text = f("Platform {platform}", &[("platform", &pf)]) + &if changed { format!(" · {}", t("changed")) } else { String::new() };
            col.append(&lbl(&text, &["mono", if changed { "error-text" } else { "muted" }], 1));
        }
        let r = hbox(8);
        r.append(&line_badge(leg));
        let dir = leg.headsign.as_ref().map(|hs| f("to {place}", &[("place", hs)])).unwrap_or_else(|| leg.line_long_name.clone().unwrap_or_default());
        r.append(&lbl(&dir, &[], 2));
        col.append(&r);
        let mut extra = vec![p("{n} stop", "{n} stops", (leg.intermediate_stops + 1) as i64, &[]), crate::fmt::duration(leg.duration_s() as f64)];
        if let Some(a) = &leg.agency {
            extra.push(a.clone());
        }
        col.append(&lbl(&extra.join(" · "), &["caption", "muted"], 2));
        if leg.cancelled {
            col.append(&lbl(t("Cancelled"), &["caption", "error-text"], 1));
        } else if leg.delayed_minutes().unwrap_or(0) > 0 {
            col.append(&lbl(&f("{n} min late", &[("n", &leg.delayed_minutes().unwrap_or(0))]), &["caption", "error-text"], 1));
        } else if leg.real_time {
            col.append(&lbl(t("On time"), &["caption", "muted"], 1));
        }
    }
    row.append(&col);
    card.append(&row);
    if leg.kind.is_transit() {
        let r2 = hbox(8);
        let tl = lbl(&crate::fmt::clock(leg.end), &["mono"], 1);
        tl.set_width_chars(6);
        r2.append(&tl);
        let c = vbox(0);
        c.append(&lbl(&f("Get off at {place}", &[("place", &to_name)]), &[], 2));
        if let Some(pf) = leg.to.track.clone().or_else(|| leg.to.scheduled_track.clone()) {
            c.append(&lbl(&f("Platform {platform}", &[("platform", &pf)]), &["mono", "muted"], 1));
        }
        r2.append(&c);
        card.append(&r2);
    }
}
