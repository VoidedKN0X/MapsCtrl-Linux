// SPDX-License-Identifier: GPL-3.0-only
//! Terrain data for hillshading (TerrainRepository.kt): 1x1 degree elevation tiles in the SRTM .hgt layout
//! (the Mapzen/Tilezen "skadi" tiles on AWS Open Data), downloaded per map only after you agreed to the size.
//! Kept gzip-compressed as downloaded ("N43E007.hgt.gz"), checked to unpack to a known tile size.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::bus::{emit, Topic};
use crate::data::{data_dir, http, maps::InstalledMap};

pub const BASE_URL: &str = "https://elevation-tiles-prod.s3.amazonaws.com/skadi/";
pub const MAX_TILES_PER_REGION: usize = 400;
pub const VALID_SIZES: [usize; 2] = [3601 * 3601 * 2, 1201 * 1201 * 2];

#[derive(Clone, Debug)]
pub struct TerrainRegion {
    pub map_path: String,
    pub map_name: String,
    pub tiles: Vec<String>,
    pub have: usize,
}
impl TerrainRegion {
    pub fn complete(&self) -> bool {
        !self.tiles.is_empty() && self.have == self.tiles.len()
    }
    pub fn too_big(&self) -> bool {
        self.tiles.len() > MAX_TILES_PER_REGION
    }
}

#[derive(Clone, Debug)]
pub enum TerrainJob {
    Sizing(String),
    Confirm { map_path: String, tiles: Vec<String>, bytes: u64 },
    Running { map_path: String, done: usize, total: usize, bytes: u64 },
    Failed { map_path: String, message: String },
}
impl TerrainJob {
    pub fn map_path(&self) -> &str {
        match self {
            TerrainJob::Sizing(p) => p,
            TerrainJob::Confirm { map_path, .. } | TerrainJob::Running { map_path, .. } | TerrainJob::Failed { map_path, .. } => map_path,
        }
    }
}

#[derive(Default)]
struct State {
    files: BTreeMap<String, u64>,
    absent: BTreeSet<String>,
    job: Option<TerrainJob>,
    cancel: Arc<AtomicBool>,
    boxes: HashMap<String, Option<(f64, f64, f64, f64)>>,
    version: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap();
    f(g.get_or_insert_with(State::default))
}

pub fn dir() -> PathBuf {
    data_dir().join("dem")
}

pub fn tile_path(name: &str) -> PathBuf {
    dir().join(format!("{name}.hgt.gz"))
}

pub fn is_name(s: &str) -> bool {
    regex_lite::Regex::new(r"^[NS]\d{2}[EW]\d{3}$").unwrap().is_match(s)
}

pub fn name(lat: i32, lon: i32) -> String {
    format!("{}{:02}{}{:03}", if lat < 0 { 'S' } else { 'N' }, lat.abs(), if lon < 0 { 'W' } else { 'E' }, lon.abs())
}

pub fn url(name: &str) -> String {
    format!("{BASE_URL}{}/{name}.hgt.gz", &name[..3])
}

/// Every tile touching the box, or the first cap + 1.
pub fn tiles_for(south: f64, west: f64, north: f64, east: f64) -> Vec<String> {
    let s = south.clamp(-90.0, 89.999).floor() as i32;
    let n = north.clamp(-90.0, 89.999).floor() as i32;
    let w = west.clamp(-180.0, 179.999).floor() as i32;
    let e = east.clamp(-180.0, 179.999).floor() as i32;
    let mut out = vec![];
    for lat in s..=n {
        for lon in w..=e {
            out.push(name(lat, lon));
            if out.len() > MAX_TILES_PER_REGION {
                return out;
            }
        }
    }
    out
}

pub fn init() {
    let _ = std::fs::create_dir_all(dir());
    for e in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        if http::is_partial(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    refresh();
}

fn refresh() {
    let absent: BTreeSet<String> = std::fs::read_to_string(dir().join("absent.txt")).unwrap_or_default().lines().filter(|l| is_name(l)).map(str::to_string).collect();
    let files: BTreeMap<String, u64> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let t = n.strip_suffix(".hgt.gz")?.to_string();
            is_name(&t).then(|| (t, e.metadata().map(|m| m.len()).unwrap_or(0)))
        })
        .collect();
    with(|s| {
        s.absent = absent;
        s.files = files;
        s.version += 1;
    });
    emit(Topic::Terrain);
}

pub fn files() -> BTreeMap<String, u64> {
    with(|s| s.files.clone())
}
/// Changes when tiles were added or removed.
pub fn version() -> u64 {
    with(|s| s.version)
}
pub fn job() -> Option<TerrainJob> {
    with(|s| s.job.clone())
}

fn mark_absent(tiles: &[String]) {
    if tiles.is_empty() {
        return;
    }
    let all: BTreeSet<String> = with(|s| s.absent.iter().cloned().chain(tiles.iter().cloned()).collect());
    let _ = std::fs::write(dir().join("absent.txt"), all.into_iter().collect::<Vec<_>>().join("\n"));
    refresh();
}

fn bbox(file: &Path) -> Option<(f64, f64, f64, f64)> {
    let key = file.display().to_string();
    if let Some(b) = with(|s| s.boxes.get(&key).copied()) {
        return b;
    }
    let b = mapsforge::MapFile::open(file, None).ok().map(|m| m.bounds());
    with(|s| s.boxes.insert(key, b));
    b
}

/// One region per downloaded map, with the tiles it needs. Blocking (reads map headers).
pub fn regions(maps: &[InstalledMap]) -> Vec<TerrainRegion> {
    let have: BTreeSet<String> = with(|s| s.files.keys().cloned().chain(s.absent.iter().cloned()).collect());
    maps.iter()
        .filter_map(|m| {
            let (s, w, n, e) = bbox(&crate::data::maps::map_file(&m.path))?;
            let tiles = tiles_for(s, w, n, e);
            let h = tiles.iter().filter(|t| have.contains(*t)).count();
            Some(TerrainRegion { map_path: m.path.clone(), map_name: m.name.clone(), tiles, have: h })
        })
        .collect()
}

fn set_job(j: Option<TerrainJob>) {
    with(|s| s.job = j);
    emit(Topic::Terrain);
}

/// Asks the server for the size of the tiles the region still needs, then waits for you to agree.
pub fn prepare(region: TerrainRegion) {
    if matches!(job(), Some(TerrainJob::Running { .. }) | Some(TerrainJob::Sizing(_))) || region.too_big() {
        return;
    }
    let missing: Vec<String> = with(|s| region.tiles.iter().filter(|t| !s.files.contains_key(*t) && !s.absent.contains(*t)).cloned().collect());
    if missing.is_empty() {
        return;
    }
    let path = region.map_path.clone();
    set_job(Some(TerrainJob::Sizing(path.clone())));
    crate::rt::rt().spawn(async move {
        let mut sizes = vec![];
        for chunk in missing.chunks(4) {
            let futs = chunk.iter().map(|t| async move { (t.clone(), http::head(&url(t)).await) });
            sizes.extend(futures_util::future::join_all(futs).await);
        }
        if !matches!(job(), Some(TerrainJob::Sizing(_))) {
            return;
        }
        if sizes.iter().any(|(_, r)| match r {
            Ok((c, _)) => !(200..300).contains(c) && *c != 403 && *c != 404,
            Err(_) => true,
        }) {
            let msg = sizes.iter().find_map(|(_, r)| r.as_ref().err().map(http::describe)).unwrap_or_else(|| "Server error".into());
            set_job(Some(TerrainJob::Failed { map_path: path, message: msg }));
            return;
        }
        let absent: Vec<String> = sizes.iter().filter(|(_, r)| matches!(r, Ok((403 | 404, _)))).map(|(t, _)| t.clone()).collect();
        mark_absent(&absent);
        let present: Vec<(String, i64)> = sizes.into_iter().filter_map(|(t, r)| r.ok().filter(|(c, _)| (200..300).contains(c)).map(|(_, l)| (t, l))).collect();
        let bytes = present.iter().map(|(_, l)| (*l).max(0) as u64).sum();
        set_job(Some(TerrainJob::Confirm { map_path: path, tiles: present.into_iter().map(|p| p.0).collect(), bytes }));
    });
}

/// You agreed: download the tiles from the confirmation.
pub fn download() {
    let Some(TerrainJob::Confirm { map_path, tiles, .. }) = job() else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    with(|s| s.cancel = cancel.clone());
    set_job(Some(TerrainJob::Running { map_path: map_path.clone(), done: 0, total: tiles.len(), bytes: 0 }));
    crate::rt::rt().spawn(async move {
        let mut bytes = 0u64;
        let total = tiles.len();
        let mut result = Ok(());
        for (i, t) in tiles.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                result = Err(anyhow::anyhow!(http::CancelledError));
                break;
            }
            let dest = tile_path(t);
            if !dest.exists() {
                let tmp = dir().join(format!("{t}.download"));
                let mp = map_path.clone();
                let b0 = bytes;
                let r = http::download(&url(t), &tmp, &cancel, &move |d, _| {
                    with(|s| s.job = Some(TerrainJob::Running { map_path: mp.clone(), done: i, total, bytes: b0 + d }));
                    emit(Topic::Terrain);
                })
                .await;
                if let Err(e) = r {
                    http::discard_partial(&tmp);
                    result = Err(e);
                    break;
                }
                bytes += std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                if let Err(e) = check_tile(&tmp) {
                    let _ = std::fs::remove_file(&tmp);
                    result = Err(e);
                    break;
                }
                if std::fs::rename(&tmp, &dest).is_err() {
                    result = Err(anyhow::anyhow!("Couldn't save {t}"));
                    break;
                }
            }
            set_job(Some(TerrainJob::Running { map_path: map_path.clone(), done: i + 1, total, bytes }));
            refresh();
        }
        match result {
            Ok(()) => set_job(None),
            Err(e) if http::is_cancelled(&e) => set_job(None),
            Err(e) => set_job(Some(TerrainJob::Failed { map_path, message: http::describe(&e) })),
        }
        refresh();
    });
}

/// A downloaded .hgt.gz must unpack to a tile of a known size.
fn check_tile(p: &Path) -> anyhow::Result<()> {
    let f = std::fs::File::open(p)?;
    let mut d = flate2::read::GzDecoder::new(f);
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let n = d.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n;
        if total > VALID_SIZES[0] {
            anyhow::bail!("Not an elevation tile");
        }
    }
    if !VALID_SIZES.contains(&total) {
        anyhow::bail!("Not an elevation tile");
    }
    Ok(())
}

pub fn cancel() {
    with(|s| s.cancel.store(true, Ordering::Relaxed));
    if !matches!(job(), Some(TerrainJob::Running { .. })) {
        set_job(None);
    }
}

pub fn dismiss() {
    if matches!(job(), Some(TerrainJob::Failed { .. }) | Some(TerrainJob::Confirm { .. })) {
        set_job(None);
    }
}

/// Deletes the tiles of `region` no other complete region still uses.
pub fn delete(region: &TerrainRegion, others: &[TerrainRegion]) {
    let keep: BTreeSet<&String> = others.iter().filter(|o| o.map_path != region.map_path && o.complete()).flat_map(|o| o.tiles.iter()).collect();
    for t in region.tiles.iter().filter(|t| !keep.contains(t)) {
        let _ = std::fs::remove_file(tile_path(t));
    }
    refresh();
}

pub fn running() -> bool {
    matches!(job(), Some(TerrainJob::Running { .. }))
}
