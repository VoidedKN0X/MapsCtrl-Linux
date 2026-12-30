// SPDX-License-Identifier: GPL-3.0-only
//! The place sheet (PlaceSheet.kt): name, category, address, details from the OSM tags, and Route to /
//! Save / Share, plus Home and Work.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::prefs;
use crate::geo;
use crate::i18n::{f, t};
use crate::saved::{self, ROLE_HOME, ROLE_WORK};
use crate::search::{opening_hours, Place};
use crate::ui::home::{self, Home};
use crate::ui::{hbox, lbl, square, vbox};

thread_local! {
    static EXPANDED: Cell<bool> = const { Cell::new(false) };
    static LAST: std::cell::RefCell<Option<(String, geo::LatLon)>> = const { std::cell::RefCell::new(None) };
}

struct Detail {
    icon: &'static str,
    text: String,
    action: Option<Box<dyn Fn()>>,
}

fn details(h: &Rc<Home>, p: &Place) -> Vec<Detail> {
    let tg = &p.tags;
    let mut out = vec![];
    if let Some(oh) = tg.get("opening_hours") {
        let hours = oh.replace("; ", "\n").replace(';', "\n");
        let status = match opening_hours::is_open_now(Some(oh)) {
            Some(true) => format!("{}\n", t("Open now")),
            Some(false) => format!("{}\n", t("Closed now")),
            None => String::new(),
        };
        out.push(Detail { icon: "mapsctrl-access-time-symbolic", text: status + &hours, action: None });
    }
    if let Some(ph) = tg.get("phone").or_else(|| tg.get("contact:phone")) {
        let num = ph.split(';').next().unwrap_or("").trim().replace(' ', "");
        let w = h.win.clone();
        out.push(Detail { icon: "mapsctrl-phone-symbolic", text: ph.clone(), action: Some(Box::new(move || crate::ui::open_url(&w, &format!("tel:{num}")))) });
    }
    if let Some(site) = tg.get("website").or_else(|| tg.get("contact:website")).or_else(|| tg.get("url")) {
        let url = if site.starts_with("http") { site.clone() } else { format!("https://{site}") };
        let w = h.win.clone();
        let shown = site.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
        out.push(Detail { icon: "mapsctrl-language-symbolic", text: shown, action: Some(Box::new(move || crate::ui::open_url(&w, &url))) });
    }
    if let Some(c) = tg.get("cuisine") {
        out.push(Detail { icon: "mapsctrl-restaurant-symbolic", text: c.split(';').map(|s| s.trim().replace('_', " ")).collect::<Vec<_>>().join(", "), action: None });
    }
    if let Some(w) = tg.get("wheelchair") {
        let v = match w.trim().to_lowercase().as_str() {
            "yes" => t("yes").to_string(),
            "no" => t("no").to_string(),
            "limited" => t("limited").to_string(),
            "designated" => t("designated").to_string(),
            _ => w.clone(),
        };
        out.push(Detail { icon: "mapsctrl-accessible-symbolic", text: f("Wheelchair access: {v}", &[("v", &v)]), action: None });
    }
    let skip = ["name", "opening_hours", "phone", "contact:phone", "website", "contact:website", "url", "cuisine", "wheelchair", "source", "note:name"];
    for (k, v) in tg {
        if skip.contains(&k.as_str()) || k.starts_with("addr:") || k.starts_with("name:") || k.starts_with("wikidata") || k.starts_with("wikimedia") || k.contains("wikipedia") || k.starts_with("brand:") || k.starts_with("source:") || k.starts_with("check_date") {
            continue;
        }
        out.push(Detail { icon: "mapsctrl-info-symbolic", text: format!("{}: {}", k.replace('_', " "), v.replace('_', " ")), action: None });
    }
    out
}

fn detail_row(icon: &str, text: &str, mono: bool, action: Option<Box<dyn Fn()>>, trailing: Option<&str>) -> gtk::Widget {
    let r = hbox(12);
    r.add_css_class("detail-row");
    let i = gtk::Image::from_icon_name(icon);
    i.add_css_class("dim-label");
    i.set_valign(gtk::Align::Start);
    r.append(&i);
    let l = lbl(text, &[], 20);
    l.set_hexpand(true);
    l.set_selectable(action.is_none());
    if mono {
        l.add_css_class("mono");
    } else if action.is_some() {
        l.add_css_class("accent-text");
    }
    r.append(&l);
    if let Some(tr) = trailing {
        let i = gtk::Image::from_icon_name(tr);
        i.add_css_class("dim-label");
        r.append(&i);
    }
    match action {
        Some(a) => {
            let b = gtk::Button::builder().css_classes(["flat"]).child(&r).build();
            b.connect_clicked(move |_| a());
            b.upcast()
        }
        None => r.upcast(),
    }
}

/// Shares the place as text with a geo: link (to the clipboard: Phosh has no share sheet).
fn share(h: &Rc<Home>, p: &Place) {
    let geo_uri = format!("geo:{},{}?q={},{}({})", p.point.lat, p.point.lon, p.point.lat, p.point.lon, gtk::glib::Uri::escape_string(&p.name, None, false));
    let text = [Some(p.name.clone()), p.address(), Some(p.point.format()), Some(geo_uri)].into_iter().flatten().collect::<Vec<_>>().join("\n");
    crate::ui::widgets::copy(&h.win, &text);
}

pub fn sheet(h: &Rc<Home>, place: &Place) -> gtk::Widget {
    let key = (place.name.clone(), place.point);
    if LAST.with(|l| l.borrow().as_ref() != Some(&key)) {
        EXPANDED.with(|e| e.set(false));
        LAST.with(|l| l.replace(Some(key)));
    }
    let entry = saved::entry_for(place);
    let card = vbox(0);
    card.add_css_class("sheet");
    let top = hbox(10);
    let head = vbox(2);
    head.set_hexpand(true);
    let label = place.category.clone().or_else(|| place.kind().map(|k| {
        let k = k.replace('_', " ");
        let mut c = k.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    })).unwrap_or_else(|| if entry.is_some() { t("Saved place").into() } else { t("Place").into() });
    head.append(&crate::ui::widgets::label(&label));
    head.append(&lbl(&place.name, &["sheet-title"], 2));
    let units = prefs::load().units;
    let sub = [place.address(), crate::location::fix().map(|fx| crate::fmt::distance(geo::distance(fx.point, place.point), units))].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
    if !sub.is_empty() {
        head.append(&lbl(&sub, &["muted"], 2));
    }
    top.append(&head);
    let hh = h.clone();
    let close = square("mapsctrl-close-symbolic", t("Close"), move || home::select(&hh, None, false));
    close.set_valign(gtk::Align::Start);
    top.append(&close);
    card.append(&top);
    // Route to, Save, Share.
    // (On two lines when the words don't fit beside each other: large text, longer languages.)
    let actions = adw::WrapBox::builder().child_spacing(10).line_spacing(10).justify(adw::JustifyMode::Fill).justify_last_line(true).margin_top(14).build();
    let p2 = place.clone();
    let route = crate::ui::widgets::cta(t("Route to"), Some("mapsctrl-directions-symbolic"), move |_| {
        if let Some(h) = home::current() {
            h.selected.replace(None);
        }
        crate::nav::open(p2.clone(), prefs::load().travel_mode, None);
    });
    route.set_hexpand(true);
    actions.append(&route);
    let save = gtk::Button::builder().css_classes(["map-button"]).build();
    let sc = adw::ButtonContent::builder().label(if entry.is_some() { t("Saved") } else { t("Save") }).icon_name(if entry.is_some() { "mapsctrl-bookmark-filled-symbolic" } else { "mapsctrl-bookmark-symbolic" }).build();
    save.set_child(Some(&sc));
    save.set_size_request(-1, 52);
    if entry.is_some() {
        save.add_css_class("on");
    }
    let (p2, e2, w) = (place.clone(), entry.clone(), h.win.clone());
    save.connect_clicked(move |_| match &e2 {
        Some(e) => {
            saved::delete_place(&e.id);
            w.toast(t("Removed from Saved"));
        }
        None => {
            saved::save(&p2);
            w.toast(t("Saved"));
        }
    });
    actions.append(&save);
    let (hh, p2) = (h.clone(), place.clone());
    let sh = square("mapsctrl-share-symbolic", t("Share"), move || share(&hh, &p2));
    sh.set_size_request(52, 52);
    actions.append(&sh);
    card.append(&actions);
    // Home and Work.
    let roles = adw::WrapBox::builder().child_spacing(4).margin_top(4).build();
    for (role, set_l, is_l, icon) in [(ROLE_HOME, t("Set as home"), t("Home"), "mapsctrl-home-symbolic"), (ROLE_WORK, t("Set as work"), t("Work"), "mapsctrl-work-symbolic")] {
        let has = entry.as_ref().and_then(|e| e.role.as_deref()) == Some(role);
        let b = gtk::Button::builder().css_classes(["flat"]).build();
        // (The words go on in a second line: "Définir comme domicile" with large text made the card wider than the screen.)
        let c = hbox(6);
        c.append(&gtk::Image::from_icon_name(icon));
        let l = gtk::Label::builder().label(if has { is_l } else { set_l }).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).build();
        c.append(&l);
        b.set_child(Some(&c));
        if has {
            b.add_css_class("accent-text");
        }
        let p2 = place.clone();
        b.connect_clicked(move |_| if has { saved::clear_role(role) } else { saved::set_role(&p2, role) });
        roles.append(&b);
    }
    card.append(&roles);
    // Details.
    let list = vbox(0);
    list.set_margin_top(10);
    let w = h.win.clone();
    let coords = place.point.format();
    let c2 = coords.clone();
    list.append(&detail_row("mapsctrl-place-symbolic", &coords, true, Some(Box::new(move || crate::ui::widgets::copy(&w, &c2))), Some("mapsctrl-copy-symbolic")));
    let ds = details(h, place);
    let expanded = EXPANDED.with(|e| e.get());
    let n = ds.len();
    for (i, d) in ds.into_iter().enumerate() {
        if !expanded && i >= 3 {
            break;
        }
        list.append(&detail_row(d.icon, &d.text, false, d.action, None));
    }
    if n > 3 && !expanded {
        let more = gtk::Button::builder().label(f("{n} more details", &[("n", &(n - 3))])).css_classes(["flat", "accent-text"]).halign(gtk::Align::Start).build();
        let hh = h.clone();
        more.connect_clicked(move |_| {
            EXPANDED.with(|e| e.set(true));
            home::refresh(&hh);
        });
        list.append(&more);
    }
    let max_h = (h.win.widget().height().max(700) as f64 * 0.3) as i32;
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(max_h).child(&list).build();
    card.append(&sc);
    card.upcast()
}
