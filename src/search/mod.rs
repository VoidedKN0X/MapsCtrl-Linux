// SPDX-License-Identifier: GPL-3.0-only
//! Offline search over the downloaded Mapsforge POI files (PoiDatabase.kt, SearchRepository.kt): names,
//! addresses, any tag text, categories, and typed coordinates. Nothing is sent anywhere.

pub mod opening_hours;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::geo::{self, LatLon};

/// Anything the place sheet can show: a POI, a saved place, a coordinate or a tapped point.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub name: String,
    pub point: LatLon,
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub saved_id: Option<String>,
}

impl Place {
    pub fn at(name: impl Into<String>, point: LatLon) -> Self {
        Self { name: name.into(), point, tags: BTreeMap::new(), category: None, saved_id: None }
    }
    /// "Avenue de la Madone 4, 98000 Monaco".
    pub fn address(&self) -> Option<String> {
        let t = &self.tags;
        let street = t.get("addr:street").or_else(|| t.get("addr:place"));
        let line1 = [street, t.get("addr:housenumber")].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
        let line2 = [t.get("addr:postcode"), t.get("addr:city")].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
        let s = [line1, line2].into_iter().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(", ");
        (!s.trim().is_empty()).then_some(s)
    }
    /// The main OSM type of the place ("amenity=restaurant" -> "restaurant").
    pub fn kind(&self) -> Option<String> {
        for k in ["amenity", "shop", "tourism", "leisure", "highway", "railway", "public_transport", "historic", "natural", "place", "office", "healthcare", "sport", "man_made", "aeroway", "emergency", "craft"] {
            if let Some(v) = self.tags.get(k) {
                return Some(v.clone());
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
pub struct SearchResult {
    pub place: Place,
    pub distance: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickCategory {
    Food,
    Fuel,
    Charging,
    Parking,
    Supermarket,
    Hotel,
    Pharmacy,
    Atm,
    Toilets,
    Transport,
}

impl QuickCategory {
    pub const ALL: [QuickCategory; 10] = [Self::Food, Self::Fuel, Self::Charging, Self::Parking, Self::Supermarket, Self::Hotel, Self::Pharmacy, Self::Atm, Self::Toilets, Self::Transport];
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Food => &["Restaurants", "Fast food restaurants", "Cafes", "Pubs", "Bars"],
            Self::Fuel => &["Fuel stations"],
            Self::Charging => &["Electric vehicle charging facilities"],
            Self::Parking => &["Car parking places"],
            Self::Supermarket => &["Supermarkets", "Convenience"],
            Self::Hotel => &["Hotels"],
            Self::Pharmacy => &["Pharmacies", "Hospitals"],
            Self::Atm => &["ATMs and cash points", "Banks"],
            Self::Toilets => &["Public toilets"],
            Self::Transport => &["Stations", "Bus stops", "Platforms", "Stop positions"],
        }
    }
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Food => t("Food"),
            Self::Fuel => t("Fuel"),
            Self::Charging => t("Charging"),
            Self::Parking => t("Parking"),
            Self::Supermarket => t("Groceries"),
            Self::Hotel => t("Hotels"),
            Self::Pharmacy => t("Pharmacy"),
            Self::Atm => t("Cash"),
            Self::Toilets => t("Toilets"),
            Self::Transport => t("Transport"),
        }
    }
}

#[derive(Clone, Debug)]
struct Hit {
    id: i64,
    point: LatLon,
    tags: BTreeMap<String, String>,
    categories: Vec<i64>,
    source: String,
}

struct Category {
    names: BTreeMap<String, String>,
    parent: Option<i64>,
}
impl Category {
    fn label(&self, lang: &str) -> String {
        self.names.get(lang).or_else(|| self.names.get("en")).or_else(|| self.names.values().next()).cloned().unwrap_or_default()
    }
}

/// One Mapsforge POI file (SQLite with an R-tree, categories and, in newer files, a trigram index). Read-only.
struct PoiDb {
    conn: rusqlite::Connection,
    name: String,
    categories: HashMap<i64, Category>,
    has_fts: bool,
}

fn parse_tags(data: &str) -> BTreeMap<String, String> {
    data.split(['\r', '\n'])
        .filter_map(|kv| {
            let i = kv.find('=')?;
            (i > 0).then(|| (kv[..i].to_string(), kv[i + 1..].to_string()))
        })
        .collect()
}

/// Lower case without accents: "Café Paris" -> "cafe paris".
pub fn normalize(s: &str) -> String {
    let d = gtk::glib::normalize(s.to_lowercase(), gtk::glib::NormalizeMode::All);
    d.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect::<String>().trim().to_string()
}

impl PoiDb {
    fn open(path: &PathBuf) -> Option<Self> {
        let conn = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
        let mut categories = HashMap::new();
        if let Ok(mut st) = conn.prepare("SELECT id, name, parent FROM poi_categories") {
            let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<i64>>(2)?)));
            for (id, raw, parent) in rows.into_iter().flatten().flatten() {
                let mut names = parse_tags(&raw);
                if names.is_empty() {
                    names.insert("en".into(), raw);
                }
                categories.insert(id, Category { names, parent });
            }
        }
        let has_fts = conn.prepare("SELECT rowid FROM poi_data_fts WHERE data LIKE ? LIMIT 1").and_then(|mut s| s.query_row(["%abc%"], |_| Ok(())).or_else(|e| if matches!(e, rusqlite::Error::QueryReturnedNoRows) { Ok(()) } else { Err(e) })).is_ok();
        Some(Self { conn, name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), categories, has_fts })
    }

    fn query(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Vec<Hit> {
        let Ok(mut st) = self.conn.prepare(sql) else { return vec![] };
        let rows = st.query_map(args, |r| {
            let data: String = r.get(1)?;
            Ok(Hit { id: r.get(0)?, point: LatLon::new(r.get(2)?, r.get(3)?), tags: parse_tags(&data), categories: vec![], source: self.name.clone() })
        });
        let mut hits: Vec<Hit> = rows.into_iter().flatten().flatten().collect();
        if hits.is_empty() {
            return hits;
        }
        let mut cats: HashMap<i64, Vec<i64>> = HashMap::new();
        for chunk in hits.chunks(500) {
            let ids = chunk.iter().map(|h| h.id.to_string()).collect::<Vec<_>>().join(",");
            if let Ok(mut st) = self.conn.prepare(&format!("SELECT id, category FROM poi_category_map WHERE id IN ({ids})")) {
                for (id, c) in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).into_iter().flatten().flatten() {
                    cats.entry(id).or_default().push(c);
                }
            }
        }
        for h in hits.iter_mut() {
            h.categories = cats.remove(&h.id).unwrap_or_default();
        }
        hits
    }

    fn search_text(&self, words: &[String]) -> Vec<Hit> {
        let usable: Vec<&String> = words.iter().filter(|w| w.chars().count() >= 2).collect();
        if usable.is_empty() {
            return vec![];
        }
        let (from, id_col) = if self.has_fts && usable.iter().all(|w| w.chars().count() >= 3) { ("poi_data_fts f", "f.rowid") } else { ("poi_data f", "f.id") };
        let wh = usable.iter().map(|_| "f.data LIKE ?").collect::<Vec<_>>().join(" AND ");
        let sql = format!("SELECT d.id, d.data, i.minLat, i.minLon FROM {from} JOIN poi_data d ON d.id = {id_col} JOIN poi_index i ON i.id = d.id WHERE {wh} LIMIT 300");
        let pats: Vec<String> = usable.iter().map(|w| format!("%{}%", w.replace(['%', '_'], ""))).collect();
        let args: Vec<&dyn rusqlite::ToSql> = pats.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
        self.query(&sql, &args)
    }

    fn in_categories(&self, ids: &HashSet<i64>, s: f64, w: f64, n: f64, e: f64) -> Vec<Hit> {
        if ids.is_empty() {
            return vec![];
        }
        let list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
        let sql = format!("SELECT DISTINCT d.id, d.data, i.minLat, i.minLon FROM poi_index i JOIN poi_category_map m ON m.id = i.id JOIN poi_data d ON d.id = i.id WHERE i.minLat <= ? AND i.maxLat >= ? AND i.minLon <= ? AND i.maxLon >= ? AND m.category IN ({list}) LIMIT 300");
        self.query(&sql, &[&n, &s, &e, &w])
    }

    fn in_box(&self, s: f64, w: f64, n: f64, e: f64) -> Vec<Hit> {
        self.query("SELECT d.id, d.data, i.minLat, i.minLon FROM poi_index i JOIN poi_data d ON d.id = i.id WHERE i.minLat <= ? AND i.maxLat >= ? AND i.minLon <= ? AND i.maxLon >= ? LIMIT 50", &[&n, &s, &e, &w])
    }

    fn with_tag(&self, tag: &str, s: f64, w: f64, n: f64, e: f64) -> Vec<Hit> {
        let pat = format!("%{tag}%");
        let (k, v) = tag.split_once('=').unwrap_or((tag, ""));
        self.query("SELECT d.id, d.data, i.minLat, i.minLon FROM poi_index i JOIN poi_data d ON d.id = i.id WHERE i.minLat <= ? AND i.maxLat >= ? AND i.minLon <= ? AND i.maxLon >= ? AND d.data LIKE ? LIMIT 500", &[&n, &s, &e, &w, &pat])
            .into_iter()
            .filter(|h| h.tags.get(k).map(|x| x == v).unwrap_or(false))
            .collect()
    }

    fn with_children(&self, roots: &HashSet<i64>) -> HashSet<i64> {
        let mut out = roots.clone();
        loop {
            let mut grew = false;
            for (id, c) in &self.categories {
                if c.parent.is_some_and(|p| out.contains(&p)) && out.insert(*id) {
                    grew = true;
                }
            }
            if !grew {
                return out;
            }
        }
    }

    fn nearby_in(&self, ids: &HashSet<i64>, near: LatLon) -> Vec<Hit> {
        if ids.is_empty() {
            return vec![];
        }
        let mut result = vec![];
        for km in [1.5, 5.0, 20.0, 80.0] {
            let dlat = km / 111.0;
            let dlon = km / (111.0 * near.lat.to_radians().cos().max(0.1));
            result = self.in_categories(ids, near.lat - dlat, near.lon - dlon, near.lat + dlat, near.lon + dlon);
            if result.len() >= 25 {
                break;
            }
        }
        result
    }

    fn to_place(&self, h: &Hit) -> Place {
        let lang = crate::i18n::language();
        let cat = h.categories.iter().find_map(|c| self.categories.get(c)).map(|c| c.label(lang));
        let t = &h.tags;
        let name = t
            .get(&format!("name:{lang}"))
            .or_else(|| t.get("name"))
            .or_else(|| t.get("brand"))
            .or_else(|| t.get("operator"))
            .cloned()
            .or_else(|| {
                let s = [t.get("addr:street"), t.get("addr:housenumber")].into_iter().flatten().cloned().collect::<Vec<_>>().join(" ");
                (!s.trim().is_empty()).then_some(s)
            })
            .or_else(|| cat.clone())
            .unwrap_or_else(|| h.point.format());
        let mut tags = t.clone();
        tags.remove("normalized_name");
        Place { name, point: h.point, tags, category: cat, saved_id: None }
    }
}

type Db = Arc<Mutex<PoiDb>>;
static OPEN: Mutex<Option<HashMap<PathBuf, Db>>> = Mutex::new(None);

/// The open POI files for the downloaded maps (opened as needed, closed when a map is gone).
fn databases() -> Vec<Db> {
    let files = crate::data::maps::poi_files();
    let mut g = OPEN.lock().unwrap();
    let open = g.get_or_insert_with(HashMap::new);
    open.retain(|k, _| files.contains(k));
    files
        .iter()
        .filter_map(|f| {
            if let Some(d) = open.get(f) {
                return Some(d.clone());
            }
            let d = Arc::new(Mutex::new(PoiDb::open(f)?));
            open.insert(f.clone(), d.clone());
            Some(d)
        })
        .collect()
}

/// Closes the POI files (a map was added or deleted).
pub fn reset() {
    OPEN.lock().unwrap().take();
}

pub fn has_search_data() -> bool {
    !crate::data::maps::poi_files().is_empty()
}

/// Searches everything (blocking: call it off the main thread).
pub fn search(query: &str, near: Option<LatLon>) -> Vec<SearchResult> {
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    if let Some(p) = geo::parse_coordinates(q) {
        return vec![SearchResult { place: Place::at(p.format(), p), distance: near.map(|n| geo::distance(n, p)) }];
    }
    let norm = normalize(q);
    let words: Vec<String> = norm.split([' ', ',', '\t']).filter(|w| !w.is_empty()).map(str::to_string).collect();
    let text_words: Vec<String> = words.iter().filter(|w| w.chars().any(char::is_alphabetic)).cloned().collect();
    let numbers: Vec<String> = words.iter().filter(|w| w.chars().all(|c| c.is_ascii_digit())).cloned().collect();
    let mut seen = HashSet::new();
    let mut scored = vec![];
    for db in databases() {
        let db = db.lock().unwrap();
        let mut hits = if text_words.is_empty() { vec![] } else { db.search_text(&text_words) };
        if norm.chars().count() >= 4 {
            if let Some(near) = near {
                let cats: HashSet<i64> = db.categories.iter().filter(|(_, c)| c.names.values().any(|n| normalize(n).contains(&norm))).map(|(id, _)| *id).collect();
                if !cats.is_empty() {
                    hits.extend(db.nearby_in(&db.with_children(&cats), near));
                }
            }
        }
        for h in hits {
            if !seen.insert(format!("{}{}", h.source, h.id)) {
                continue;
            }
            let n = h.tags.get("normalized_name").cloned().or_else(|| h.tags.get("name").map(|s| normalize(s))).unwrap_or_default();
            let first = text_words.first().cloned().unwrap_or(norm.clone());
            let mut score = if n == norm {
                0
            } else if n.starts_with(&norm) {
                1
            } else if n.split([' ', '-']).any(|w| w.starts_with(&first)) {
                2
            } else if n.contains(&norm) {
                3
            } else {
                5
            };
            if !numbers.is_empty() {
                score = if h.tags.get("addr:housenumber").is_some_and(|hn| numbers.contains(hn)) { score.min(1) } else { score + 3 };
            }
            let place = db.to_place(&h);
            let d = near.map(|n| geo::distance(n, h.point));
            scored.push((score, d.unwrap_or(0.0), SearchResult { place, distance: d }));
        }
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)));
    scored.into_iter().take(80).map(|s| s.2).collect()
}

/// A quick category near `near`.
pub fn category(cat: QuickCategory, near: LatLon) -> Vec<SearchResult> {
    let mut out: Vec<SearchResult> = vec![];
    for db in databases() {
        let db = db.lock().unwrap();
        let roots: HashSet<i64> = db.categories.iter().filter(|(_, c)| c.names.get("en").is_some_and(|n| cat.names().contains(&n.as_str()))).map(|(id, _)| *id).collect();
        for h in db.nearby_in(&db.with_children(&roots), near) {
            let p = db.to_place(&h);
            out.push(SearchResult { distance: Some(geo::distance(near, p.point)), place: p });
        }
    }
    out.sort_by(|a, b| a.distance.partial_cmp(&b.distance).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(80);
    out
}

/// The named POI closest to `p` within `radius` metres (a tap on the map).
pub fn nearest(p: LatLon, radius: f64) -> Option<Place> {
    let dlat = radius / 111_000.0;
    let dlon = radius / (111_000.0 * p.lat.to_radians().cos().max(0.1));
    let mut best: Option<(f64, Place)> = None;
    for db in databases() {
        let db = db.lock().unwrap();
        for h in db.in_box(p.lat - dlat, p.lon - dlon, p.lat + dlat, p.lon + dlon) {
            if h.tags.get("name").is_none() && h.tags.get("addr:housenumber").is_none() {
                continue;
            }
            let d = geo::distance(p, h.point);
            if d <= radius && best.as_ref().is_none_or(|b| d < b.0) {
                best = Some((d, db.to_place(&h)));
            }
        }
    }
    best.map(|b| b.1)
}

/// Speed cameras in the search data inside a box.
pub fn speed_cameras(s: f64, w: f64, n: f64, e: f64) -> Vec<LatLon> {
    databases().iter().flat_map(|db| db.lock().unwrap().with_tag("highway=speed_camera", s, w, n, e).into_iter().map(|h| h.point).collect::<Vec<_>>()).collect()
}
