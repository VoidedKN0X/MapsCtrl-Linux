// SPDX-License-Identifier: GPL-3.0-only
pub mod background;
pub mod chart;
pub mod downloads;
pub mod egg;
pub mod home;
#[allow(dead_code)] // shared file, not every app uses all of it
pub mod cover;
pub mod in_front;
pub mod lock;
pub mod unreadable;
pub mod more;
pub mod nav_ui;
pub mod place;
pub mod route_panel;
pub mod saved_tab;
pub mod search_ui;
pub mod settings;
pub mod sheet;
pub mod transit_ui;
pub mod widgets;
pub mod window;

use adw::prelude::*;
use gtk::{gio, glib};

thread_local! {
    static FEEDBACK: std::cell::RefCell<Option<gio::DBusProxy>> = const { std::cell::RefCell::new(None) };
}

/// A light tick through feedbackd (Android's haptic feedback: tabs, switches). Does nothing without feedbackd.
pub fn haptic(event: &'static str) {
    let have = FEEDBACK.with(|f| f.borrow().clone());
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(crate::app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match have {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}

/// A square map-style button with an icon (CtrlSquareButton).
pub fn square(icon: &str, tooltip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["map-button"]).valign(gtk::Align::Center).build();
    b.connect_clicked(move |_| on());
    b
}

/// A label with css classes, ellipsized to `lines` lines.
pub fn lbl(text: &str, css: &[&str], lines: i32) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(lines > 1).wrap_mode(gtk::pango::WrapMode::WordChar).ellipsize(gtk::pango::EllipsizeMode::End).lines(lines).build();
    for c in css {
        l.add_css_class(c);
    }
    l
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn clear(b: &gtk::Box) {
    while let Some(c) = b.first_child() {
        b.remove(&c);
        crate::ui::release::removed(&c);
    }
}

/// A bottom sheet (CtrlBottomSheet): an AdwDialog, which libadwaita shows as a sheet from the bottom on a phone.
pub fn sheet(win: &window::Window, title: &str, body: &impl IsA<gtk::Widget>) -> adw::Dialog {
    let tv = adw::ToolbarView::new();
    let h = adw::HeaderBar::new();
    h.set_title_widget(Some(&gtk::Label::builder().label(title).css_classes(["title-4"]).build()));
    tv.add_top_bar(&h);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(body).build();
    tv.set_content(Some(&sc));
    let d = adw::Dialog::builder().child(&tv).build();
    // Search results come later: the sheet grows with them.
    sheet::follow(&d, 420);
    d.present(Some(win.widget()));
    d
}

/// Opens a link in the browser.
pub fn open_url(win: &window::Window, url: &str) {
    widgets::open_url(win, url);
}

/// A tappable row inside a card: icon, text (and optional subtitle).
pub fn tap_row(icon: &str, text: &str, sub: Option<&str>, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["flat"]).build();
    let r = hbox(14);
    let img = gtk::Image::from_icon_name(icon);
    img.add_css_class("accent-text");
    r.append(&img);
    let c = vbox(0);
    c.set_hexpand(true);
    c.append(&lbl(text, &[], 1));
    if let Some(s) = sub {
        c.append(&lbl(s, &["caption", "muted"], 1));
    }
    r.append(&c);
    b.set_child(Some(&r));
    b.connect_clicked(move |_| on());
    b
}
pub mod blurbar;
pub mod release;
#[cfg(feature = "testhooks")]
pub mod frametest;
#[cfg(feature = "testhooks")]
pub mod soak;
