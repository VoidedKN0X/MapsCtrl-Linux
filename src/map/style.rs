// SPDX-License-Identifier: GPL-3.0-only
//! MapsCtrl's own map style (CtrlRenderTheme.kt), as a vector style for libshumate: neutral greys, muted
//! water and green, white roads with grey edges, and no violet (kept for your route, selection and
//! position). One rule set, two palettes (day and night). Zoom levels and widths follow the Mapsforge theme
//! (256 px tiles; line widths grow 1.5x per zoom level above 12, as Mapsforge does).

use serde_json::{json, Value};

pub struct Palette {
    pub land: &'static str,
    pub water: &'static str,
    pub water_line: &'static str,
    pub water_text: &'static str,
    pub green: &'static str,
    pub forest: &'static str,
    pub farm: &'static str,
    pub residential: &'static str,
    pub industrial: &'static str,
    pub commercial: &'static str,
    pub cemetery: &'static str,
    pub sand: &'static str,
    pub ice: &'static str,
    pub military: &'static str,
    pub building: &'static str,
    pub building_line: &'static str,
    pub road: &'static str,
    pub road_casing: &'static str,
    pub major: &'static str,
    pub major_casing: &'static str,
    pub motorway: &'static str,
    pub motorway_casing: &'static str,
    pub path: &'static str,
    pub track: &'static str,
    pub rail: &'static str,
    pub boundary: &'static str,
    pub aeroway: &'static str,
    pub text: &'static str,
    #[allow(dead_code)]
    pub text_halo: &'static str,
    pub text_muted: &'static str,
    pub place_text: &'static str,
    pub poi: &'static str,
    pub poi_glyph: &'static str,
    pub poi_transport: &'static str,
    pub poi_health: &'static str,
    /// Terrain shading strength, 0..255.
    pub hill_magnitude: u8,
}

pub const DAY: Palette = Palette {
    land: "#F1F1EE", water: "#C7D2DC", water_line: "#B3C1CE", water_text: "#5E7184",
    green: "#DDE4D6", forest: "#D3DCCB", farm: "#ECECE4", residential: "#EAEAE6", industrial: "#E6E4E9",
    commercial: "#ECE8E6", cemetery: "#DCE2D8", sand: "#EEEAD9", ice: "#F6F8FA", military: "#EBE4E4",
    building: "#E1E1DC", building_line: "#D2D2CB",
    road: "#FFFFFF", road_casing: "#D2D2CC", major: "#FFFFFF", major_casing: "#BDBDB6",
    motorway: "#F9F9F7", motorway_casing: "#9C9CA4", path: "#9B9BA2", track: "#B5AE9E", rail: "#A2A2A8",
    boundary: "#A9A3B4", aeroway: "#DADADF",
    text: "#3C3C44", text_halo: "#F1F1EE", text_muted: "#6C6C74", place_text: "#1E1E24",
    poi: "#6C6C76", poi_glyph: "#FFFFFF", poi_transport: "#5D6F84", poi_health: "#B05A5A",
    hill_magnitude: 90,
};

pub const NIGHT: Palette = Palette {
    land: "#141417", water: "#1B232C", water_line: "#25303B", water_text: "#7D8C9B",
    green: "#171D18", forest: "#151B16", farm: "#18181A", residential: "#18181B", industrial: "#1A191D",
    commercial: "#1B191A", cemetery: "#181C18", sand: "#1D1C18", ice: "#1E2124", military: "#1E1A1A",
    building: "#202024", building_line: "#2A2A30",
    road: "#2C2C33", road_casing: "#0E0E11", major: "#3A3A43", major_casing: "#0C0C0E",
    motorway: "#4A4A55", motorway_casing: "#0A0A0C", path: "#5A5A63", track: "#5C574C", rail: "#4C4C54",
    boundary: "#5C566A", aeroway: "#26262B",
    text: "#C9C9CF", text_halo: "#141417", text_muted: "#8E8E96", place_text: "#E8E8EC",
    poi: "#55555F", poi_glyph: "#E8E8EC", poi_transport: "#4A5B6E", poi_health: "#8E4A4A",
    hill_magnitude: 140,
};

/// The data source's name in the style.
pub const SOURCE: &str = "mapsforge";

/// A Mapsforge stroke width at zoom 12 and below, growing 1.5x per level above.
fn width(w: f64) -> Value {
    json!(["interpolate", ["exponential", 1.5], ["zoom"], 12, w, 20, w * 1.5f64.powi(8)])
}

struct B {
    layers: Vec<Value>,
    n: usize,
}

impl B {
    fn push(&mut self, mut v: Value) {
        self.n += 1;
        v["id"] = json!(format!("l{}", self.n));
        if v.get("source-layer").is_some() {
            v["source"] = json!(SOURCE);
        }
        self.layers.push(v);
    }
    fn fill(&mut self, filter: Value, color: &str, minzoom: u8) {
        self.push(json!({"type": "fill", "source-layer": "areas", "minzoom": minzoom, "filter": filter, "paint": {"fill-color": color}}));
    }
    fn area_outline(&mut self, filter: Value, color: &str, w: f64, minzoom: u8) {
        self.push(json!({"type": "line", "source-layer": "areas", "minzoom": minzoom, "filter": filter, "paint": {"line-color": color, "line-width": width(w)}}));
    }
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, filter: Value, color: &str, w: f64, minzoom: u8, maxzoom: Option<u8>, dash: Option<(f64, f64)>, butt: bool) {
        let mut v = json!({"type": "line", "source-layer": "ways", "minzoom": minzoom, "filter": filter,
            "layout": {"line-cap": if butt { "butt" } else { "round" }, "line-join": "round"},
            "paint": {"line-color": color, "line-width": width(w)}});
        if let Some(m) = maxzoom {
            v["maxzoom"] = json!(m + 1);
        }
        if let Some((a, b)) = dash {
            // Mapsforge dashes are in pixels; the style's are in line widths (at zoom 15).
            let wz = w * 1.5f64.powi(3);
            v["paint"]["line-dasharray"] = json!([a / wz, b / wz]);
        }
        self.push(v);
    }
}

fn any_of(key: &str, values: &[&str]) -> Value {
    let mut v = vec![json!("in"), json!(key)];
    v.extend(values.iter().map(|s| json!(s)));
    Value::Array(v)
}

fn eq(key: &str, value: &str) -> Value {
    json!(["==", key, value])
}

fn all(parts: Vec<Value>) -> Value {
    let mut v = vec![json!("all")];
    v.extend(parts);
    Value::Array(v)
}

fn not_area() -> Value {
    json!(["!", ["in", ["get", "area"], ["literal", ["yes", "true"]]]])
}

/// The style JSON for the day or night palette.
pub fn style(night: bool) -> String {
    let c = if night { &NIGHT } else { &DAY };
    let mut b = B { layers: vec![], n: 0 };
    b.push(json!({"type": "background", "paint": {"background-color": c.land}}));
    // Sea and land.
    b.push(json!({"type": "fill", "source-layer": "water", "paint": {"fill-color": c.water}}));
    b.fill(any_of("natural", &["issea", "sea"]), c.water, 0);
    b.fill(eq("natural", "nosea"), c.land, 0);
    // Land use.
    b.fill(any_of("landuse", &["forest", "wood"]), c.forest, 0);
    b.fill(any_of("natural", &["wood", "scrub", "heath", "fell"]), c.forest, 0);
    b.fill(any_of("landuse", &["grass", "meadow", "village_green", "recreation_ground", "greenfield", "orchard", "vineyard", "allotments"]), c.green, 0);
    b.fill(any_of("natural", &["grassland", "wetland", "marsh"]), c.green, 0);
    b.fill(any_of("leisure", &["park", "garden", "common", "golf_course", "nature_reserve", "dog_park", "playground"]), c.green, 0);
    b.fill(any_of("leisure", &["pitch", "sports_centre", "stadium", "track"]), c.green, 0);
    b.area_outline(any_of("leisure", &["pitch", "sports_centre", "stadium", "track"]), c.forest, 0.2, 0);
    b.fill(any_of("landuse", &["farm", "farmland", "farmyard"]), c.farm, 0);
    b.fill(eq("landuse", "residential"), c.residential, 0);
    b.fill(any_of("landuse", &["industrial", "railway", "quarry", "landfill", "brownfield", "construction"]), c.industrial, 0);
    b.fill(any_of("landuse", &["commercial", "retail"]), c.commercial, 0);
    b.fill(eq("landuse", "cemetery"), c.cemetery, 0);
    b.fill(eq("amenity", "grave_yard"), c.cemetery, 0);
    b.fill(eq("landuse", "military"), c.military, 0);
    b.fill(any_of("natural", &["beach", "scree"]), c.sand, 0);
    b.fill(eq("natural", "glacier"), c.ice, 0);
    b.fill(any_of("aeroway", &["aerodrome", "airport"]), c.aeroway, 10);
    b.fill(any_of("aeroway", &["apron", "terminal"]), c.aeroway, 13);
    b.area_outline(any_of("aeroway", &["apron", "terminal"]), c.building_line, 0.2, 13);
    // Water.
    b.fill(eq("natural", "water"), c.water, 0);
    b.fill(any_of("landuse", &["reservoir", "basin"]), c.water, 0);
    b.fill(any_of("waterway", &["riverbank", "dock"]), c.water, 0);
    b.fill(any_of("leisure", &["swimming_pool", "water_park"]), c.water, 15);
    b.area_outline(any_of("leisure", &["swimming_pool", "water_park"]), c.water_line, 0.2, 15);
    let open = json!(["!=", "closed", true]);
    b.line(all(vec![open.clone(), eq("waterway", "river")]), c.water, 1.4, 8, None, None, false);
    b.line(all(vec![open.clone(), eq("waterway", "canal")]), c.water, 1.0, 10, None, None, false);
    b.line(all(vec![open.clone(), any_of("waterway", &["stream", "drain"])]), c.water, 0.4, 13, None, None, false);
    b.line(all(vec![open.clone(), eq("waterway", "dam")]), c.building_line, 0.6, 14, None, None, false);
    // Boundaries.
    b.line(all(vec![eq("boundary", "administrative"), eq("admin_level", "2")]), c.boundary, 0.6, 0, None, Some((8.0, 4.0)), true);
    b.line(all(vec![eq("boundary", "administrative"), eq("admin_level", "4")]), c.boundary, 0.3, 7, None, Some((6.0, 4.0)), true);
    b.line(eq("boundary", "national_park"), c.forest, 0.8, 9, None, None, false);
    // Buildings.
    b.fill(json!(["has", "building"]), c.building, 15);
    b.area_outline(json!(["has", "building"]), c.building_line, 0.15, 15);
    b.line(eq("man_made", "pier"), c.road, 0.6, 14, None, None, true);
    // Aeroways.
    b.line(eq("aeroway", "runway"), c.major, 3.0, 11, None, None, true);
    b.line(eq("aeroway", "taxiway"), c.major, 0.8, 13, None, None, false);
    // Railways.
    let rail = any_of("railway", &["rail", "light_rail", "narrow_gauge", "preserved", "funicular", "monorail"]);
    b.line(rail.clone(), c.rail, 0.5, 9, None, None, true);
    b.line(rail, c.land, 0.25, 13, None, Some((6.0, 6.0)), true);
    b.line(any_of("railway", &["subway", "tram"]), c.rail, 0.3, 13, None, None, true);
    b.line(eq("route", "ferry"), c.water_text, 0.3, 10, None, Some((8.0, 6.0)), false);
    // Roads.
    b.fill(all(vec![any_of("area", &["yes", "true"]), any_of("highway", &["pedestrian", "footway", "service", "living_street", "platform"])]), c.road, 15);
    b.area_outline(all(vec![any_of("area", &["yes", "true"]), any_of("highway", &["pedestrian", "footway", "service", "living_street", "platform"])]), c.road_casing, 0.2, 15);
    let road = |v: &[&str]| all(vec![not_area(), any_of("highway", v)]);
    b.line(road(&["footway", "path", "pedestrian", "steps", "cycleway", "bridleway"]), c.path, 0.3, 15, None, Some((3.0, 3.0)), true);
    b.line(road(&["track"]), c.track, 0.4, 14, None, Some((6.0, 3.0)), true);
    b.line(road(&["service", "living_street"]), c.road_casing, 0.9, 14, None, None, false);
    b.line(road(&["residential", "unclassified", "road"]), c.road_casing, 1.35, 13, None, None, false);
    b.line(road(&["tertiary", "tertiary_link"]), c.major_casing, 1.6, 11, None, None, false);
    b.line(road(&["secondary", "secondary_link"]), c.major_casing, 1.8, 9, None, None, false);
    b.line(road(&["primary", "primary_link"]), c.major_casing, 2.0, 8, None, None, false);
    b.line(road(&["trunk", "trunk_link"]), c.motorway_casing, 2.1, 7, None, None, false);
    b.line(road(&["motorway", "motorway_link"]), c.motorway_casing, 2.3, 5, None, None, false);
    b.line(road(&["service", "living_street"]), c.road, 0.65, 14, None, None, false);
    b.line(road(&["residential", "unclassified", "road"]), c.road, 1.05, 13, None, None, false);
    b.line(road(&["residential", "unclassified", "road"]), c.road_casing, 0.5, 11, Some(12), None, false);
    b.line(road(&["tertiary", "tertiary_link"]), c.major, 1.3, 11, None, None, false);
    b.line(road(&["secondary", "secondary_link"]), c.major, 1.5, 9, None, None, false);
    b.line(road(&["primary", "primary_link"]), c.major, 1.7, 8, None, None, false);
    b.line(road(&["trunk", "trunk_link"]), c.motorway, 1.8, 7, None, None, false);
    b.line(road(&["motorway", "motorway_link"]), c.motorway, 1.9, 5, None, None, false);
    // Barriers.
    b.line(any_of("barrier", &["wall", "city_wall", "retaining_wall"]), c.building_line, 0.25, 16, None, None, false);

    // Labels along ways.
    let path_text = |b: &mut B, filter: Value, field: &str, color: &str, size: f64, minzoom: u8, maxzoom: Option<u8>, spacing: f64| {
        let mut v = json!({"type": "symbol", "source-layer": "ways", "minzoom": minzoom, "filter": filter,
            "layout": {"symbol-placement": "line", "text-field": ["get", field], "text-size": size, "symbol-spacing": spacing, "text-keep-upright": true, "text-padding": 2},
            "paint": {"text-color": color}});
        if let Some(m) = maxzoom {
            v["maxzoom"] = json!(m + 1);
        }
        b.push(v);
    };
    path_text(&mut b, all(vec![any_of("waterway", &["river", "canal"]), json!(["has", "name"])]), "name", c.water_text, 11.0, 13, None, 300.0);
    path_text(&mut b, all(vec![not_area(), any_of("highway", &["residential", "unclassified", "road", "living_street", "pedestrian", "service", "tertiary", "secondary", "primary", "trunk"]), json!(["has", "name"])]), "name", c.text, 11.0, 15, None, 250.0);
    path_text(&mut b, all(vec![any_of("highway", &["motorway", "trunk", "primary"]), json!(["has", "ref"])]), "ref", c.text_muted, 10.0, 10, Some(14), 250.0);

    // Points of interest: one symbol per place, the first rule that matches wins.
    let poi = |rules: &[(&str, &[&str], &str, u8)]| -> Value {
        let mut v = vec![json!("case")];
        for (key, vals, sym, minzoom) in rules {
            let cond = if vals.is_empty() { json!(["has", key]) } else { any_of(key, vals) };
            v.push(json!(["all", cond, [">=", ["zoom"], *minzoom]]));
            v.push(json!(format!("s_{sym}")));
        }
        v.push(json!(""));
        Value::Array(v)
    };
    let symbols: Vec<(&str, &[&str], &str, u8)> = vec![
        ("railway", &["station", "halt"], "train", 14),
        ("aeroway", &["aerodrome", "airport"], "airport", 14),
        ("amenity", &["fuel"], "fuel", 14),
        ("amenity", &["charging_station"], "charging", 14),
        ("amenity", &["parking"], "parking", 14),
        ("amenity", &["ferry_terminal"], "ferry", 14),
        ("amenity", &["hospital", "clinic"], "hospital", 16),
        ("amenity", &["pharmacy"], "pharmacy", 16),
        ("amenity", &["restaurant", "fast_food", "food_court", "bbq"], "food", 16),
        ("amenity", &["cafe", "ice_cream"], "cafe", 16),
        ("amenity", &["pub", "bar", "biergarten", "nightclub"], "bar", 16),
        ("amenity", &["doctors", "dentist"], "doctor", 16),
        ("amenity", &["bank", "atm", "bureau_de_change"], "money", 16),
        ("amenity", &["toilets"], "toilets", 16),
        ("amenity", &["school", "kindergarten", "college", "university", "library"], "school", 16),
        ("amenity", &["place_of_worship"], "worship", 16),
        ("amenity", &["police", "fire_station", "townhall", "post_office", "embassy"], "civic", 16),
        ("amenity", &["cinema", "theatre", "arts_centre"], "culture", 16),
        ("amenity", &["bicycle_rental", "bicycle_parking"], "bicycle", 17),
        ("amenity", &["drinking_water", "fountain"], "water", 17),
        ("shop", &["supermarket", "convenience", "bakery", "mall", "department_store"], "shop", 16),
        ("shop", &[], "shop", 17),
        ("tourism", &["hotel", "hostel", "guest_house", "motel", "alpine_hut", "camp_site"], "hotel", 16),
        ("tourism", &["museum", "attraction", "gallery", "zoo", "theme_park"], "museum", 16),
        ("tourism", &["viewpoint"], "viewpoint", 16),
        ("tourism", &["information"], "info", 17),
        ("historic", &["castle", "monument", "memorial", "ruins"], "museum", 16),
        ("highway", &["bus_stop"], "bus", 17),
        ("railway", &["tram_stop"], "tram", 16),
        ("leisure", &["playground", "sports_centre", "swimming_pool", "fitness_centre"], "leisure", 17),
        ("natural", &["peak", "volcano"], "peak", 12),
    ];
    let priority = json!(["case",
        any_of("railway", &["station", "halt"]), 1, any_of("aeroway", &["aerodrome", "airport"]), 1,
        eq("amenity", "fuel"), 2, eq("amenity", "charging_station"), 3, any_of("amenity", &["hospital", "clinic", "parking"]), 4,
        eq("amenity", "pharmacy"), 5, any_of("natural", &["peak", "volcano"]), 5, 10]);
    // Captions under the symbols: names of POIs at 16+, stations, airports and fuel at 14+, peaks at 12+.
    let caption = json!(["case",
        ["all", ["any", any_of("railway", &["station", "halt"]), any_of("aeroway", &["aerodrome", "airport"]), eq("amenity", "fuel")], [">=", ["zoom"], 14]], ["get", "name"],
        ["all", any_of("natural", &["peak", "volcano"]), [">=", ["zoom"], 12]], ["get", "name"],
        [">=", ["zoom"], 16], ["get", "name"],
        ""]);
    b.push(json!({"type": "symbol", "source-layer": "pois", "minzoom": 12,
        "filter": ["!", ["has", "place"]],
        "layout": {"icon-image": poi(&symbols), "icon-size": 1.0, "text-field": caption, "text-size": 10, "text-anchor": "top", "text-offset": [0, 0.9], "text-optional": true, "symbol-sort-key": priority, "text-padding": 2},
        "paint": {"text-color": c.text_muted}}));
    // House numbers and area names.
    b.push(json!({"type": "symbol", "source-layer": "labels", "minzoom": 18, "filter": ["all", ["has", "addr:housenumber"], ["!", ["has", "name"]]],
        "layout": {"text-field": ["get", "addr:housenumber"], "text-size": 9}, "paint": {"text-color": c.text_muted}}));
    b.push(json!({"type": "symbol", "source-layer": "pois", "minzoom": 18, "filter": ["all", ["has", "addr:housenumber"], ["!", ["has", "name"]]],
        "layout": {"text-field": ["get", "addr:housenumber"], "text-size": 9}, "paint": {"text-color": c.text_muted}}));
    b.push(json!({"type": "symbol", "source-layer": "labels", "minzoom": 16, "filter": ["all", ["has", "name"], any_of("leisure", &["park", "garden", "nature_reserve"])],
        "layout": {"text-field": ["get", "name"], "text-size": 11}, "paint": {"text-color": c.text_muted}}));
    b.push(json!({"type": "symbol", "source-layer": "labels", "minzoom": 16, "filter": ["all", ["has", "name"], eq("natural", "water")],
        "layout": {"text-field": ["get", "name"], "text-size": 11}, "paint": {"text-color": c.water_text}}));
    // Places.
    let place = |b: &mut B, v: &str, min: u8, max: Option<u8>, size: f64, color: &str, upper: bool, key: i32| {
        let mut l = json!({"type": "symbol", "source-layer": "pois", "minzoom": min, "filter": eq("place", v),
            "layout": {"text-field": ["get", "name"], "text-size": size, "symbol-sort-key": key},
            "paint": {"text-color": color}});
        if upper {
            l["layout"]["text-transform"] = json!("uppercase");
        }
        if let Some(m) = max {
            l["maxzoom"] = json!(m + 1);
        }
        b.push(l);
    };
    place(&mut b, "country", 0, Some(6), 13.0, c.text_muted, true, 0);
    place(&mut b, "city", 5, Some(15), 15.0, c.place_text, false, 10);
    place(&mut b, "town", 8, Some(16), 13.0, c.place_text, false, 20);
    place(&mut b, "village", 11, None, 12.0, c.text, false, 30);
    place(&mut b, "suburb", 12, Some(16), 12.0, c.text_muted, true, 40);
    place(&mut b, "hamlet", 14, None, 11.0, c.text_muted, false, 50);
    place(&mut b, "locality", 14, None, 11.0, c.text_muted, false, 50);
    place(&mut b, "island", 10, None, 11.0, c.text, false, 60);

    json!({
        "version": 8,
        "name": if night { "MapsCtrl night" } else { "MapsCtrl day" },
        "sources": {SOURCE: {"type": "vector", "tiles": ["mapsctrl://{z}/{x}/{y}"], "minzoom": 0, "maxzoom": crate::map::source::MAX_DATA_ZOOM}},
        "layers": b.layers,
    })
    .to_string()
}

// What the style above draws from zoom levels on, so the tiles below the data zoom carry only what
// shows at their zoom (libshumate evaluates every layer's filter on every feature of its source layer,
// so features that are never drawn still cost time). Keep in step with the layers above.

fn tag<'a>(tags: &'a [mapsforge::Tag], k: &str) -> Option<&'a str> {
    tags.iter().find(|t| t.key == k).map(|t| t.value.as_str())
}

fn min_of(a: Option<u8>, b: Option<u8>) -> Option<u8> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The first zoom at which a closed way is drawn as an area (fill or outline), None when never.
pub fn area_min_zoom(tags: &[mapsforge::Tag]) -> Option<u8> {
    let mut m = None;
    if let Some(v) = tag(tags, "natural") {
        if matches!(v, "issea" | "sea" | "nosea" | "wood" | "scrub" | "heath" | "fell" | "grassland" | "wetland" | "marsh" | "beach" | "scree" | "glacier" | "water") {
            m = min_of(m, Some(0));
        }
    }
    if let Some(v) = tag(tags, "landuse") {
        if matches!(v, "forest" | "wood" | "grass" | "meadow" | "village_green" | "recreation_ground" | "greenfield" | "orchard" | "vineyard" | "allotments" | "farm" | "farmland" | "farmyard" | "residential" | "industrial" | "railway" | "quarry" | "landfill" | "brownfield" | "construction" | "commercial" | "retail" | "cemetery" | "military" | "reservoir" | "basin") {
            m = min_of(m, Some(0));
        }
    }
    if let Some(v) = tag(tags, "leisure") {
        if matches!(v, "park" | "garden" | "common" | "golf_course" | "nature_reserve" | "dog_park" | "playground" | "pitch" | "sports_centre" | "stadium" | "track") {
            m = min_of(m, Some(0));
        } else if matches!(v, "swimming_pool" | "water_park") {
            m = min_of(m, Some(15));
        }
    }
    if tag(tags, "amenity") == Some("grave_yard") {
        m = min_of(m, Some(0));
    }
    match tag(tags, "aeroway") {
        Some("aerodrome" | "airport") => m = min_of(m, Some(10)),
        Some("apron" | "terminal") => m = min_of(m, Some(13)),
        _ => {}
    }
    if matches!(tag(tags, "waterway"), Some("riverbank" | "dock")) {
        m = min_of(m, Some(0));
    }
    if tag(tags, "building").is_some() {
        m = min_of(m, Some(15));
    }
    if matches!(tag(tags, "area"), Some("yes" | "true")) && matches!(tag(tags, "highway"), Some("pedestrian" | "footway" | "service" | "living_street" | "platform")) {
        m = min_of(m, Some(15));
    }
    m
}

/// The first zoom at which a way is drawn as a line or gets a label along it, None when never.
pub fn line_min_zoom(tags: &[mapsforge::Tag], closed: bool) -> Option<u8> {
    let mut m = None;
    let named = tag(tags, "name").is_some();
    match tag(tags, "waterway") {
        Some("river") if !closed => m = min_of(m, Some(8)),
        Some("canal") if !closed => m = min_of(m, Some(10)),
        Some("stream" | "drain") if !closed => m = min_of(m, Some(13)),
        Some("dam") if !closed => m = min_of(m, Some(14)),
        _ => {}
    }
    if named && matches!(tag(tags, "waterway"), Some("river" | "canal")) {
        m = min_of(m, Some(13));
    }
    match tag(tags, "boundary") {
        Some("administrative") => match tag(tags, "admin_level") {
            Some("2") => m = min_of(m, Some(0)),
            Some("4") => m = min_of(m, Some(7)),
            _ => {}
        },
        Some("national_park") => m = min_of(m, Some(9)),
        _ => {}
    }
    if tag(tags, "man_made") == Some("pier") {
        m = min_of(m, Some(14));
    }
    match tag(tags, "aeroway") {
        Some("runway") => m = min_of(m, Some(11)),
        Some("taxiway") => m = min_of(m, Some(13)),
        _ => {}
    }
    match tag(tags, "railway") {
        Some("rail" | "light_rail" | "narrow_gauge" | "preserved" | "funicular" | "monorail") => m = min_of(m, Some(9)),
        Some("subway" | "tram") => m = min_of(m, Some(13)),
        _ => {}
    }
    if tag(tags, "route") == Some("ferry") {
        m = min_of(m, Some(10));
    }
    let hw = tag(tags, "highway");
    if !matches!(tag(tags, "area"), Some("yes" | "true")) {
        let z = match hw {
            Some("footway" | "path" | "pedestrian" | "steps" | "cycleway" | "bridleway") => Some(15),
            Some("track" | "service" | "living_street") => Some(14),
            Some("residential" | "unclassified" | "road" | "tertiary" | "tertiary_link") => Some(11),
            Some("secondary" | "secondary_link") => Some(9),
            Some("primary" | "primary_link") => Some(8),
            Some("trunk" | "trunk_link") => Some(7),
            Some("motorway" | "motorway_link") => Some(5),
            _ => None,
        };
        m = min_of(m, z);
    }
    if matches!(hw, Some("motorway" | "trunk" | "primary")) && tag(tags, "ref").is_some() {
        m = min_of(m, Some(10));
    }
    if matches!(tag(tags, "barrier"), Some("wall" | "city_wall" | "retaining_wall")) {
        m = min_of(m, Some(16));
    }
    m
}

/// The first zoom at which a point of interest shows (symbol, caption or place name).
pub fn poi_min_zoom(tags: &[mapsforge::Tag]) -> Option<u8> {
    if let Some(p) = tag(tags, "place") {
        return match p {
            "country" => Some(0),
            "city" => Some(5),
            "town" => Some(8),
            "island" => Some(10),
            "village" => Some(11),
            "suburb" => Some(12),
            "hamlet" | "locality" => Some(14),
            _ => None,
        };
    }
    let early = matches!(tag(tags, "railway"), Some("station" | "halt"))
        || matches!(tag(tags, "aeroway"), Some("aerodrome" | "airport"))
        || matches!(tag(tags, "amenity"), Some("fuel" | "charging_station" | "parking" | "ferry_terminal"));
    if early {
        Some(14)
    } else if matches!(tag(tags, "natural"), Some("peak" | "volcano")) {
        Some(12)
    } else {
        // Every other symbol, caption and house number shows from zoom 16 on.
        Some(16)
    }
}
