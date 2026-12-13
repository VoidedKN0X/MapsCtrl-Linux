// SPDX-License-Identifier: GPL-3.0-only
//! BRouter's routing data (SegmentRepository.kt): 5x5 degree .rd5 tiles from brouter.de, downloaded
//! only when you agree.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::bus::{emit, Topic};
use crate::data::{directory, http};
use crate::routing::router::{segment_dir, SEGMENTS_URL};

#[derive(Clone, Debug)]
pub struct SegmentFile {
    pub tile: String,
    pub bytes: u64,
}

#[derive(Default)]
struct State {
    files: Vec<SegmentFile>,
    /// Tile -> (bytes so far, total), while downloading.
    progress: BTreeMap<String, (u64, i64)>,
    active: bool,
    error: Option<String>,
    server_sizes: Option<BTreeMap<String, u64>>,
    cancel: Arc<AtomicBool>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

pub fn init() {
    let _ = std::fs::create_dir_all(segment_dir());
    for e in std::fs::read_dir(segment_dir()).into_iter().flatten().flatten() {
        if http::is_partial(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    refresh();
}

fn refresh() {
    let mut files: Vec<SegmentFile> = std::fs::read_dir(segment_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let tile = n.strip_suffix(".rd5")?.to_string();
            Some(SegmentFile { tile, bytes: e.metadata().map(|m| m.len()).unwrap_or(0) })
        })
        .collect();
    files.sort_by(|a, b| a.tile.cmp(&b.tile));
    with(|s| s.files = files);
    emit(Topic::Segments);
}

pub fn files() -> Vec<SegmentFile> {
    with(|s| s.files.clone())
}
pub fn progress() -> BTreeMap<String, (u64, i64)> {
    with(|s| s.progress.clone())
}
pub fn active() -> bool {
    with(|s| s.active)
}
pub fn error() -> Option<String> {
    with(|s| s.error.clone())
}

/// Download sizes of `tiles` from the server's listing (fetched once). Tiles the server lacks are left out.
pub async fn sizes(tiles: Vec<String>) -> anyhow::Result<BTreeMap<String, u64>> {
    let all = match with(|s| s.server_sizes.clone()) {
        Some(a) => a,
        None => {
            let a: BTreeMap<String, u64> = directory::parse(&http::get_text(SEGMENTS_URL).await?).into_iter().filter_map(|e| Some((e.name.strip_suffix(".rd5")?.to_string(), e.bytes.unwrap_or(0)))).collect();
            with(|s| s.server_sizes = Some(a.clone()));
            a
        }
    };
    Ok(tiles.into_iter().filter_map(|t| all.get(&t).map(|&b| (t, b))).collect())
}

/// Downloads the tiles; `done(ok)` runs on the main loop afterwards.
pub fn download(tiles: Vec<String>, done: impl FnOnce(bool) + 'static) {
    if active() {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    with(|s| {
        s.cancel = cancel.clone();
        s.error = None;
        s.active = true;
    });
    emit(Topic::Segments);
    crate::rt::spawn_local(async move {
        let ok = crate::rt::run(async move {
            let mut ok = true;
            for t in tiles {
                let dest = segment_dir().join(format!("{t}.rd5"));
                if dest.exists() {
                    continue;
                }
                with(|s| s.progress.insert(t.clone(), (0, -1)));
                let t2 = t.clone();
                let r = http::download(&format!("{SEGMENTS_URL}{t}.rd5"), &dest, &cancel, &move |d, tot| {
                    with(|s| s.progress.insert(t2.clone(), (d, tot)));
                    emit(Topic::Segments);
                })
                .await;
                with(|s| s.progress.remove(&t));
                if let Err(e) = r {
                    ok = false;
                    if http::is_cancelled(&e) {
                        http::discard_partial(&dest);
                    } else {
                        with(|s| s.error = Some(http::describe(&e)));
                    }
                    break;
                }
            }
            ok
        })
        .await;
        with(|s| s.active = false);
        refresh();
        done(ok);
    });
}

pub fn cancel() {
    with(|s| s.cancel.store(true, Ordering::Relaxed));
}

pub fn delete(tile: &str) {
    let _ = std::fs::remove_file(segment_dir().join(format!("{tile}.rd5")));
    refresh();
}
