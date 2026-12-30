// SPDX-License-Identifier: GPL-3.0-only
//! More (MoreScreen.kt): go to coordinates, map colours, a voice test, ETA sharing and credits.

use adw::prelude::*;

use crate::bus::{self, Topic};
use crate::data::prefs;
use crate::geo;
use crate::i18n::t;
use crate::search::Place;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;
use crate::ui::vbox;

pub fn tab(win: &Window) -> gtk::Widget {
    let body = widgets::column();
    body.append(&widgets::tab_head(win, t("More")));
    let content = vbox(0);
    body.append(&content);
    let (w, c2) = (win.clone(), content.clone());
    let render = move || render(&w, &c2);
    render();
    bus::watch(&content, Topic::Settings, render);
    let sp = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sp.set_size_request(-1, widgets::BOTTOM_CLEARANCE);
    body.append(&sp);
    widgets::scroll(&body).upcast()
}

fn render(win: &Window, c: &gtk::Box) {
    crate::ui::clear(c);
    let cfg = prefs::load();
    let g = Group::new(Some(t("Tools")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Go to coordinates"), Some(t("Decimal degrees, degrees-minutes-seconds or a geo: link")), Some("mapsctrl-my-location-symbolic"), move || goto(&w)));
    let options: Vec<(String, String)> = prefs::MAP_STYLES.iter().map(|s| (s.to_string(), prefs::map_style_label(s).to_string())).collect();
    g.add(&widgets::choice_row(win, t("Map colours"), Some("mapsctrl-contrast-symbolic"), options, cfg.map_style.clone(), |v| {
        prefs::update(|p| p.map_style = v);
        bus::emit(Topic::Settings);
    }));
    g.add(&widgets::button_row(t("Test the voice"), Some(t("Speaks a direction with your phone's text-to-speech")), Some("mapsctrl-record-voice-symbolic"), crate::nav::test_voice));
    g.add(&widgets::row(t("Share ETA with ntfy"), Some(if cfg.ntfy_enabled { t("On") } else { t("Off · set it up in Settings") }), Some("mapsctrl-share-symbolic")));
    c.append(&g.root);
    let g = Group::new(Some(t("About")));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Credits and licences"), Some(t("Map data, libraries and fonts")), Some("mapsctrl-gavel-symbolic"), move || crate::ui::settings::open_licences(&w)));
    c.append(&g.root);
}

fn goto(win: &Window) {
    let d = adw::AlertDialog::new(Some(t("Go to coordinates")), None);
    let b = vbox(6);
    let e = gtk::Entry::builder().placeholder_text(t("50.8466, 4.3528")).activates_default(true).build();
    crate::ui::hint::fits(&e);
    let help = crate::ui::lbl(t("For example 50.8466, 4.3528 or 50°50'48\"N 4°21'10\"E"), &["caption", "muted"], 3);
    b.append(&e);
    b.append(&help);
    d.set_extra_child(Some(&b));
    d.add_response("cancel", t("Cancel"));
    d.add_response("go", t("Go"));
    d.set_default_response(Some("go"));
    d.set_response_appearance("go", adw::ResponseAppearance::Suggested);
    d.set_response_enabled("go", false);
    let d2 = d.clone();
    e.connect_changed(move |e| {
        let txt = e.text();
        let ok = geo::parse_coordinates(&txt).is_some();
        d2.set_response_enabled("go", ok);
        if !txt.trim().is_empty() && !ok {
            help.set_label(t("These aren't coordinates MapsCtrl understands."));
            help.add_css_class("error-text");
        } else {
            help.set_label(t("For example 50.8466, 4.3528 or 50°50'48\"N 4°21'10\"E"));
            help.remove_css_class("error-text");
        }
    });
    let e2 = e.clone();
    d.connect_response(None, move |_, r| {
        if r != "go" {
            return;
        }
        if let (Some(p), Some(h)) = (geo::parse_coordinates(&e2.text()), crate::ui::home::current()) {
            crate::ui::home::set_tab(&h, "map");
            crate::ui::home::select(&h, Some(Place::at(p.format(), p)), true);
        }
    });
    d.present(Some(win.widget()));
    e.grab_focus();
}
