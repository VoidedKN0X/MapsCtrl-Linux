// SPDX-License-Identifier: GPL-3.0-only
//! MapsCtrl for Linux phones: private, offline maps and navigation, on GTK4/libadwaita and libshumate.

/// A test or debug hook from the environment (`<APP>_TAB`, …): only in builds with the
/// `testhooks` feature; release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: ::std::result::Result<String, ::std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

/// Forgets a test hook once it has been used (testhooks builds only).
#[macro_export]
macro_rules! unhook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        unsafe {
            std::env::remove_var($name)
        };
    }};
}

mod plain;
mod bus;
mod data;
mod fmt;
mod geo;
mod haptic;
mod i18n;
// (Shared: each app uses the part it needs.)
#[allow(dead_code)]
mod intact;
mod location;
mod map;
mod nav;
mod routing;
mod rt;
mod save_failed;
mod saved;
mod search;
mod theme;
mod transit;
mod ui;

use adw::prelude::*;
use gtk::gio;

// Also malloc for GTK and libshumate (feature "override", exported in build.rs).
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub const APP_ID: &str = "com.vknxworks.MapsCtrl";

/// The app id: with MAPSCTRL_TEST=1 a separate one (own D-Bus name and keyring items), so a test
/// instance never talks to a running MapsCtrl or its keys. Point XDG_DATA_HOME/XDG_CONFIG_HOME at a
/// test folder too.
pub fn app_id() -> &'static str {
    static ID: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    ID.get_or_init(|| if crate::hook!("MAPSCTRL_TEST").is_ok_and(|v| v == "1") { "com.vknxworks.MapsCtrl.Test" } else { APP_ID })
}

fn main() -> gtk::glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();
    data::guard::harden_process();
    // How the lock's file is, before anything is written.
    data::lock::init();
    let _ = rt::rt();
    // "Forgot PIN?": what it started is finished before anything shows.
    data::reset::finish();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    if let Ok(v) = crate::hook!("MAPSCTRL_BENCH") {
        map::bench::run(&v);
        return gtk::glib::ExitCode::SUCCESS;
    }
    gio::resources_register_include!("mapsctrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: MapsCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() && data::lock::is_open() {
                ui::lock::lock_now();
            }
        });
        #[cfg(feature = "testhooks")]
        ui::soak::font("MAPSCTRL_TEST_FONT");
        let p = data::prefs::load();
        theme::init("/com/vknxworks/MapsCtrl", &p.theme, p.wallpaper_colour, p.reduce_transparency);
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
    app.connect_shutdown(|_| data::later::last_try(saved::seal_now));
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
