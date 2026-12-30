// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (tabs at the bottom, pushed screens on top), toasts, and the
//! app lock watching when you leave and come back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    overlay: gtk::Overlay,

}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&toasts));
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("MapsCtrl")
            .default_width(400)
            .default_height(800)
            .width_request(360)
            .height_request(120)
            .build();
        crate::ui::cover::install(&win, &overlay);
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        // While navigating, recording or downloading, closing the window keeps that going in the background.
        win.connect_close_request(|w| {
            if crate::ui::background::keeps_running() {
                w.set_visible(false);
                crate::ui::lock::on_background();
                gtk::glib::Propagation::Stop
            } else {
                gtk::glib::Propagation::Proceed
            }
        });
        win.connect_is_active_notify(|w| {
            if w.is_active() {
                crate::ui::lock::on_foreground();
            } else {
                crate::ui::lock::on_background();
                crate::saved::flush_recent();
            }
        });
        // Closed screens are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        crate::ui::touchtext::install(&win);
        let this = Self(Rc::new(Inner { win, nav, toasts, overlay }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    /// The layer over everything (the easter egg plays there).
    pub fn overlay(&self) -> &gtk::Overlay {
        &self.0.overlay
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    /// Shows a toast, above the floating tab bar when the tabs show (Android's snackbar sits over
    /// the bottom bar).
    fn show_toast(&self, toast: adw::Toast) {
        let tabs = self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home");
        if tabs {
            self.0.toasts.add_css_class("above-bar");
        } else {
            self.0.toasts.remove_css_class("above-bar");
        }
        self.0.toasts.add_toast(toast);
    }
    pub fn toast(&self, t: &str) {
        // A long text wraps instead of being cut off at the edge of the message.
        let toast = adw::Toast::new("");
        // Fewer characters a line when the text is large, or the message is measured wider than the screen,
        // too low for its lines, and the first and last line are cut off.
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        let label = gtk::Label::builder().label(t).wrap(t.chars().count() as i32 > chars).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
        toast.set_custom_title(Some(&label));
        toast.set_timeout(4);
        self.show_toast(toast);
    }

    /// Builds the main screen (and the lock screen over it when the app lock is on).
    pub fn start(&self) {
        let home = crate::ui::home::page(self);
        self.0.nav.replace(&[home.clone()]);
        if crate::data::lock::enabled() && !crate::data::lock::is_open() {
            crate::ui::lock::lock_screen(self);
        }
        // Your position only while MapsCtrl is in front of you and unlocked (the lock hides this layer).
        crate::ui::in_front::watch(&self.0.overlay, crate::location::map_in_front);
        // Navigation, recording and downloads keep the app (and the phone) awake while they run.
        crate::bus::watch_all(&home, &[crate::bus::Topic::Nav, crate::bus::Topic::Recorder, crate::bus::Topic::Downloads, crate::bus::Topic::Segments, crate::bus::Topic::Terrain, crate::bus::Topic::Settings], crate::ui::background::update);
        let w = self.clone();
        crate::bus::watch(&home, crate::bus::Topic::Saved, move || {
            w.check_saved();
            if crate::saved::take_not_saved() {
                // (Instead of the "Saved" that is on the screen already.)
                w.0.toasts.dismiss_all();
                w.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            // (Also what was found before: the saved places are read last.)
            tell_unreadable(w.widget());
        });
        self.check_saved();
        // The keyring's question can be up for minutes, and nothing can be saved before the saved places were read.
        if !crate::saved::ready() {
            let w = self.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || w.say_saved());
        }
        let me = self.clone();
        crate::save_failed::on_failure(move || {
            let now = me.widget().is_visible() && !(crate::data::lock::enabled() && !crate::data::lock::is_open());
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        crate::save_failed::later();
    }

    /// The saved places are encrypted and can't be opened: say so instead of showing the map
    /// (AppRoot.kt, UnreadableSaved), offer to try again, and only start empty when asked to.
    fn check_saved(&self) {
        // (Nearly always they are read at once: nothing shows for that.)
        if crate::saved::ready() {
            self.say_saved();
        }
    }

    fn say_saved(&self) {
        use crate::i18n::t;
        // "silent": the keyring doesn't answer, so nothing is known about them (and there is no "Start empty").
        // "asked": it hasn't answered yet.
        let asked = !crate::saved::ready();
        let silent = asked || crate::saved::silent();
        let want = silent.then_some(if asked { "asked" } else { "silent" }).or(crate::saved::unreadable().then_some("unreadable"));
        let shown = ["asked", "silent", "unreadable"].into_iter().find(|t| self.0.nav.find_page(t).is_some());
        if want == shown {
            return;
        }
        if shown.is_some() {
            self.0.nav.pop_to_tag("home");
        }
        if let Some(tag) = want {
            let s = adw::StatusPage::builder().icon_name("mapsctrl-lock-symbolic").title(if silent { t("Waiting for the keyring") } else { t("Can't open your saved places") }).description(if silent {
                t("This phone's keyring isn't answering, and it keeps the key to your saved places and tracks. Nothing is lost: MapsCtrl goes on by itself when the keyring answers.")
            } else {
                t("Your saved places and tracks are stored encrypted on this phone, and the key that opens them is missing from the phone's keyring or no longer matches. Nothing has been deleted or changed. Try again first; restarting the phone can help too.")
            }).vexpand(true).build();
            let b = gtk::Box::new(gtk::Orientation::Vertical, 12);
            b.set_halign(gtk::Align::Center);
            let retry = gtk::Button::builder().label(t("Try again")).css_classes(["pill", "suggested-action"]).build();
            retry.connect_clicked(|_| crate::saved::retry());
            b.append(&retry);
            let empty = gtk::Button::builder().label(t("Start empty")).css_classes(["flat"]).build();
            let w = self.clone();
            empty.connect_clicked(move |_| {
                crate::ui::widgets::confirm(&w, t("Start with nothing saved?"), Some(t("Only do this if trying again doesn't help. The saved places and tracks that can't be opened are kept aside on this phone, not deleted, but MapsCtrl won't show them. Your maps and settings are not affected.")), t("Start empty"), true, crate::saved::start_empty);
            });
            empty.set_visible(!silent);
            // (Its password question is up.)
            retry.set_visible(!asked);
            b.append(&empty);
            s.set_child(Some(&b));
            let page = adw::NavigationPage::builder().title("MapsCtrl").tag(tag).can_pop(false).child(&s).build();
            self.0.nav.push(&page);
        }
    }
}

/// Says once what of the app's own files couldn't be read.
/// Not behind the app lock: the note stays until it is unlocked (lock.rs asks again then).
pub fn tell_unreadable(win: &adw::ApplicationWindow) {
    if crate::ui::cover::shown(win) {
        return;
    }
    use crate::i18n::t;
    let (dir, data) = (crate::data::prefs::dir(), crate::data::data_dir());
    crate::ui::unreadable::tell(win, &[
        (dir.join("settings.json"), t("Settings: some are back to what they were at the start, and recent searches, sharing your arrival time and public transport are off. Check them.")),
        (data.join("saved.json"), t("Saved places and tracks: some may be missing.")),
        (crate::data::maps::index_file(), t("Downloaded maps: some may be missing from the list. Download them again.")),
        (crate::data::lock::lost_file(), t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again.")),
    ]);
}
