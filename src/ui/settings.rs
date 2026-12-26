// SPDX-License-Identifier: GPL-3.0-only
//! You (YouScreen.kt), Settings (SettingsScreen.kt, BackupGroup.kt) and Credits and licences
//! (LicencesScreen.kt).

use std::rc::Rc;

use adw::prelude::*;

use crate::bus::{self, Topic};
use crate::data::{lock, prefs};
use crate::i18n::{f, p, t};
use crate::nav::voice;
use crate::routing::{TravelMode, Units};
use crate::ui::lock::Request;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;
use crate::ui::{hbox, lbl, vbox};

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/MapsCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/MapsCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

fn device_name() -> String {
    let pretty = std::fs::read_to_string("/etc/machine-info").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_HOSTNAME=").map(|v| v.trim_matches('"').to_string())));
    let model = std::fs::read_to_string("/proc/device-tree/model").ok().map(|s| s.trim_end_matches('\0').trim().to_string());
    pretty.or(model).filter(|s| !s.is_empty()).unwrap_or_else(|| t("This phone").to_string())
}

/// The You page, from the profile button: this phone and what's on it, Settings, and About.
pub fn open_you(win: &Window) {
    let body = widgets::column();
    let head = hbox(16);
    head.set_margin_start(20);
    head.set_margin_end(20);
    head.set_margin_top(10);
    head.set_margin_bottom(14);
    let tile = gtk::Box::builder().css_classes(["avatar-tile"]).width_request(68).height_request(68).valign(gtk::Align::Center).build();
    let i = gtk::Image::from_icon_name("mapsctrl-phone-android-symbolic");
    i.set_pixel_size(30);
    i.set_hexpand(true);
    tile.append(&i);
    head.append(&tile);
    let c = vbox(4);
    c.set_valign(gtk::Align::Center);
    c.append(&lbl(&device_name(), &["you-name"], 2));
    let installed = crate::data::maps::installed();
    let bytes: u64 = installed.iter().map(|m| m.map_bytes + m.poi_bytes).sum();
    c.append(&lbl(&p("{n} map · {size}", "{n} maps · {size}", installed.len() as i64, &[("size", &crate::fmt::bytes(bytes))]), &["mono", "muted"], 1));
    c.append(&lbl(t("Offline · search and routing stay on this phone"), &["mono", "muted"], 2));
    head.append(&c);
    body.append(&head);
    let g = Group::new(Some(t("App")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), Some(t("Map, units, navigation, voice, public transport, ETA sharing and app lock")), Some("mapsctrl-tune-symbolic"), move || open_settings(&w)));
    body.append(&g.root);
    let g = Group::new(Some(t("About")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Credits and licences"), Some(t("Map data, libraries and fonts")), Some("mapsctrl-map-symbolic"), move || open_licences(&w)));
    for (title, sub, icon, url) in [(t("Report a bug"), t("Found a problem or have an idea? Open an issue on GitHub"), "mapsctrl-bug-symbolic", ISSUES_URL), (t("Source code"), "github.com/VoidedKN0X/MapsCtrl-Linux", "mapsctrl-code-symbolic", REPO_URL)] {
        let w = win.clone();
        g.add(&widgets::nav_row(title, Some(sub), Some(icon), move || crate::ui::open_url(&w, url)));
    }
    let w = win.clone();
    let lic = widgets::button_row(t("Licence"), Some(t("GNU General Public License v3.0")), Some("mapsctrl-gavel-symbolic"), move || crate::ui::open_url(&w, LICENCE_URL));
    lic.add_suffix(&lbl(t("GPL-3.0"), &["mono", "muted"], 1));
    g.add(&lic);
    body.append(&g.root);
    let foot = vbox(12);
    foot.set_margin_start(20);
    foot.set_margin_end(20);
    foot.set_margin_top(18);
    let w = win.clone();
    foot.append(&widgets::cta(t("Support MapsCtrl"), Some("mapsctrl-favorite-symbolic"), move |_| crate::ui::open_url(&w, SPONSOR_URL)));
    let badges = lbl(&t("Google-free · Telemetry-free · arm64").to_uppercase(), &["ctrl-label"], 2);
    badges.set_xalign(0.5);
    foot.append(&badges);
    let ver = lbl(&f("MapsCtrl {version} · VKNXWorks", &[("version", &env!("CARGO_PKG_VERSION"))]), &["mono", "muted"], 1);
    ver.set_xalign(0.5);
    foot.append(&ver);
    body.append(&foot);
    // The You page's bar: a square close button and PROFILE in the middle.
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::back_bar(t("Profile"), "window-close-symbolic", true));
    tv.set_content(Some(&widgets::scroll(&body)));
    win.push(&adw::NavigationPage::builder().title(t("Profile")).child(&tv).build());
}

pub fn open_settings(win: &Window) {
    let body = widgets::column();
    let content = vbox(0);
    body.append(&content);
    let (w, c2) = (win.clone(), content.clone());
    let render = Rc::new(move || render(&w, &c2));
    render();
    let r = render.clone();
    // Rebuilt when a restore or the lock changes settings; not while typing in the ntfy fields.
    bus::watch(&content, Topic::Settings, move || r());
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&body));
    win.push(&page);
}

fn render(win: &Window, c: &gtk::Box) {
    crate::ui::clear(c);
    let s = prefs::load();
    // Map.
    let g = Group::new(Some(t("Map")));
    let styles: Vec<(String, String)> = prefs::MAP_STYLES.iter().map(|x| (x.to_string(), prefs::map_style_label(x).to_string())).collect();
    g.add(&widgets::choice_row(win, t("Map colours"), Some("mapsctrl-contrast-symbolic"), styles, s.map_style.clone(), |v| {
        prefs::update(|p| p.map_style = v);
        bus::emit(Topic::Settings);
    }));
    g.add(&widgets::choice_row(win, t("Units"), Some("mapsctrl-straighten-symbolic"), vec![(Units::Metric, t("Kilometres").to_string()), (Units::Imperial, t("Miles").to_string())], s.units, |v| {
        prefs::update(|p| p.units = v);
        bus::emit(Topic::Settings);
    }));
    c.append(&g.root);
    // Navigation.
    let g = Group::new(Some(t("Navigation")));
    g.add(&widgets::choice_row(win, t("Travel mode"), Some("mapsctrl-car-symbolic"), TravelMode::ALL.iter().map(|m| (*m, m.label().to_string())).collect(), s.travel_mode, |v| {
        prefs::update(|p| p.travel_mode = v);
        bus::emit(Topic::Settings);
    }));
    g.add(&widgets::switch_row(t("Spoken directions"), Some(t("Uses the phone's own text-to-speech; offline voices work without a connection")), Some("mapsctrl-record-voice-symbolic"), s.voice, |v| {
        prefs::update(|p| p.voice = v);
    }));
    let test = widgets::button_row(t("Test the voice"), Some(t("Speaks a direction with your phone's text-to-speech")), None, crate::nav::test_voice);
    // Nothing to test without a voice program (espeak-ng is optional): the line below says how to add one.
    test.set_sensitive(voice::engine().is_some());
    g.add(&test);
    let engine = match voice::engine() {
        Some(voice::Engine::SpeechDispatcher) => t("Speech Dispatcher, in the phone's language when it has a voice for it").to_string(),
        Some(voice::Engine::Espeak) => t("eSpeak NG, in the phone's language").to_string(),
        Some(voice::Engine::Flite) => t("Flite (English only). Install espeak-ng for spoken directions in your language").to_string(),
        None => t("No text-to-speech on this phone. Install espeak-ng (sudo apk add espeak-ng) for spoken directions").to_string(),
    };
    g.add(&widgets::row(t("Voice and language"), Some(&engine), None));
    g.add(&widgets::switch_row(t("Speed limit"), Some(t("Shows the limit of the road you're on, from OpenStreetMap")), Some("mapsctrl-speed-symbolic"), s.speed_limit, |v| {
        prefs::update(|p| p.speed_limit = v);
    }));
    g.add(&widgets::switch_row(t("Speed camera warnings"), Some(t("Warns before fixed speed cameras on your route that are in OpenStreetMap. Check that this is allowed where you drive.")), Some("mapsctrl-camera-symbolic"), s.speed_cameras, |v| {
        prefs::update(|p| p.speed_cameras = v);
    }));
    g.add(&widgets::switch_row(t("Over-speed alert"), Some(t("A beep and a spoken warning while navigating when you go faster than the speed limit. On a moped the limit is never more than 25 km/h. Only where the map knows the limit")), Some("mapsctrl-notification-important-symbolic"), s.over_speed_alert, |v| {
        prefs::update(|p| p.over_speed_alert = v);
        bus::emit(Topic::Settings);
    }));
    if s.over_speed_alert {
        let opts: Vec<(i32, String)> = [0, 3, 5, 10].iter().map(|m| (*m, f("{n} km/h", &[("n", m)]))).collect();
        g.add(&widgets::choice_row(win, t("Warn above the limit by"), None, opts, s.over_speed_margin, |v| {
            prefs::update(|p| p.over_speed_margin = v);
        }));
    }
    g.add(&widgets::switch_row(t("Keep the screen on"), Some(t("While navigating")), Some("mapsctrl-light-mode-symbolic"), s.keep_screen_on, |v| {
        prefs::update(|p| p.keep_screen_on = v);
        crate::ui::background::update();
    }));
    g.add(&widgets::switch_row(t("Run in the background"), Some(t("Navigation, track recording and map downloads go on after you close MapsCtrl. Off: they stop when you close it.")), Some("mapsctrl-navigation-symbolic"), s.run_in_background, |v| {
        prefs::update(|p| p.run_in_background = v);
        crate::ui::background::update();
    }));
    c.append(&g.root);
    // Public transport.
    let g = Group::new(Some(t("Public transport"))).with_footer(t("When you pick Transit, MapsCtrl sends your start and destination points and the time you chose to api.transitous.org, a free, community-run service, and nothing else. Turn this off to hide Transit; nothing is ever sent unless you pick it."));
    g.add(&widgets::switch_row(t("Transit in route planning"), Some(t("Public transport journeys from Transitous, online")), Some("mapsctrl-transit-symbolic"), s.transit_enabled, |v| {
        prefs::update(|p| p.transit_enabled = v);
        bus::emit(Topic::Settings);
    }));
    c.append(&g.root);
    ntfy_group(win, c, &s);
    appearance_group(win, c, &s);
    privacy_group(win, c, &s);
    backup_group(win, c);
}

fn ntfy_group(win: &Window, c: &gtk::Box, s: &prefs::Prefs) {
    let valid = crate::nav::ntfy_topic_url(&s.ntfy_server, &s.ntfy_topic).is_some();
    let g = Group::new(Some(t("Share ETA with ntfy"))).with_footer(t("While you navigate, MapsCtrl sends your arrival time and the distance left (never your position) to this ntfy topic: at the start, every 5 minutes and when you arrive. Anyone who knows the topic can read it, so use a hard-to-guess topic or your own server."));
    let sw = widgets::switch_row(t("Share my ETA"), Some(if valid { t("Off by default") } else { t("Enter an https:// server and a topic first") }), Some("mapsctrl-share-symbolic"), s.ntfy_enabled && valid, |_| {});
    sw.connect_active_notify(|r| {
        let cur = prefs::load();
        let ok = crate::nav::ntfy_topic_url(&cur.ntfy_server, &cur.ntfy_topic).is_some();
        if r.is_active() && !ok {
            r.set_active(false);
            return;
        }
        prefs::update(|p| p.ntfy_enabled = r.is_active());
    });
    g.add(&sw);
    let server = adw::EntryRow::builder().title(t("Server")).text(&s.ntfy_server).input_purpose(gtk::InputPurpose::Url).build();
    server.set_tooltip_text(Some(t("https://ntfy.example.org")));
    let sw2 = sw.clone();
    server.connect_changed(move |e| {
        let v = e.text().trim().to_string();
        let p = prefs::update(|p| p.ntfy_server = v);
        let ok = crate::nav::ntfy_topic_url(&p.ntfy_server, &p.ntfy_topic).is_some();
        sw2.set_subtitle(if ok { t("Off by default") } else { t("Enter an https:// server and a topic first") });
        if !ok && sw2.is_active() {
            sw2.set_active(false);
        }
    });
    g.add(&server);
    let topic = adw::EntryRow::builder().title(t("Topic")).text(&s.ntfy_topic).build();
    let sw2 = sw.clone();
    topic.connect_changed(move |e| {
        let v = e.text().trim().to_string();
        let p = prefs::update(|p| p.ntfy_topic = v);
        let ok = crate::nav::ntfy_topic_url(&p.ntfy_server, &p.ntfy_topic).is_some();
        sw2.set_subtitle(if ok { t("Off by default") } else { t("Enter an https:// server and a topic first") });
        if !ok && sw2.is_active() {
            sw2.set_active(false);
        }
    });
    g.add(&topic);
    let w = win.clone();
    g.add(&widgets::button_row(t("Send a test message"), Some(t("Checks the server and topic")), Some("mapsctrl-send-symbolic"), move || {
        let p = prefs::load();
        if crate::nav::ntfy_topic_url(&p.ntfy_server, &p.ntfy_topic).is_none() {
            return;
        }
        let w = w.clone();
        crate::rt::spawn_local(async move {
            let ok = crate::rt::run(crate::nav::ntfy_send(p.ntfy_server, p.ntfy_topic, "MapsCtrl".into(), t("Test message from MapsCtrl").into())).await;
            w.toast(if ok { t("Sent") } else { t("Couldn't send. Check the server and topic.") });
        });
    }));
    c.append(&g.root);
}

fn appearance_group(win: &Window, c: &gtk::Box, s: &prefs::Prefs) {
    let g = Group::new(Some(t("Appearance")));
    let themes = vec![("system".to_string(), t("Follow system").to_string()), ("light".into(), t("Light").into()), ("dark".into(), t("Dark").into()), ("black".into(), t("Pure black").into())];
    g.add(&widgets::choice_row(win, t("Theme"), Some("mapsctrl-contrast-symbolic"), themes, s.theme.clone(), |v| {
        prefs::update(|p| p.theme = v.clone());
        crate::theme::apply(&v);
        bus::emit(Topic::Settings);
    }));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), None, s.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), None, s.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
    }));
    c.append(&g.root);
}

fn privacy_group(win: &Window, c: &gtk::Box, s: &prefs::Prefs) {
    let lock_on = lock::enabled();
    let g = Group::new(Some(t("Privacy"))).with_footer(t("The lock covers MapsCtrl's screens: your saved places, Home and Work, tracks and recent searches. MapsCtrl has no account, analytics or tracking, and goes online only for what you start."));
    let w = win.clone();
    let row = widgets::switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening MapsCtrl. Navigation, spoken directions, track recording and ETA sharing keep running while it's locked.")), Some("mapsctrl-lock-symbolic"), lock_on, move |on| {
        if on == lock::enabled() {
            return;
        }
        let w2 = w.clone();
        let req = if on { Request::Enable } else { Request::Disable };
        crate::ui::lock::pin_request(&w, req, move || {
            w2.toast(t("Saved"));
            bus::emit(Topic::Settings);
        });
    });
    // Left without a PIN: the switch shows the real state again.
    row.connect_map(|r| r.set_active(lock::enabled()));
    g.add(&row);
    if lock_on {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {n} digits, separate from your phone's PIN", &[("n", &lock::PIN_MIN)])), Some("mapsctrl-password-symbolic"), move || {
            let w2 = w.clone();
            crate::ui::lock::pin_request(&w, Request::Change, move || w2.toast(t("Saved")));
        }));
        let fp = widgets::switch_row(t("Unlock with fingerprint"), Some(t("Your fingerprint, checked by fprintd. The PIN is still needed after a restart and every 72 hours.")), Some("mapsctrl-fingerprint-symbolic"), lock::biometric_enabled(), |_| {});
        let w = win.clone();
        let fp2 = fp.clone();
        fp.connect_active_notify(move |r| {
            if r.is_active() == lock::biometric_enabled() {
                return;
            }
            if !r.is_active() {
                lock::disable_biometric();
                return;
            }
            let (w, fp2) = (w.clone(), fp2.clone());
            crate::rt::spawn_local(async move {
                let fingers = crate::ui::lock::fingers().await;
                if fingers.as_deref().is_none_or(str::is_empty) {
                    w.toast(t("Set up a fingerprint on this phone first"));
                    fp2.set_active(false);
                    return;
                }
                let w2 = w.clone();
                crate::ui::lock::pin_request(&w, Request::Fingerprint, move || {
                    let (w, at) = (w2.clone(), lock::locks());
                    w.toast(t("Confirm your fingerprint"));
                    crate::rt::spawn_local(async move {
                        let ok = crate::ui::lock::verify_fingerprint_since(at).await && lock::enable_biometric(&crate::ui::lock::fingers().await.unwrap_or_default());
                        if ok {
                            w.toast(t("Saved"));
                        } else if lock::locks() == at {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        bus::emit(Topic::Settings); // (the page once more, with the switch as it is)
                    });
                });
            });
        });
        // Left without the PIN: the switch shows the real state again.
        fp.connect_map(|r| r.set_active(lock::biometric_enabled()));
        g.add(&fp);
        let opts: Vec<(String, String)> = prefs::LOCK_TIMEOUTS.iter().map(|x| (x.to_string(), prefs::lock_timeout_label(x).to_string())).collect();
        g.add(&widgets::choice_row(win, t("Lock again"), Some("mapsctrl-timer-symbolic"), opts, s.lock_timeout.clone(), |v| {
            prefs::update(|p| p.lock_timeout = v);
        }));
    }
    let loc = widgets::button_row(t("Location permission"), Some(if crate::location::denied() { t("Not allowed. Allow MapsCtrl in the phone's privacy settings (location), then tap here to try again.") } else { t("Allowed. Your position stays on this phone.") }), Some("mapsctrl-location-on-symbolic"), || {
        crate::location::restart();
        bus::emit(Topic::Settings);
    });
    g.add(&loc);
    g.add(&widgets::switch_row(t("Keep recent searches"), Some(t("The places you pick in search are listed under Recent, stored encrypted on this phone with your saved places. Turning this off forgets them")), Some("mapsctrl-history-symbolic"), s.keep_recent_searches, |v| {
        prefs::update(|p| p.keep_recent_searches = v);
        if !v {
            crate::saved::clear_recent();
        }
    }));
    c.append(&g.root);
}

fn backup_group(win: &Window, c: &gtk::Box) {
    let g = Group::new(Some(t("Back up and restore"))).with_footer(t("The file holds MapsCtrl's settings only. Not in it: your ntfy topic (treated like a password), where the map was last, and your saved places, tracks and recent searches (export places and tracks as GPX in Saved). Restoring never turns \"Hide in screenshots\" off."));
    let w = win.clone();
    g.add(&widgets::button_row(t("Save settings to a file"), Some(t("A small JSON file in a place you pick")), Some("mapsctrl-download-symbolic"), move || {
        crate::ui::lock::expect_return();
        let now = gtk::glib::DateTime::now_local().unwrap();
        let name = format!("mapsctrl-settings-{}.json", now.format("%Y-%m-%d").map(|s| s.to_string()).unwrap_or_default());
        let d = gtk::FileDialog::builder().title(t("Save settings to a file")).initial_name(name).build();
        let w2 = w.clone();
        d.save(Some(w.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            let Some(path) = file.path() else { return };
            let created = gtk::glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default();
            let ok = std::fs::write(path, prefs::backup_export(&prefs::load(), &created)).is_ok();
            w2.toast(if ok { t("Settings saved") } else { t("Couldn't save the settings file") });
        });
    }));
    let w = win.clone();
    g.add(&widgets::button_row(t("Restore settings from a file"), Some(t("Shows what will change and asks first")), Some("mapsctrl-upload-symbolic"), move || {
        crate::ui::lock::expect_return();
        let d = gtk::FileDialog::builder().title(t("Restore settings from a file")).build();
        let w2 = w.clone();
        d.open(Some(w.widget()), gtk::gio::Cancellable::NONE, move |r| {
            let Ok(file) = r else { return };
            let Some(path) = file.path() else { return };
            let text = std::fs::read(&path).ok().filter(|b| b.len() <= 256 * 1024).map(|b| String::from_utf8_lossy(&b).into_owned());
            match text.ok_or(prefs::BackupError::NotValid).and_then(|t| prefs::backup_parse(&t)) {
                Err(prefs::BackupError::TooNew) => w2.toast(t("This settings file is from a newer MapsCtrl. Update MapsCtrl first.")),
                Err(_) => w2.toast(t("This isn't a MapsCtrl settings file")),
                Ok(b) => {
                    let cur = prefs::load();
                    let changes = prefs::backup_changes(&b, &cur);
                    let date: String = b.created_at.clone().unwrap_or_else(|| "?".into()).chars().take(10).collect();
                    let body = if changes.is_empty() {
                        f("The file saved on {date} has the same settings as now. Nothing will change.", &[("date", &date)])
                    } else {
                        f("From the file saved on {date}, these settings will be replaced:\n\n{list}", &[("date", &date), ("list", &changes.iter().map(|c| format!("• {c}")).collect::<Vec<_>>().join("\n"))])
                    };
                    let w3 = w2.clone();
                    widgets::confirm(&w2, t("Restore settings?"), Some(&body), t("Restore"), false, move || {
                        if changes.is_empty() {
                            return;
                        }
                        let before = prefs::load();
                        let next = prefs::backup_apply(&b, &before);
                        prefs::save(&next);
                        if before.keep_recent_searches && b.settings.keep_recent_searches == Some(false) {
                            crate::saved::clear_recent();
                        }
                        crate::theme::apply(&next.theme);
                        bus::emit(Topic::Settings);
                        w3.toast(t("Settings restored"));
                    });
                }
            }
        });
    }));
    c.append(&g.root);
}

/// Map data credit and the licences of everything MapsCtrl is built with.
pub fn open_licences(win: &Window) {
    let body = widgets::column();
    let row = |g: &Group, title: &str, sub: &str, value: Option<&str>, url: &'static str| {
        let w = win.clone();
        let r = widgets::button_row(title, Some(sub), None, move || crate::ui::open_url(&w, url));
        if let Some(v) = value {
            // (Whole: "LGPL-2.1" cut off says nothing. The text beside it wraps.)
            let l = lbl(v, &["mono", "muted"], 1);
            l.set_ellipsize(gtk::pango::EllipsizeMode::None);
            r.add_suffix(&l);
        }
        g.add(&r);
    };
    let g = Group::new(Some(t("Map data"))).with_footer(t("Maps, search data and routing data are made from OpenStreetMap, available under the Open Database License. Terrain data and public transport journeys come from the sources above."));
    row(&g, t("© OpenStreetMap contributors"), t("Open Database License"), Some("ODbL"), "https://www.openstreetmap.org/copyright");
    row(&g, t("Terrain Tiles (Mapzen / Tilezen)"), t("Elevation data for hillshading: SRTM, GMTED and ETOPO1 (USGS, NOAA), EU-DEM (Copernicus) and national sources such as © Kartverket and © Commonwealth of Australia (Geoscience Australia). Tap for the full list."), None, "https://github.com/tilezen/joerd/blob/master/docs/attribution.md");
    row(&g, t("Transitous"), t("Public transport journeys, from timetables published by transport operators. Tap for the sources."), None, "https://transitous.org/sources/");
    body.append(&g.root);
    let g = Group::new(Some(t("Libraries")));
    row(&g, t("Mapsforge"), t("The map file format, read by MapsCtrl's own reader"), Some("LGPL-3.0"), "https://github.com/mapsforge/mapsforge");
    row(&g, t("BRouter"), t("Offline routing"), Some("MIT"), "https://github.com/abrensch/brouter");
    row(&g, t("libshumate"), t("Offline vector map rendering"), Some("LGPL-2.1"), "https://gitlab.gnome.org/GNOME/libshumate");
    row(&g, t("SQLite"), t("Reads the offline search data"), Some(t("Public domain")), "https://sqlite.org/copyright.html");
    row(&g, t("GTK, libadwaita and gtk-rs"), t("The app's interface"), Some("LGPL / MIT"), "https://gtk-rs.org");
    row(&g, t("Rust, Tokio, reqwest, rustls, serde and other crates"), t("Language and libraries"), Some("MIT / Apache-2.0"), "https://www.rust-lang.org");
    body.append(&g.root);
    let (page, _) = widgets::page(t("Credits and licences"), &widgets::scroll(&body));
    win.push(&page);
}
