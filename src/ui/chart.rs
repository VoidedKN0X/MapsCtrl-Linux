// SPDX-License-Identifier: GPL-3.0-only
//! Elevation profiles (ElevationChart.kt): climb, descent, lowest and highest point, and the profile as a
//! filled line.

use gtk::prelude::*;

use crate::geo::ElevationProfile;
use crate::i18n::f;
use crate::routing::Units;
use crate::ui::{hbox, lbl, vbox};

pub fn elevation(profile: &ElevationProfile, units: Units) -> gtk::Widget {
    let p = profile.downsample(240);
    let up = crate::fmt::height(profile.ascent, units);
    let down = crate::fmt::height(profile.descent, units);
    let lo = crate::fmt::height(profile.min() as f64, units);
    let hi = crate::fmt::height(profile.max() as f64, units);
    let c = vbox(6);
    let top = hbox(14);
    top.append(&lbl(&f("↑ {h}", &[("h", &up)]), &["mono"], 1));
    top.append(&lbl(&f("↓ {h}", &[("h", &down)]), &["mono"], 1));
    let range = lbl(&format!("{lo} – {hi}"), &["mono", "muted"], 1);
    range.set_hexpand(true);
    range.set_xalign(1.0);
    top.append(&range);
    c.append(&top);
    let area = gtk::DrawingArea::builder().content_height(96).hexpand(true).build();
    area.update_property(&[gtk::accessible::Property::Description(&f("Elevation profile: {up} up, {down} down, lowest {lo}, highest {hi}", &[("up", &up), ("down", &down), ("lo", &lo), ("hi", &hi)]))]);
    area.set_draw_func(move |a, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        let fg = a.color();
        let len = p.length().max(1.0);
        let min = p.min();
        let span = (p.max() - min).max(20.0);
        let x = |d: f64| d / len * w;
        let y = |e: f32| h - ((e - min) / span) as f64 * h * 0.9 - h * 0.05;
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.15);
        cr.set_line_width(1.0);
        cr.move_to(0.0, h - 0.5);
        cr.line_to(w, h - 0.5);
        let _ = cr.stroke();
        cr.move_to(0.0, h);
        for i in 0..p.heights.len() {
            cr.line_to(x(p.distances[i]), y(p.heights[i]));
        }
        cr.line_to(x(*p.distances.last().unwrap_or(&0.0)), h);
        cr.close_path();
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.2);
        let _ = cr.fill();
        for i in 0..p.heights.len() {
            let (px, py) = (x(p.distances[i]), y(p.heights[i]));
            if i == 0 { cr.move_to(px, py) } else { cr.line_to(px, py) }
        }
        cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 1.0);
        cr.set_line_width(2.0);
        let _ = cr.stroke();
    });
    c.append(&area);
    let bottom = hbox(0);
    let a = lbl(&crate::fmt::distance(0.0, units), &["ctrl-label"], 1);
    a.set_hexpand(true);
    bottom.append(&a);
    bottom.append(&lbl(&crate::fmt::distance(profile.length(), units), &["ctrl-label"], 1));
    c.append(&bottom);
    c.upcast()
}
