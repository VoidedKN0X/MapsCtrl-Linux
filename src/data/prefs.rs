// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings (AppSettings.kt, SettingsBackup.kt): a JSON file in ~/.config/mapsctrl.

use std::cell::RefCell;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::routing::{Avoid, TravelMode, Units};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// App theme: "system", "light", "dark" or "black".
    pub theme: String,
    /// "Colour from wallpaper" (on by default since Ctrl Island): the tones come from the phone's
    /// accent colour instead of MapsCtrl's sky blue. A new key, so the old switch (off by default
    /// before) doesn't carry over, as on Android.
    pub wallpaper_colour: bool,
    /// Solid panels instead of glass.
    pub reduce_transparency: bool,
    pub units: Units,
    /// Map colours: "SYSTEM", "DAY" or "NIGHT".
    pub map_style: String,
    pub travel_mode: TravelMode,
    pub voice: bool,
    pub speed_cameras: bool,
    pub speed_limit: bool,
    /// Download the search data (POI file) with each map.
    pub with_search_data: bool,
    pub ntfy_enabled: bool,
    pub ntfy_server: String,
    pub ntfy_topic: String,
    pub keep_screen_on: bool,
    /// "Run in the background": navigation, track recording and downloads go on after the window
    /// closes (as Android's foreground services). Off: they stop with the window.
    pub run_in_background: bool,
    pub last_lat: f64,
    pub last_lon: f64,
    pub last_zoom: f64,
    pub hide_screenshots: bool,
    pub hide_recents: bool,
    /// "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,
    pub hillshading: bool,
    pub transit_enabled: bool,
    pub avoid_tolls: bool,
    pub avoid_motorways: bool,
    pub avoid_unpaved: bool,
    pub avoid_ferries: bool,
    pub over_speed_alert: bool,
    pub over_speed_margin: i32,
    pub keep_recent_searches: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            units: Units::Metric,
            map_style: "SYSTEM".into(),
            travel_mode: TravelMode::Car,
            voice: true,
            speed_cameras: true,
            speed_limit: true,
            with_search_data: true,
            ntfy_enabled: false,
            ntfy_server: String::new(),
            ntfy_topic: String::new(),
            keep_screen_on: true,
            run_in_background: true,
            last_lat: 50.8467,
            last_lon: 4.3525,
            last_zoom: 4.0,
            hide_screenshots: false,
            hide_recents: false,
            lock_timeout: "IMMEDIATELY".into(),
            hillshading: false,
            transit_enabled: true,
            avoid_tolls: false,
            avoid_motorways: false,
            avoid_unpaved: false,
            avoid_ferries: false,
            over_speed_alert: false,
            over_speed_margin: 5,
            keep_recent_searches: true,
        }
    }
}

pub const LOCK_TIMEOUTS: [&str; 6] = ["IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1", "RESTART"];

pub fn lock_timeout_label(v: &str) -> &'static str {
    use crate::i18n::t;
    match v {
        "MINUTE_1" => t("After 1 minute away"),
        "MINUTES_5" => t("After 5 minutes away"),
        "MINUTES_15" => t("After 15 minutes away"),
        "HOUR_1" => t("After 1 hour away"),
        "RESTART" => t("Only when the app restarts"),
        _ => t("As soon as you leave the app"),
    }
}

pub const MAP_STYLES: [&str; 3] = ["SYSTEM", "DAY", "NIGHT"];

pub fn map_style_label(v: &str) -> &'static str {
    use crate::i18n::t;
    match v {
        "DAY" => t("Always day"),
        "NIGHT" => t("Always night"),
        _ => t("Follow the phone (day or night)"),
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }
    pub fn avoid(&self) -> Vec<Avoid> {
        let mut v = vec![];
        if self.avoid_tolls { v.push(Avoid::Tolls) }
        if self.avoid_motorways { v.push(Avoid::Motorways) }
        if self.avoid_unpaved { v.push(Avoid::Unpaved) }
        if self.avoid_ferries { v.push(Avoid::Ferries) }
        v
    }
    pub fn set_avoid(&mut self, a: Avoid, on: bool) {
        match a {
            Avoid::Tolls => self.avoid_tolls = on,
            Avoid::Motorways => self.avoid_motorways = on,
            Avoid::Unpaved => self.avoid_unpaved = on,
            Avoid::Ferries => self.avoid_ferries = on,
        }
    }
    /// The map in night colours, for the given system darkness.
    pub fn night(&self, dark: bool) -> bool {
        match self.map_style.as_str() {
            "DAY" => false,
            "NIGHT" => true,
            _ => dark,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Settings files (SettingsBackup.kt): settings only, never the ntfy topic, the app lock or where the
// map was last. Restoring can only make privacy and the lock stricter.

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct BackupSettings {
    pub units: Option<String>,
    pub map_style: Option<String>,
    pub travel_mode: Option<String>,
    pub voice: Option<bool>,
    pub speed_cameras: Option<bool>,
    pub speed_limit: Option<bool>,
    pub with_search_data: Option<bool>,
    pub ntfy_enabled: Option<bool>,
    pub ntfy_server: Option<String>,
    pub keep_screen_on: Option<bool>,
    pub hide_screenshots: Option<bool>,
    pub hide_recents: Option<bool>,
    pub lock_timeout: Option<String>,
    pub hillshading: Option<bool>,
    pub transit_enabled: Option<bool>,
    pub avoid_tolls: Option<bool>,
    pub avoid_motorways: Option<bool>,
    pub avoid_unpaved: Option<bool>,
    pub avoid_ferries: Option<bool>,
    pub over_speed_alert: Option<bool>,
    pub over_speed_margin: Option<i32>,
    pub keep_recent_searches: Option<bool>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    pub app: String,
    pub format: i32,
    pub app_version: String,
    pub created_at: Option<String>,
    pub settings: BackupSettings,
}

pub enum BackupError {
    NotValid,
    TooNew,
}

fn units_name(u: Units) -> &'static str {
    match u { Units::Metric => "METRIC", Units::Imperial => "IMPERIAL" }
}

pub fn backup_export(s: &Prefs, created_at: &str) -> String {
    let b = Backup {
        app: "MapsCtrl".into(),
        format: 1,
        app_version: env!("CARGO_PKG_VERSION").into(),
        created_at: Some(created_at.into()),
        settings: BackupSettings {
            units: Some(units_name(s.units).into()),
            map_style: Some(s.map_style.clone()),
            travel_mode: Some(s.travel_mode.name().into()),
            voice: Some(s.voice),
            speed_cameras: Some(s.speed_cameras),
            speed_limit: Some(s.speed_limit),
            with_search_data: Some(s.with_search_data),
            ntfy_enabled: Some(s.ntfy_enabled),
            ntfy_server: Some(s.ntfy_server.clone()),
            keep_screen_on: Some(s.keep_screen_on),
            hide_screenshots: Some(s.hide_screenshots),
            hide_recents: Some(s.hide_recents),
            lock_timeout: Some(s.lock_timeout.clone()),
            hillshading: Some(s.hillshading),
            transit_enabled: Some(s.transit_enabled),
            avoid_tolls: Some(s.avoid_tolls),
            avoid_motorways: Some(s.avoid_motorways),
            avoid_unpaved: Some(s.avoid_unpaved),
            avoid_ferries: Some(s.avoid_ferries),
            over_speed_alert: Some(s.over_speed_alert),
            over_speed_margin: Some(s.over_speed_margin),
            keep_recent_searches: Some(s.keep_recent_searches),
        },
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn backup_parse(text: &str) -> Result<Backup, BackupError> {
    let b: Backup = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if b.app != "MapsCtrl" {
        return Err(BackupError::NotValid);
    }
    if b.format > 1 {
        return Err(BackupError::TooNew);
    }
    if b.format < 1 {
        return Err(BackupError::NotValid);
    }
    Ok(b)
}

pub fn backup_apply(b: &Backup, current: &Prefs) -> Prefs {
    let f = &b.settings;
    let mut s = current.clone();
    match f.units.as_deref() { Some("METRIC") => s.units = Units::Metric, Some("IMPERIAL") => s.units = Units::Imperial, _ => {} }
    if let Some(v) = f.map_style.as_deref().filter(|v| MAP_STYLES.contains(v)) { s.map_style = v.into() }
    if let Some(m) = f.travel_mode.as_deref().and_then(TravelMode::from_name) { s.travel_mode = m }
    if let Some(v) = f.voice { s.voice = v }
    if let Some(v) = f.speed_cameras { s.speed_cameras = v }
    if let Some(v) = f.speed_limit { s.speed_limit = v }
    if let Some(v) = f.with_search_data { s.with_search_data = v }
    if let Some(v) = &f.ntfy_server {
        if v.is_empty() || v.starts_with("https://") {
            s.ntfy_server = v.trim().chars().take(300).collect();
        }
    }
    if f.ntfy_enabled == Some(false) { s.ntfy_enabled = false }
    if s.ntfy_server != current.ntfy_server { s.ntfy_enabled = false }
    if let Some(v) = f.keep_screen_on { s.keep_screen_on = v }
    if f.hide_screenshots == Some(true) { s.hide_screenshots = true }
    if f.hide_recents == Some(true) { s.hide_recents = true }
    if let Some(t) = f.lock_timeout.as_deref() {
        if let (Some(new), Some(cur)) = (LOCK_TIMEOUTS.iter().position(|x| *x == t), LOCK_TIMEOUTS.iter().position(|x| *x == s.lock_timeout)) {
            if new < cur { s.lock_timeout = t.into() }
        }
    }
    if let Some(v) = f.hillshading { s.hillshading = v }
    if let Some(v) = f.transit_enabled { s.transit_enabled = v }
    if let Some(v) = f.avoid_tolls { s.avoid_tolls = v }
    if let Some(v) = f.avoid_motorways { s.avoid_motorways = v }
    if let Some(v) = f.avoid_unpaved { s.avoid_unpaved = v }
    if let Some(v) = f.avoid_ferries { s.avoid_ferries = v }
    if let Some(v) = f.over_speed_alert { s.over_speed_alert = v }
    if let Some(v) = f.over_speed_margin.filter(|v| (0..=20).contains(v)) { s.over_speed_margin = v }
    if f.keep_recent_searches == Some(false) { s.keep_recent_searches = false }
    s
}

/// Which settings `backup_apply` would change, as labels for the confirmation.
pub fn backup_changes(b: &Backup, current: &Prefs) -> Vec<String> {
    use crate::i18n::{f, t};
    let n = backup_apply(b, current);
    let mut out: Vec<String> = vec![];
    let mut add = |c: bool, s: &str| if c { out.push(s.to_string()) };
    add(n.units != current.units, t("Units"));
    add(n.map_style != current.map_style, t("Map colours"));
    add(n.travel_mode != current.travel_mode, t("Travel mode"));
    add(n.voice != current.voice, t("Spoken directions"));
    add(n.speed_cameras != current.speed_cameras, t("Speed camera warnings"));
    add(n.speed_limit != current.speed_limit, t("Speed limit"));
    add(n.with_search_data != current.with_search_data, t("Search data"));
    if n.ntfy_server != current.ntfy_server {
        let srv = if n.ntfy_server.is_empty() { "–".to_string() } else { n.ntfy_server.clone() };
        out.push(f("ETA sharing server: {server} (sharing turns off until you turn it on again)", &[("server", &srv)]));
    } else if n.ntfy_enabled != current.ntfy_enabled {
        out.push(t("Share ETA with ntfy").into());
    }
    let mut add = |c: bool, s: &str| if c { out.push(s.to_string()) };
    add(n.keep_screen_on != current.keep_screen_on, t("Keep the screen on"));
    add(n.hide_screenshots != current.hide_screenshots, t("Hide in screenshots"));
    add(n.hide_recents != current.hide_recents, t("Hide in recent apps"));
    add(n.lock_timeout != current.lock_timeout, t("Lock again"));
    add(n.hillshading != current.hillshading, t("Hillshading"));
    add(n.transit_enabled != current.transit_enabled, t("Transit in route planning"));
    add(n.avoid() != current.avoid(), t("Route options"));
    add(n.over_speed_alert != current.over_speed_alert || n.over_speed_margin != current.over_speed_margin, t("Over-speed alert"));
    add(n.keep_recent_searches != current.keep_recent_searches, t("Keep recent searches"));
    out
}

pub fn dir() -> PathBuf {
    gtk::glib::user_config_dir().join("mapsctrl")
}

fn path() -> PathBuf {
    dir().join("settings.json")
}

thread_local! {
    static CACHE: RefCell<Option<Prefs>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Rc<dyn Fn(&Prefs)>)>> = const { RefCell::new(Vec::new()) };
}

pub fn load() -> Prefs {
    if let Some(p) = CACHE.try_with(|c| c.borrow().clone()).ok().flatten() {
        return p;
    }
    let p: Prefs = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
    p
}


pub fn save(p: &Prefs) {
    let path = path();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec_pretty(p) {
        let tmp = path.with_extension("json.tmp");
        // Only for you (it holds the ntfy topic of the ETA share).
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let written = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| f.write_all(&j));
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
    let _ = CACHE.try_with(|c| c.replace(Some(p.clone())));
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, _)| r.upgrade().is_some());
        w.iter().map(|(_, f)| f.clone()).collect()
    });
    for f in list {
        f(p);
    }
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    let mut p = load();
    f(&mut p);
    save(&p);
    p
}

