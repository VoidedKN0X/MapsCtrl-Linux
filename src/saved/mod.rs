// SPDX-License-Identifier: GPL-3.0-only
//! Saved places and tracks, recent searches (SavedRepository.kt), GPX (Gpx.kt) and track recording
//! (TrackRecorder.kt).
//!
//! Everything is in one JSON file in the app's data folder, encrypted at rest (AES-256-GCM) with a data key
//! kept in the keyring (the Linux stand-in for the Android Keystore). A file that is encrypted but can't be
//! opened is never written over: the app says so and offers to try again or start empty.

pub mod gpx;
pub mod recorder;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::bus::{emit, Topic};
use crate::data::keys;
use crate::geo::{self, LatLon};
use crate::intact;
use crate::search::Place;

pub const ROLE_HOME: &str = "home";
pub const ROLE_WORK: &str = "work";
const MAX_RECENT: usize = 15;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedPlace {
    pub id: String,
    pub name: String,
    pub point: LatLon,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub role: Option<String>,
}

impl SavedPlace {
    pub fn new(p: &Place) -> Self {
        Self { id: uuid::Uuid::new_v4().to_string(), name: p.name.clone(), point: p.point, note: String::new(), tags: p.tags.clone(), category: p.category.clone(), created: crate::fmt::now_ms(), role: None }
    }
    pub fn to_place(&self) -> Place {
        Place { name: self.name.clone(), point: self.point, tags: self.tags.clone(), category: self.category.clone(), saved_id: Some(self.id.clone()) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedTrack {
    pub id: String,
    pub name: String,
    pub segments: Vec<Vec<LatLon>>,
    /// Epoch millis per point (same shape as segments), when recorded here.
    #[serde(default)]
    pub times: Vec<Vec<Option<i64>>>,
    #[serde(default)]
    pub created: i64,
    #[serde(default = "yes")]
    pub visible: bool,
    #[serde(default)]
    pub elevations: Vec<Vec<Option<f32>>>,
}

fn yes() -> bool {
    true
}

impl SavedTrack {
    pub fn length_m(&self) -> f64 {
        self.segments.iter().map(|s| s.windows(2).map(|w| geo::distance(w[0], w[1])).sum::<f64>()).sum()
    }
    /// The heights flattened along the segments, or empty when not every segment has them.
    pub fn flat_elevations(&self) -> Vec<Option<f32>> {
        if self.elevations.len() == self.segments.len() && self.elevations.iter().zip(&self.segments).all(|(e, s)| e.len() == s.len()) {
            self.elevations.iter().flatten().copied().collect()
        } else {
            vec![]
        }
    }
    pub fn points(&self) -> Vec<LatLon> {
        self.segments.iter().flatten().copied().collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct SavedFile {
    #[serde(default)]
    places: Vec<SavedPlace>,
    #[serde(default)]
    tracks: Vec<SavedTrack>,
    #[serde(default)]
    recent: Vec<Place>,
}

#[derive(Default)]
struct State {
    data: SavedFile,
    ready: bool,
    unreadable: bool,
    /// [unreadable] only because the keyring didn't answer: nothing is known about the file then.
    silent: bool,
    recent_pending: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

const MAGIC: &[u8] = b"MCSEALED1";

fn file() -> PathBuf {
    crate::data::data_dir().join("saved.json")
}
fn tmp() -> PathBuf {
    crate::data::data_dir().join("saved.json.tmp")
}

fn is_sealed(b: &[u8]) -> bool {
    b.starts_with(MAGIC)
}

/// Why the saved file doesn't open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shut {
    /// The keyring didn't answer: it may open in a moment.
    Silent,
    /// The keyring has no key for it, or one that doesn't fit, or it can't be read.
    Unreadable,
}

/// What [b] holds; [key] is what the keyring says about the key to it.
fn plain_of(b: &[u8], key: &Result<Option<[u8; 32]>, ()>) -> Result<Vec<u8>, Shut> {
    if !is_sealed(b) {
        return Ok(b.to_vec());
    }
    let key = key.map_err(|_| Shut::Silent)?.ok_or(Shut::Unreadable)?;
    keys::open(&key, &b[MAGIC.len()..]).ok_or(Shut::Unreadable)
}

fn decode(b: &[u8]) -> Option<SavedFile> {
    serde_json::from_slice(b).ok()
}

/// A copy is kept (intact.rs) before the file goes.
fn set_aside(f: &Path) {
    if intact::damaged(f) == intact::State::Damaged {
        let _ = std::fs::remove_file(f);
    }
}

/// The bytes that go in the file: encrypted when the keyring gives the key.
fn sealed_or_plain(plain: Vec<u8>) -> Vec<u8> {
    match keys::get(keys::DATA, true).ok().flatten() {
        Some(key) => {
            let mut out = MAGIC.to_vec();
            out.extend(keys::seal(&key, &plain));
            out
        }
        None => {
            crate::data::later::later(seal_now);
            plain
        }
    }
}

/// Reads the file. Err: it's encrypted and can't be opened (left untouched).
fn load() -> Result<SavedFile, Shut> {
    let sealed = [file(), tmp()].iter().any(|f| std::fs::read(f).is_ok_and(|b| is_sealed(&b)));
    let key = if sealed { keys::get(keys::DATA, false) } else { Ok(None) };
    if !file().exists() && tmp().exists() {
        if let Ok(b) = std::fs::read(tmp()) {
            if plain_of(&b, &key).ok().and_then(|p| decode(&p)).is_some() {
                let _ = std::fs::rename(tmp(), file());
            }
        }
    }
    // (There, but it can't be read: never taken for "nothing saved".)
    let Some(bytes) = intact::bytes(&file()).map_err(|_| Shut::Unreadable)? else { return Ok(SavedFile::default()) };
    let sealed = is_sealed(&bytes);
    let plain = plain_of(&bytes, &key)?;
    // What can't be read costs only itself, and a copy of the whole file is kept.
    let (data, state) = intact::parse::<SavedFile>(&file(), &plain);
    match state {
        intact::State::Untouchable => return Err(Shut::Unreadable),
        intact::State::Damaged => {
            let _ = intact::write(&file(), &sealed_or_plain(serde_json::to_vec(&data).unwrap_or_default()));
        }
        _ if !sealed => {
            let _ = intact::write(&file(), &sealed_or_plain(plain));
        }
        _ => {}
    }
    Ok(data)
}

/// Opens the saved file (blocking: the keyring). Call once at start, off the main thread.
pub fn open() {
    let read = |s: &State| s.ready && !s.unreadable;
    if with(|s| read(s)) {
        return;
    }
    let loaded = load();
    with(|s| {
        // (Read by "Try again" meanwhile.)
        if read(s) {
            return;
        }
        s.unreadable = loaded.is_err();
        s.silent = matches!(loaded, Err(Shut::Silent));
        if let Ok(d) = loaded {
            s.data = d;
        }
        s.ready = true;
    });
    emit(Topic::Saved);
    if silent() {
        again();
    }
}

/// The keyring didn't answer: the file is read as soon as it does (its password question isn't shown again for that,
/// see guard.rs).
fn again() {
    static AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if AGAIN.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let mut wait = 3;
        while silent() {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            if silent() {
                open();
            }
            wait = (wait * 2).min(30);
        }
        AGAIN.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// Tries again after the file couldn't be opened. The keyring may show its password question again.
pub fn retry() {
    crate::data::guard::ask_again();
    crate::rt::rt().spawn_blocking(open);
}

/// Gives up on a file that can't be opened: it's set aside, not deleted, and the lists start empty.
pub fn start_empty() {
    if !unreadable() || silent() {
        return;
    }
    set_aside(&file());
    if file().exists() {
        return;
    }
    with(|s| {
        s.data = SavedFile::default();
        s.unreadable = false;
    });
    emit(Topic::Saved);
}

/// Something changed here couldn't be written (a full phone).
static NOT_SAVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once after that, for the window that tells you.
pub fn take_not_saved() -> bool {
    NOT_SAVED.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// The file is encrypted when it's still an ordinary one and the keyring answers. False: not yet.
pub fn seal_now() -> bool {
    // (Not read yet: what is in the file isn't known here, and the empty lists must never go over it.)
    if !ready() {
        return false;
    }
    match intact::bytes(&file()) {
        Ok(Some(b)) if !is_sealed(&b) => keys::get(keys::DATA, true).is_ok_and(|k| k.is_some()) && write(),
        _ => true,
    }
}

fn write() -> bool {
    static WRITING: Mutex<()> = Mutex::new(());
    let _g = WRITING.lock().unwrap();
    let (ready, unreadable, data) = with(|s| (s.ready, s.unreadable, s.data.clone()));
    if !ready {
        return false;
    }
    if unreadable {
        return true;
    }
    let plain = serde_json::to_vec(&data).unwrap_or_default();
    intact::write(&file(), &sealed_or_plain(plain)).is_ok()
}

/// One change, written straight away (off the main thread).
fn change(f: impl FnOnce(&mut SavedFile)) {
    // (The page over the map says that the keyring is waited for; a change that got through before it is said too.)
    if !ready() || unreadable() {
        NOT_SAVED.store(true, std::sync::atomic::Ordering::SeqCst);
        emit(Topic::Saved);
        return;
    }
    let ok = with(|s| {
        if s.unreadable || !s.ready {
            return false;
        }
        f(&mut s.data);
        s.recent_pending = false;
        true
    });
    if ok {
        emit(Topic::Saved);
        crate::rt::rt().spawn_blocking(|| {
            if !write() {
                NOT_SAVED.store(true, std::sync::atomic::Ordering::SeqCst);
                emit(Topic::Saved);
            }
        });
    }
}

pub fn ready() -> bool {
    with(|s| s.ready)
}
pub fn unreadable() -> bool {
    with(|s| s.unreadable)
}
/// [unreadable] only because the keyring doesn't answer.
pub fn silent() -> bool {
    with(|s| s.unreadable && s.silent)
}
pub fn places() -> Vec<SavedPlace> {
    with(|s| s.data.places.clone())
}
pub fn tracks() -> Vec<SavedTrack> {
    with(|s| s.data.tracks.clone())
}
pub fn recent() -> Vec<Place> {
    with(|s| s.data.recent.clone())
}

/// The saved entry for a place (by id, else by name and point).
pub fn entry_for(p: &Place) -> Option<SavedPlace> {
    let ps = places();
    ps.iter().find(|s| Some(&s.id) == p.saved_id.as_ref()).or_else(|| ps.iter().find(|s| s.point == p.point && s.name == p.name)).cloned()
}

pub fn save(p: &Place) {
    let sp = entry_for(p).map(|mut e| {
        e.name = p.name.clone();
        e
    }).unwrap_or_else(|| SavedPlace::new(p));
    change(|d| {
        d.places.retain(|x| x.id != sp.id);
        d.places.push(sp);
    });
}

pub fn update_place(p: SavedPlace) {
    change(|d| {
        for x in d.places.iter_mut() {
            if x.id == p.id {
                *x = p.clone();
            }
        }
    });
}

pub fn delete_place(id: &str) {
    let id = id.to_string();
    change(|d| d.places.retain(|x| x.id != id));
}

/// Makes `place` your Home or Work; it's saved first when it isn't yet.
pub fn set_role(place: &Place, role: &str) {
    let target = entry_for(place).unwrap_or_else(|| SavedPlace::new(place));
    let role = role.to_string();
    change(|d| {
        d.places.retain(|x| x.id != target.id);
        for x in d.places.iter_mut() {
            if x.role.as_deref() == Some(&role) {
                x.role = None;
            }
        }
        let mut t = target;
        t.role = Some(role);
        d.places.push(t);
    });
}

pub fn clear_role(role: &str) {
    let role = role.to_string();
    change(|d| {
        for x in d.places.iter_mut() {
            if x.role.as_deref() == Some(&role) {
                x.role = None;
            }
        }
    });
}

pub fn role_place(role: &str) -> Option<SavedPlace> {
    places().into_iter().find(|p| p.role.as_deref() == Some(role))
}

/// Puts a place you picked in search at the top of Recent; written a few seconds later.
pub fn add_recent(place: &Place) {
    let mut p = place.clone();
    p.saved_id = None;
    let first = with(|s| {
        if s.unreadable || !s.ready {
            return None;
        }
        s.data.recent.retain(|r| !(r.name == p.name && r.point == p.point));
        s.data.recent.insert(0, p);
        s.data.recent.truncate(MAX_RECENT);
        let first = !s.recent_pending;
        s.recent_pending = true;
        Some(first)
    });
    emit(Topic::Saved);
    if first == Some(true) {
        gtk::glib::timeout_add_seconds_local_once(5, flush_recent);
    }
}

/// Writes a waiting recent-search change now.
pub fn flush_recent() {
    if with(|s| std::mem::take(&mut s.recent_pending)) {
        crate::rt::rt().spawn_blocking(write);
    }
}

pub fn clear_recent() {
    change(|d| d.recent.clear());
}

pub fn add_track(t: SavedTrack) {
    change(|d| d.tracks.push(t));
}
pub fn update_track(t: SavedTrack) {
    change(|d| {
        for x in d.tracks.iter_mut() {
            if x.id == t.id {
                *x = t.clone();
            }
        }
    });
}
pub fn delete_track(id: &str) {
    let id = id.to_string();
    change(|d| d.tracks.retain(|x| x.id != id));
}

/// Imports a GPX file: waypoints become places, tracks and routes become tracks.
pub fn import_gpx(text: &str) -> Option<(usize, usize)> {
    let data = gpx::read(text)?;
    if unreadable() {
        return Some((0, 0));
    }
    let (np, nt) = (data.waypoints.len(), data.tracks.len());
    change(|d| {
        for w in data.waypoints {
            d.places.push(SavedPlace { id: uuid::Uuid::new_v4().to_string(), name: w.name, point: w.point, note: w.description.unwrap_or_default(), tags: BTreeMap::new(), category: None, created: w.time.unwrap_or_else(crate::fmt::now_ms), role: None });
        }
        for t in data.tracks {
            d.tracks.push(SavedTrack { id: uuid::Uuid::new_v4().to_string(), name: t.name, segments: t.segments, times: t.times, created: crate::fmt::now_ms(), visible: true, elevations: t.elevations });
        }
    });
    Some((np, nt))
}

/// Places and tracks as GPX.
pub fn export_gpx(places: &[SavedPlace], tracks: &[SavedTrack]) -> String {
    let data = gpx::GpxData {
        waypoints: places.iter().map(|p| gpx::Waypoint { point: p.point, name: p.name.clone(), description: (!p.note.trim().is_empty()).then(|| p.note.clone()), time: Some(p.created) }).collect(),
        tracks: tracks.iter().map(|t| gpx::Track { name: t.name.clone(), segments: t.segments.clone(), times: t.times.clone(), elevations: t.elevations.clone() }).collect(),
    };
    gpx::write(&data, "MapsCtrl")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_keyring_says_nothing_about_the_file() {
        let k = [7u8; 32];
        let sealed = [MAGIC, &keys::seal(&k, b"{}")].concat();
        assert_eq!(plain_of(&sealed, &Err(())), Err(Shut::Silent));
        // It answers: there is no key, or one that doesn't fit, or the right one.
        assert_eq!(plain_of(&sealed, &Ok(None)), Err(Shut::Unreadable));
        assert_eq!(plain_of(&sealed, &Ok(Some([8; 32]))), Err(Shut::Unreadable));
        assert_eq!(plain_of(&sealed, &Ok(Some(k))).unwrap(), b"{}");
        // What isn't encrypted needs no key.
        assert_eq!(plain_of(b"{}", &Err(())).unwrap(), b"{}");
    }
}
