//! The Mapsforge binary map file reader (format versions 3, 4 and 5), a port of
//! `org.mapsforge.map.reader.MapFile` 0.25.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::buffer::{ReadBuffer, corrupt};
use crate::mercator::{BBox, tile_x_to_longitude, tile_y_to_latitude};

// ---------------------------------------------------------------------------------------------
// Public data model
// ---------------------------------------------------------------------------------------------

/// An OSM-style key/value tag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tag {
    pub key: String,
    pub value: String,
}

impl Tag {
    pub fn new(key: &str, value: &str) -> Tag {
        Tag { key: key.into(), value: value.into() }
    }

    /// Parses `key=value` (split at the first `=`; no `=` gives an empty value).
    pub fn parse(s: &str) -> Tag {
        match s.find('=') {
            Some(i) => Tag::new(&s[..i], &s[i + 1..]),
            None => Tag::new(s, ""),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn value(&self) -> &str {
        &self.value
    }
}

/// Looks a tag value up by key.
pub fn tag_value<'a>(tags: &'a [Tag], key: &str) -> Option<&'a str> {
    tags.iter().find(|t| &*t.key == key).map(|t| &*t.value)
}

/// A point of interest.
#[derive(Clone, Debug, PartialEq)]
pub struct Poi {
    pub lat: f64,
    pub lon: f64,
    /// OSM `layer` (-5..=10); the file stores `layer + 5`.
    pub layer: i8,
    /// Tags from the tag table, then `name` (localized), `addr:housenumber` and `ele` when present.
    pub tags: Vec<Tag>,
}

impl Poi {
    pub fn tag(&self, key: &str) -> Option<&str> {
        tag_value(&self.tags, key)
    }
}

/// A way (one way data block of a map way, like Mapsforge's `Way`).
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    /// OSM `layer` (-5..=10); the file stores `layer + 5`.
    pub layer: i8,
    /// Tags from the tag table, then `name` (localized), `addr:housenumber` and `ref` when present.
    pub tags: Vec<Tag>,
    /// `(lat, lon)` rings: the first is the way (or a multipolygon's outer ring), the rest inner rings.
    pub rings: Vec<Vec<(f64, f64)>>,
    /// Where the map writer wants the label, `(lat, lon)`.
    pub label_position: Option<(f64, f64)>,
}

impl Way {
    pub fn tag(&self, key: &str) -> Option<&str> {
        tag_value(&self.tags, key)
    }

    /// Whether the first ring is closed: first and last point within 1e-9 degrees, like
    /// Mapsforge's `LatLongUtils.isClosedWay` (delta decoding can leave tiny rounding errors).
    pub fn is_closed(&self) -> bool {
        match self.rings.first() {
            Some(r) if r.len() > 2 => {
                let (a, b) = (r[0], r[r.len() - 1]);
                ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt() < 1e-9
            }
            _ => false,
        }
    }
}

/// The result of a tile query.
#[derive(Clone, Debug, Default)]
pub struct TileData {
    pub pois: Vec<Poi>,
    pub ways: Vec<Way>,
    /// All index entries the query touched have the "completely covered by water" bit.
    pub is_water: bool,
}

/// One zoom interval (sub-file) of the map file.
#[derive(Clone, Debug)]
pub struct SubFileInfo {
    pub base_zoom: u8,
    pub zoom_min: u8,
    pub zoom_max: u8,
    /// Absolute start of the sub-file in the map file.
    pub start_address: u64,
    pub size: u64,
}

/// The map file header.
#[derive(Clone, Debug)]
pub struct MapHeader {
    pub file_version: u32,
    pub file_size: u64,
    /// Creation date in milliseconds since 1970.
    pub date_ms: i64,
    pub bbox: BBox,
    pub tile_size: u16,
    pub projection: String,
    pub debug: bool,
    pub start_position: Option<(f64, f64)>,
    pub start_zoom: Option<u8>,
    /// The map writer's preferred languages, e.g. `"en,de,fr"`.
    pub languages: Option<String>,
    pub comment: Option<String>,
    pub created_by: Option<String>,
    pub poi_tags: Vec<Tag>,
    pub way_tags: Vec<Tag>,
    pub sub_files: Vec<SubFileInfo>,
    pub zoom_min: u8,
    pub zoom_max: u8,
}

impl MapHeader {
    /// The preferred languages split at commas, or empty.
    pub fn language_list(&self) -> Vec<&str> {
        match &self.languages {
            Some(l) if !l.trim().is_empty() => l.split(',').collect(),
            _ => Vec::new(),
        }
    }
}

/// Picks a name from a multilingual name string (`default\rlang\bname\rlang\bname...`), exactly like
/// Mapsforge's `MapDataStore.extract`: `None`/blank `language` gives the default name; otherwise
/// the name in that language (case-insensitive), else for `de-AT`/`de_AT` a plain `de` name, else
/// the default name. Returns `None` only for a blank string.
pub fn extract_localized(s: &str, language: Option<&str>) -> Option<String> {
    if java_trim_is_empty(s) {
        return None;
    }
    let names = java_split(s, '\r');
    let first = names.first().copied().unwrap_or("");
    let language = match language {
        Some(l) if !java_trim_is_empty(l) => l,
        _ => return Some(first.to_owned()),
    };
    let lang_lower = language.to_lowercase();
    let lang_has_region = language.contains('-') || language.contains('_');
    let mut fallback: Option<&str> = None;
    for piece in names.iter().skip(1) {
        let parts = java_split(piece, '\u{8}');
        if parts.len() != 2 {
            continue;
        }
        let (code, name) = (parts[0], parts[1]);
        if code.to_lowercase() == lang_lower {
            return Some(name.to_owned());
        }
        if fallback.is_none() && !code.contains('-') && lang_has_region && lang_lower.starts_with(&code.to_lowercase()) {
            fallback = Some(name);
        }
    }
    Some(fallback.unwrap_or(first).to_owned())
}

fn java_trim_is_empty(s: &str) -> bool {
    s.chars().all(|c| c <= ' ')
}

/// `String.split` with a single-char literal: trailing empty strings removed.
fn java_split(s: &str, sep: char) -> Vec<&str> {
    let mut v: Vec<&str> = s.split(sep).collect();
    while v.len() > 1 && v.last() == Some(&"") {
        v.pop();
    }
    if v.len() == 1 && v[0].is_empty() && s.contains(sep) {
        v.clear();
    }
    v
}

// ---------------------------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------------------------

const MAGIC: &[u8] = b"mapsforge binary OSM";
const HEADER_SIZE_MIN: i32 = 70;
const HEADER_SIZE_MAX: i32 = 1_000_000;
const BITMASK_INDEX_OFFSET: u64 = 0x7F_FFFF_FFFF;
const BITMASK_INDEX_WATER: u64 = 0x80_0000_0000;
const BYTES_PER_INDEX_ENTRY: u64 = 5;
const INDEX_ENTRIES_PER_BLOCK: u64 = 128;
const INDEX_CACHE_SIZE: usize = 64;
/// Mapsforge's `Parameters.MAXIMUM_BUFFER_SIZE`: larger blocks are skipped.
const MAXIMUM_BUFFER_SIZE: u64 = 10_000_000;
const WAY_FILTER_DISTANCE: i32 = 20;

const POI_FEATURE_NAME: u8 = 0x80;
const POI_FEATURE_HOUSE_NUMBER: u8 = 0x40;
const POI_FEATURE_ELEVATION: u8 = 0x20;
const WAY_FEATURE_NAME: u8 = 0x80;
const WAY_FEATURE_HOUSE_NUMBER: u8 = 0x40;
const WAY_FEATURE_REF: u8 = 0x20;
const WAY_FEATURE_LABEL_POSITION: u8 = 0x10;
const WAY_FEATURE_DATA_BLOCKS_BYTE: u8 = 0x08;
const WAY_FEATURE_DOUBLE_DELTA_ENCODING: u8 = 0x04;

/// A tag of the header's tag table; `var` is set for wildcard values (`%b %h %i %f %s`).
#[derive(Clone, Debug)]
struct TableTag {
    tag: Tag,
    var: Option<u8>,
}

#[derive(Clone, Debug)]
struct SubFile {
    info: SubFileInfo,
    index_start: u64,
    boundary_left: i64,
    boundary_top: i64,
    blocks_width: i64,
    blocks_height: i64,
    number_of_blocks: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selector {
    All,
    Pois,
    Named,
}

/// Small LRU cache of 128-entry index blocks (Mapsforge's `IndexCache`).
struct IndexCache {
    entries: Vec<((usize, u64), Arc<[u8]>)>,
}

/// An open Mapsforge map file. All queries take `&self` and may run from several threads.
pub struct MapFile {
    file: FileReader,
    header: MapHeader,
    poi_tags: Vec<TableTag>,
    way_tags: Vec<TableTag>,
    sub_files: Vec<SubFile>,
    /// For each zoom level 0..=zoom_max, the sub-file covering it.
    zoom_to_sub_file: Vec<Option<usize>>,
    index_cache: Mutex<IndexCache>,
    language: Option<String>,
}

/// Positional reads; `pread` on Unix, a locked seek+read elsewhere.
struct FileReader {
    #[cfg(unix)]
    file: File,
    #[cfg(not(unix))]
    file: Mutex<File>,
}

impl FileReader {
    fn new(file: File) -> Self {
        #[cfg(unix)]
        {
            FileReader { file }
        }
        #[cfg(not(unix))]
        {
            FileReader { file: Mutex::new(file) }
        }
    }

    fn read_exact_at(&self, buf: &mut [u8], offset: u64) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            self.file.read_exact_at(buf, offset)
        }
        #[cfg(not(unix))]
        {
            use std::io::{Read, Seek, SeekFrom};
            let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
            f.seek(SeekFrom::Start(offset))?;
            f.read_exact(buf)
        }
    }

    fn read_vec(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut v = vec![0u8; len];
        self.read_exact_at(&mut v, offset)?;
        Ok(v)
    }
}

fn parse_table_tags(r: &mut ReadBuffer, what: &str) -> io::Result<Vec<TableTag>> {
    let n = r.read_i16()?;
    if n < 0 {
        return Err(corrupt(format!("invalid number of {what} tags: {n}")));
    }
    let mut v = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let tag = Tag::parse(&r.read_string()?);
        let vb = tag.value.as_bytes();
        let var = if vb.len() == 2 && vb[0] == b'%' { Some(vb[1]) } else { None };
        v.push(TableTag { tag, var });
    }
    Ok(v)
}

/// Java's `Float.toString` (shortest digits; plain notation for 1e-3 <= |f| < 1e7, else `d.dddE±n`).
fn java_float_to_string(f: f32) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let a = f.abs();
    if (1e-3..1e7).contains(&a) {
        let s = format!("{f}");
        if s.contains('.') { s } else { s + ".0" }
    } else {
        // Rust: "1.234e-5" / "1e10"
        let s = format!("{f:e}");
        let (m, e) = s.split_once('e').unwrap();
        let m = if m.contains('.') { m.to_string() } else { format!("{m}.0") };
        format!("{m}E{e}")
    }
}

/// Reads `n` tag ids, then the values of wildcard tags (Mapsforge `ReadBuffer.readTags`).
fn read_tags(r: &mut ReadBuffer, table: &[TableTag], n: u8, out: &mut Vec<Tag>) -> io::Result<()> {
    let mut ids = [0u32; 16];
    for id in ids.iter_mut().take(n as usize) {
        *id = r.read_var_u()?;
        if *id as usize >= table.len() {
            return Err(corrupt(format!("invalid tag ID: {id}")));
        }
    }
    for &id in &ids[..n as usize] {
        let t = &table[id as usize];
        match t.var {
            None => out.push(t.tag.clone()),
            Some(kind) => {
                let value: Option<String> = match kind {
                    b'b' => Some(r.read_i8()?.to_string()),
                    b'i' => {
                        let i = r.read_i32()?;
                        if t.tag.key.contains(":colour") {
                            Some(format!("#{:x}", i as u32))
                        } else {
                            Some(i.to_string())
                        }
                    }
                    b'f' => Some(java_float_to_string(r.read_f32()?)),
                    b'h' => Some(r.read_i16()?.to_string()),
                    b's' => Some(r.read_string()?),
                    _ => None,
                };
                match value {
                    Some(v) => out.push(Tag { key: t.tag.key.clone(), value: v.into() }),
                    None => out.push(t.tag.clone()),
                }
            }
        }
    }
    Ok(())
}

fn check_signature(r: &mut ReadBuffer, prefix: &str, len: usize) -> io::Result<()> {
    let sig = r.read_bytes(len)?;
    if !sig.starts_with(prefix.as_bytes()) {
        return Err(corrupt(format!("invalid signature, expected {prefix}")));
    }
    Ok(())
}

impl MapFile {
    /// Opens a map file and reads its header. `language` selects names from multilingual maps
    /// (see [`extract_localized`]); `None` gives the default names.
    pub fn open(path: &Path, language: Option<&str>) -> io::Result<MapFile> {
        let file = File::open(path)?;
        let file_size = file.metadata()?.len();
        let file = FileReader::new(file);

        let mut head = [0u8; 24];
        file.read_exact_at(&mut head, 0)
            .map_err(|_| corrupt("reading magic byte has failed"))?;
        if &head[..20] != MAGIC {
            return Err(corrupt("invalid magic byte"));
        }
        let header_size = i32::from_be_bytes(head[20..24].try_into().unwrap());
        if !(HEADER_SIZE_MIN..=HEADER_SIZE_MAX).contains(&header_size) {
            return Err(corrupt(format!("invalid remaining header size: {header_size}")));
        }
        let data = file.read_vec(24, header_size as usize)?;
        let mut r = ReadBuffer::new(&data);

        let file_version = r.read_i32()?;
        if !(3..=5).contains(&file_version) {
            return Err(corrupt(format!("unsupported file version: {file_version}")));
        }
        let header_file_size = r.read_i64()?;
        if header_file_size as u64 != file_size {
            return Err(corrupt(format!("invalid file size: {header_file_size}")));
        }
        let date_ms = r.read_i64()?;
        if date_ms < 1_200_000_000_000 {
            return Err(corrupt(format!("invalid map date: {date_ms}")));
        }
        let min_lat = r.read_i32()? as f64 / 1e6;
        let min_lon = r.read_i32()? as f64 / 1e6;
        let max_lat = r.read_i32()? as f64 / 1e6;
        let max_lon = r.read_i32()? as f64 / 1e6;
        if min_lat > max_lat || min_lon > max_lon || min_lat < -90.0 || max_lat > 90.0 || min_lon < -180.0 || max_lon > 180.0 {
            return Err(corrupt("invalid bounding box"));
        }
        let bbox = BBox::new(min_lat, min_lon, max_lat, max_lon);
        let tile_size = r.read_i16()? as u16;
        let projection = r.read_string()?;
        if projection != "Mercator" {
            return Err(corrupt(format!("unsupported projection: {projection}")));
        }
        let flags = r.read_u8()?;
        let debug = flags & 0x80 != 0;
        let start_position = if flags & 0x40 != 0 {
            let lat = r.read_i32()? as f64 / 1e6;
            let lon = r.read_i32()? as f64 / 1e6;
            Some((lat, lon))
        } else {
            None
        };
        let start_zoom = if flags & 0x20 != 0 {
            let z = r.read_i8()?;
            if !(0..=22).contains(&z) {
                return Err(corrupt(format!("invalid map start zoom level: {z}")));
            }
            Some(z as u8)
        } else {
            None
        };
        let languages = if flags & 0x10 != 0 { Some(r.read_string()?) } else { None };
        let comment = if flags & 0x08 != 0 { Some(r.read_string()?) } else { None };
        let created_by = if flags & 0x04 != 0 { Some(r.read_string()?) } else { None };
        let poi_tags = parse_table_tags(&mut r, "POI")?;
        let way_tags = parse_table_tags(&mut r, "way")?;

        let n = r.read_i8()?;
        if n < 1 {
            return Err(corrupt(format!("invalid number of sub-files: {n}")));
        }
        let mut sub_files = Vec::with_capacity(n as usize);
        let (mut zoom_min, mut zoom_max) = (u8::MAX, 0u8);
        for _ in 0..n {
            let base = r.read_i8()?;
            if !(0..=20).contains(&base) {
                return Err(corrupt(format!("invalid base zoom level: {base}")));
            }
            let zmin = r.read_i8()?;
            let zmax = r.read_i8()?;
            if !(0..=22).contains(&zmin) || !(0..=22).contains(&zmax) || zmin > zmax {
                return Err(corrupt(format!("invalid zoom level range: {zmin} {zmax}")));
            }
            let start = r.read_i64()?;
            if start < HEADER_SIZE_MIN as i64 || start as u64 >= file_size {
                return Err(corrupt(format!("invalid start address: {start}")));
            }
            let size = r.read_i64()?;
            if size < 1 {
                return Err(corrupt(format!("invalid sub-file size: {size}")));
            }
            let (base, zmin, zmax) = (base as u8, zmin as u8, zmax as u8);
            let index_start = start as u64 + if debug { 16 } else { 0 };
            let bottom = crate::mercator::latitude_to_tile_y(bbox.min_lat, base) as i64;
            let left = crate::mercator::longitude_to_tile_x(bbox.min_lon, base) as i64;
            let top = crate::mercator::latitude_to_tile_y(bbox.max_lat, base) as i64;
            let right = crate::mercator::longitude_to_tile_x(bbox.max_lon, base) as i64;
            let w = right - left + 1;
            let h = bottom - top + 1;
            zoom_min = zoom_min.min(zmin);
            zoom_max = zoom_max.max(zmax);
            sub_files.push(SubFile {
                info: SubFileInfo { base_zoom: base, zoom_min: zmin, zoom_max: zmax, start_address: start as u64, size: size as u64 },
                index_start,
                boundary_left: left,
                boundary_top: top,
                blocks_width: w,
                blocks_height: h,
                number_of_blocks: w * h,
            });
        }
        let mut zoom_to_sub_file = vec![None; zoom_max as usize + 1];
        for (i, sf) in sub_files.iter().enumerate() {
            for z in sf.info.zoom_min..=sf.info.zoom_max {
                zoom_to_sub_file[z as usize] = Some(i);
            }
        }
        let header = MapHeader {
            file_version: file_version as u32,
            file_size,
            date_ms,
            bbox,
            tile_size,
            projection,
            debug,
            start_position,
            start_zoom,
            languages,
            comment,
            created_by,
            poi_tags: poi_tags.iter().map(|t| t.tag.clone()).collect(),
            way_tags: way_tags.iter().map(|t| t.tag.clone()).collect(),
            sub_files: sub_files.iter().map(|s| s.info.clone()).collect(),
            zoom_min,
            zoom_max,
        };
        Ok(MapFile {
            file,
            header,
            poi_tags,
            way_tags,
            sub_files,
            zoom_to_sub_file,
            index_cache: Mutex::new(IndexCache { entries: Vec::with_capacity(INDEX_CACHE_SIZE) }),
            language: language.filter(|l| !l.trim().is_empty()).map(str::to_owned),
        })
    }

    pub fn header(&self) -> &MapHeader {
        &self.header
    }

    /// `(min_lat, min_lon, max_lat, max_lon)`.
    pub fn bounds(&self) -> (f64, f64, f64, f64) {
        let b = self.header.bbox;
        (b.min_lat, b.min_lon, b.max_lat, b.max_lon)
    }

    pub fn bbox(&self) -> BBox {
        self.header.bbox
    }

    /// The start position from the header (Mapsforge falls back to the bbox center; see
    /// [`MapFile::start_position_or_center`]).
    pub fn start_position(&self) -> Option<(f64, f64)> {
        self.header.start_position
    }

    pub fn start_position_or_center(&self) -> (f64, f64) {
        self.header.start_position.unwrap_or_else(|| self.header.bbox.center())
    }

    /// The start zoom from the header (Mapsforge's default is 12).
    pub fn start_zoom(&self) -> Option<u8> {
        self.header.start_zoom
    }

    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// Whether the tile intersects the map's bounding box.
    pub fn supports_tile(&self, x: u32, y: u32, z: u8) -> bool {
        BBox::of_tile(x, y, z).intersects(&self.header.bbox)
    }

    /// Whether the tile lies completely inside the map's bounding box.
    pub fn supports_full_tile(&self, x: u32, y: u32, z: u8) -> bool {
        let t = BBox::of_tile(x, y, z);
        let b = &self.header.bbox;
        b.intersects(&t) && b.contains_bbox(&t)
    }

    /// All ways and POIs for a tile (Mapsforge `readMapData`).
    pub fn read_tile(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read(x, y, z, Selector::All)
    }

    /// All POIs and only the ways with a name, house number or ref (Mapsforge `readNamedItems`).
    pub fn read_named_items(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read(x, y, z, Selector::Named)
    }

    /// Only POIs (Mapsforge `readPoiData`).
    pub fn read_poi_data(&self, x: u32, y: u32, z: u8) -> io::Result<TileData> {
        self.read(x, y, z, Selector::Pois)
    }

    fn index_entry(&self, sf_idx: usize, block: i64) -> io::Result<u64> {
        let sf = &self.sub_files[sf_idx];
        if block < 0 || block >= sf.number_of_blocks {
            return Err(corrupt(format!("invalid block number: {block}")));
        }
        let block = block as u64;
        let index_block = block / INDEX_ENTRIES_PER_BLOCK;
        let key = (sf_idx, index_block);
        let data = {
            let mut cache = self.index_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(i) = cache.entries.iter().position(|(k, _)| *k == key) {
                let e = cache.entries.remove(i);
                let d = e.1.clone();
                cache.entries.insert(0, e);
                d
            } else {
                drop(cache);
                let index_block_size = INDEX_ENTRIES_PER_BLOCK * BYTES_PER_INDEX_ENTRY;
                let index_end = sf.index_start + sf.number_of_blocks as u64 * BYTES_PER_INDEX_ENTRY;
                let start = sf.index_start + index_block * index_block_size;
                let len = index_block_size.min(index_end - start);
                let d: Arc<[u8]> = self.file.read_vec(start, len as usize)?.into();
                let mut cache = self.index_cache.lock().unwrap_or_else(|e| e.into_inner());
                cache.entries.insert(0, (key, d.clone()));
                cache.entries.truncate(INDEX_CACHE_SIZE);
                d
            }
        };
        let off = ((block % INDEX_ENTRIES_PER_BLOCK) * BYTES_PER_INDEX_ENTRY) as usize;
        let e = data.get(off..off + 5).ok_or_else(|| corrupt("index entry out of range"))?;
        Ok(e.iter().fold(0u64, |a, &b| (a << 8) | b as u64))
    }

    fn read(&self, x: u32, y: u32, z: u8, selector: Selector) -> io::Result<TileData> {
        let mut out = TileData::default();
        // Query zoom: the tile's zoom clamped to the map's zoom range.
        let qz = z.clamp(self.header.zoom_min, self.header.zoom_max);
        let Some(&Some(sf_idx)) = self.zoom_to_sub_file.get(qz as usize) else {
            return Ok(out);
        };
        let sf = &self.sub_files[sf_idx];
        let base = sf.info.base_zoom;
        let (tx, ty) = (x as i64, y as i64);
        let (from_x, from_y, to_x, to_y, use_bitmask, bitmask);
        if z < base {
            let d = base - z;
            from_x = tx << d;
            from_y = ty << d;
            to_x = from_x + (1i64 << d) - 1;
            to_y = from_y + (1i64 << d) - 1;
            use_bitmask = false;
            bitmask = 0;
        } else if z > base {
            let d = z - base;
            from_x = tx >> d;
            from_y = ty >> d;
            to_x = from_x;
            to_y = from_y;
            use_bitmask = true;
            bitmask = tile_bitmask(x, y, d);
        } else {
            from_x = tx;
            from_y = ty;
            to_x = tx;
            to_y = ty;
            use_bitmask = false;
            bitmask = 0;
        }
        let from_block_x = (from_x - sf.boundary_left).max(0);
        let from_block_y = (from_y - sf.boundary_top).max(0);
        let to_block_x = (to_x - sf.boundary_left).min(sf.blocks_width - 1);
        let to_block_y = (to_y - sf.boundary_top).min(sf.blocks_height - 1);

        let bbox = BBox::of_tile(x, y, z);
        let q = Query {
            query_zoom: qz,
            use_bitmask,
            bitmask,
            filter_required: qz > base,
            bbox,
            way_filter_bbox: bbox.extend_meters(WAY_FILTER_DISTANCE),
            selector,
        };

        let mut query_is_water = true;
        let mut read_water_info = false;
        let mut buf: Vec<u8> = Vec::new();
        for row in from_block_y..=to_block_y {
            for col in from_block_x..=to_block_x {
                let block_number = row * sf.blocks_width + col;
                let entry = self.index_entry(sf_idx, block_number)?;
                if query_is_water {
                    query_is_water &= entry & BITMASK_INDEX_WATER != 0;
                    read_water_info = true;
                }
                let ptr = entry & BITMASK_INDEX_OFFSET;
                if ptr < 1 || ptr > sf.info.size {
                    return Err(corrupt(format!("invalid current block pointer: {ptr}")));
                }
                let next = if block_number + 1 == sf.number_of_blocks {
                    sf.info.size
                } else {
                    let n = self.index_entry(sf_idx, block_number + 1)? & BITMASK_INDEX_OFFSET;
                    if n > sf.info.size {
                        return Err(corrupt(format!("invalid next block pointer: {n}")));
                    }
                    n
                };
                if next < ptr {
                    return Err(corrupt("current block size must not be negative"));
                }
                let size = next - ptr;
                if size == 0 || size > MAXIMUM_BUFFER_SIZE {
                    continue;
                }
                let abs = sf.info.start_address + ptr;
                if ptr + size > self.header.file_size || abs + size > self.header.file_size {
                    return Err(corrupt("current block larger than file size"));
                }
                buf.resize(size as usize, 0);
                self.file.read_exact_at(&mut buf, abs)?;
                let tile_lat = tile_y_to_latitude(sf.boundary_top + row, base);
                let tile_lon = tile_x_to_longitude(sf.boundary_left + col, base);
                let (np, nw) = (out.pois.len(), out.ways.len());
                if self.process_block(&q, sf, tile_lat, tile_lon, &buf, &mut out).is_err() {
                    // A broken block is skipped as a whole, like Mapsforge.
                    out.pois.truncate(np);
                    out.ways.truncate(nw);
                }
            }
        }
        out.is_water = query_is_water && read_water_info;
        Ok(out)
    }

    fn process_block(&self, q: &Query, sf: &SubFile, tile_lat: f64, tile_lon: f64, data: &[u8], out: &mut TileData) -> io::Result<()> {
        let mut r = ReadBuffer::new(data);
        let debug = self.header.debug;
        if debug {
            check_signature(&mut r, "###TileStart", 32)?;
        }
        // Zoom table: cumulative counts per zoom level of the sub-file.
        let rows = (sf.info.zoom_max - sf.info.zoom_min) as usize + 1;
        let want = (q.query_zoom - sf.info.zoom_min) as usize;
        let (mut pois_cum, mut ways_cum) = (0u32, 0u32);
        let (mut n_pois, mut n_ways) = (0u32, 0u32);
        for row in 0..rows {
            pois_cum = pois_cum.wrapping_add(r.read_var_u()?);
            ways_cum = ways_cum.wrapping_add(r.read_var_u()?);
            if row == want {
                n_pois = pois_cum;
                n_ways = ways_cum;
            }
        }
        let first_way_offset = r.read_var_u()? as i32;
        if first_way_offset < 0 {
            return Err(corrupt("invalid first way offset"));
        }
        let first_way_offset = first_way_offset as usize + r.position();
        if first_way_offset > r.len() {
            return Err(corrupt("invalid first way offset"));
        }

        // POIs
        for _ in 0..n_pois {
            if debug {
                check_signature(&mut r, "***POIStart", 32)?;
            }
            let lat = tile_lat + r.read_var_s()? as f64 / 1e6;
            let lon = tile_lon + r.read_var_s()? as f64 / 1e6;
            let special = r.read_u8()?;
            let layer = (special >> 4) as i8 - 5;
            let mut tags = Vec::with_capacity((special & 0x0f) as usize + 2);
            read_tags(&mut r, &self.poi_tags, special & 0x0f, &mut tags)?;
            let features = r.read_u8()?;
            if features & POI_FEATURE_NAME != 0 {
                let s = r.read_string()?;
                if let Some(name) = extract_localized(&s, self.language.as_deref()) {
                    tags.push(Tag { key: "name".into(), value: name.into() });
                }
            }
            if features & POI_FEATURE_HOUSE_NUMBER != 0 {
                tags.push(Tag { key: "addr:housenumber".into(), value: r.read_string()?.into() });
            }
            if features & POI_FEATURE_ELEVATION != 0 {
                tags.push(Tag { key: "ele".into(), value: r.read_var_s()?.to_string().into() });
            }
            if !q.filter_required || q.bbox.contains(lat, lon) {
                out.pois.push(Poi { lat, lon, layer, tags });
            }
        }
        if q.selector == Selector::Pois {
            return Ok(());
        }
        if r.position() > first_way_offset {
            return Err(corrupt("invalid buffer position"));
        }
        r.set_position(first_way_offset)?;

        // Ways
        for _ in 0..n_ways {
            if debug {
                check_signature(&mut r, "---WayStart", 32)?;
            }
            let way_data_size = r.read_var_u()? as i32;
            if way_data_size < 0 {
                return Err(corrupt("invalid way data size"));
            }
            if q.use_bitmask {
                let tile_bitmask = r.read_i16()? as u16;
                if q.bitmask & tile_bitmask == 0 {
                    r.skip((way_data_size as usize).checked_sub(2).ok_or_else(|| corrupt("invalid way data size"))?)?;
                    continue;
                }
            } else {
                r.skip(2)?;
            }
            let special = r.read_u8()?;
            let layer = (special >> 4) as i8 - 5;
            let mut tags = Vec::with_capacity((special & 0x0f) as usize + 3);
            read_tags(&mut r, &self.way_tags, special & 0x0f, &mut tags)?;
            let features = r.read_u8()?;
            let has_name = features & WAY_FEATURE_NAME != 0;
            let has_house_number = features & WAY_FEATURE_HOUSE_NUMBER != 0;
            let has_ref = features & WAY_FEATURE_REF != 0;
            if has_name {
                let s = r.read_string()?;
                if let Some(name) = extract_localized(&s, self.language.as_deref()) {
                    tags.push(Tag { key: "name".into(), value: name.into() });
                }
            }
            if has_house_number {
                tags.push(Tag { key: "addr:housenumber".into(), value: r.read_string()?.into() });
            }
            if has_ref {
                tags.push(Tag { key: "ref".into(), value: r.read_string()?.into() });
            }
            let label = if features & WAY_FEATURE_LABEL_POSITION != 0 {
                let dlat = r.read_var_s()?;
                let dlon = r.read_var_s()?;
                Some((dlat, dlon))
            } else {
                None
            };
            let blocks = if features & WAY_FEATURE_DATA_BLOCKS_BYTE != 0 { r.read_var_u()? as i32 } else { 1 };
            if blocks < 1 {
                return Err(corrupt("invalid number of way data blocks"));
            }
            let double_delta = features & WAY_FEATURE_DOUBLE_DELTA_ENCODING != 0;
            let wanted = q.selector == Selector::All || has_name || has_house_number || has_ref;
            for _ in 0..blocks {
                let rings = read_way_data_block(&mut r, tile_lat, tile_lon, double_delta)?;
                if q.filter_required && !intersects_area(&q.way_filter_bbox, &rings) {
                    continue;
                }
                if wanted {
                    let label_position = label.map(|(dlat, dlon)| {
                        let (lat0, lon0) = rings[0][0];
                        (lat0 + dlat as f64 / 1e6, lon0 + dlon as f64 / 1e6)
                    });
                    out.ways.push(Way { layer, tags: tags.clone(), rings, label_position });
                }
            }
        }
        Ok(())
    }
}

struct Query {
    query_zoom: u8,
    use_bitmask: bool,
    bitmask: u16,
    filter_required: bool,
    bbox: BBox,
    way_filter_bbox: BBox,
    selector: Selector,
}

fn read_way_data_block(r: &mut ReadBuffer, tile_lat: f64, tile_lon: f64, double_delta: bool) -> io::Result<Vec<Vec<(f64, f64)>>> {
    let n_rings = r.read_var_u()? as i32;
    if !(1..=i16::MAX as i32).contains(&n_rings) {
        return Err(corrupt(format!("invalid number of way coordinate blocks: {n_rings}")));
    }
    let mut rings = Vec::with_capacity(n_rings as usize);
    for _ in 0..n_rings {
        let n = r.read_var_u()? as i32;
        if !(2..=i16::MAX as i32).contains(&n) {
            return Err(corrupt(format!("invalid number of way nodes: {n}")));
        }
        let mut ring = Vec::with_capacity(n as usize);
        let mut lat = tile_lat + r.read_var_s()? as f64 / 1e6;
        let mut lon = tile_lon + r.read_var_s()? as f64 / 1e6;
        ring.push((lat, lon));
        let (mut prev_dlat, mut prev_dlon) = (0.0f64, 0.0f64);
        for _ in 1..n {
            let a = r.read_var_s()? as f64 / 1e6;
            let b = r.read_var_s()? as f64 / 1e6;
            if double_delta {
                let dlat = a + prev_dlat;
                let dlon = b + prev_dlon;
                lat += dlat;
                lon += dlon;
                prev_dlat = dlat;
                prev_dlon = dlon;
            } else {
                lat += a;
                lon += b;
            }
            // Decoding near the date line can step slightly outside [-180, 180].
            if lon < -180.0 && -180.0 - lon < 0.001 {
                lon = -180.0;
            } else if lon > 180.0 && lon - 180.0 < 0.001 {
                lon = 180.0;
            }
            ring.push((lat, lon));
        }
        rings.push(ring);
    }
    Ok(rings)
}

/// Mapsforge `BoundingBox.intersectsArea`: any point inside, or the bounding boxes intersect.
fn intersects_area(bbox: &BBox, rings: &[Vec<(f64, f64)>]) -> bool {
    if rings.is_empty() || rings[0].is_empty() {
        return false;
    }
    if rings.iter().flatten().any(|&(lat, lon)| bbox.contains(lat, lon)) {
        return true;
    }
    let (lat0, lon0) = rings[0][0];
    let mut b = BBox::new(lat0, lon0, lat0, lon0);
    for &(lat, lon) in rings.iter().flatten() {
        b.min_lat = b.min_lat.min(lat);
        b.max_lat = b.max_lat.max(lat);
        b.min_lon = b.min_lon.min(lon);
        b.max_lon = b.max_lon.max(lon);
    }
    bbox.intersects(&b)
}

/// Sub-tile bitmask of a tile `zoom_diff` levels below the sub-file's base zoom
/// (Mapsforge `QueryCalculations.calculateTileBitmask`).
pub(crate) fn tile_bitmask(x: u32, y: u32, zoom_diff: u8) -> u16 {
    let (x, y) = (x as u64, y as u64);
    if zoom_diff == 1 {
        return match (x % 2, y % 2) {
            (0, 0) => 0xcc00,
            (1, 0) => 0x3300,
            (0, 1) => 0x00cc,
            _ => 0x0033,
        };
    }
    let sx = x >> (zoom_diff - 2);
    let sy = y >> (zoom_diff - 2);
    let (px, py) = (sx >> 1, sy >> 1);
    let (bx, by) = (sx % 2, sy % 2);
    // Within the 4x4 grid: column = 2*(px%2) + bx, row = 2*(py%2) + by; bit 15 is top-left.
    let col = 2 * (px % 2) + bx;
    let row = 2 * (py % 2) + by;
    1u16 << (15 - (row * 4 + col))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmask_matches_java_tables() {
        // Upper-left parent quadrant.
        assert_eq!(tile_bitmask(0, 0, 2), 0x8000);
        assert_eq!(tile_bitmask(1, 0, 2), 0x4000);
        assert_eq!(tile_bitmask(0, 1, 2), 0x0800);
        assert_eq!(tile_bitmask(1, 1, 2), 0x0400);
        // Upper right
        assert_eq!(tile_bitmask(2, 0, 2), 0x2000);
        assert_eq!(tile_bitmask(3, 0, 2), 0x1000);
        assert_eq!(tile_bitmask(2, 1, 2), 0x0200);
        assert_eq!(tile_bitmask(3, 1, 2), 0x0100);
        // Lower left
        assert_eq!(tile_bitmask(0, 2, 2), 0x0080);
        assert_eq!(tile_bitmask(1, 2, 2), 0x0040);
        assert_eq!(tile_bitmask(0, 3, 2), 0x0008);
        assert_eq!(tile_bitmask(1, 3, 2), 0x0004);
        // Lower right
        assert_eq!(tile_bitmask(2, 2, 2), 0x0020);
        assert_eq!(tile_bitmask(3, 2, 2), 0x0010);
        assert_eq!(tile_bitmask(2, 3, 2), 0x0002);
        assert_eq!(tile_bitmask(3, 3, 2), 0x0001);
        // Deeper zooms map onto their zoom+2 ancestor.
        assert_eq!(tile_bitmask(7, 7, 3), 0x0001);
        assert_eq!(tile_bitmask(1, 0, 1), 0x3300);
    }

    #[test]
    fn localized_names() {
        let s = "Monaco\ren\u{8}Monaco EN\rfr\u{8}Monaco FR\rde\u{8}Monako";
        assert_eq!(extract_localized(s, None).unwrap(), "Monaco");
        assert_eq!(extract_localized(s, Some("DE")).unwrap(), "Monako");
        assert_eq!(extract_localized(s, Some("de-AT")).unwrap(), "Monako");
        assert_eq!(extract_localized(s, Some("de_CH")).unwrap(), "Monako");
        assert_eq!(extract_localized(s, Some("it")).unwrap(), "Monaco");
        assert_eq!(extract_localized(s, Some(" ")).unwrap(), "Monaco");
        assert_eq!(extract_localized("\rde\u{8}X", Some("en")).unwrap(), "");
        assert_eq!(extract_localized("A\rde\u{8}", Some("de")).unwrap(), "A");
        assert_eq!(extract_localized("  ", None), None);
    }

    #[test]
    fn float_strings() {
        assert_eq!(java_float_to_string(1.0), "1.0");
        assert_eq!(java_float_to_string(2.5), "2.5");
        assert_eq!(java_float_to_string(-0.1), "-0.1");
        assert_eq!(java_float_to_string(1.0e7), "1.0E7");
        assert_eq!(java_float_to_string(1.5e-5), "1.5E-5");
    }
}
