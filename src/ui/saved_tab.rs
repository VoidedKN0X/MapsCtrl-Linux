// SPDX-License-Identifier: GPL-3.0-only
//! Saved (SavedScreen.kt): track recording, saved places and tracks, GPX import and export, and the
//! track sheet with its elevation profile and "Follow".

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::bus::{self, Topic};
use crate::data::prefs;
use crate::geo;
use crate::i18n::{f, t};
use crate::routing::TravelMode;
use crate::saved::{self, recorder, SavedPlace, SavedTrack};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;
use crate::ui::{hbox, lbl, square, vbox};

fn small(icon: &str, tip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let b = square(icon, tip, on);
    // 40 square, as Android's CtrlSquareButton(size = 40.dp): the square buttons' 44 left a track's
    // name too little room beside four of them.
    b.add_css_class("square-40");
    b
}

pub fn tab(win: &Window) -> gtk::Widget {
    let body = widgets::column();
    body.append(&widgets::tab_head(win, t("Saved")));
    let content = vbox(0);
    body.append(&content);
    let w = win.clone();
    let c2 = content.clone();
    let render = Rc::new(move || render(&w, &c2));
    render();
    let r = render.clone();
    bus::watch_all(&content, &[Topic::Saved, Topic::Recorder, Topic::Settings], move || r());
    // The distances follow your position, but only every so often.
    let r = render.clone();
    let last = Cell::new(0i64);
    bus::watch(&content, Topic::Location, move || {
        let now = crate::fmt::now_ms();
        if now - last.get() > 30_000 {
            last.set(now);
            r();
        }
    });
    let sp = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sp.set_size_request(-1, widgets::BOTTOM_CLEARANCE);
    body.append(&sp);
    widgets::scroll(&body).upcast()
}

fn render(win: &Window, c: &gtk::Box) {
    crate::ui::clear(c);
    let units = prefs::load().units;
    let fix = crate::location::fix();
    // Recording.
    let g = Group::new(Some(t("Track recording")));
    if crate::location::denied() {
        g.set_footer(Some(t("Recording needs the location permission.")));
    }
    if recorder::recording() {
        let r = widgets::row(t("Recording"), Some(&f("{n} points · {distance}", &[("n", &recorder::count()), ("distance", &crate::fmt::distance(recorder::distance(), units))])), None);
        let i = gtk::Image::from_icon_name("mapsctrl-record-symbolic");
        i.add_css_class("error-text");
        r.add_prefix(&i);
        r.add_suffix(&small("mapsctrl-stop-symbolic", t("Stop and save"), || recorder::stop(true)));
        g.add(&r);
    } else {
        let w = win.clone();
        let r = widgets::button_row(t("Record a track"), Some(t("Keeps recording with the screen off; save it when you stop")), None, move || {
            if !recorder::start() {
                w.toast(t("Recording needs the location permission."));
            }
        });
        let i = gtk::Image::from_icon_name("mapsctrl-record-symbolic");
        i.add_css_class("accent-text");
        r.add_prefix(&i);
        g.add(&r);
    }
    c.append(&g.root);
    // Places.
    let mut places = saved::places();
    places.sort_by_key(|p| -p.created);
    let g = Group::new(Some(t("Places")));
    if saved::ready() && places.is_empty() {
        g.set_footer(Some(t("Save a place from its sheet on the map, or import a GPX file.")));
    }
    for p in places {
        let sub = [p.category.clone(), Some(fix.map(|fx| crate::fmt::distance(geo::distance(fx.point, p.point), units)).unwrap_or_else(|| p.point.format()))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let pl = p.clone();
        let r = widgets::button_row(&p.name, Some(&sub), None, move || {
            if let Some(h) = crate::ui::home::current() {
                crate::ui::home::set_tab(&h, "map");
                crate::ui::home::select(&h, Some(pl.to_place()), true);
            }
        });
        let i = gtk::Image::from_icon_name("mapsctrl-bookmark-filled-symbolic");
        i.add_css_class("accent-text");
        r.add_prefix(&i);
        let (w, p2) = (win.clone(), p.clone());
        r.add_suffix(&small("mapsctrl-edit-symbolic", t("Rename"), move || rename_place(&w, &p2)));
        let (w, p2) = (win.clone(), p.clone());
        r.add_suffix(&small("mapsctrl-delete-symbolic", t("Delete"), move || {
            let id = p2.id.clone();
            widgets::confirm(&w, &f("Delete {name}?", &[("name", &p2.name)]), Some(t("It's removed from Saved on this phone.")), t("Delete"), true, move || saved::delete_place(&id));
        }));
        g.add(&r);
    }
    c.append(&g.root);
    // Tracks.
    let mut tracks = saved::tracks();
    tracks.sort_by_key(|t| -t.created);
    let g = Group::new(Some(t("Tracks")));
    if saved::ready() && tracks.is_empty() {
        g.set_footer(Some(t("Record a track or import one from a GPX file.")));
    }
    for tr in tracks {
        let (w, t2) = (win.clone(), tr.clone());
        let r = widgets::button_row(&tr.name, Some(&f("{length} · {date}", &[("length", &crate::fmt::distance(tr.length_m(), units)), ("date", &crate::fmt::date_short(tr.created))])), Some("mapsctrl-timeline-symbolic"), move || track_sheet(&w, &t2));
        let t2 = tr.clone();
        r.add_suffix(&small(if tr.visible { "mapsctrl-visibility-symbolic" } else { "mapsctrl-visibility-off-symbolic" }, if tr.visible { t("Hide on the map") } else { t("Show on the map") }, move || {
            let mut x = t2.clone();
            x.visible = !x.visible;
            saved::update_track(x);
        }));
        let (w, t2) = (win.clone(), tr.clone());
        r.add_suffix(&small("mapsctrl-upload-symbolic", t("Export as GPX"), move || export(&w, vec![], vec![t2.clone()], &format!("{}.gpx", safe_name(&t2.name)))));
        let (w, t2) = (win.clone(), tr.clone());
        r.add_suffix(&small("mapsctrl-edit-symbolic", t("Rename"), move || {
            let t3 = t2.clone();
            widgets::prompt(&w, t("Rename"), None, &t2.name, "", t("Rename"), gtk::InputPurpose::FreeForm, move |name| {
                if !name.trim().is_empty() {
                    let mut x = t3.clone();
                    x.name = name.trim().to_string();
                    saved::update_track(x);
                }
            });
        }));
        let (w, t2) = (win.clone(), tr.clone());
        r.add_suffix(&small("mapsctrl-delete-symbolic", t("Delete"), move || {
            let id = t2.id.clone();
            widgets::confirm(&w, &f("Delete {name}?", &[("name", &t2.name)]), Some(t("It's removed from Saved on this phone.")), t("Delete"), true, move || saved::delete_track(&id));
        }));
        g.add(&r);
    }
    c.append(&g.root);
    // GPX.
    let w = win.clone();
    let first = widgets::cta(t("Import GPX"), Some("mapsctrl-download-symbolic"), move |_| import(&w));
    let w = win.clone();
    let ex = gtk::Button::builder().css_classes(["map-button"]).build();
    ex.set_child(Some(&adw::ButtonContent::builder().can_shrink(true).icon_name("mapsctrl-upload-symbolic").label(t("Export GPX")).build()));
    ex.set_sensitive(!saved::places().is_empty() || !saved::tracks().is_empty());
    ex.connect_clicked(move |_| export(&w, saved::places(), saved::tracks(), "MapsCtrl.gpx"));
    let row = widgets::button_pair(&first, &ex);
    row.set_margin_start(20);
    row.set_margin_end(20);
    row.set_margin_top(12);
    c.append(&row);
}

fn safe_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || " ._-".contains(c) { c } else { '_' }).take(60).collect();
    if n.trim().is_empty() { "track".into() } else { n }
}

fn rename_place(w: &Window, p: &SavedPlace) {
    let p2 = p.clone();
    widgets::prompt(w, t("Rename"), None, &p.name, "", t("Rename"), gtk::InputPurpose::FreeForm, move |name| {
        if !name.trim().is_empty() {
            let mut x = p2.clone();
            x.name = name.trim().to_string();
            saved::update_place(x);
        }
    });
}

fn gpx_filter() -> gtk::gio::ListStore {
    let f = gtk::FileFilter::new();
    f.set_name(Some("GPX"));
    f.add_pattern("*.gpx");
    f.add_pattern("*.GPX");
    f.add_mime_type("application/gpx+xml");
    let all = gtk::FileFilter::new();
    all.set_name(Some("*"));
    all.add_pattern("*");
    let l = gtk::gio::ListStore::new::<gtk::FileFilter>();
    l.append(&f);
    l.append(&all);
    l
}

fn import(win: &Window) {
    crate::ui::lock::expect_return();
    let d = gtk::FileDialog::builder().title(t("Import GPX")).filters(&gpx_filter()).build();
    let w = win.clone();
    d.open(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let Some(path) = file.path() else { return };
        let text = std::fs::read(&path).ok().filter(|b| b.len() < 64 * 1024 * 1024).map(|b| String::from_utf8_lossy(&b).into_owned());
        if saved::unreadable() {
            return w.toast(t("Can't open your saved places"));
        }
        match text.and_then(|s| saved::import_gpx(&s)) {
            Some((p, tr)) => w.toast(&f("Imported {places} places and {tracks} tracks", &[("places", &p), ("tracks", &tr)])),
            None => w.toast(t("That file couldn't be read as GPX.")),
        }
    });
}

fn export(win: &Window, places: Vec<SavedPlace>, tracks: Vec<SavedTrack>, name: &str) {
    crate::ui::lock::expect_return();
    let d = gtk::FileDialog::builder().title(t("Export GPX")).initial_name(name).filters(&gpx_filter()).build();
    let w = win.clone();
    d.save(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let Some(path) = file.path() else { return };
        let ok = crate::data::save_as::write(&path, saved::export_gpx(&places, &tracks).as_bytes()).is_ok();
        w.toast(if ok { t("Exported") } else { t("Couldn't write the file.") });
    });
}

fn mode_label(m: TravelMode) -> &'static str {
    m.label()
}

/// A track: length, time and elevation profile; show it on the map or follow it.
fn track_sheet(win: &Window, track: &SavedTrack) {
    let units = prefs::load().units;
    let body = vbox(8);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(16);
    let times: Vec<i64> = track.times.iter().flatten().filter_map(|x| *x).collect();
    let duration = (times.len() >= 2).then(|| (times.iter().max().unwrap() - times.iter().min().unwrap()) as f64 / 1000.0);
    body.append(&lbl(&[Some(crate::fmt::distance(track.length_m(), units)), duration.map(crate::fmt::duration)].into_iter().flatten().collect::<Vec<_>>().join(" · "), &["mono", "muted"], 1));
    let points = track.points();
    match geo::ElevationProfile::of(&points, &track.flat_elevations()) {
        Some(p) => body.append(&crate::ui::chart::elevation(&p, units)),
        None => body.append(&lbl(t("This track has no heights, so there's no elevation profile. GPX files with heights (<ele>) show one."), &["caption", "muted"], 4)),
    }
    body.append(&widgets::label(t("Follow as")));
    let mode = Rc::new(Cell::new(prefs::load().travel_mode));
    let modes = hbox(8);
    let buttons: Rc<RefCell<Vec<(TravelMode, gtk::Button)>>> = Rc::new(RefCell::new(vec![]));
    for m in TravelMode::ALL {
        let b = gtk::Button::builder().label(mode_label(m)).css_classes(["choice"]).build();
        if m == mode.get() {
            b.add_css_class("on");
        }
        let (mode, buttons2) = (mode.clone(), buttons.clone());
        b.connect_clicked(move |_| {
            mode.set(m);
            for (mm, bb) in buttons2.borrow().iter() {
                if *mm == m { bb.add_css_class("on") } else { bb.remove_css_class("on") }
            }
        });
        buttons.borrow_mut().push((m, b.clone()));
        modes.append(&b);
    }
    body.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).child(&modes).build());
    let actions = hbox(10);
    actions.set_homogeneous(true);
    let dialog: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let (d2, t2) = (dialog.clone(), track.clone());
    actions.append(&widgets::cta(t("Follow"), Some("mapsctrl-navigation-symbolic"), move |_| {
        let d_now = d2.borrow().clone();
        if let Some(d) = d_now.as_ref() {
            d.close();
        }
        if let Some(h) = crate::ui::home::current() {
            crate::ui::home::set_tab(&h, "map");
            h.selected.replace(None);
        }
        if crate::location::denied() {
            crate::location::restart();
        }
        crate::nav::follow_track(&t2, mode.get());
    }));
    let show = gtk::Button::builder().label(t("Show on map")).css_classes(["map-button"]).build();
    let (d2, pts) = (dialog.clone(), points.clone());
    show.connect_clicked(move |_| {
        let d_now = d2.borrow().clone();
        if let Some(d) = d_now.as_ref() {
            d.close();
        }
        if let Some(h) = crate::ui::home::current() {
            crate::ui::home::set_tab(&h, "map");
            h.map.fit(&pts, 17.0, 0.25, 0.25);
        }
    });
    actions.append(&show);
    body.append(&actions);
    body.append(&lbl(t("Following a track shows it like a route, with the distance and time left, your trip statistics and the climb ahead. There are no turn directions and no rerouting."), &["caption", "muted"], 5));
    dialog.replace(Some(crate::ui::sheet(win, &track.name, &body)));
}
