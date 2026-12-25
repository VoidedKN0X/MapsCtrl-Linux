// SPDX-License-Identifier: GPL-3.0-only
//! "Forgot PIN?": everything behind the lock goes first, the app lock last.
//!
//! That a reset has started is written down first, in a file that survives MapsCtrl being killed, and
//! MapsCtrl starts again: nothing of the old run (open connections, copies in memory) can write anything
//! back. The erasing happens at that start, before a window shows, and is done again at the next one
//! if it was cut off. The lock is only taken off when everything is gone. Only MapsCtrl's own files and
//! keyring items are touched.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::data::{guard, lock, prefs};

const MARKER: &str = "reset-started";
/// The last try left something behind (the lock screen says so).
static FAILED: AtomicBool = AtomicBool::new(false);

/// Where the lock's own state is.
fn dir() -> PathBuf {
    prefs::dir()
}

/// Makes a new or removed file in [dir] survive a power cut.
fn sync_dir(dir: &Path) {
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Test builds: CTRL_TEST_RESET_KILL=<step> ends the app at that step, with no chance to tidy up.
fn test_kill(step: &str) {
    if crate::hook!("CTRL_TEST_RESET_KILL").as_deref() == Ok(step) {
        std::process::abort();
    }
}

/// This program, also while an update is replacing its file.
fn exe() -> String {
    let own = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    own.strip_suffix(" (deleted)").map(str::to_string).unwrap_or(own)
}

/// Writes down that everything has to go, and starts MapsCtrl again to do it. Only returns when that
/// didn't work; nothing has been erased then.
pub fn start() {
    if guard::write_private(&dir().join(MARKER), b"1").is_err() {
        return;
    }
    sync_dir(&dir());
    test_kill("started");
    use std::os::unix::process::CommandExt;
    let _ = std::process::Command::new(exe()).exec();
    let _ = std::fs::remove_file(dir().join(MARKER));
}

/// The right PIN (or finger) was given after all: what's left stays.
pub fn cancel() {
    let m = dir().join(MARKER);
    if m.exists() {
        let _ = std::fs::remove_file(m);
    }
    FAILED.store(false, Ordering::SeqCst);
}

pub fn failed() -> bool {
    FAILED.load(Ordering::SeqCst)
}

/// At the start, before anything else: finishes a reset that was started. Without one, nothing.
pub fn finish() {
    if !dir().join(MARKER).exists() {
        return;
    }
    if !erase() {
        FAILED.store(true, Ordering::SeqCst);
        return;
    }
    let p = prefs::load();
    prefs::save(&prefs::Prefs { last_lat: p.last_lat, last_lon: p.last_lon, last_zoom: p.last_zoom, ..Default::default() });
    test_kill("erased");
    if !lock::disable() {
        FAILED.store(true, Ordering::SeqCst);
        return;
    }
    test_kill("unlocked");
    crate::intact::forget(&prefs::dir());
    crate::intact::forget(&super::data_dir());
    let _ = std::fs::remove_file(dir().join(MARKER));
    sync_dir(&dir());
}

/// Deletes one file. True when it isn't there any more.
fn gone(file: &Path) -> bool {
    std::fs::remove_file(file).is_ok() || !file.exists()
}

/// Saved places, tracks and recent searches; the settings are reset (the map opens where it was). Downloaded maps, search, routing and
/// terrain data stay.
fn erase() -> bool {
    erase_in(&super::data_dir())
}

/// saved.json, its unfinished copy and every copy set aside because it couldn't be read ("saved.json.unreadable…").
fn erase_in(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return !dir.exists();
    };
    rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("saved.json")).fold(true, |ok, e| gone(&e.path()) & ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_set_aside_go_too_and_maps_stay() {
        let d = std::env::temp_dir().join(format!("mapsctrl-reset-{}", std::process::id()));
        std::fs::create_dir_all(d.join("maps")).unwrap();
        for f in ["saved.json", "saved.json.tmp", "saved.json.unreadable", "saved.json.unreadable.17", "maps/a.map", "other.json"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        assert!(erase_in(&d));
        let mut left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["maps", "other.json"]);
        assert!(d.join("maps/a.map").exists());
        let _ = std::fs::remove_dir_all(&d);
        assert!(erase_in(&d));
    }
}
