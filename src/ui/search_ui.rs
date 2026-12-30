// SPDX-License-Identifier: GPL-3.0-only
//! Offline search (SearchScreen.kt): names, addresses, categories and coordinates from the downloaded
//! search data, quick categories, "Open now", Home and Work and recent searches.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::prefs;
use crate::geo::{self, LatLon};
use crate::i18n::{f, t};
use crate::saved::{self, ROLE_HOME, ROLE_WORK};
use crate::search::{self, opening_hours, Place, QuickCategory, SearchResult};
use crate::ui::home::{self, Home};
use crate::ui::{hbox, lbl, square, vbox};

struct S {
    h: Rc<Home>,
    list: gtk::Box,
    entry: gtk::SearchEntry,
    all: RefCell<Vec<SearchResult>>,
    open_now: Cell<bool>,
    busy: Cell<bool>,
    generation: Cell<u64>,
}

fn near(h: &Home) -> LatLon {
    crate::location::fix().map(|f| f.point).unwrap_or_else(|| h.map.camera().center)
}

/// A place you picked: remembered under Recent (when that's on), shown on the map.
fn pick(s: &Rc<S>, place: Place) {
    if prefs::load().keep_recent_searches && place.saved_id.is_none() {
        saved::add_recent(&place);
    }
    let h = s.h.clone();
    home::close_search(&h);
    home::set_tab(&h, "map");
    home::select(&h, Some(place), true);
}

pub fn show(h: &Rc<Home>) {
    let layer = &h.search_layer;
    crate::ui::clear(layer);
    let top = hbox(10);
    top.set_margin_start(20);
    top.set_margin_end(20);
    top.set_margin_top(12);
    top.set_margin_bottom(12);
    let hh = h.clone();
    top.append(&square("go-previous-symbolic", t("Back"), move || home::close_search(&hh)));
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Place, address, coordinates")).hexpand(true).text(h.query.borrow().as_str()).build();
    entry.update_property(&[gtk::accessible::Property::Label(t("Search places, addresses, coordinates"))]);
    crate::ui::hint::fits(&entry);
    top.append(&entry);
    layer.append(&top);
    let list = vbox(0);
    let s = Rc::new(S { h: h.clone(), list: list.clone(), entry: entry.clone(), all: RefCell::new(vec![]), open_now: Cell::new(false), busy: Cell::new(false), generation: Cell::new(0) });
    // Chips: Open now and the quick categories.
    let chips = hbox(8);
    chips.set_margin_start(20);
    chips.set_margin_end(20);
    let open = gtk::ToggleButton::builder().label(t("Open now")).css_classes(["search-chip"]).build();
    let s2 = s.clone();
    open.connect_toggled(move |b| {
        s2.open_now.set(b.is_active());
        filter(&s2);
    });
    chips.append(&open);
    for cat in QuickCategory::ALL {
        let b = gtk::Button::builder().label(cat.label()).css_classes(["search-chip"]).build();
        let s2 = s.clone();
        b.connect_clicked(move |_| {
            // First: emptying the field starts a search of its own, which would throw this one's answer away.
            s2.entry.set_text("");
            let g = s2.generation.get() + 1;
            s2.generation.set(g);
            s2.busy.set(true);
            render(&s2);
            let n = near(&s2.h);
            let s3 = s2.clone();
            crate::rt::spawn_local(async move {
                let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || search::category(cat, n)).await.unwrap_or_default() }).await;
                if s3.generation.get() == g {
                    s3.busy.set(false);
                    s3.all.replace(r);
                    filter(&s3);
                }
            });
        });
        chips.append(&b);
    }
    let csc = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&chips).build();
    layer.append(&csc);
    crate::ui::room::only_with(h.win.widget(), &csc);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list).build();
    sc.set_margin_top(8);
    layer.append(&sc);
    let s2 = s.clone();
    entry.connect_search_changed(move |e| {
        s2.h.query.replace(e.text().to_string());
        run(&s2);
    });
    let s2 = s.clone();
    entry.connect_activate(move |_| {
        if let Some(r) = s2.h.results.borrow().first().cloned() {
            pick(&s2, r.place);
        }
    });
    let s2 = s.clone();
    entry.connect_stop_search(move |_| home::close_search(&s2.h));
    run(&s);
    glib::idle_add_local_once(move || {
        entry.grab_focus();
    });
}

fn run(s: &Rc<S>) {
    let q = s.h.query.borrow().trim().to_string();
    let g = s.generation.get() + 1;
    s.generation.set(g);
    if q.is_empty() {
        s.all.replace(vec![]);
        s.busy.set(false);
        filter(s);
        return;
    }
    s.busy.set(true);
    let s2 = s.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
        if s2.generation.get() != g {
            return;
        }
        render(&s2);
        let n = near(&s2.h);
        let saved_hits: Vec<SearchResult> = saved::places().into_iter().filter(|p| p.name.to_lowercase().contains(&q.to_lowercase())).map(|p| SearchResult { distance: Some(geo::distance(n, p.point)), place: p.to_place() }).collect();
        let s3 = s2.clone();
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || search::search(&q, Some(n))).await.unwrap_or_default() }).await;
            if s3.generation.get() == g {
                let mut all = saved_hits;
                all.extend(r);
                s3.all.replace(all);
                s3.busy.set(false);
                filter(&s3);
            }
        });
    });
}

fn filter(s: &Rc<S>) {
    let all = s.all.borrow().clone();
    let shown: Vec<SearchResult> = if s.open_now.get() { all.into_iter().filter(|r| opening_hours::is_open_now(r.place.tags.get("opening_hours").map(|s| s.as_str())) == Some(true)).collect() } else { all };
    s.h.results.replace(shown);
    render(s);
}

fn message(icon: &str, title: &str, body: &str) -> gtk::Widget {
    let p = adw::StatusPage::builder().icon_name(icon).title(title).description(body).build();
    p.add_css_class("compact");
    p.upcast()
}

fn render(s: &Rc<S>) {
    crate::ui::clear(&s.list);
    let results = s.h.results.borrow().clone();
    let q = s.h.query.borrow().trim().to_string();
    let busy = s.busy.get();
    let has_data = search::has_search_data();
    let recent = if prefs::load().keep_recent_searches { saved::recent() } else { vec![] };
    let home_p = saved::role_place(ROLE_HOME);
    let work_p = saved::role_place(ROLE_WORK);
    let units = prefs::load().units;
    let n = near(&s.h);
    if q.is_empty() && results.is_empty() && !busy && (has_data || !recent.is_empty() || home_p.is_some() || work_p.is_some()) {
        // Home and Work, then Recent.
        let row = hbox(10);
        row.set_margin_start(20);
        row.set_margin_end(20);
        row.set_margin_top(8);
        row.set_homogeneous(true);
        for (icon, label, place) in [("mapsctrl-home-symbolic", t("Home"), home_p.clone()), ("mapsctrl-work-symbolic", t("Work"), work_p.clone())] {
            let b = gtk::Button::builder().css_classes(["shortcut"]).build();
            let r = hbox(10);
            let i = gtk::Image::from_icon_name(icon);
            if place.is_some() {
                i.add_css_class("accent-text");
            } else {
                i.add_css_class("dim-label");
            }
            r.append(&i);
            let c = vbox(0);
            c.append(&lbl(label, &["heading"], 1));
            c.append(&lbl(place.as_ref().map(|p| p.name.as_str()).unwrap_or(t("Not set")), &["caption", "muted"], 1));
            r.append(&c);
            b.set_child(Some(&r));
            b.set_sensitive(place.is_some());
            let s2 = s.clone();
            b.connect_clicked(move |_| {
                if let Some(p) = &place {
                    let h = s2.h.clone();
                    home::close_search(&h);
                    home::set_tab(&h, "map");
                    h.selected.replace(None);
                    crate::nav::open(p.to_place(), prefs::load().travel_mode, None);
                }
            });
            row.append(&b);
        }
        s.list.append(&row);
        if home_p.is_none() || work_p.is_none() {
            let l = lbl(t("Open a place and tap \"Set as home\" or \"Set as work\" for a one-tap route there."), &["caption", "muted"], 3);
            l.set_margin_start(20);
            l.set_margin_end(20);
            l.set_margin_top(4);
            s.list.append(&l);
        }
        if !recent.is_empty() {
            let hdr = hbox(0);
            hdr.set_margin_start(20);
            hdr.set_margin_end(8);
            hdr.set_margin_top(16);
            let l = crate::ui::widgets::label(t("Recent"));
            l.set_hexpand(true);
            hdr.append(&l);
            let clear = gtk::Button::builder().label(t("Clear")).css_classes(["flat"]).build();
            let w = s.h.win.clone();
            let s2 = s.clone();
            clear.connect_clicked(move |_| {
                let s3 = s2.clone();
                crate::ui::widgets::confirm(&w, t("Clear recent searches?"), Some(t("The list of places you picked in search is forgotten. Your saved places stay.")), t("Clear"), true, move || {
                    saved::clear_recent();
                    render(&s3);
                });
            });
            hdr.append(&clear);
            s.list.append(&hdr);
            for p in recent {
                let sub = [p.category.clone(), p.address()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let d = crate::fmt::distance(geo::distance(n, p.point), units);
                s.list.append(&result_row(s, "mapsctrl-history-symbolic", false, &p.name, &sub, Some(&d), p.clone()));
            }
        }
        return;
    }
    if busy && results.is_empty() {
        let sp = adw::Spinner::builder().width_request(32).height_request(32).margin_top(32).halign(gtk::Align::Center).build();
        s.list.append(&sp);
        return;
    }
    if !has_data && results.is_empty() {
        s.list.append(&message("mapsctrl-search-off-symbolic", t("No search data yet"), t("Search works offline with the search data that comes with each map. Download a map in Downloads, with \"Search data\" on. Coordinates work without it.")));
        return;
    }
    let all_n = s.all.borrow().len();
    if s.open_now.get() && results.is_empty() && all_n > 0 && !busy {
        s.list.append(&message("mapsctrl-search-off-symbolic", t("Nothing open right now"), &f("None of the {n} places found is open by its listed hours. Places without opening hours in the map data, or with hours MapsCtrl can't read (holidays, months, dates), are left out while \"Open now\" is on.", &[("n", &all_n)])));
        return;
    }
    if results.is_empty() && !q.is_empty() && !busy {
        s.list.append(&message("mapsctrl-search-off-symbolic", t("Nothing found"), t("Try another spelling, a street name, a category such as \"pharmacy\", or coordinates.")));
        return;
    }
    if results.len() > 1 {
        let b = gtk::Button::builder().css_classes(["flat"]).build();
        b.set_child(Some(&adw::ButtonContent::builder().icon_name("mapsctrl-map-symbolic").label(f("Show all {n} on the map", &[("n", &results.len())])).halign(gtk::Align::Start).build()));
        crate::ui::fit::button(&b);
        b.add_css_class("accent-text");
        b.set_margin_start(8);
        let s2 = s.clone();
        b.connect_clicked(move |_| {
            let h = s2.h.clone();
            let pts: Vec<LatLon> = h.results.borrow().iter().map(|r| r.place.point).collect();
            home::close_search(&h);
            home::set_tab(&h, "map");
            h.map.fit(&pts, 17.0, 0.25, 0.25);
        });
        s.list.append(&b);
    }
    for r in results {
        let status = match opening_hours::is_open_now(r.place.tags.get("opening_hours").map(|s| s.as_str())) {
            Some(true) => Some(t("Open now").to_string()),
            Some(false) => Some(t("Closed now").to_string()),
            None => None,
        };
        let sub = [status, r.place.category.clone(), r.place.address()].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let d = r.distance.map(|d| crate::fmt::distance(d, units));
        s.list.append(&result_row(s, "mapsctrl-place-symbolic", r.place.saved_id.is_some(), &r.place.name, &sub, d.as_deref(), r.place.clone()));
    }
}

fn result_row(s: &Rc<S>, icon: &str, accent: bool, name: &str, sub: &str, dist: Option<&str>, place: Place) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["flat", "result-row"]).build();
    let r = hbox(14);
    let i = gtk::Image::from_icon_name(icon);
    i.add_css_class(if accent { "accent-text" } else { "dim-label" });
    r.append(&i);
    let c = vbox(0);
    c.set_hexpand(true);
    c.append(&lbl(name, &[], 1));
    if !sub.is_empty() {
        c.append(&lbl(sub, &["caption", "muted"], 1));
    }
    r.append(&c);
    if let Some(d) = dist {
        r.append(&lbl(d, &["mono", "muted"], 1));
    }
    b.set_child(Some(&r));
    let s2 = s.clone();
    b.connect_clicked(move |_| pick(&s2, place.clone()));
    b.upcast()
}
