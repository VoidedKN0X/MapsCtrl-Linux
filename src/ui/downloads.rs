// SPDX-License-Identifier: GPL-3.0-only
//! Downloads (DownloadsScreen.kt): your maps (update, delete), adding maps from the server or a file,
//! search data, routing data, terrain data and storage.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::bus::{self, Topic};
use crate::data::{directory, maps, prefs, segments, terrain};
use crate::data::maps::DownloadState;
use crate::i18n::{f, p, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;
use crate::ui::{hbox, lbl, square, vbox};

fn small(icon: &str, tip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let b = square(icon, tip, on);
    b.set_size_request(40, 40);
    b
}

pub fn tab(win: &Window) -> gtk::Widget {
    let body = widgets::column();
    body.append(&widgets::tab_head(win, t("Downloads")));
    let content = vbox(0);
    body.append(&content);
    let regions: Rc<RefCell<Vec<terrain::TerrainRegion>>> = Rc::new(RefCell::new(vec![]));
    let (w, c2, r2) = (win.clone(), content.clone(), regions.clone());
    let render = Rc::new(move || render(&w, &c2, &r2));
    render();
    let r = render.clone();
    bus::watch_all(&content, &[Topic::Maps, Topic::Downloads, Topic::Segments, Topic::Terrain, Topic::Settings], move || r());
    // Terrain regions come from the maps' headers: read off the main thread.
    let (rg, r) = (regions.clone(), render.clone());
    let load = Rc::new(move || {
        let (rg, r) = (rg.clone(), r.clone());
        crate::rt::spawn_local(async move {
            let list = maps::installed();
            let v = crate::rt::run(async move { tokio::task::spawn_blocking(move || terrain::regions(&list)).await.unwrap_or_default() }).await;
            rg.replace(v);
            r();
        });
    });
    load();
    let l = load.clone();
    bus::watch_all(&content, &[Topic::Maps, Topic::Terrain], move || l());
    // The download notification follows the downloads.
    bus::watch_all(&content, &[Topic::Downloads, Topic::Segments, Topic::Terrain], crate::ui::background::update);
    let sp = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sp.set_size_request(-1, widgets::BOTTOM_CLEARANCE);
    body.append(&sp);
    widgets::scroll(&body).upcast()
}

fn stat(title: &str, value: &str, sub: &str) -> gtk::Widget {
    let b = vbox(2);
    b.add_css_class("stat-tile");
    b.set_hexpand(true);
    let l = widgets::label(title);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_lines(2);
    b.append(&l);
    b.append(&lbl(value, &["stat-value"], 1));
    b.append(&lbl(sub, &["caption", "muted"], 3));
    b.upcast()
}

fn free_space() -> u64 {
    let dir = crate::data::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    gtk::gio::File::for_path(&dir).query_filesystem_info("filesystem::free", gtk::gio::Cancellable::NONE).map(|i| i.attribute_uint64("filesystem::free")).unwrap_or(0)
}

fn download_row(name: &str, path: &str, st: &DownloadState) -> gtk::Widget {
    match st {
        DownloadState::Running { done, total, search_data } => {
            let c = vbox(4);
            c.set_margin_top(10);
            c.set_margin_bottom(12);
            c.set_margin_start(14);
            c.set_margin_end(14);
            let top = hbox(10);
            top.append(&gtk::Image::from_icon_name("mapsctrl-download-symbolic"));
            let l = lbl(name, &[], 1);
            l.set_hexpand(true);
            top.append(&l);
            let p2 = path.to_string();
            top.append(&small("mapsctrl-close-symbolic", t("Cancel"), move || maps::cancel(&p2)));
            c.append(&top);
            c.append(&widgets::progress(if *total > 0 { *done as f64 / *total as f64 } else { 0.0 }, "accent"));
            let what = if *search_data { t("Search data") } else { t("Map") };
            let amount = if *total > 0 { format!("{} / {}", crate::fmt::bytes(*done), crate::fmt::bytes(*total as u64)) } else { crate::fmt::bytes(*done) };
            c.append(&lbl(&format!("{what}  {amount}"), &["mono", "muted", "caption"], 1));
            c.upcast()
        }
        DownloadState::Failed(msg) => {
            let r = widgets::row_failed(name, &f("Download failed: {reason}", &[("reason", msg)]));
            let p2 = path.to_string();
            r.add_suffix(&small("mapsctrl-close-symbolic", t("Close"), move || maps::dismiss_error(&p2)));
            r.upcast()
        }
    }
}

fn render(win: &Window, c: &gtk::Box, regions: &Rc<RefCell<Vec<terrain::TerrainRegion>>>) {
    crate::ui::clear(c);
    let installed = maps::installed();
    let downloads = maps::downloads();
    let updates = maps::updates();
    let segs = segments::files();
    let cfg = prefs::load();
    // Storage.
    let stats = hbox(10);
    stats.set_margin_start(20);
    stats.set_margin_end(20);
    stats.set_homogeneous(true);
    if widgets::large_text() {
        stats.set_orientation(gtk::Orientation::Vertical);
    }
    let map_bytes: u64 = installed.iter().map(|m| m.map_bytes + m.poi_bytes).sum();
    stats.append(&stat(t("Maps"), &crate::fmt::bytes(map_bytes), &p("{n} map on this phone", "{n} maps on this phone", installed.len() as i64, &[])));
    stats.append(&stat(t("Routing data"), &crate::fmt::bytes(segs.iter().map(|s| s.bytes).sum()), &f("{size} free", &[("size", &crate::fmt::bytes(free_space()))])));
    c.append(&stats);
    // Your maps.
    let g = Group::new(Some(t("Your maps")));
    let pending: Vec<(&String, &DownloadState)> = downloads.iter().filter(|(k, _)| !installed.iter().any(|m| &m.path == *k)).collect();
    if installed.is_empty() && pending.is_empty() {
        g.set_footer(Some(t("No maps yet. Add a country or region from the download server, or import a Mapsforge .map file you already have.")));
    }
    for (path, st) in &pending {
        let name = directory::display_name(path.rsplit('/').next().unwrap_or(path));
        g.add(&download_row(&name, path, st));
    }
    for m in &installed {
        if let Some(st) = downloads.get(&m.path) {
            g.add(&download_row(&m.name, &m.path, st));
            continue;
        }
        let mut sub = f("Map {size}", &[("size", &crate::fmt::bytes(m.map_bytes))]);
        if m.poi_bytes > 0 {
            sub += &format!(" · {}", f("search {size}", &[("size", &crate::fmt::bytes(m.poi_bytes))]));
        }
        if m.imported {
            sub += &format!(" · {}", t("imported"));
        }
        let r = widgets::row(&m.name, Some(&sub), Some("mapsctrl-map-symbolic"));
        if updates.contains(&m.path) {
            let m2 = m.clone();
            let ws = cfg.with_search_data;
            let b = small("mapsctrl-update-symbolic", t("Update"), move || maps::update(m2.clone(), ws));
            b.add_css_class("on");
            r.add_suffix(&b);
        }
        let (w, m2) = (win.clone(), m.clone());
        r.add_suffix(&small("mapsctrl-delete-symbolic", t("Delete"), move || {
            let path = m2.path.clone();
            widgets::confirm(&w, &f("Delete {name}?", &[("name", &m2.name)]), Some(t("The map and its search data are removed from this phone. You can download them again any time.")), t("Delete"), true, move || maps::delete(&path));
        }));
        g.add(&r);
    }
    c.append(&g.root);
    let w = win.clone();
    let first = widgets::cta(t("Add maps"), Some("mapsctrl-public-symbolic"), move |_| browse(&w, String::new()));
    let w = win.clone();
    let imp = gtk::Button::builder().css_classes(["map-button"]).build();
    imp.set_child(Some(&adw::ButtonContent::builder().can_shrink(true).icon_name("mapsctrl-file-open-symbolic").label(t("Import .map")).build()));
    imp.connect_clicked(move |_| import(&w));
    let row = widgets::button_pair(&first, &imp);
    row.set_margin_start(20);
    row.set_margin_end(20);
    row.set_margin_top(6);
    c.append(&row);
    if installed.iter().any(|m| !m.imported) {
        let b = gtk::Button::builder().css_classes(["flat"]).halign(gtk::Align::Start).margin_start(16).build();
        b.set_child(Some(&adw::ButtonContent::builder().icon_name("mapsctrl-refresh-symbolic").label(t("Check for updates")).build()));
        crate::ui::fit::button(&b);
        let w = win.clone();
        b.connect_clicked(move |b| {
            b.set_sensitive(false);
            if let Some(cont) = b.child().and_downcast::<adw::ButtonContent>() {
                cont.set_label(t("Checking…"));
            }
            let w = w.clone();
            crate::rt::spawn_local(async move {
                crate::rt::run(maps::check_updates()).await;
                if maps::updates().is_empty() {
                    w.toast(t("Your maps are up to date"));
                }
                bus::emit(Topic::Maps);
            });
        });
        c.append(&b);
    }
    // Download options.
    let g = Group::new(Some(t("Download options")));
    g.add(&widgets::switch_row(t("Search data"), Some(t("Download the places and addresses for offline search with each map (about half the map's size)")), None, cfg.with_search_data, |v| {
        prefs::update(|p| p.with_search_data = v);
    }));
    c.append(&g.root);
    // Routing data.
    let g = Group::new(Some(t("Routing data"))).with_footer(t("Routing data comes in tiles of 5 by 5 degrees from brouter.de. MapsCtrl asks before downloading the tiles a route needs."));
    if segs.is_empty() {
        g.add(&widgets::row(t("None yet"), None, Some("mapsctrl-route-symbolic")));
    }
    for s in segs {
        let r = widgets::row(&s.tile.replace('_', " "), Some(&crate::fmt::bytes(s.bytes)), Some("mapsctrl-route-symbolic"));
        let (w, tile) = (win.clone(), s.tile.clone());
        r.add_suffix(&small("mapsctrl-delete-symbolic", t("Delete"), move || {
            let t2 = tile.clone();
            widgets::confirm(&w, &f("Delete routing tile {tile}?", &[("tile", &tile)]), Some(t("Routes in this area need it again later; MapsCtrl will ask before downloading it.")), t("Delete"), true, move || segments::delete(&t2));
        }));
        g.add(&r);
    }
    c.append(&g.root);
    terrain_group(win, c, &regions.borrow());
    let src = lbl(t("Maps and search data: download.mapsforge.org. Routing data: brouter.de. Both are made from OpenStreetMap. Terrain data: Terrain Tiles on AWS Open Data. They are only fetched when you start a download."), &["caption", "muted"], 8);
    // In line with the notes under the groups.
    src.set_margin_start(36);
    src.set_margin_end(36);
    src.set_margin_top(12);
    c.append(&src);
}

fn terrain_group(win: &Window, c: &gtk::Box, regions: &[terrain::TerrainRegion]) {
    let tiles = terrain::files();
    let job = terrain::job();
    let g = Group::new(Some(t("Terrain data (hillshading)"))).with_footer(&f("Elevation data from Terrain Tiles (Mapzen / Tilezen, on AWS Open Data), in tiles of 1 by 1 degree. MapsCtrl shows the size and asks before downloading. {size} on this phone.", &[("size", &crate::fmt::bytes(tiles.values().sum()))]));
    if regions.is_empty() {
        g.add(&widgets::row(t("Download a map first"), None, Some("mapsctrl-terrain-symbolic")));
    }
    let tiles_text = |n: usize| p("{n} tile", "{n} tiles", n as i64, &[]);
    for r in regions {
        let mine = job.as_ref().filter(|j| j.map_path() == r.map_path);
        let sub = match mine {
            Some(terrain::TerrainJob::Sizing(_)) => t("Checking the size…").to_string(),
            Some(terrain::TerrainJob::Running { done, total, bytes, .. }) => f("Tile {done} of {total} · {size}", &[("done", done), ("total", total), ("size", &crate::fmt::bytes(*bytes))]),
            Some(terrain::TerrainJob::Failed { message, .. }) => f("Download failed: {reason}", &[("reason", message)]),
            _ if r.too_big() => t("Too big for terrain data: use a smaller region").to_string(),
            _ if r.complete() => f("Downloaded · {tiles}", &[("tiles", &tiles_text(r.tiles.len()))]),
            _ if r.have > 0 => f("On this phone: {have} of {total}", &[("have", &r.have), ("total", &r.tiles.len())]),
            _ => tiles_text(r.tiles.len()),
        };
        let failed = matches!(mine, Some(terrain::TerrainJob::Failed { .. }));
        let row = if failed { widgets::row_failed(&r.map_name, &sub) } else { widgets::row(&r.map_name, Some(&sub), Some("mapsctrl-terrain-symbolic")) };
        match mine {
            Some(terrain::TerrainJob::Running { .. }) | Some(terrain::TerrainJob::Sizing(_)) => row.add_suffix(&small("mapsctrl-close-symbolic", t("Cancel"), terrain::cancel)),
            Some(terrain::TerrainJob::Failed { .. }) => row.add_suffix(&small("mapsctrl-close-symbolic", t("Close"), terrain::dismiss)),
            _ => {
                if !r.complete() && !r.too_big() {
                    let r2 = r.clone();
                    let b = small("mapsctrl-download-symbolic", t("Download"), move || terrain::prepare(r2.clone()));
                    b.set_sensitive(job.is_none() || matches!(job, Some(terrain::TerrainJob::Failed { .. })));
                    row.add_suffix(&b);
                }
                if r.have > 0 {
                    let (w, r2, all) = (win.clone(), r.clone(), regions.to_vec());
                    row.add_suffix(&small("mapsctrl-delete-symbolic", t("Delete"), move || {
                        let (r3, all) = (r2.clone(), all.clone());
                        widgets::confirm(&w, &f("Delete terrain data for {name}?", &[("name", &r2.map_name)]), Some(t("Hillshading stops showing in this area. Tiles another map still uses are kept.")), t("Delete"), true, move || terrain::delete(&r3, &all));
                    }));
                }
            }
        }
        g.add(&row);
        if let Some(terrain::TerrainJob::Running { done, total, .. }) = mine {
            let pb = widgets::progress(if *total > 0 { *done as f64 / *total as f64 } else { 0.0 }, "accent");
            pb.set_margin_start(52);
            pb.set_margin_end(16);
            pb.set_margin_bottom(12);
            g.add(&pb);
        }
    }
    c.append(&g.root);
    // You agree to the size: then it downloads.
    thread_local! {
        static ASKED: RefCell<Option<String>> = const { RefCell::new(None) };
        static DIALOG: RefCell<Option<adw::AlertDialog>> = const { RefCell::new(None) };
    }
    if !matches!(job, Some(terrain::TerrainJob::Confirm { .. })) {
        if let Some(d) = DIALOG.with(|d| d.borrow_mut().take()) {
            d.force_close();
        }
        ASKED.with(|a| a.replace(None));
    }
    if let Some(terrain::TerrainJob::Confirm { map_path, tiles, bytes }) = job {
        let key = format!("{map_path}{}", tiles.len());
        if ASKED.with(|a| a.borrow().as_deref() != Some(&key)) {
            ASKED.with(|a| a.replace(Some(key)));
            let name = regions.iter().find(|r| r.map_path == map_path).map(|r| r.map_name.clone()).unwrap_or_default();
            let d = adw::AlertDialog::new(Some(&f("Terrain data for {name}?", &[("name", &name)])), Some(&f("{tiles}, about {size} from elevation-tiles-prod.s3.amazonaws.com. Use Wi-Fi for big regions.", &[("tiles", &tiles_text(tiles.len())), ("size", &crate::fmt::bytes(bytes))])));
            d.add_response("cancel", t("Cancel"));
            d.add_response("ok", t("Download"));
            d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
            d.set_response_enabled("ok", !tiles.is_empty());
            d.connect_response(None, |_, r| {
                if r == "ok" {
                    terrain::download();
                } else {
                    terrain::dismiss();
                }
                ASKED.with(|a| a.replace(None));
                DIALOG.with(|d| d.replace(None));
            });
            d.present(Some(win.widget()));
            DIALOG.with(|x| x.replace(Some(d)));
        }
    }
}

fn import(win: &Window) {
    crate::ui::lock::expect_return();
    let flt = gtk::FileFilter::new();
    flt.set_name(Some("Mapsforge .map"));
    flt.add_pattern("*.map");
    let l = gtk::gio::ListStore::new::<gtk::FileFilter>();
    l.append(&flt);
    let d = gtk::FileDialog::builder().title(t("Import .map")).filters(&l).build();
    let w = win.clone();
    d.open(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let Some(path) = file.path() else { return };
        w.toast(t("Importing…"));
        let w = w.clone();
        crate::rt::spawn_local(async move {
            let name = crate::rt::run(async move { tokio::task::spawn_blocking(move || maps::import(&path)).await.ok().flatten() }).await;
            match name {
                Some(n) => w.toast(&f("Added {name}", &[("name", &n)])),
                None => w.toast(t("That file isn't a Mapsforge map (.map).")),
            }
        });
    });
}

/// The download server's folders and regions.
pub fn browse(win: &Window, path: String) {
    let body = vbox(0);
    let title = if path.is_empty() { t("Add maps").to_string() } else { directory::display_name(path.trim_end_matches('/').rsplit('/').next().unwrap_or("")) };
    let content = vbox(0);
    let source = lbl(t("download.mapsforge.org"), &["mono", "muted", "caption"], 1);
    source.set_margin_start(14);
    source.set_margin_bottom(6);
    body.append(&source);
    body.append(&content);
    let items: Rc<RefCell<Option<Result<Vec<maps::CatalogItem>, String>>>> = Rc::new(RefCell::new(None));
    let (w, c2, i2, p2) = (win.clone(), content.clone(), items.clone(), path.clone());
    let render: Rc<dyn Fn()> = Rc::new(move || render_browse(&w, &c2, &i2, &p2));
    let load = {
        let (items, render, path) = (items.clone(), render.clone(), path.clone());
        Rc::new(move || {
            items.replace(None);
            render();
            let (items, render, path) = (items.clone(), render.clone(), path.clone());
            crate::rt::spawn_local(async move {
                let r = crate::rt::run(maps::browse(path)).await;
                items.replace(Some(r.map_err(|e| e.to_string())));
                render();
            });
        })
    };
    load();
    let r = render.clone();
    bus::watch_all(&content, &[Topic::Maps, Topic::Downloads, Topic::Settings], move || r());
    RELOAD.with(|x| x.replace(Some(load.clone())));
    body.set_margin_start(4);
    body.set_margin_bottom(120);
    let (page, _) = widgets::page(&title, &widgets::scroll(&body));
    win.push(&page);
}

thread_local! {
    static RELOAD: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

fn render_browse(win: &Window, c: &gtk::Box, items: &Rc<RefCell<Option<Result<Vec<maps::CatalogItem>, String>>>>, _path: &str) {
    crate::ui::clear(c);
    match &*items.borrow() {
        None => c.append(&adw::Spinner::builder().width_request(32).height_request(32).margin_top(40).halign(gtk::Align::Center).build()),
        Some(Err(_)) => {
            let s = adw::StatusPage::builder().icon_name("mapsctrl-cloud-off-symbolic").title(t("Couldn't load the list")).description(t("Check your connection and try again.")).build();
            let b = gtk::Button::builder().label(t("Try again")).css_classes(["pill"]).halign(gtk::Align::Center).build();
            b.connect_clicked(|_| {
                if let Some(f) = RELOAD.with(|r| r.borrow().clone()) {
                    f();
                }
            });
            s.set_child(Some(&b));
            c.append(&s);
        }
        Some(Ok(list)) => {
            let installed = maps::installed();
            let downloads = maps::downloads();
            let cfg = prefs::load();
            let g = Group::new(None);
            for item in list {
                if item.is_folder {
                    let (w, p) = (win.clone(), item.path.clone());
                    g.add(&widgets::nav_row(&item.name, None, Some("mapsctrl-folder-symbolic"), move || browse(&w, format!("{p}/"))));
                    continue;
                }
                if let Some(st) = downloads.get(&item.path) {
                    g.add(&download_row(&item.name, &item.path, st));
                    continue;
                }
                let have = installed.iter().any(|m| m.path == item.path);
                let size = [item.map_bytes.map(|b| f("Map {size}", &[("size", &format!("~{}", crate::fmt::bytes(b)))])), item.poi_bytes.filter(|_| cfg.with_search_data).map(|b| f("search {size}", &[("size", &format!("~{}", crate::fmt::bytes(b)))]))].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                let row = if have {
                    let r = widgets::row(&item.name, Some(&size), Some("mapsctrl-map-symbolic"));
                    let i = gtk::Image::from_icon_name("mapsctrl-check-circle-symbolic");
                    i.add_css_class("accent-text");
                    i.set_tooltip_text(Some(t("Downloaded")));
                    r.add_suffix(&i);
                    r
                } else {
                    let (w, it) = (win.clone(), item.clone());
                    let r = widgets::button_row(&item.name, Some(&size), Some("mapsctrl-map-symbolic"), move || confirm_download(&w, &it));
                    r.add_suffix(&gtk::Image::from_icon_name("mapsctrl-download-symbolic"));
                    r
                };
                g.add(&row);
            }
            c.append(&g.root);
        }
    }
}

fn confirm_download(win: &Window, item: &maps::CatalogItem) {
    let ws = prefs::load().with_search_data;
    let total = item.map_bytes.unwrap_or(0) + if ws { item.poi_bytes.unwrap_or(0) } else { 0 };
    let d = adw::AlertDialog::new(Some(&f("Download {name}?", &[("name", &item.name)])), Some(&f("About {size} from download.mapsforge.org. Use Wi-Fi for big maps.", &[("size", &crate::fmt::bytes(total))])));
    d.connect_map(|d| crate::ui::widgets::whole_buttons(d.upcast_ref()));
    d.add_response("cancel", t("Cancel"));
    d.add_response("ok", t("Download"));
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let it = item.clone();
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            maps::download(it.clone(), ws);
            crate::ui::background::update();
        }
    });
    d.present(Some(win.widget()));
}
