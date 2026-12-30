// SPDX-License-Identifier: GPL-3.0-only
//! The home screen (HomeScreen.kt, MapOverlay.kt): the map with its tabs (Map, Saved, Downloads, More),
//! the search pill, the map buttons, the scale, the place sheet, route planning and navigation on top.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::bus::{self, Topic};
use crate::data::{maps, prefs, terrain};
use crate::geo::{self, LatLon};
use crate::i18n::{f, p, t};
use crate::map::view::MapView;
use crate::nav::{self, PlanStatus, RouteStart};
use crate::search::{Place, SearchResult};
use crate::ui::window::Window;
use crate::ui::{hbox, lbl, square, vbox};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Off,
    Follow,
    Compass,
}

pub struct Home {
    pub win: Window,
    pub map: MapView,
    pub tab: RefCell<String>,
    pub selected: RefCell<Option<Place>>,
    pub search_open: Cell<bool>,
    pub query: RefCell<String>,
    pub results: RefCell<Vec<SearchResult>>,
    pub follow: Cell<Follow>,
    pub pick_start: Cell<bool>,
    pub pick_stop: Cell<bool>,
    pub nav_panned: Cell<bool>,
    root: gtk::Overlay,
    /// The map with the tab pages and its buttons over it: what the tab bar blurs.
    under: gtk::Overlay,
    map_layer: RefCell<Vec<gtk::Widget>>,
    tabbar: gtk::Box,
    pages: gtk::Stack,
    stack: adw::ViewStack,
    place_box: gtk::Box,
    no_maps: gtk::Box,
    waiting: gtk::Label,
    follow_btn: gtk::Button,
    north: gtk::Button,
    scale_label: gtk::Label,
    scale_bar: gtk::Box,
    pub search_layer: gtk::Box,
    plan_layer: RefCell<Vec<gtk::Widget>>,
    nav_layer: RefCell<Vec<gtk::Widget>>,
    last_route_id: Cell<u64>,
    last_journey: Cell<Option<(u64, usize)>>,
}

thread_local! {
    static HOME: RefCell<Option<Rc<Home>>> = const { RefCell::new(None) };
}

pub fn current() -> Option<Rc<Home>> {
    HOME.with(|h| h.borrow().clone())
}

fn night_now() -> bool {
    prefs::load().night(adw::StyleManager::default().is_dark())
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let pr = prefs::load();
    // The maps open before the map asks for its first tiles (only the headers are read), so the
    // first screen is drawn once, straight from them, at the last place you looked at.
    crate::map::source::set_maps(&maps::map_files());
    let map = MapView::new(LatLon::new(pr.last_lat, pr.last_lon), pr.last_zoom, night_now());
    let root = gtk::Overlay::new();
    let under = gtk::Overlay::new();
    under.set_child(Some(map.widget()));
    root.set_child(Some(&under));
    let stack = adw::ViewStack::new();
    // (Each tab as high as it needs to be, not as the highest of them: with the keyboard open there is little height.)
    stack.set_vhomogeneous(false);
    let pages = gtk::Stack::new();
    pages.add_css_class("panel-page");
    let home = Rc::new(Home {
        win: win.clone(),
        map: map.clone(),
        tab: RefCell::new("map".into()),
        selected: RefCell::new(None),
        search_open: Cell::new(false),
        query: RefCell::new(String::new()),
        results: RefCell::new(vec![]),
        follow: Cell::new(Follow::Off),
        pick_start: Cell::new(false),
        pick_stop: Cell::new(false),
        nav_panned: Cell::new(false),
        root: root.clone(),
        under,
        map_layer: RefCell::new(vec![]),
        tabbar: hbox(0),
        pages,
        stack,
        place_box: vbox(0),
        no_maps: vbox(6),
        waiting: lbl(t("Waiting for your position…"), &["caption", "muted"], 1),
        follow_btn: square("mapsctrl-location-searching-symbolic", t("Show my position"), || {}),
        north: square("mapsctrl-navigation-symbolic", t("Turn north up"), || {}),
        scale_label: lbl("", &["scale-label"], 1),
        scale_bar: hbox(0),
        search_layer: vbox(0),
        plan_layer: RefCell::new(vec![]),
        nav_layer: RefCell::new(vec![]),
        last_route_id: Cell::new(0),
        last_journey: Cell::new(None),
    });
    HOME.with(|h| h.replace(Some(home.clone())));
    // Turned: the panels go beside or under each other.
    let was = Cell::new(false);
    crate::ui::fit::when_sized(&root, move |_, _| {
        let Some(h) = current() else { return };
        let low = crate::ui::low(&h.win);
        if was.replace(low) != low && (h.plan_layer.borrow().len() + h.nav_layer.borrow().len()) > 0 {
            refresh(&h);
        }
    });
    crate::ui::finger::watch(&win.widget(), |at| {
        let Some(h) = current() else { return false };
        let on = |l: &RefCell<Vec<gtk::Widget>>| l.borrow().iter().any(|w| at == w || at.is_ancestor(w));
        on(&h.plan_layer) || on(&h.nav_layer)
    });
    build(&home);
    adw::NavigationPage::builder().title("MapsCtrl").tag("home").child(&root).build()
}

fn build(h: &Rc<Home>) {
    // Tab pages over the map: Saved, Downloads, More; the Map tab is the map itself.
    let tabs: [(&str, &str, &str); 4] = [
        ("map", t("Map"), "mapsctrl-map-symbolic"),
        ("saved", t("Saved"), "mapsctrl-bookmark-symbolic"),
        ("downloads", t("Downloads"), "mapsctrl-download-symbolic"),
        ("more", t("More"), "mapsctrl-more-symbolic"),
    ];
    for (name, title, icon) in tabs {
        let content: gtk::Widget = match name {
            "saved" => crate::ui::saved_tab::tab(&h.win),
            "downloads" => crate::ui::downloads::tab(&h.win),
            "more" => crate::ui::more::tab(&h.win),
            _ => gtk::Box::new(gtk::Orientation::Vertical, 0).upcast(),
        };
        h.pages.add_named(&content, Some(name));
        h.stack.add_titled_with_icon(&gtk::Box::new(gtk::Orientation::Vertical, 0), Some(name), title, icon);
    }
    h.pages.set_visible(false);
    h.under.add_overlay(&h.pages);
    let hh = h.clone();
    h.stack.connect_visible_child_name_notify(move |s| {
        let name = s.visible_child_name().map(|n| n.to_string()).unwrap_or_else(|| "map".into());
        hh.tab.replace(name.clone());
        if name != "map" {
            hh.pages.set_visible_child_name(&name);
        }
        refresh(&hh);
    });
    tab_bar(h, &tabs);

    build_map_overlay(h);
    h.search_layer.add_css_class("panel-page");
    h.search_layer.set_visible(false);
    h.root.add_overlay(&h.search_layer);
    // The bar floats over the map and the tab pages with them blurred behind it (blurbar.rs).
    // What the bar blurs gets the page colour, so nothing sharp shows through the blur.
    h.under.add_css_class("ctrl-blur-source");
    let bar = crate::ui::blurbar::BlurBar::new(&h.tabbar, &h.under, 999.0, false);
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    h.tabbar.bind_property("visible", &bar, "visible").sync_create().build();
    // While the map pans, the bar shifts its blurred map along instead of blurring it again every
    // frame (blurbar.rs): where a fixed place on the map is on screen, and a key that changes with
    // the zoom or the rotation. Not over the tab pages (lists are blurred as they scroll).
    {
        let (m, pages) = (h.map.clone(), h.pages.clone());
        let anchor = Cell::new((LatLon::default(), 0u64, (f64::NAN, f64::NAN)));
        bar.set_tracker(move || {
            if pages.is_visible() {
                return None;
            }
            let c = m.camera();
            let (_, key, view) = anchor.get();
            if view != (c.zoom, c.rotation) {
                anchor.set((c.center, key + 1, (c.zoom, c.rotation)));
            }
            let (place, key, _) = anchor.get();
            let (x, y) = m.to_px(place);
            Some((x, y, key))
        });
    }
    h.root.add_overlay(&bar);
    // MAPSCTRL_TEST_FRAMES=12 (test instances): after 12 s, scrolls the visible tab page for 4 s and
    // prints the frame times (with or without blur: CTRL_BLUR=0).
    #[cfg(feature = "testhooks")]
    {
        crate::ui::frametest::schedule(&h.pages, "MAPSCTRL_TEST_FRAMES");
        // MAPSCTRL_TEST_PAN=12: after 12 s, pans the map for 4 s (left and back at 1500 px/s, as a
        // fling does) and prints the frame times, to measure the map under the blurred tab bar.
        if let Some(secs) = crate::hook!("MAPSCTRL_TEST_PAN").ok().and_then(|v| v.parse::<u32>().ok()) {
            let m = h.map.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || pan_test(&m));
        }
    }

    // Map input.
    let hh = h.clone();
    h.map.connect_user_pan(move || {
        if hh.follow.get() != Follow::Off {
            hh.follow.set(Follow::Off);
            crate::location::compass("map", false);
            refresh_buttons(&hh);
        }
        if nav::navigating() && !hh.nav_panned.get() {
            hh.nav_panned.set(true);
            refresh(&hh);
        }
    });
    let hh = h.clone();
    h.map.connect_tap(move |p, x, y| on_tap(&hh, p, x, y));
    let hh = h.clone();
    h.map.connect_long_press(move |p| {
        if !nav::navigating() && !nav::active() {
            select(&hh, Some(Place::at(t("Dropped pin"), p)), false);
        }
    });
    // The scale, the north button and remembering where the map was.
    let hh = h.clone();
    let save_pending = Rc::new(Cell::new(false));
    let was_out = Rc::new(Cell::new(h.map.camera().zoom <= 2.05));
    h.map.connect_camera(move |cam| {
        update_scale(&hh, cam.meters_per_pixel);
        hh.north.set_visible(cam.rotation.abs() > 0.5 && !nav::navigating());
        hh.north.set_child(Some(&{
            let i = gtk::Image::from_icon_name("mapsctrl-navigation-symbolic");
            i
        }));
        // Easter egg: zoom all the way out and the whole world says hi.
        let out = cam.zoom <= 2.05;
        if out && !was_out.get() {
            crate::ui::egg::hello();
        }
        was_out.set(out);
        if !save_pending.replace(true) {
            let sp = save_pending.clone();
            let hh2 = hh.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                sp.set(false);
                let c = hh2.map.camera();
                prefs::update(|p| {
                    p.last_lat = c.center.lat;
                    p.last_lon = c.center.lon;
                    p.last_zoom = c.zoom;
                });
            });
        }
    });
    update_scale(h, h.map.camera().meters_per_pixel);

    // Data feeding the map.
    let hh = h.clone();
    bus::watch(&h.root, Topic::Maps, move || reload_maps(&hh));
    reload_maps(h);
    let hh = h.clone();
    bus::watch_all(&h.root, &[Topic::Settings, Topic::Saved, Topic::Plan, Topic::Nav, Topic::Transit, Topic::Recorder, Topic::Terrain, Topic::Maps], move || refresh(&hh));
    let hh = h.clone();
    bus::watch(&h.root, Topic::Location, move || on_position(&hh));
    let hh = h.clone();
    adw::StyleManager::default().connect_dark_notify(move |_| refresh(&hh));
    let hh = h.clone();
    bus::watch(&h.root, Topic::Terrain, move || hh.map.set_hillshading(prefs::load().hillshading && !terrain::files().is_empty(), true));
    h.map.set_hillshading(prefs::load().hillshading && !terrain::files().is_empty(), false);
    if let Ok(v) = crate::hook!("MAPSCTRL_FAKE_FIX") {
        let parts: Vec<f64> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        if parts.len() >= 2 {
            crate::location::set_fake(crate::location::Fix { point: LatLon::new(parts[0], parts[1]), accuracy: 8.0, bearing: parts.get(2).map(|b| *b as f32), speed: parts.get(3).map(|s| *s as f32), time: crate::fmt::now_ms() });
        }
    }
    refresh(h);
    // For checking screens on a device: MAPSCTRL_TAB=saved, MAPSCTRL_PAGE=you|settings|licences|search|layers.
    if let Ok(tb) = crate::hook!("MAPSCTRL_TAB") {
        h.stack.set_visible_child_name(&tb);
    }
    if let Ok(pg) = crate::hook!("MAPSCTRL_PAGE") {
        let hh = h.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || open_target(&hh, &pg));
    }
    // MAPSCTRL_TEST_SOAK=<secs> (test builds): every few seconds the next tab, screen or map move, for
    // long runs (the map moves and zooms around where it started).
    #[cfg(feature = "testhooks")]
    {
        use crate::ui::soak::Step;
        let mut steps: Vec<Step> = vec![];
        let start = h.map.camera();
        for (i, tab) in ["map", "saved", "map", "downloads", "map", "more", "map"].into_iter().enumerate() {
            let hh = h.clone();
            steps.push((tab, Rc::new(move || {
                set_tab(&hh, tab);
                if tab == "map" {
                    // Around the start, a few screens away, and zoomed in or out a step.
                    let k = i as f64 - 3.0;
                    let d = 300.0 * k * start.meters_per_pixel / 111_320.0;
                    hh.map.move_to(LatLon::new(start.center.lat + d / 2.0, start.center.lon + d), Some(start.zoom + (k % 2.0)), true, 0.0);
                }
            })));
        }
        for t in ["search", "settings", "you", "layers", "search:Vaduz", "licences"] {
            let hh = h.clone();
            steps.push((t, Rc::new(move || open_target(&hh, t))));
        }
        crate::ui::soak::start(h.win.widget(), "MAPSCTRL_TEST_SOAK", "MAPSCTRL_TEST_FONT", steps);
    }
}

fn open_target(h: &Rc<Home>, target: &str) {
    match target {
        #[cfg(feature = "testhooks")]
        "toast" => h.win.toast("A message that is long enough to wrap over two lines"),
        #[cfg(feature = "testhooks")]
        "app-lock" => crate::ui::lock::pin_request(&h.win, crate::ui::lock::Request::Enable, || {}),
        "you" => crate::ui::settings::open_you(&h.win),
        "settings" => crate::ui::settings::open_settings(&h.win),
        "licences" => crate::ui::settings::open_licences(&h.win),
        "search" => open_search(h, ""),
        "layers" => layers_sheet(h),
        t if t.starts_with("search:") => open_search(h, &t[7..]),
        t if t.starts_with("gpx:") => {
            let path = t[4..].to_string();
            let hh = h.clone();
            // After the saved file has been opened.
            glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
                if !crate::saved::ready() {
                    return glib::ControlFlow::Continue;
                }
                if let Some((p, n)) = std::fs::read_to_string(&path).ok().and_then(|s| crate::saved::import_gpx(&s)) {
                    hh.win.toast(&f("Imported {places} places and {tracks} tracks", &[("places", &p), ("tracks", &n)]));
                }
                glib::ControlFlow::Break
            });
        }
        "follow" => {
            glib::timeout_add_local(std::time::Duration::from_millis(300), || {
                if !crate::saved::ready() {
                    return glib::ControlFlow::Continue;
                }
                if let Some(t) = crate::saved::tracks().first() {
                    nav::follow_track(t, crate::routing::TravelMode::Bike);
                    if crate::hook!("MAPSCTRL_SIMULATE").is_ok() {
                        simulate();
                    }
                }
                glib::ControlFlow::Break
            });
        }
        t if t.starts_with("transit:") => {
            if let Some(p) = geo::parse_coordinates(&t[8..]) {
                nav::open(Place::at(p.format(), p), prefs::load().travel_mode, None);
                nav::set_transit();
            }
        }
        t if t.starts_with("route:") => {
            if let Some(p) = geo::parse_coordinates(&t[6..]) {
                nav::open(Place::at(p.format(), p), prefs::load().travel_mode, None);
            }
        }
        t if t.starts_with("browse:") => crate::ui::downloads::browse(&h.win, t[7..].to_string()),
        t if t.starts_with("download:") => {
            // download:europe/monaco — as if picked in Add maps.
            let path = t[9..].to_string();
            let folder = path.rfind('/').map(|i| path[..=i].to_string()).unwrap_or_default();
            crate::rt::spawn_local(async move {
                if let Ok(list) = crate::rt::run(crate::data::maps::browse(folder)).await {
                    if let Some(item) = list.into_iter().find(|i| i.path == path) {
                        crate::data::maps::download(item, prefs::load().with_search_data);
                    }
                }
            });
            h.stack.set_visible_child_name("downloads");
        }
        t if t.starts_with("terrain:") => {
            // terrain:europe/monaco — asks for the size, then downloads as if you agreed.
            let path = t[8..].to_string();
            if let Some(r) = terrain::regions(&maps::installed()).into_iter().find(|r| r.map_path == path) {
                terrain::prepare(r);
                glib::timeout_add_local(std::time::Duration::from_millis(500), || match terrain::job() {
                    Some(terrain::TerrainJob::Confirm { .. }) => {
                        terrain::download();
                        glib::ControlFlow::Break
                    }
                    Some(terrain::TerrainJob::Sizing(_)) => glib::ControlFlow::Continue,
                    _ => glib::ControlFlow::Break,
                });
            }
        }
        t if t.starts_with("nav:") => {
            // nav:lat,lon — plan a route there and start as soon as it's ready; with MAPSCTRL_SIMULATE the
            // position then drives along the route.
            if let Some(p) = geo::parse_coordinates(&t[4..]) {
                nav::open(Place::at(p.format(), p), prefs::load().travel_mode, None);
                glib::timeout_add_local(std::time::Duration::from_millis(500), || {
                    let pl = nav::plan();
                    match (&pl.status, pl.destination.clone()) {
                        (PlanStatus::Ready(r), Some(d)) => {
                            let r = r.clone();
                            nav::close();
                            nav::start(r, d, vec![], false, None);
                            if crate::hook!("MAPSCTRL_SIMULATE").is_ok() {
                                simulate();
                            }
                            glib::ControlFlow::Break
                        }
                        (PlanStatus::Computing | PlanStatus::Idle, _) => glib::ControlFlow::Continue,
                        _ => glib::ControlFlow::Break,
                    }
                });
            }
        }
        t if t.starts_with("place:") => {
            // place:lat,lon[,zoom]
            let parts: Vec<&str> = t[6..].split(',').collect();
            let zoom = parts.get(2).and_then(|z| z.trim().parse::<f64>().ok());
            if let Some(p) = geo::parse_coordinates(&parts.iter().take(2).cloned().collect::<Vec<_>>().join(",")) {
                h.map.move_to(p, Some(zoom.unwrap_or(16.0)), false, if zoom.is_some() { 0.0 } else { 0.22 });
                if zoom.is_none() {
                    select(h, Some(Place::at(p.format(), p)), false);
                }
            }
        }
        _ => {}
    }
}

/// Test drive: moves the (fake) position along the route being navigated, about 15 m/s.
fn simulate() {
    let along = Rc::new(Cell::new(0.0f64));
    // MAPSCTRL_SIMULATE=offroute: after 300 m the position leaves the route (120 m to the east) and
    // drives on beside it, until the app has made a new route from there (which it then follows).
    let stray = crate::hook!("MAPSCTRL_SIMULATE").is_ok_and(|v| v == "offroute");
    let first = Rc::new(Cell::new(None::<(usize, f64)>));
    let last = Rc::new(Cell::new(None::<LatLon>));
    glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
        let Some(n) = nav::nav() else { return glib::ControlFlow::Break };
        let r = &n.route;
        let key = (r.points.len(), r.cumulative.last().copied().unwrap_or(0.0));
        let original = *first.get().get_or_insert(key) == key;
        if first.get().is_none() {
            first.set(Some(key));
        }
        if stray && !original && along.get() > 300.0 && last.get().is_some() {
            // The new route starts where the position was: begin again at its start.
            along.set(0.0);
            last.set(None);
        }
        let d = along.get() + 15.0;
        along.set(d);
        let i = r.cumulative.iter().position(|&c| c > d).unwrap_or(r.points.len() - 1).max(1);
        let (a, b) = (r.points[i - 1], r.points[i]);
        let seg = (r.cumulative[i] - r.cumulative[i - 1]).max(0.01);
        let f = ((d - r.cumulative[i - 1]) / seg).clamp(0.0, 1.0);
        let mut p = LatLon::new(a.lat + (b.lat - a.lat) * f, a.lon + (b.lon - a.lon) * f);
        if stray && original && d > 300.0 {
            p = LatLon::new(p.lat, p.lon + 120.0 / (111_320.0 * p.lat.to_radians().cos()));
            last.set(Some(p));
        }
        crate::location::set_fake(crate::location::Fix { point: p, accuracy: 5.0, bearing: Some(geo::bearing(a, b) as f32), speed: Some(15.0), time: crate::fmt::now_ms() });
        glib::ControlFlow::Continue
    });
}

fn reload_maps(h: &Rc<Home>) {
    let files = maps::map_files();
    let hh = h.clone();
    // Only the headers are read: quick. Tiles already drawn stay when the maps are the same.
    let changed = crate::map::source::set_maps(&files);
    crate::rt::spawn_local(async move {
        if changed {
            hh.map.reload_maps();
        }
        refresh(&hh);
    });
}

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, 60 tall, in the
/// see-through bar tone with a thin edge and a soft shadow. The selected tab is a soft pill of a deeper
/// accent tone with its icon and name; the others show just their icon. A light tick on change.
fn tab_bar(h: &Rc<Home>, tabs: &[(&'static str, &'static str, &'static str)]) {
    let bar = &h.tabbar;
    bar.set_spacing(2);
    bar.add_css_class("ctrl-tabbar");
    // Large text: the room goes to the name of the tab.
    if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304 * 6 / 5) {
        bar.add_css_class("large");
    }
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    let mut parts: Vec<(&'static str, gtk::Button, gtk::Label)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::from_icon_name(icon_name);
        img.set_pixel_size(20);
        let label = gtk::Label::builder().label(*title).css_classes(["ctrl-tab-label"]).ellipsize(gtk::pango::EllipsizeMode::End).build();
        crate::ui::widgets::tab_fits(bar, &label);
        let inner = hbox(8);
        inner.set_halign(gtk::Align::Center);
        inner.append(&img);
        inner.append(&label);
        let b = gtk::Button::builder().child(&inner).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, pages, n) = (h.stack.clone(), h.pages.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::ui::haptic(crate::haptic::TOUCH);
            } else if let Some(page) = pages.visible_child().filter(|_| n != "map") {
                // The tab you are on: back to the top of its list. (The pages themselves are in
                // `pages`; the bar's own stack only holds the names. The map has no top.)
                to_top(&page);
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((name, b, label));
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b, label) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
            } else {
                b.remove_css_class("selected");
            }
            label.set_visible(sel);
            b.set_has_tooltip(!sel);
        }
    };
    update(&h.stack);
    h.stack.connect_visible_child_name_notify(update);
}

fn update_scale(h: &Home, mpp: f64) {
    if mpp <= 0.0 {
        return;
    }
    let units = prefs::load().units;
    let max = mpp * 100.0;
    let nice = |m: f64| {
        let e = 10f64.powf(m.log10().floor());
        let fr = m / e;
        (if fr >= 5.0 { 5.0 } else if fr >= 2.0 { 2.0 } else { 1.0 }) * e
    };
    let (meters, label) = match units {
        crate::routing::Units::Metric => {
            let n = nice(max);
            (n, crate::fmt::distance(n, units))
        }
        crate::routing::Units::Imperial => {
            let feet = max * 3.28084;
            if feet < 5280.0 {
                let n = nice(feet);
                (n / 3.28084, crate::routing::instructions::feet(n as i64))
            } else {
                let n = nice(feet / 5280.0);
                (n * 1609.344, crate::routing::instructions::miles(&crate::fmt::decimal(n, if n < 1.0 { 1 } else { 0 })))
            }
        }
    };
    h.scale_label.set_label(&label);
    h.scale_bar.set_size_request((meters / mpp).round() as i32, 4);
}

fn build_map_overlay(h: &Rc<Home>) {
    // Top: wordmark, profile button, search pill.
    let top = vbox(12);
    top.add_css_class("map-top");
    top.set_valign(gtk::Align::Start);
    let row = hbox(0);
    row.set_size_request(-1, 44);
    let mark = crate::ui::widgets::wordmark();
    mark.set_hexpand(true);
    row.append(&mark);
    row.append(&crate::ui::widgets::profile_button(&h.win));
    top.append(&row);
    let pill = gtk::Button::builder().css_classes(["search-pill"]).build();
    let pr = hbox(12);
    pr.append(&gtk::Image::from_icon_name("system-search-symbolic"));
    pr.append(&lbl(t("Place, address, coordinates"), &[], if crate::ui::widgets::large_text() { 2 } else { 1 }));
    pill.set_child(Some(&pr));
    let hh = h.clone();
    pill.connect_clicked(move |_| open_search(&hh, ""));
    top.append(&pill);

    // Right: layers, north, zoom, position.
    let right = vbox(10);
    right.set_halign(gtk::Align::End);
    right.set_valign(gtk::Align::Center);
    right.set_margin_end(20);
    let hh = h.clone();
    right.append(&square("mapsctrl-layers-symbolic", t("Map layers"), move || layers_sheet(&hh)));
    let hh = h.clone();
    h.north.connect_clicked(move |_| {
        if hh.follow.get() == Follow::Compass {
            hh.follow.set(Follow::Follow);
            crate::location::compass("map", false);
        }
        hh.map.rotate(0.0);
        refresh_buttons(&hh);
    });
    h.north.set_visible(false);
    right.append(&h.north);
    let m = h.map.clone();
    right.append(&square("list-add-symbolic", t("Zoom in"), move || m.zoom_in()));
    let m = h.map.clone();
    right.append(&square("list-remove-symbolic", t("Zoom out"), move || m.zoom_out()));
    let hh = h.clone();
    h.follow_btn.connect_clicked(move |_| {
        if crate::location::denied() {
            crate::location::restart();
            hh.win.toast(t("Allow location"));
        }
        let next = match hh.follow.get() {
            Follow::Off => Follow::Follow,
            Follow::Follow => Follow::Compass,
            Follow::Compass => {
                hh.map.rotate(0.0);
                Follow::Off
            }
        };
        hh.follow.set(next);
        crate::location::compass("map", next == Follow::Compass);
        refresh_buttons(&hh);
        on_position(&hh);
    });
    right.append(&h.follow_btn);

    // Bottom: scale and credit, then the place sheet or the "no maps" card.
    let bottom = vbox(0);
    bottom.set_valign(gtk::Align::End);
    let sr = hbox(0);
    sr.set_margin_start(20);
    sr.set_margin_end(20);
    sr.set_margin_top(6);
    sr.set_margin_bottom(6);
    let scale = vbox(2);
    scale.set_hexpand(true);
    scale.set_valign(gtk::Align::End);
    h.scale_label.set_halign(gtk::Align::Start);
    scale.append(&h.scale_label);
    h.scale_bar.add_css_class("scale-bar");
    h.scale_bar.set_halign(gtk::Align::Start);
    scale.append(&h.scale_bar);
    sr.append(&scale);
    // (Its last word was cut on a window 360 px wide in French.)
    let credit = lbl(t("© OpenStreetMap contributors"), &["map-credit"], 2);
    credit.set_lines(2);
    credit.set_valign(gtk::Align::End);
    sr.append(&credit);
    // (In a low window, with the keyboard open, the two would lie over the search button.)
    crate::ui::room::bar(h.win.widget(), &sr);
    bottom.append(&sr);
    bottom.append(&h.place_box);
    // No maps yet.
    h.no_maps.add_css_class("sheet");
    let kind = crate::ui::widgets::label(t("Offline maps"));
    h.no_maps.append(&kind);
    h.no_maps.append(&lbl(t("No maps yet"), &["sheet-title"], 2));
    let why = lbl(t("Download a country or region to see it here, search it and find routes, all without a connection."), &["muted"], 4);
    h.no_maps.append(&why);
    let hh = h.clone();
    let b = crate::ui::widgets::cta(t("Download maps"), Some("mapsctrl-download-symbolic"), move |_| hh.stack.set_visible_child_name("downloads"));
    b.set_margin_top(10);
    h.no_maps.append(&b);
    bottom.append(&h.no_maps);
    h.waiting.set_margin_start(20);
    h.waiting.set_margin_bottom(4);
    bottom.append(&h.waiting);
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_size_request(-1, 72);
    bottom.append(&spacer);
    // The buttons on the right sit half-way up the map, but never under what the bottom shows (a
    // place's sheet, the "No maps yet" card) nor over the search pill: they move up to stay whole.
    let (top_w, right_w, bottom_w, credits) = (top.clone(), right.clone(), bottom.clone(), sr.clone());
    let card = h.no_maps.clone();
    h.under.connect_get_child_position(move |ov, w| {
        if w != right_w.upcast_ref::<gtk::Widget>() {
            return None;
        }
        let (width, height) = (ov.width(), ov.height());
        // A phone on its side: only the title and the button of the "No maps yet" card, without the scale, the credit and the
        // buttons of a map that isn't there, or they lie over the search pill and the profile button.
        let whole = height >= 400;
        let no_map_line = !whole && card.get_visible();
        right_w.set_child_visible(!no_map_line);
        if why.get_visible() != whole || credits.get_visible() == no_map_line {
            let (a, b, c) = (kind.clone(), why.clone(), credits.clone());
            glib::idle_add_local_once(move || {
                a.set_visible(whole);
                b.set_visible(whole);
                c.set_visible(!no_map_line);
            });
        }
        // (On its side there is no room for all of them under each other: the last one, my position, was half off the screen.)
        let side = if whole { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal };
        if right_w.orientation() != side {
            let r = right_w.clone();
            glib::idle_add_local_once(move || r.set_orientation(side));
        }
        let rw = right_w.measure(gtk::Orientation::Horizontal, -1).1;
        let rh = right_w.measure(gtk::Orientation::Vertical, rw).1;
        let above = top_w.measure(gtk::Orientation::Vertical, width).1;
        let below = bottom_w.measure(gtk::Orientation::Vertical, width).1;
        let y = ((height - rh) / 2).min(height - below - 8 - rh).max(above + 8).max(0);
        // No room for them above the credit line (the phone held sideways): it ends beside them, not on them.
        let end = if y + rh > height - below { rw + 8 } else { 20 };
        if credits.margin_end() != end {
            let c = credits.clone();
            glib::idle_add_local_once(move || c.set_margin_end(end));
        }
        Some(gtk::gdk::Rectangle::new(width - rw, y, rw, rh))
    });
    for w in [top.upcast::<gtk::Widget>(), right.upcast(), bottom.upcast()] {
        h.under.add_overlay(&w);
        h.map_layer.borrow_mut().push(w);
    }
}

fn refresh_buttons(h: &Home) {
    let (icon, tip) = match h.follow.get() {
        Follow::Off => ("mapsctrl-location-searching-symbolic", t("Show my position")),
        Follow::Follow => ("mapsctrl-my-location-symbolic", t("Turn the map with the compass")),
        Follow::Compass => ("mapsctrl-explore-symbolic", t("Stop following my position")),
    };
    h.follow_btn.set_icon_name(icon);
    h.follow_btn.set_tooltip_text(Some(tip));
    if h.follow.get() == Follow::Off {
        h.follow_btn.remove_css_class("on");
    } else {
        h.follow_btn.add_css_class("on");
    }
}

/// Shows a place's sheet (or closes it with None).
pub fn select(h: &Rc<Home>, p: Option<Place>, center: bool) {
    if center {
        if let Some(pl) = &p {
            h.map.move_to(pl.point, Some(16.0), false, 0.22);
        }
    }
    h.selected.replace(p);
    refresh(h);
}

fn on_tap(h: &Rc<Home>, p: LatLon, x: f64, y: f64) {
    if h.pick_start.get() {
        h.pick_start.set(false);
        nav::set_start(RouteStart::At(Place::at(t("Point on the map"), p)));
        return;
    }
    if h.pick_stop.get() {
        h.pick_stop.set(false);
        nav::add_stop(Place::at(t("Point on the map"), p));
        return;
    }
    if nav::navigating() || nav::active() || h.tab.borrow().as_str() != "map" {
        return;
    }
    if let Some(s) = h.map.saved_near(x, y, &crate::saved::places()) {
        select(h, Some(s.to_place()), false);
    } else if h.selected.borrow().is_some() {
        select(h, None, false);
    } else {
        let radius = (h.map.camera().meters_per_pixel * 28.0).clamp(5.0, 400.0);
        let hh = h.clone();
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || crate::search::nearest(p, radius)).await.ok().flatten() }).await;
            if let Some(pl) = r {
                select(&hh, Some(pl), false);
            }
        });
    }
}

/// Your position and heading on the map, and the map following you (heading up while navigating).
fn on_position(h: &Rc<Home>) {
    let fix = crate::location::fix();
    let navigating = nav::navigating();
    let compass = crate::location::compass_heading();
    let heading = fix.and_then(|f| {
        if f.speed.unwrap_or(0.0) > 1.5 && f.bearing.is_some() {
            f.bearing
        } else {
            compass
        }
    });
    h.map.set_overlay(|o| {
        o.fix = fix;
        o.heading = heading;
    });
    h.waiting.set_visible(fix.is_none() && h.follow.get() != Follow::Off && h.selected.borrow().is_none() && !h.map_layer.borrow().is_empty());
    let Some(f) = fix else { return };
    if navigating && !h.nav_panned.get() {
        h.map.move_to(f.point, None, false, 0.0);
        h.map.rotate(heading.unwrap_or(0.0) as f64);
    } else if h.follow.get() != Follow::Off && !navigating {
        h.map.move_to(f.point, None, true, 0.0);
        if h.follow.get() == Follow::Compass {
            h.map.rotate(heading.unwrap_or(0.0) as f64);
        }
    }
}

/// Opens the search screen with `query`.
pub fn open_search(h: &Rc<Home>, query: &str) {
    h.query.replace(query.to_string());
    h.search_open.set(true);
    crate::ui::search_ui::show(h);
    refresh(h);
}

pub fn close_search(h: &Rc<Home>) {
    h.search_open.set(false);
    crate::ui::clear(&h.search_layer);
    refresh(h);
}

/// A geo: link from another app: shown on the map (coordinates) or searched (a place name).
pub fn open_geo(_win: &Window, uri: &str) {
    let Some(h) = current() else { return };
    h.stack.set_visible_child_name("map");
    let p = geo::parse_coordinates(uri);
    let q = geo::geo_uri_query(uri);
    match (p, q) {
        (Some(p), _) if !(p.lat == 0.0 && p.lon == 0.0) => {
            let label = geo::geo_uri_label(uri).unwrap_or_else(|| p.format());
            h.map.move_to(p, Some(16.0), false, 0.22);
            select(&h, Some(Place::at(label, p)), false);
        }
        (_, Some(q)) => open_search(&h, &q),
        _ => {}
    }
}

/// Map layers: hillshading, with a way to the terrain data it needs.
fn layers_sheet(h: &Rc<Home>) {
    let body = vbox(0);
    let tiles = terrain::files();
    let sub = if tiles.is_empty() {
        t("Needs terrain data: download it for your maps first").to_string()
    } else {
        f("Shades hills and mountains · {tiles}, {size}", &[("tiles", &p("{n} tile", "{n} tiles", tiles.len() as i64, &[])), ("size", &crate::fmt::bytes(tiles.values().sum()))])
    };
    let g = crate::ui::widgets::Group::new(None).with_footer(t("Terrain shading from elevation data on this phone. Contour lines aren't available yet."));
    g.add(&crate::ui::widgets::switch_row(t("Hillshading"), Some(&sub), Some("mapsctrl-terrain-symbolic"), prefs::load().hillshading, |v| {
        prefs::update(|p| p.hillshading = v);
        if let Some(h) = current() {
            h.map.set_hillshading(v && !terrain::files().is_empty(), false);
        }
        bus::emit(Topic::Settings);
    }));
    let d: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let (hh, d2) = (h.clone(), d.clone());
    g.add(&crate::ui::widgets::nav_row(t("Terrain data"), Some(t("Download or delete it per map in Downloads")), Some("mapsctrl-download-symbolic"), move || {
        let d_now = d2.borrow().clone();
        if let Some(d) = d_now.as_ref() {
            d.close();
        }
        hh.stack.set_visible_child_name("downloads");
    }));
    body.append(&g.root);
    body.set_margin_bottom(16);
    d.replace(Some(crate::ui::sheet(&h.win, t("Map layers"), &body)));
}

/// The panels over the map, made anew.
fn panels(h: &Rc<Home>, pl: &nav::PlanState, navs: Option<&nav::NavState>) {
    for w in h.plan_layer.borrow_mut().drain(..).chain(h.nav_layer.borrow_mut().drain(..)) {
        h.root.remove_overlay(&w);
    }
    let (new, layer) = match navs {
        Some(n) => (crate::ui::nav_ui::build(h, n), &h.nav_layer),
        None if pl.destination.is_some() => (crate::ui::route_panel::build(h, pl), &h.plan_layer),
        None => return,
    };
    for w in new {
        crate::ui::finger::keys(&w);
        h.root.add_overlay(&w);
        layer.borrow_mut().push(w);
    }
}

/// Brings the screen in line with the state: which layers show, the overlays on the map, the panels.
pub fn refresh(h: &Rc<Home>) {
    let pl = nav::plan();
    let navs = nav::nav();
    let tab = h.tab.borrow().clone();
    let planning = pl.destination.is_some() && navs.is_none();
    let navigating = navs.is_some();
    let searching = h.search_open.get();
    let show_bar = !navigating && !planning && !searching;
    thread_local! { static WAS_NAV: Cell<bool> = const { Cell::new(false) }; }
    if WAS_NAV.with(|w| w.replace(navigating)) != navigating {
        crate::location::compass("nav", navigating);
        on_nav_changed(h, navigating);
    }
    h.tabbar.set_visible(show_bar);
    h.pages.set_visible(tab != "map" && !navigating && !planning);
    h.search_layer.set_visible(searching);
    let on_map = tab == "map" && !navigating && !planning;
    for w in h.map_layer.borrow().iter() {
        w.set_visible(on_map);
    }
    h.map.set_night(night_now());
    // Panels.
    if (planning && h.plan_layer.borrow().is_empty()) || (navigating && h.nav_layer.borrow().is_empty()) {
        crate::ui::from_top();
    }
    // (Not under a finger. A panel that has to go, because the trip ended or began, goes at once.)
    let same = if navigating { &h.nav_layer } else { &h.plan_layer };
    let waits = (planning || navigating) && !same.borrow().is_empty() && crate::ui::finger::wait(|| {
        if let Some(h) = current() {
            refresh(&h);
        }
    });
    if !waits {
        panels(h, &pl, navs.as_ref());
    }
    if !navigating && h.nav_panned.get() {
        h.nav_panned.set(false);
    }
    // Keep the search and tab bar on top.
    if searching {
        h.root.remove_overlay(&h.search_layer);
        h.root.add_overlay(&h.search_layer);
    }
    // The place sheet or the "no maps" card.
    crate::ui::clear(&h.place_box);
    let sel = h.selected.borrow().clone();
    if let Some(p) = &sel {
        h.place_box.append(&crate::ui::place::sheet(h, p));
    }
    h.no_maps.set_visible(sel.is_none() && maps::installed().is_empty());
    h.waiting.set_visible(crate::location::fix().is_none() && h.follow.get() != Follow::Off && sel.is_none());
    refresh_buttons(h);
    // What's drawn on the map.
    let transit_on = pl.transit && pl.destination.is_some() && !navigating;
    let route = navs.as_ref().map(|n| n.route.clone()).or_else(|| if transit_on { None } else { pl.chosen() });
    let others: Vec<Vec<LatLon>> = if !navigating && !pl.transit && pl.destination.is_some() { pl.routes().iter().filter(|r| route.as_ref().is_none_or(|c| c.id != r.id)).map(|r| r.points.clone()).collect() } else { vec![] };
    let stops: Vec<LatLon> = match &navs {
        Some(n) => n.stops.iter().map(|s| s.point).collect(),
        None if pl.destination.is_some() && !pl.transit => pl.stops.iter().map(|s| s.point).collect(),
        None => vec![],
    };
    let journey = if transit_on {
        let ts = crate::transit::state();
        if let crate::transit::Status::Ready(plan) = &ts.status { plan.journeys().get(ts.selected).cloned().map(|j| (j, ts.selected)) } else { None }
    } else {
        None
    };
    let tracks: Vec<Vec<LatLon>> = crate::saved::tracks().into_iter().filter(|t| t.visible).flat_map(|t| t.segments).collect();
    let saved_pts: Vec<LatLon> = crate::saved::places().iter().map(|p| p.point).collect();
    let results: Vec<LatLon> = if sel.is_none() { h.results.borrow().iter().map(|r| r.place.point).collect() } else { vec![] };
    let start_pt = match &pl.start {
        RouteStart::At(p) if pl.destination.is_some() => Some(p.point),
        _ => None,
    };
    let rec = crate::saved::recorder::points();
    h.map.set_overlay(|o| {
        o.route = route.as_ref().map(|r| r.points.clone());
        o.alternatives = others;
        o.transit = journey.as_ref().map(|j| j.0.legs.clone()).unwrap_or_default();
        o.tracks = tracks;
        o.recording = rec;
        o.saved = saved_pts;
        o.results = results;
        o.selected = sel.as_ref().map(|p| p.point);
        o.route_start = start_pt;
        o.route_end = if navigating { navs.as_ref().map(|n| n.destination.point) } else { pl.destination.as_ref().map(|d| d.point) };
        o.stops = stops;
    });
    // Show a new route whole; a new journey between the panels.
    if let PlanStatus::Ready(r) = &pl.status {
        if !navigating && h.last_route_id.get() != r.id {
            h.last_route_id.set(r.id);
            h.map.fit(&r.points, 17.0, 0.3, 0.4);
        }
    }
    if let Some((j, i)) = &journey {
        let key = (j.start as u64 ^ j.end as u64, *i);
        if h.last_journey.get() != Some(key) {
            h.last_journey.set(Some(key));
            let pts: Vec<LatLon> = j.legs.iter().flat_map(|l| l.geometry.clone()).collect();
            h.map.fit(&pts, 17.0, 0.3, 0.5);
        }
    }
}

/// Starting navigation leaves the map turned to your heading; when it ends, north goes up again.
pub fn on_nav_changed(h: &Rc<Home>, started: bool) {
    h.nav_panned.set(false);
    if started {
        if let Some(n) = nav::nav() {
            if let Some(p) = n.route.points.first() {
                h.map.move_to(*p, Some(17.0), false, 0.0);
            }
        }
    } else {
        h.map.rotate(0.0);
    }
}

pub fn set_tab(h: &Rc<Home>, name: &str) {
    h.stack.set_visible_child_name(name);
}

/// Test builds: pans the map for 4 s, one step a frame, and prints the frame times.
#[cfg(feature = "testhooks")]
fn pan_test(m: &MapView) {
    let Some(clock) = m.widget().frame_clock() else { return };
    let start = m.camera();
    let t0 = clock.frame_time();
    let times = Rc::new(RefCell::new(Vec::<i64>::new()));
    let t2 = times.clone();
    let handler = Cell::new(Some(clock.connect_after_paint(move |c| t2.borrow_mut().push(c.frame_time()))));
    let (m, c2) = (m.clone(), clock.clone());
    m.widget().clone().add_tick_callback(move |_, c| {
        let t = (c.frame_time() - t0) as f64 / 1_000_000.0;
        let d = 1500.0 * if t % 2.0 < 1.0 { t % 2.0 } else { 2.0 - t % 2.0 };
        let lon = start.center.lon + d * start.meters_per_pixel / (111_320.0 * start.center.lat.to_radians().cos());
        m.move_to(LatLon::new(start.center.lat, lon), None, false, 0.0);
        if t < 4.0 {
            return gtk::glib::ControlFlow::Continue;
        }
        if let Some(h) = handler.take() {
            c2.disconnect(h);
        }
        let mut d: Vec<f64> = times.borrow().windows(2).map(|w| (w[1] - w[0]) as f64 / 1000.0).collect();
        d.sort_by(|a, b| a.total_cmp(b));
        if let Some(last) = d.last() {
            let n = d.len();
            let mean = d.iter().sum::<f64>() / n as f64;
            eprintln!("TEST frames: map pan blur={} frames={} mean={mean:.1}ms median={:.1}ms p95={:.1}ms max={last:.1}ms fps={:.1}", crate::ui::blurbar::enabled(), n + 1, d[n / 2], d[(n * 95 / 100).min(n - 1)], 1000.0 / mean);
        }
        gtk::glib::ControlFlow::Break
    });
}

/// Scrolls the tab's main list back to its top (a tap on the tab that is already open): the first
/// scrolled list on screen under `page` that isn't at its top. Animated over a quarter of a second;
/// at once when animations are off or the way is long. At the top already: nothing happens.
///
/// A tab with no scrolled list under it at all says so in the log: either it is one fixed page, or the
/// handler was given a stack that doesn't hold the tabs' pages and does nothing (MapsCtrl 1.0.11).
fn to_top(page: &gtk::Widget) {
    use adw::prelude::*;
    let mut lists = 0;
    let mut queue = std::collections::VecDeque::from([page.clone()]);
    while let Some(w) = queue.pop_front() {
        if !w.is_mapped() {
            continue;
        }
        if let Some(sc) = w.downcast_ref::<gtk::ScrolledWindow>() {
            lists += 1;
            let adj = sc.vadjustment();
            let from = adj.value();
            if from > adj.lower() {
                let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations()) && from - adj.lower() < 20.0 * adj.page_size().max(1.0);
                if animate {
                    let (a2, to) = (adj.clone(), adj.lower());
                    let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(v));
                    adw::TimedAnimation::builder().widget(sc).value_from(from).value_to(to).duration(250).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
                } else {
                    adj.set_value(adj.lower());
                }
                return;
            }
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            queue.push_back(x);
        }
    }
    if lists == 0 {
        gtk::glib::g_warning!("tab-to-top", "no scrolled list under the open tab: nothing to scroll");
    }
}
