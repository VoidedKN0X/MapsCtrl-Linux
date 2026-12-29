// SPDX-License-Identifier: GPL-3.0-only
//! Everything on the map (MapController.kt, OverlayLayer.kt): the vector map from the downloaded .map
//! files in the Ctrl style, hillshading, and drawn on top the route, other routes, transit legs, saved
//! places and tracks, the recording, search results, the selected place and your position.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::cairo;
use shumate::prelude::*;

use crate::geo::LatLon;
use crate::location::Fix;
use crate::transit::Leg;

const VIOLET: (f64, f64, f64) = (0x8F as f64 / 255.0, 0x5C as f64 / 255.0, 1.0);
const SKY: (f64, f64, f64) = (0x38 as f64 / 255.0, 0xBD as f64 / 255.0, 0xF8 as f64 / 255.0);

fn hex(c: u32) -> (f64, f64, f64) {
    (((c >> 16) & 0xff) as f64 / 255.0, ((c >> 8) & 0xff) as f64 / 255.0, (c & 0xff) as f64 / 255.0)
}

#[derive(Default, Clone)]
pub struct Overlay {
    pub route: Option<Vec<LatLon>>,
    pub alternatives: Vec<Vec<LatLon>>,
    pub transit: Vec<Leg>,
    pub tracks: Vec<Vec<LatLon>>,
    pub recording: Vec<LatLon>,
    pub saved: Vec<LatLon>,
    pub results: Vec<LatLon>,
    pub selected: Option<LatLon>,
    pub route_start: Option<LatLon>,
    pub route_end: Option<LatLon>,
    pub stops: Vec<LatLon>,
    pub fix: Option<Fix>,
    pub heading: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub center: LatLon,
    pub zoom: f64,
    /// Degrees.
    pub rotation: f64,
    pub meters_per_pixel: f64,
}

struct Inner {
    map: shumate::Map,
    viewport: shumate::Viewport,
    vector: RefCell<Option<shumate::MapLayer>>,
    shade: RefCell<Option<shumate::MapLayer>>,
    area: gtk::DrawingArea,
    root: gtk::Overlay,
    overlay: RefCell<Overlay>,
    night: Cell<bool>,
    tile_source: crate::map::source::TileSource,
    on_tap: RefCell<Option<Rc<dyn Fn(LatLon, f64, f64)>>>,
    on_long_press: RefCell<Option<Rc<dyn Fn(LatLon)>>>,
    on_user_pan: RefCell<Option<Rc<dyn Fn()>>>,
    on_camera: RefCell<Vec<Rc<dyn Fn(Camera)>>>,
}

#[derive(Clone)]
pub struct MapView(Rc<Inner>);

impl MapView {
    pub fn new(start: LatLon, zoom: f64, night: bool) -> Self {
        let map = shumate::Map::new();
        map.set_hexpand(true);
        map.set_vexpand(true);
        let viewport = map.viewport().expect("viewport");
        viewport.set_min_zoom_level(2);
        viewport.set_max_zoom_level(20);
        let area = gtk::DrawingArea::new();
        area.set_can_target(false);
        area.set_hexpand(true);
        area.set_vexpand(true);
        let root = gtk::Overlay::new();
        root.set_child(Some(&map));
        root.add_overlay(&area);
        // From the second frame on: GTK ends the app over a drawing in the first frame of a window lower than about 137 px (the
        // phone on its side with its keyboard and the suggested words open).
        area.set_visible(false);
        let a = area.downgrade();
        root.connect_map(move |root| {
            let (a, first) = (a.clone(), Cell::new(true));
            root.add_tick_callback(move |_, _| {
                if first.replace(false) {
                    return gtk::glib::ControlFlow::Continue;
                }
                if let Some(a) = a.upgrade() {
                    a.set_visible(true);
                }
                gtk::glib::ControlFlow::Break
            });
        });
        let a = area.downgrade();
        root.connect_unmap(move |_| {
            if let Some(a) = a.upgrade() {
                a.set_visible(false);
            }
        });
        root.add_css_class("map-view");
        let this = Self(Rc::new(Inner {
            map,
            viewport: viewport.clone(),
            vector: RefCell::new(None),
            shade: RefCell::new(None),
            area: area.clone(),
            root,
            overlay: RefCell::new(Overlay::default()),
            night: Cell::new(night),
            tile_source: crate::map::source::TileSource::new(),
            on_tap: RefCell::new(None),
            on_long_press: RefCell::new(None),
            on_user_pan: RefCell::new(None),
            on_camera: RefCell::new(vec![]),
        }));
        this.build_vector();
        viewport.set_zoom_level(zoom);
        this.0.map.center_on(start.lat, start.lon);
        let weak = Rc::downgrade(&this.0);
        area.set_draw_func(move |_, cr, w, h| {
            if let Some(i) = weak.upgrade() {
                MapView(i).draw(cr, w as f64, h as f64);
            }
        });
        let weak = Rc::downgrade(&this.0);
        viewport.connect_changed(move |_| {
            if let Some(i) = weak.upgrade() {
                let v = MapView(i);
                v.0.area.queue_draw();
                let cam = v.camera();
                let list: Vec<_> = v.0.on_camera.borrow().clone();
                for f in list {
                    f(cam);
                }
            }
        });
        // Taps and long presses. (Letting go after moving the map or holding is no tap.)
        let no_tap = Rc::new(std::cell::Cell::new(false));
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(&this.0);
        let no = no_tap.clone();
        click.connect_released(move |g, n, x, y| {
            if n != 1 || no.get() {
                return;
            }
            let Some(i) = weak.upgrade() else { return };
            let v = MapView(i);
            let _ = g;
            let p = v.at(x, y);
            let f_now = v.0.on_tap.borrow().clone();
            if let Some(f) = f_now {
                f(p, x, y);
            }
        });
        this.0.map.add_controller(click);
        let long = gtk::GestureLongPress::new();
        let weak = Rc::downgrade(&this.0);
        let no = no_tap.clone();
        long.connect_pressed(move |_, x, y| {
            no.set(true);
            let Some(i) = weak.upgrade() else { return };
            let v = MapView(i);
            let p = v.at(x, y);
            let f_now = v.0.on_long_press.borrow().clone();
            if let Some(f) = f_now {
                f(p);
            }
        });
        this.0.map.add_controller(long);
        // Dragging the map yourself ends "follow my position".
        let drag = gtk::GestureDrag::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&this.0);
        let no = no_tap.clone();
        drag.connect_drag_begin(move |_, _, _| no.set(false));
        drag.connect_drag_update(move |_, dx, dy| {
            if dx.hypot(dy) > 12.0 {
                no_tap.set(true);
                if let Some(i) = weak.upgrade() {
                    let f_now = i.on_user_pan.borrow().clone();
                    if let Some(f) = f_now {
                        f();
                    }
                }
            }
        });
        this.0.map.add_controller(drag);
        let zoom2 = gtk::GestureZoom::new();
        zoom2.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&this.0);
        zoom2.connect_begin(move |_, _| {
            if let Some(i) = weak.upgrade() {
                let f_now = i.on_user_pan.borrow().clone();
                if let Some(f) = f_now {
                    f();
                }
            }
        });
        this.0.map.add_controller(zoom2);
        this
    }

    pub fn widget(&self) -> &gtk::Overlay {
        &self.0.root
    }

    fn build_vector(&self) {
        let night = self.0.night.get();
        let style = crate::map::style::style(night);
        let renderer = match shumate::VectorRenderer::new("mapsctrl", &style) {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("map style: {e}");
                return;
            }
        };
        renderer.set_data_source(crate::map::style::SOURCE, &self.0.tile_source);
        renderer.set_sprite_sheet(&crate::map::symbols::sprite_sheet(if night { &crate::map::style::NIGHT } else { &crate::map::style::DAY }));
        renderer.set_min_zoom_level(2);
        renderer.set_max_zoom_level(20);
        renderer.set_tile_size(256);
        self.0.viewport.set_reference_map_source(Some(&renderer));
        let layer = shumate::MapLayer::new(&renderer, &self.0.viewport);
        let old = self.0.vector.replace(Some(layer.clone()));
        match &old {
            Some(o) => {
                self.0.map.insert_layer_behind(&layer, Some(o));
                self.0.map.remove_layer(o);
            }
            None => match self.0.shade.borrow().as_ref() {
                Some(s) => self.0.map.insert_layer_behind(&layer, Some(s)),
                None => self.0.map.add_layer(&layer),
            },
        }
        self.0.root.remove_css_class(if night { "day" } else { "night" });
        self.0.root.add_css_class(if night { "night" } else { "day" });
    }

    /// The downloaded maps changed (they're reopened by the caller): draw again.
    pub fn reload_maps(&self) {
        let l_now = self.0.vector.borrow().clone();
        if let Some(l) = l_now.as_ref() {
            l.refresh();
        }
    }

    pub fn set_night(&self, night: bool) {
        if night == self.0.night.get() {
            return;
        }
        self.0.night.set(night);
        crate::map::hillshade::set_magnitude(if night { crate::map::style::NIGHT.hill_magnitude } else { crate::map::style::DAY.hill_magnitude });
        self.build_vector();
        let s_now = self.0.shade.borrow().clone();
        if let Some(s) = s_now.as_ref() {
            s.refresh();
        }
        self.0.area.queue_draw();
    }

    pub fn night(&self) -> bool {
        self.0.night.get()
    }

    /// Hillshading on or off; `reload` when the elevation tiles changed.
    pub fn set_hillshading(&self, on: bool, reload: bool) {
        let have = self.0.shade.borrow().clone();
        match (on, have) {
            (true, None) => {
                crate::map::hillshade::set_magnitude(if self.night() { crate::map::style::NIGHT.hill_magnitude } else { crate::map::style::DAY.hill_magnitude });
                let src = crate::map::hillshade::ShadeSource::new();
                let r = shumate::RasterRenderer::builder().data_source(&src).id("hillshade").tile_size(256).min_zoom_level(crate::map::hillshade::MIN_ZOOM).max_zoom_level(crate::map::hillshade::MAX_ZOOM).build();
                let l = shumate::MapLayer::new(&r, &self.0.viewport);
                self.0.map.add_layer(&l);
                self.0.shade.replace(Some(l));
            }
            (false, Some(l)) => {
                self.0.map.remove_layer(&l);
                self.0.shade.replace(None);
            }
            (true, Some(l)) if reload => {
                crate::map::hillshade::reset();
                l.refresh();
            }
            _ => {}
        }
    }

    pub fn connect_tap(&self, f: impl Fn(LatLon, f64, f64) + 'static) {
        self.0.on_tap.replace(Some(Rc::new(f)));
    }
    pub fn connect_long_press(&self, f: impl Fn(LatLon) + 'static) {
        self.0.on_long_press.replace(Some(Rc::new(f)));
    }
    pub fn connect_user_pan(&self, f: impl Fn() + 'static) {
        self.0.on_user_pan.replace(Some(Rc::new(f)));
    }
    pub fn connect_camera(&self, f: impl Fn(Camera) + 'static) {
        self.0.on_camera.borrow_mut().push(Rc::new(f));
    }

    pub fn at(&self, x: f64, y: f64) -> LatLon {
        let (lat, lon) = self.0.viewport.widget_coords_to_location(&self.0.map, x, y);
        LatLon::new(lat, lon)
    }

    pub fn to_px(&self, p: LatLon) -> (f64, f64) {
        self.0.viewport.location_to_widget_coords(&self.0.map, p.lat, p.lon)
    }

    pub fn camera(&self) -> Camera {
        let v = &self.0.viewport;
        let (lat, lon) = (v.latitude(), v.longitude());
        let zoom = v.zoom_level();
        let mpp = lat.to_radians().cos() * 2.0 * std::f64::consts::PI * 6378137.0 / (256.0 * 2f64.powf(zoom));
        Camera { center: LatLon::new(lat, lon), zoom, rotation: v.rotation().to_degrees(), meters_per_pixel: mpp }
    }

    pub fn set_overlay(&self, f: impl FnOnce(&mut Overlay)) {
        f(&mut self.0.overlay.borrow_mut());
        self.0.area.queue_draw();
    }

    /// Centres the map on `p`; with `lift` (a fraction of the height) the point sits that much higher.
    pub fn move_to(&self, target: LatLon, zoom: Option<f64>, animate: bool, lift: f64) {
        let z = zoom.unwrap_or_else(|| self.0.viewport.zoom_level());
        let p = if lift == 0.0 {
            target
        } else {
            let mpp = target.lat.to_radians().cos() * 2.0 * std::f64::consts::PI * 6378137.0 / (256.0 * 2f64.powf(z));
            let h = self.0.map.height().max(600) as f64;
            LatLon::new(target.lat - lift * h * mpp / 111_320.0, target.lon)
        };
        if animate && zoom.is_none() {
            self.0.map.go_to_full_with_duration(p.lat, p.lon, z, 300);
        } else if animate {
            self.0.map.go_to_full_with_duration(p.lat, p.lon, z, 400);
        } else {
            self.0.map.stop_go_to();
            if let Some(z) = zoom {
                self.0.viewport.set_zoom_level(z);
            }
            self.0.map.center_on(p.lat, p.lon);
        }
    }

    pub fn zoom_in(&self) {
        self.0.map.zoom_in();
    }
    pub fn zoom_out(&self) {
        self.0.map.zoom_out();
    }

    /// Shows all of `points`, leaving room for panels at the top and bottom (fractions of the height).
    pub fn fit(&self, points: &[LatLon], max_zoom: f64, top: f64, bottom: f64) {
        if points.is_empty() {
            return;
        }
        if points.len() == 1 {
            self.move_to(points[0], Some(max_zoom), false, 0.0);
            return;
        }
        let (mut s, mut n, mut w, mut e) = (90.0f64, -90.0f64, 180.0f64, -180.0f64);
        for p in points {
            s = s.min(p.lat);
            n = n.max(p.lat);
            w = w.min(p.lon);
            e = e.max(p.lon);
        }
        let width = self.0.map.width().max(360) as f64 * 0.8;
        let free = (1.0 - top - bottom).clamp(0.15, 1.0);
        let height = self.0.map.height().max(600) as f64 * free * 0.9;
        let y = |lat: f64| {
            let r = lat.to_radians();
            (1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0
        };
        let dx = ((e - w) / 360.0).max(1e-9);
        let dy = (y(s) - y(n)).abs().max(1e-9);
        let zx = (width / 256.0 / dx).log2();
        let zy = (height / 256.0 / dy).log2();
        let z = zx.min(zy).floor().clamp(2.0, max_zoom);
        let c = LatLon::new((s + n) / 2.0, (w + e) / 2.0);
        self.move_to(c, Some(z), false, (bottom - top) / 2.0);
    }

    /// Turns the map so `heading` (degrees) points up; 0 is north up.
    pub fn rotate(&self, heading: f64) {
        self.0.viewport.set_rotation(-heading.to_radians());
    }

    // ------------------------------------------------------------------ drawing

    fn line(&self, cr: &cairo::Context, pts: &[LatLon]) {
        let mut first = true;
        for p in pts {
            let (x, y) = self.to_px(*p);
            if first {
                cr.move_to(x, y);
                first = false;
            } else {
                cr.line_to(x, y);
            }
        }
    }

    fn stroke_line(&self, cr: &cairo::Context, pts: &[LatLon], rgb: (f64, f64, f64), alpha: f64, width: f64, dash: Option<&[f64]>) {
        if pts.len() < 2 {
            return;
        }
        self.line(cr, pts);
        cr.set_source_rgba(rgb.0, rgb.1, rgb.2, alpha);
        cr.set_line_width(width);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_dash(dash.unwrap_or(&[]), 0.0);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
    }

    fn circle(cr: &cairo::Context, x: f64, y: f64, r: f64, rgb: (f64, f64, f64), a: f64) {
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(rgb.0, rgb.1, rgb.2, a);
        let _ = cr.fill();
    }

    fn ring(cr: &cairo::Context, x: f64, y: f64, r: f64, w: f64, rgb: (f64, f64, f64)) {
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(rgb.0, rgb.1, rgb.2);
        cr.set_line_width(w);
        let _ = cr.stroke();
    }

    fn pin(cr: &cairo::Context, x: f64, y: f64, ring: (f64, f64, f64)) {
        let r = 11.0;
        cr.move_to(x, y);
        cr.curve_to(x - r * 0.5, y - r * 1.1, x - r, y - r * 1.4, x - r, y - r * 2.1);
        cr.arc(x, y - r * 2.1, r, std::f64::consts::PI, 0.0);
        cr.curve_to(x + r, y - r * 1.4, x + r * 0.5, y - r * 1.1, x, y);
        cr.close_path();
        let path = cr.copy_path().ok();
        cr.set_source_rgb(ring.0, ring.1, ring.2);
        cr.set_line_width(3.0);
        let _ = cr.stroke();
        if let Some(p) = path {
            cr.append_path(&p);
        }
        cr.set_source_rgb(VIOLET.0, VIOLET.1, VIOLET.2);
        let _ = cr.fill();
        Self::circle(cr, x, y - r * 2.1, r * 0.38, ring, 1.0);
    }

    fn draw(&self, cr: &cairo::Context, w: f64, h: f64) {
        let o = self.0.overlay.borrow().clone();
        let night = self.0.night.get();
        let ring = if night { (0x14 as f64 / 255.0, 0x14 as f64 / 255.0, 0x17 as f64 / 255.0) } else { (1.0, 1.0, 1.0) };
        let visible = |x: f64, y: f64| x > -60.0 && y > -60.0 && x < w + 60.0 && y < h + 60.0;
        // Tracks, then other routes, then the route.
        for t in &o.tracks {
            self.stroke_line(cr, t, if night { hex(0x9A7BD6) } else { hex(0x0369A1) }, 0.8, 3.5, None);
        }
        for a in &o.alternatives {
            self.stroke_line(cr, a, if night { hex(0x6E6E78) } else { hex(0x8A8A94) }, 0.8, 6.0, None);
        }
        if let Some(r) = &o.route {
            let casing = if night { hex(0x0E0E11) } else { (1.0, 1.0, 1.0) };
            self.stroke_line(cr, r, casing, 1.0, 9.0, None);
            self.stroke_line(cr, r, if night { SKY } else { hex(0x7A45F0) }, 1.0, 6.0, None);
        }
        for leg in &o.transit {
            if leg.geometry.len() < 2 {
                continue;
            }
            if leg.kind.is_transit() {
                let casing = if night { hex(0x0E0E11) } else { (1.0, 1.0, 1.0) };
                self.stroke_line(cr, &leg.geometry, casing, 1.0, 9.0, None);
                let c = leg.color.map(hex).unwrap_or(if night { SKY } else { hex(0x7A45F0) });
                self.stroke_line(cr, &leg.geometry, c, 1.0, 6.0, None);
            } else {
                self.stroke_line(cr, &leg.geometry, if night { hex(0xB9B9C2) } else { hex(0x5C5C66) }, 1.0, 4.0, Some(&[2.0, 7.0]));
            }
        }
        self.stroke_line(cr, &o.recording, SKY, 1.0, 4.0, None);
        // Search results: grey dots.
        for p in &o.results {
            let (x, y) = self.to_px(*p);
            if visible(x, y) {
                Self::circle(cr, x, y, 6.5, ring, 1.0);
                Self::circle(cr, x, y, 4.5, if night { hex(0x9A9AA4) } else { hex(0x5C5C64) }, 1.0);
            }
        }
        // Saved places: violet-edged dots.
        for p in &o.saved {
            let (x, y) = self.to_px(*p);
            if visible(x, y) {
                Self::circle(cr, x, y, 7.0, ring, 1.0);
                Self::ring(cr, x, y, 5.0, 2.5, VIOLET);
            }
        }
        if let Some(p) = o.route_start {
            let (x, y) = self.to_px(p);
            Self::circle(cr, x, y, 8.0, ring, 1.0);
            Self::ring(cr, x, y, 5.0, 3.0, VIOLET);
        }
        for p in &o.stops {
            let (x, y) = self.to_px(*p);
            Self::circle(cr, x, y, 8.0, ring, 1.0);
            Self::circle(cr, x, y, 5.5, VIOLET, 1.0);
        }
        if let Some(p) = o.selected.or(o.route_end) {
            let (x, y) = self.to_px(p);
            Self::pin(cr, x, y, ring);
        }
        if let (Some(s), Some(e)) = (o.selected, o.route_end) {
            if s != e {
                let (x, y) = self.to_px(e);
                Self::pin(cr, x, y, ring);
            }
        }
        // Your position.
        if let Some(f) = o.fix {
            let (x, y) = self.to_px(f.point);
            let mpp = self.camera().meters_per_pixel;
            let acc = f.accuracy as f64 / mpp.max(1e-6);
            if acc > 12.0 && acc < 4000.0 {
                Self::circle(cr, x, y, acc, VIOLET, 0x22 as f64 / 255.0);
                cr.arc(x, y, acc, 0.0, std::f64::consts::TAU);
                cr.set_source_rgba(VIOLET.0, VIOLET.1, VIOLET.2, 0x55 as f64 / 255.0);
                cr.set_line_width(1.0);
                let _ = cr.stroke();
            }
            if let Some(hd) = o.heading {
                // The wedge points where you're heading, on the turned map.
                let a = (hd as f64).to_radians() + self.0.viewport.rotation();
                let _ = cr.save();
                cr.translate(x, y);
                cr.rotate(a);
                cr.move_to(0.0, -22.0);
                cr.line_to(-9.0, -4.0);
                cr.line_to(9.0, -4.0);
                cr.close_path();
                cr.set_source_rgb(SKY.0, SKY.1, SKY.2);
                let _ = cr.fill();
                let _ = cr.restore();
            }
            Self::circle(cr, x, y, 10.0, ring, 1.0);
            Self::circle(cr, x, y, 7.0, VIOLET, 1.0);
        }
    }

    /// Saved place markers close to a screen point, for taps.
    pub fn saved_near(&self, x: f64, y: f64, places: &[crate::saved::SavedPlace]) -> Option<crate::saved::SavedPlace> {
        places
            .iter()
            .map(|p| {
                let (px, py) = self.to_px(p.point);
                ((px - x).hypot(py - y), p)
            })
            .filter(|(d, _)| *d < 24.0)
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap())
            .map(|(_, p)| p.clone())
    }
}


