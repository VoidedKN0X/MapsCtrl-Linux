// SPDX-License-Identifier: GPL-3.0-only
//! Maps from download.mapsforge.org (MapRepository.kt): browsing the server's folders, downloads with
//! progress, updates, deleting, and importing a .map file you already have.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::bus::{emit, Topic};
use crate::data::{data_dir, directory, http};

pub const MAPS_BASE: &str = "https://download.mapsforge.org/maps/v5/";
pub const POIS_BASE: &str = "https://download.mapsforge.org/pois/v5/";

/// The map server's address. Test builds can point it at a stand-in (MAPSCTRL_MAPS_BASE, with the
/// points of interest under MAPSCTRL_POIS_BASE).
fn maps_base() -> String {
    crate::hook!("MAPSCTRL_MAPS_BASE").unwrap_or_else(|_| MAPS_BASE.to_string())
}

fn pois_base() -> String {
    crate::hook!("MAPSCTRL_POIS_BASE").unwrap_or_else(|_| POIS_BASE.to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMap {
    /// Server path without extension ("europe/monaco"); "imported/<name>" for imported files.
    pub path: String,
    pub name: String,
    pub map_bytes: u64,
    #[serde(default)]
    pub poi_bytes: u64,
    #[serde(default)]
    pub server_date: Option<String>,
    #[serde(default)]
    pub installed_at: i64,
    #[serde(default)]
    pub imported: bool,
}

#[derive(Clone, Debug)]
pub struct CatalogItem {
    pub path: String,
    pub name: String,
    pub is_folder: bool,
    pub map_bytes: Option<u64>,
    pub poi_bytes: Option<u64>,
    pub modified: Option<String>,
}

#[derive(Clone, Debug)]
pub enum DownloadState {
    Running { done: u64, total: i64, search_data: bool },
    Failed(String),
}

#[derive(Default)]
struct State {
    installed: Vec<InstalledMap>,
    downloads: BTreeMap<String, DownloadState>,
    updates: BTreeSet<String>,
    cancel: BTreeMap<String, Arc<AtomicBool>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

fn maps_dir() -> PathBuf {
    data_dir().join("maps")
}
fn poi_dir() -> PathBuf {
    data_dir().join("poi")
}
fn index_file() -> PathBuf {
    maps_dir().join("installed.json")
}
fn file_key(path: &str) -> String {
    path.replace('/', "~")
}
pub fn map_file(path: &str) -> PathBuf {
    maps_dir().join(file_key(path) + ".map")
}
pub fn poi_file(path: &str) -> PathBuf {
    poi_dir().join(file_key(path) + ".poi")
}

/// Reads the list of downloaded maps and cleans up half-finished downloads. Call once at start.
pub fn init() {
    let _ = std::fs::create_dir_all(maps_dir());
    let _ = std::fs::create_dir_all(poi_dir());
    let list: Vec<InstalledMap> = std::fs::read(index_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let list: Vec<InstalledMap> = list.into_iter().filter(|m| map_file(&m.path).exists()).collect();
    with(|s| s.installed = list);
    for d in [maps_dir(), poi_dir()] {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if http::is_partial(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

pub fn installed() -> Vec<InstalledMap> {
    with(|s| s.installed.clone())
}
pub fn downloads() -> BTreeMap<String, DownloadState> {
    with(|s| s.downloads.clone())
}
pub fn updates() -> BTreeSet<String> {
    with(|s| s.updates.clone())
}
pub fn map_files() -> Vec<PathBuf> {
    installed().iter().map(|m| map_file(&m.path)).filter(|f| f.exists()).collect()
}
pub fn poi_files() -> Vec<PathBuf> {
    installed().iter().map(|m| poi_file(&m.path)).filter(|f| f.exists()).collect()
}
pub fn any_running() -> bool {
    with(|s| s.downloads.values().any(|d| matches!(d, DownloadState::Running { .. })))
}

fn save(transform: impl FnOnce(&mut Vec<InstalledMap>)) {
    let list = with(|s| {
        transform(&mut s.installed);
        s.installed.sort_by_key(|m| m.name.to_lowercase());
        s.installed.clone()
    });
    if let Ok(j) = serde_json::to_vec(&list) {
        let tmp = index_file().with_extension("json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, index_file());
        }
    }
    emit(Topic::Maps);
}

fn folder_of(path: &str) -> String {
    match path.rfind('/') {
        Some(i) => format!("{}/", &path[..i]),
        None => String::new(),
    }
}

/// The regions and folders in `folder` ("" for the top, "europe/"). Runs on Tokio.
pub async fn browse(folder: String) -> anyhow::Result<Vec<CatalogItem>> {
    let (mu, pu) = (format!("{}{folder}", maps_base()), format!("{}{folder}", pois_base()));
    let (maps, pois) = tokio::join!(http::get_text(&mu), http::get_text(&pu));
    let entries = directory::parse(&maps?);
    let poi_sizes: BTreeMap<String, Option<u64>> = pois.map(|p| directory::parse(&p)).unwrap_or_default().into_iter().filter(|e| e.name.ends_with(".poi")).map(|e| (e.name.trim_end_matches(".poi").to_string(), e.bytes)).collect();
    let dates: BTreeMap<String, Option<String>> = entries.iter().filter(|e| e.name.ends_with(".map")).map(|e| (format!("{folder}{}", e.name.trim_end_matches(".map")), e.modified.clone())).collect();
    let newer: Vec<String> = installed().into_iter().filter(|m| dates.get(&m.path).is_some_and(|d| *d != m.server_date)).map(|m| m.path).collect();
    if !newer.is_empty() {
        with(|s| s.updates.extend(newer));
        emit(Topic::Maps);
    }
    let mut out: Vec<CatalogItem> = entries
        .into_iter()
        .filter_map(|e| {
            if e.is_dir {
                Some(CatalogItem { path: format!("{folder}{}", e.name), name: directory::display_name(&e.name), is_folder: true, map_bytes: None, poi_bytes: None, modified: e.modified })
            } else if let Some(base) = e.name.strip_suffix(".map") {
                Some(CatalogItem { path: format!("{folder}{base}"), name: directory::display_name(base), is_folder: false, map_bytes: e.bytes, poi_bytes: poi_sizes.get(base).copied().flatten(), modified: e.modified })
            } else {
                None
            }
        })
        .collect();
    out.sort_by_key(|i| (!i.is_folder, i.name.to_lowercase()));
    Ok(out)
}

/// Asks the server for newer versions of every downloaded map.
pub async fn check_updates() {
    let folders: BTreeSet<String> = installed().iter().filter(|m| !m.imported).map(|m| folder_of(&m.path)).collect();
    for f in folders {
        let _ = browse(f).await;
    }
}

pub fn download(item: CatalogItem, with_search: bool) {
    if item.is_folder || with(|s| matches!(s.downloads.get(&item.path), Some(DownloadState::Running { .. }))) {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let path = item.path.clone();
    with(|s| {
        s.downloads.insert(path.clone(), DownloadState::Running { done: 0, total: item.map_bytes.map(|b| b as i64).unwrap_or(-1), search_data: false });
        s.cancel.insert(path.clone(), cancel.clone());
    });
    emit(Topic::Downloads);
    crate::rt::rt().spawn(async move {
        let p2 = path.clone();
        let progress = move |search: bool| {
            let p = p2.clone();
            move |done: u64, total: i64| {
                with(|s| {
                    if s.downloads.contains_key(&p) {
                        s.downloads.insert(p.clone(), DownloadState::Running { done, total, search_data: search });
                    }
                });
                emit(Topic::Downloads);
            }
        };
        let dest = map_file(&path);
        let r = http::download(&format!("{}{path}.map", maps_base()), &dest, &cancel, &progress(false)).await;
        let result = match r {
            Ok(()) => {
                let mut poi_bytes = 0;
                if with_search {
                    let poi = poi_file(&path);
                    match http::download(&format!("{}{path}.poi", pois_base()), &poi, &cancel, &progress(true)).await {
                        Ok(()) => poi_bytes = std::fs::metadata(&poi).map(|m| m.len()).unwrap_or(0),
                        Err(e) if http::is_cancelled(&e) => {
                            cleanup(&path);
                            return;
                        }
                        Err(_) => {}
                    }
                }
                let entry = InstalledMap { path: path.clone(), name: item.name.clone(), map_bytes: std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0), poi_bytes, server_date: item.modified.clone(), installed_at: crate::fmt::now_ms(), imported: false };
                save(|l| {
                    l.retain(|m| m.path != path);
                    l.push(entry);
                });
                with(|s| {
                    s.updates.remove(&path);
                    s.downloads.remove(&path);
                    s.cancel.remove(&path);
                });
                crate::search::reset();
                Ok(())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            if http::is_cancelled(&e) {
                cleanup(&path);
            } else {
                with(|s| {
                    s.downloads.insert(path.clone(), DownloadState::Failed(http::describe(&e)));
                    s.cancel.remove(&path);
                });
            }
        }
        emit(Topic::Downloads);
        emit(Topic::Maps);
    });
}

fn cleanup(path: &str) {
    http::discard_partial(&map_file(path));
    http::discard_partial(&poi_file(path));
    with(|s| {
        s.downloads.remove(path);
        s.cancel.remove(path);
    });
    emit(Topic::Downloads);
}

/// Updates a downloaded map to the server's current version.
pub fn update(m: InstalledMap, with_search: bool) {
    crate::rt::rt().spawn(async move {
        let item = browse(folder_of(&m.path)).await.ok().and_then(|l| l.into_iter().find(|i| i.path == m.path));
        match item {
            Some(i) => {
                let ws = with_search || m.poi_bytes > 0;
                gtk::glib::MainContext::default().invoke(move || download(i, ws));
            }
            None => {
                with(|s| s.downloads.insert(m.path.clone(), DownloadState::Failed("not on the server".into())));
                emit(Topic::Downloads);
            }
        }
    });
}

pub fn cancel(path: &str) {
    if let Some(c) = with(|s| s.cancel.get(path).cloned()) {
        c.store(true, Ordering::Relaxed);
    }
    with(|s| {
        s.downloads.remove(path);
    });
    emit(Topic::Downloads);
}

pub fn dismiss_error(path: &str) {
    with(|s| s.downloads.remove(path));
    emit(Topic::Downloads);
}

pub fn delete(path: &str) {
    let _ = std::fs::remove_file(map_file(path));
    let _ = std::fs::remove_file(poi_file(path));
    save(|l| l.retain(|m| m.path != path));
    crate::search::reset();
}

/// Copies a .map file you picked. Returns its name, or None when it isn't a Mapsforge map.
pub fn import(src: &Path) -> Option<String> {
    let display = src.file_stem()?.to_string_lossy().to_string();
    let base: String = display.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).take(60).collect();
    let base = if base.is_empty() { "map".to_string() } else { base };
    let path = format!("imported/{base}");
    let dest = map_file(&path);
    let tmp = http::part_file(&dest);
    std::fs::copy(src, &tmp).ok()?;
    let mut magic = [0u8; 20];
    use std::io::Read;
    let ok = std::fs::File::open(&tmp).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && &magic == b"mapsforge binary OSM";
    if !ok {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    let _ = std::fs::remove_file(&dest);
    std::fs::rename(&tmp, &dest).ok()?;
    let name = directory::display_name(&base);
    let entry = InstalledMap { path: path.clone(), name: name.clone(), map_bytes: std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0), poi_bytes: 0, server_date: None, installed_at: crate::fmt::now_ms(), imported: true };
    save(|l| {
        l.retain(|m| m.path != path);
        l.push(entry);
    });
    Some(name)
}
