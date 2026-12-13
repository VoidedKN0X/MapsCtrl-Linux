// SPDX-License-Identifier: GPL-3.0-only
//! MapsCtrl for Linux phones: private, offline maps and navigation, on GTK4/libadwaita and libshumate.

mod bus;
mod data;
mod fmt;
mod geo;
mod i18n;
mod location;
mod map;
mod nav;
mod routing;
mod rt;
mod saved;
mod search;
mod theme;
mod transit;
mod ui;

use adw::prelude::*;
use gtk::gio;

pub const APP_ID: &str = "com.vknxworks.MapsCtrl";

fn main() -> gtk::glib::ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("MAPSCTRL_LOG").unwrap_or_else(|_| "warn,mapsctrl=info".into()))
        .init();
    let _ = rt::rt();
    gio::resources_register_include!("mapsctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        let p = data::prefs::load();
        theme::init("/com/vknxworks/MapsCtrl", &p.theme);
        theme::set_options(p.system_accent, p.reduce_transparency);
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/MapsCtrl/icons");
        }
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        let act = gio::SimpleAction::new("activate", None);
        let a = app.clone();
        act.connect_activate(move |_, _| activate(&a));
        app.add_action(&act);
        data::maps::init();
        data::segments::init();
        data::terrain::init();
        nav::init();
        saved::recorder::init();
        rt::rt().spawn_blocking(|| {
            routing::router::ensure_profiles();
            saved::open();
        });
    });
    app.connect_activate(activate);
    // geo: links from other apps.
    app.connect_open(|app, files, _| {
        activate(app);
        for f in files {
            let uri = f.uri().to_string();
            if uri.to_lowercase().starts_with("geo:") {
                if let Some(w) = ui::window::Window::current() {
                    ui::home::open_geo(&w, &uri);
                }
            }
        }
    });
    app.run()
}

fn activate(app: &adw::Application) {
    if let Some(w) = ui::window::Window::current() {
        w.present();
        return;
    }
    let win = ui::window::Window::new(app);
    win.start();
    win.present();
}
