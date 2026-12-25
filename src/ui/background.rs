// SPDX-License-Identifier: GPL-3.0-only
//! What keeps running when you leave MapsCtrl (NavigationService.kt, DownloadService.kt): navigation, track
//! recording and downloads go on with the window closed and the screen off. The app holds itself open,
//! keeps the phone from suspending, and shows a notification while one of them runs.

use std::cell::RefCell;

use adw::prelude::*;
use gtk::gio;

use crate::i18n::{f, t};

#[derive(Default)]
struct State {
    hold: Option<gio::ApplicationHoldGuard>,
    suspend: Option<u32>,
    idle: Option<u32>,
    /// What the navigation notification says now.
    nav_shown: Option<String>,
    /// The percentage the download notification shows now, when there is one.
    dl_shown: Option<Option<u64>>,
    timer: Option<gtk::glib::SourceId>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn app() -> Option<adw::Application> {
    gio::Application::default().and_downcast::<adw::Application>()
}

fn downloading() -> bool {
    crate::data::maps::any_running() || crate::data::segments::active() || crate::data::terrain::running()
}

/// Something is running that should outlive the window.
pub fn keeps_running() -> bool {
    crate::data::prefs::load().run_in_background && (crate::nav::navigating() || crate::saved::recorder::recording() || downloading())
}

/// Download progress over everything with a known size, in percent.
fn percent() -> Option<u64> {
    let (mut done, mut total) = (0u64, 0u64);
    for d in crate::data::maps::downloads().values() {
        if let crate::data::maps::DownloadState::Running { done: a, total: b, .. } = d {
            if *b > 0 {
                done += a;
                total += *b as u64;
            }
        }
    }
    for (a, b) in crate::data::segments::progress().values() {
        if *b > 0 {
            done += a;
            total += *b as u64;
        }
    }
    if total == 0 {
        if let Some(crate::data::terrain::TerrainJob::Running { done: a, total: b, .. }) = crate::data::terrain::job() {
            if b > 0 {
                return Some((a * 100 / b) as u64);
            }
        }
        return None;
    }
    Some(done.min(total) * 100 / total)
}

/// Re-checks what runs (call after navigation, recording or a download starts or stops).
pub fn update() {
    let Some(app) = app() else { return };
    let nav = crate::nav::navigating();
    let rec = crate::saved::recorder::recording();
    let dl = downloading();
    let screen_on = nav && crate::data::prefs::load().keep_screen_on;
    let win = crate::ui::window::Window::current().map(|w| w.widget().clone().upcast::<gtk::Window>());
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let any = nav || rec || dl;
        if any && s.hold.is_none() {
            s.hold = Some(app.hold());
        } else if !any {
            s.hold = None;
        }
        if (nav || rec || dl) && s.suspend.is_none() {
            let id = app.inhibit(win.as_ref(), gtk::ApplicationInhibitFlags::SUSPEND, Some(t("Navigating")));
            if id != 0 {
                s.suspend = Some(id);
            }
        } else if !(nav || rec || dl) {
            if let Some(id) = s.suspend.take() {
                app.uninhibit(id);
            }
        }
        if screen_on && s.idle.is_none() {
            let id = app.inhibit(win.as_ref(), gtk::ApplicationInhibitFlags::IDLE, Some(t("Keep the screen on")));
            if id != 0 {
                s.idle = Some(id);
            }
        } else if !screen_on {
            if let Some(id) = s.idle.take() {
                app.uninhibit(id);
            }
        }
        // "Navigating" / "Recording a track".
        let text = if nav { Some(t("Navigating")) } else if rec { Some(t("Recording a track")) } else { None };
        // Sent only when it says something new: this runs with every position.
        if s.nav_shown.as_deref() != text {
            match text {
                Some(text) => {
                    let n = gio::Notification::new("MapsCtrl");
                    n.set_body(Some(text));
                    n.set_priority(gio::NotificationPriority::Low);
                    n.set_default_action("app.activate");
                    app.send_notification(Some("navigation"), &n);
                }
                None => app.withdraw_notification("navigation"),
            }
            s.nav_shown = text.map(str::to_string);
        }
        if dl && s.timer.is_none() {
            s.timer = Some(gtk::glib::timeout_add_seconds_local(1, || {
                show_downloads();
                gtk::glib::ControlFlow::Continue
            }));
        } else if !dl {
            if let Some(id) = s.timer.take() {
                id.remove();
            }
            if s.dl_shown.take().is_some() {
                app.withdraw_notification("downloads");
            }
        }
    });
    if dl {
        show_downloads();
    }
}

fn show_downloads() {
    let Some(app) = app() else { return };
    if !downloading() {
        update();
        return;
    }
    let now = percent();
    if STATE.with(|s| std::mem::replace(&mut s.borrow_mut().dl_shown, Some(now)) == Some(now)) {
        return;
    }
    let n = gio::Notification::new(t("Downloading maps"));
    if let Some(p) = now {
        n.set_body(Some(&f("{n}%", &[("n", &p)])));
    }
    n.set_priority(gio::NotificationPriority::Low);
    n.set_default_action("app.activate");
    app.send_notification(Some("downloads"), &n);
}
