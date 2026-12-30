// SPDX-License-Identifier: GPL-3.0-only
//! Formatting for the screen, in the phone's language and the chosen units (Format.kt).

use crate::i18n::{f, t};
use crate::routing::{instructions, Units};

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A decimal number with the phone language's separator ("1,2" in Dutch, French and German).
pub fn decimal(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    if crate::i18n::language() == "en" { s } else { s.replace('.', ",") }
}

pub fn distance(m: f64, units: Units) -> String {
    instructions::display_distance(m, units)
}

/// "1 h 05 min", "12 min", "< 1 min".
pub fn duration(seconds: f64) -> String {
    let min = (seconds / 60.0).round() as i64;
    if seconds < 30.0 {
        t("< 1 min").to_string()
    } else if min < 60 {
        f("{n} min", &[("n", &min)])
    } else {
        f("{h} h {m} min", &[("h", &(min / 60)), ("m", &format!("{:02}", min % 60))])
    }
}

/// A clock time in the phone's time zone: "14:32".
pub fn clock(unix_s: i64) -> String {
    gtk::glib::DateTime::from_unix_local(unix_s).ok().and_then(|d| d.format("%H:%M").ok()).map(|s| s.to_string()).unwrap_or_default()
}

/// The clock time `seconds` from now.
pub fn arrival(seconds: f64) -> String {
    clock(now_ms() / 1000 + seconds as i64)
}

/// "14:30", or "Tue 14:30" when it isn't today.
pub fn day_time(unix_s: i64) -> String {
    let Ok(d) = gtk::glib::DateTime::from_unix_local(unix_s) else { return String::new() };
    let today = gtk::glib::DateTime::now_local().unwrap();
    if d.ymd() == today.ymd() { clock(unix_s) } else { format!("{} {}", crate::i18n::format_date(&d, "%a"), clock(unix_s)) }
}

/// "16 Dec", with the year when it isn't this one ("16 Dec 2025"): short enough for a list row
/// beside its buttons, where the full date was cut off.
pub fn date_short(ms: i64) -> String {
    let Ok(d) = gtk::glib::DateTime::from_unix_local(ms / 1000) else { return String::new() };
    let this_year = gtk::glib::DateTime::now_local().map(|n| n.year()).unwrap_or(0);
    crate::i18n::format_date(&d, if d.year() == this_year { "%e %b" } else { "%e %b %Y" }).trim().to_string()
}

pub fn date_time(ms: i64) -> String {
    gtk::glib::DateTime::from_unix_local(ms / 1000).ok().map(|d| crate::i18n::format_date(&d, "%x %H:%M")).unwrap_or_default()
}

pub fn bytes(n: u64) -> String {
    if n < 1000 {
        return crate::i18n::p("{n} byte", "{n} bytes", n as i64, &[]); // (GLib says this in the phone's language only.)
    }
    // (GLib writes the decimal sign of the phone's language; MapsCtrl may be set to another one.)
    let s = gtk::glib::format_size(n);
    if crate::i18n::language() == "en" { s.replace(',', ".") } else { s.replace('.', ",") }
}

pub fn speed(mps: f32, units: Units) -> String {
    match units {
        Units::Metric => ((mps * 3.6).round() as i64).to_string(),
        Units::Imperial => ((mps * 2.23694).round() as i64).to_string(),
    }
}

pub fn speed_unit(units: Units) -> &'static str {
    match units {
        Units::Metric => t("km/h"),
        Units::Imperial => t("mph"),
    }
}

/// "120 m", "394 ft".
pub fn height(m: f64, units: Units) -> String {
    match units {
        Units::Metric => format!("{} m", m.round() as i64),
        Units::Imperial => format!("{} ft", (m * 3.28084).round() as i64),
    }
}
