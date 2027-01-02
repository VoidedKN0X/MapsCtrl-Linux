// SPDX-License-Identifier: GPL-3.0-only
pub mod background;
pub mod finger;
pub mod fit;
pub mod chart;
pub mod downloads;
pub mod egg;
pub mod home;
#[allow(dead_code)] // shared file, not every app uses all of it
pub mod cover;
pub mod calm;
pub mod inview;
pub mod number;
pub mod passing;
pub mod room;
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
mod title_slot;
pub mod transit_ui;
pub mod touchtext;
pub mod hint;
pub mod widgets;
pub mod window;

use adw::prelude::*;

/// A light tick through feedbackd (Android's haptic feedback: tabs, switches). Does nothing without feedbackd.
pub fn haptic(event: &'static str) {
    crate::haptic::haptic(crate::app_id(), event);
}

/// A square map-style button with an icon (CtrlSquareButton).
pub fn square(icon: &str, tooltip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["map-button"]).valign(gtk::Align::Center).build();
    b.connect_clicked(move |_| on());
    b
}

/// A label with css classes, ellipsized to `lines` lines (twice as many in large text).
pub fn lbl(text: &str, css: &[&str], lines: i32) -> gtk::Label {
    let lines = if lines > 1 && widgets::large_text() { lines * 2 } else { lines };
    let l = gtk::Label::builder().label(text).xalign(0.0).wrap(lines > 1).wrap_mode(gtk::pango::WrapMode::WordChar).ellipsize(gtk::pango::EllipsizeMode::End).lines(lines).build();
    for c in css {
        l.add_css_class(c);
    }
    l
}

/// A big number that is never cut: smaller letters when it is wider than the window without `beside` (margins, and what
/// stands next to it). At once, not only when it shows: these pages are made anew with every position.
pub fn whole(win: &window::Window, text: &str, css: &[&str], beside: i32) -> gtk::Label {
    fn fit(l: &gtk::Label, room: i32) {
        l.set_attributes(None);
        let mut scale = 1.0;
        for _ in 0..3 {
            let width = l.measure(gtk::Orientation::Horizontal, -1).0;
            if room <= 0 || width <= room {
                break;
            }
            // (Not in one go: the space between the letters doesn't get smaller with them.)
            scale *= room as f64 / width as f64 * 0.98;
            let small = gtk::pango::AttrList::new();
            small.insert(gtk::pango::AttrFloat::new_scale(scale));
            l.set_attributes(Some(&small));
        }
    }
    let l = gtk::Label::builder().label(text).xalign(0.0).css_classes(css.to_vec()).build();
    fit(&l, panel_width(win) - beside);
    let win = win.clone();
    fit::when_sized(&l, move |l, _| fit(l, panel_width(&win) - beside));
    l
}

/// The phone lies on its side: what is on top and what is at the bottom stand beside each other then ([half]).
pub fn low(win: &window::Window) -> bool {
    let w = win.widget();
    w.height() > 0 && w.height() < 560 && w.width() > w.height() * 3 / 2
}

/// The width there is for a panel over the map.
pub fn panel_width(win: &window::Window) -> i32 {
    let w = win.widget().width();
    if low(win) { w / 2 } else { w }
}

thread_local! {
    /// Where the two panels, and the figures of the trip, were scrolled to: they are made anew with every position.
    static AT: [std::cell::Cell<f64>; 3] = const { [std::cell::Cell::new(0.0), std::cell::Cell::new(0.0), std::cell::Cell::new(0.0)] };
}

/// New panels, for another route or trip: from their top.
pub fn from_top() {
    AT.with(|a| a.iter().for_each(|x| x.set(0.0)));
}

/// A panel over the map. On its side it takes the left or the right half and scrolls when it is too high: under each other
/// the lower one covered the travel modes and the way to the next turn.
pub fn half(win: &window::Window, panel: gtk::Box, left: bool) -> gtk::Widget {
    if !low(win) {
        return panel.upcast();
    }
    let side = usize::from(left);
    let valign = panel.valign();
    panel.set_valign(gtk::Align::Fill);
    let s = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).width_request(panel_width(win)).halign(if left { gtk::Align::Start } else { gtk::Align::End }).valign(valign).child(&panel).build();
    stay(&s, side);
    s.upcast()
}

/// Scrolled to where it was before it was made anew.
fn stay(s: &gtk::ScrolledWindow, side: usize) {
    let was = AT.with(|a| a[side].get());
    // (Before it is laid out for the first time: that keeps the value, as far as there is that much to scroll.)
    s.vadjustment().configure(was, 0.0, was + 1.0, 0.0, 0.0, 1.0);
    s.vadjustment().connect_value_changed(move |a| {
        if AT.with(|x| x[side].replace(a.value())) != a.value() {
            finger::scrolled();
        }
    });
}

/// The figures of the trip at large text on an upright phone: only as high as leaves your own position on the map (its middle) in
/// sight above the panel and the speed; the others are scrolled to. [others]: the height of all that stands with them.
pub fn below_position(win: &window::Window, figures: gtk::Box, others: i32) -> gtk::Widget {
    let most = (win.widget().height() / 2 - 24 - others).max(64);
    let s = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(most).child(&figures).build();
    stay(&s, 2);
    s.upcast()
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
    h.set_title_widget(Some(&gtk::Label::builder().label(title).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["title-4"]).build()));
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
