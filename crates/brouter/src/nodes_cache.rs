//! rd5 file access (`PhysicalFile`, `OsmFile`) and the `NodesCache` that loads
//! micro-caches on demand and weaves them into the graph.

use crate::expr::ExprContext;
use crate::graph::{Graph, NodeId, direct_weave};
use crate::util::{BitReader, ByteReader, crc32};
use crate::waypoint::{MatchedWaypoint, NodePairSet, WaypointMatcher, WAYPOINT_TYPE_DIRECT};
use crate::EngineError;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

pub struct PhysicalFile {
    file: File,
    file_index: [i64; 25],
    file_header_crcs: Option<[i32; 25]>,
    file_name: String,
    divisor: i32,
    elevation_type: i8,
}

fn read_at(file: &mut File, pos: u64, buf: &mut [u8]) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(pos))?;
    file.read_exact(buf)
}

impl PhysicalFile {
    fn open(path: &std::path::Path, lookup_version: i16) -> Result<PhysicalFile, String> {
        let file_name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut file = File::open(path).map_err(|e| format!("{file_name}: {e}"))?;
        let mut header = [0u8; 200];
        read_at(&mut file, 0, &mut header).map_err(|e| format!("{file_name}: {e}"))?;
        let file_index_crc = crc32(&header);
        let mut dis = ByteReader::new(&header);
        let mut file_index = [0i64; 25];
        for (i, fi) in file_index.iter_mut().enumerate() {
            let lv = dis.read_long();
            let read_version = (lv >> 48) as i16;
            if i == 0 && lookup_version != -1 && read_version != lookup_version {
                return Err(format!("lookup version mismatch (old rd5?) lookups.dat={lookup_version} {file_name}={read_version}"));
            }
            *fi = lv & 0xffff_ffff_ffff;
        }
        let mut pf = PhysicalFile { file, file_index, file_header_crcs: None, file_name, divisor: 80, elevation_type: 3 };
        let len = pf.file.metadata().map_err(|e| e.to_string())?.len() as i64;
        let pos = pf.file_index[24];
        let mut extra_len: i64 = 8 + 26 * 4;
        if len == pos {
            return Ok(pf);
        }
        if len - pos > extra_len {
            extra_len += 1;
        }
        if len < pos + extra_len {
            return Err(format!("file of size {len} too short, should be {}", pos + extra_len));
        }
        let mut buf = vec![0u8; extra_len as usize];
        read_at(&mut pf.file, pos as u64, &mut buf).map_err(|e| e.to_string())?;
        let mut dis = ByteReader::new(&buf);
        let _creation_time = dis.read_long();
        let crc_data = dis.read_int();
        if crc_data == file_index_crc {
            pf.divisor = 80;
        } else if (crc_data ^ 2) == file_index_crc {
            pf.divisor = 32;
        } else {
            return Err("top index checksum error".into());
        }
        let mut crcs = [0i32; 25];
        for c in crcs.iter_mut() {
            *c = dis.read_int();
        }
        pf.file_header_crcs = Some(crcs);
        if dis.pos < buf.len() {
            pf.elevation_type = dis.read_byte();
        }
        Ok(pf)
    }
}

/// One 1x1 degree square inside a 5x5 degree rd5 file.
struct OsmFile {
    file_key: Option<String>,
    file_offset: i64,
    pos_idx: Vec<i32>,
    /// true = this micro-cache was already decoded into the current graph
    loaded: Vec<bool>,
    lon_degree: i32,
    lat_degree: i32,
    filename: Option<String>,
    divisor: i32,
    cellsize: i32,
    indexsize: i32,
    elevation_type: i8,
}

impl OsmFile {
    fn new(pf: Option<(&String, &mut PhysicalFile)>, lon_degree: i32, lat_degree: i32) -> Result<OsmFile, String> {
        let mut f = OsmFile {
            file_key: None,
            file_offset: 0,
            pos_idx: Vec::new(),
            loaded: Vec::new(),
            lon_degree,
            lat_degree,
            filename: None,
            divisor: 0,
            cellsize: 0,
            indexsize: 0,
            elevation_type: 3,
        };
        let Some((key, rafile)) = pf else { return Ok(f) };
        let tile_index = ((lon_degree % 5) * 5 + (lat_degree % 5)) as usize;
        f.divisor = rafile.divisor;
        f.elevation_type = rafile.elevation_type;
        f.cellsize = 1_000_000 / f.divisor;
        let ncaches = (f.divisor * f.divisor) as usize;
        f.indexsize = (ncaches * 4) as i32;
        f.filename = Some(rafile.file_name.clone());
        f.file_offset = if tile_index > 0 { rafile.file_index[tile_index - 1] } else { 200 };
        if f.file_offset == rafile.file_index[tile_index] {
            return Ok(f);
        }
        f.file_key = Some(key.clone());
        let mut buf = vec![0u8; f.indexsize as usize];
        read_at(&mut rafile.file, f.file_offset as u64, &mut buf).map_err(|e| e.to_string())?;
        if let Some(crcs) = &rafile.file_header_crcs
            && crcs[tile_index] != crc32(&buf)
        {
            return Err("sub index checksum error".into());
        }
        let mut dis = ByteReader::new(&buf);
        f.pos_idx = (0..ncaches).map(|_| dis.read_int()).collect();
        f.loaded = vec![false; ncaches];
        Ok(f)
    }

    fn has_data(&self) -> bool {
        self.file_key.is_some()
    }

    fn sub_idx(&self, lon_idx: i32, lat_idx: i32) -> usize {
        ((lat_idx - self.divisor * self.lat_degree) * self.divisor + (lon_idx - self.divisor * self.lon_degree)) as usize
    }

    fn get_pos_idx(&self, idx: i64) -> i32 {
        if idx == -1 { self.indexsize } else { self.pos_idx[idx as usize] }
    }
}

/// `NodesCache` (direct weaving mode).
pub struct NodesCache {
    segment_dir: PathBuf,
    pub graph: Graph,
    lookup_version: i16,
    file_cache: HashMap<String, Option<PhysicalFile>>,
    file_rows: HashMap<(i32, i32), OsmFile>,
    detailed: bool,
    pub waypoint_matcher: Option<WaypointMatcher>,
    first_file_access_failed: bool,
    first_file_access_name: Option<String>,
    io_buf: Vec<u8>,
}

const RETRY_RANGE: f64 = 250.0;
const MAX_DYNAMIC_CATCHES: i32 = 20;

impl NodesCache {
    pub fn new(segment_dir: PathBuf, way: &mut ExprContext, lookup_version: i16, maxmem: i64, old: Option<NodesCache>, detailed: bool) -> NodesCache {
        way.set_decode_forbidden(detailed);
        let mut graph = Graph::new(2 * maxmem / 3);
        graph.maxmem = 2 * maxmem / 3;
        let (file_cache, file_rows) = match old {
            Some(o) => {
                let rows = if o.detailed == detailed {
                    let mut rows = o.file_rows;
                    for f in rows.values_mut() {
                        for l in f.loaded.iter_mut() {
                            *l = false;
                        }
                    }
                    rows
                } else {
                    HashMap::new()
                };
                (o.file_cache, rows)
            }
            None => (HashMap::new(), HashMap::new()),
        };
        NodesCache {
            segment_dir,
            graph,
            lookup_version,
            file_cache,
            file_rows,
            detailed,
            waypoint_matcher: None,
            first_file_access_failed: false,
            first_file_access_name: None,
            io_buf: Vec::new(),
        }
    }

    /// `clean(all)`: with direct weaving every decoded micro-cache is non-virgin, so both
    /// variants drop the decoded state.
    pub fn clean(&mut self, _all: bool) {
        for f in self.file_rows.values_mut() {
            for l in f.loaded.iter_mut() {
                *l = false;
            }
        }
    }

    /// `getSegmentFor`: returns false if there is no data for that position.
    fn get_segment_for(&mut self, ilon: i32, ilat: i32, way: &mut ExprContext) -> Result<bool, EngineError> {
        let lon_degree = ilon / 1_000_000;
        let lat_degree = ilat / 1_000_000;
        if !self.file_rows.contains_key(&(lon_degree, lat_degree)) {
            let f = self.file_for_segment(lon_degree, lat_degree).map_err(EngineError::Msg)?;
            self.file_rows.insert((lon_degree, lat_degree), f);
        }
        let osmf = self.file_rows.get(&(lon_degree, lat_degree)).unwrap();
        if !osmf.has_data() {
            return Ok(false);
        }
        let lon_idx = ilon / osmf.cellsize;
        let lat_idx = ilat / osmf.cellsize;
        let sub = osmf.sub_idx(lon_idx, lat_idx);
        let dynamic = self.waypoint_matcher.as_ref().is_some_and(|m| m.use_dynamic_range);
        if !osmf.loaded[sub] || dynamic {
            self.create_micro_cache(lon_degree, lat_degree, lon_idx, lat_idx, way)?;
            self.file_rows.get_mut(&(lon_degree, lat_degree)).unwrap().loaded[sub] = true;
        }
        Ok(true)
    }

    fn create_micro_cache(&mut self, lon_degree: i32, lat_degree: i32, lon_idx: i32, lat_idx: i32, way: &mut ExprContext) -> Result<(), EngineError> {
        let osmf = self.file_rows.get(&(lon_degree, lat_degree)).unwrap();
        let sub = osmf.sub_idx(lon_idx, lat_idx) as i64;
        let start_pos = osmf.get_pos_idx(sub - 1);
        let end_pos = osmf.get_pos_idx(sub);
        let size = end_pos - start_pos;
        if size <= 0 {
            return Ok(());
        }
        let divisor = osmf.divisor;
        let pos = (osmf.file_offset + start_pos as i64) as u64;
        let key = osmf.file_key.clone().unwrap();
        let pf = self.file_cache.get_mut(&key).and_then(|p| p.as_mut()).ok_or_else(|| EngineError::Msg("file vanished".into()))?;
        self.io_buf.resize(size as usize, 0);
        read_at(&mut pf.file, pos, &mut self.io_buf).map_err(|e| EngineError::Msg(format!("error reading datafile {}: {e}", pf.file_name)))?;
        let ab = std::mem::take(&mut self.io_buf);
        let read_bits;
        {
            let mut bc = BitReader::new(&ab);
            direct_weave(&mut bc, lon_idx, lat_idx, divisor, way, self.waypoint_matcher.as_mut(), &mut self.graph);
            read_bits = bc.get_reading_bit_position();
        }
        let asize = ab.len();
        let read_bytes = ((read_bits + 7) >> 3) as usize;
        if read_bytes != asize - 4 {
            let crc_data = crc32(&ab[..asize - 4]);
            let crc_footer = ByteReader::new(&ab[asize - 4..]).read_int();
            self.io_buf = ab;
            if crc_data == crc_footer {
                return Err(EngineError::Msg("old, unsupported data-format".into()));
            } else if (crc_data ^ 2) != crc_footer {
                return Err(EngineError::Msg("checkum error".into()));
            }
        } else {
            self.io_buf = ab;
        }
        Ok(())
    }

    fn file_for_segment(&mut self, lon_degree: i32, lat_degree: i32) -> Result<OsmFile, String> {
        let lon = lon_degree - 180 - lon_degree % 5;
        let lat = lat_degree - 90 - lat_degree % 5;
        let slon = if lon < 0 { format!("W{}", -lon) } else { format!("E{lon}") };
        let slat = if lat < 0 { format!("S{}", -lat) } else { format!("N{lat}") };
        let base = format!("{slon}_{slat}");
        let mut current_file_name = format!("{base}.rd5");
        if !self.file_cache.contains_key(&base) {
            let primary = self.segment_dir.join(format!("{base}.rd5"));
            let pf = if primary.exists() {
                current_file_name = primary.file_name().unwrap().to_string_lossy().into_owned();
                Some(PhysicalFile::open(&primary, self.lookup_version)?)
            } else {
                None
            };
            self.file_cache.insert(base.clone(), pf);
        }
        let pf = self.file_cache.get_mut(&base).unwrap();
        let osmf = OsmFile::new(pf.as_mut().map(|p| (&base, p)), lon_degree, lat_degree)?;
        if self.first_file_access_name.is_none() {
            self.first_file_access_name = Some(current_file_name);
            self.first_file_access_failed = osmf.filename.is_none();
        }
        Ok(osmf)
    }

    pub fn load_segment_for(&mut self, ilon: i32, ilat: i32, way: &mut ExprContext) -> Result<(), EngineError> {
        self.get_segment_for(ilon, ilat, way).map(|_| ())
    }

    /// `obtainNonHollowNode`
    pub fn obtain_non_hollow_node(&mut self, node: NodeId, way: &mut ExprContext) -> Result<bool, EngineError> {
        if !self.graph.is_hollow(node) {
            return Ok(true);
        }
        let (ilon, ilat) = (self.graph.node(node).ilon, self.graph.node(node).ilat);
        if !self.get_segment_for(ilon, ilat, way)? {
            return Ok(false);
        }
        Ok(!self.graph.is_hollow(node))
    }

    pub fn expand_hollow_link_targets(&mut self, n: NodeId, way: &mut ExprContext) -> Result<(), EngineError> {
        let mut l = self.graph.node(n).firstlink;
        while l != crate::graph::NONE {
            let t = self.graph.get_target(l, n);
            self.obtain_non_hollow_node(t, way)?;
            l = self.graph.get_next(l, n);
        }
        Ok(())
    }

    pub fn has_hollow_link_targets(&self, n: NodeId) -> bool {
        let mut l = self.graph.node(n).firstlink;
        while l != crate::graph::NONE {
            if self.graph.is_hollow(self.graph.get_target(l, n)) {
                return true;
            }
            l = self.graph.get_next(l, n);
        }
        false
    }

    /// `getGraphNode`
    pub fn get_graph_node(&mut self, ilon: i32, ilat: i32) -> NodeId {
        let g = &mut self.graph;
        let n = g.new_node(ilon, ilat);
        g.nodes[n as usize].selev = crate::graph::HOLLOW;
        let existing = g.hollow_put(n);
        if existing == crate::graph::NONE {
            return n;
        }
        g.hollow_put(existing);
        existing
    }

    /// `matchWaypointsToNodes`; the waypoints are moved in and handed back.
    pub fn match_waypoints_to_nodes(
        &mut self,
        waypoints: Vec<MatchedWaypoint>,
        max_distance: f64,
        island_pairs: &NodePairSet,
        way: &mut ExprContext,
    ) -> (Result<bool, EngineError>, Vec<MatchedWaypoint>) {
        self.waypoint_matcher = Some(WaypointMatcher::new(waypoints, max_distance, island_pairs.snapshot()));
        let res = self.match_inner(max_distance, way);
        let wps = self.waypoint_matcher.take().map(|m| m.waypoints).unwrap_or_default();
        (res, wps)
    }

    fn match_inner(&mut self, max_distance: f64, way: &mut ExprContext) -> Result<bool, EngineError> {
        let n = self.waypoint_matcher.as_ref().unwrap().waypoints.len();
        for i in 0..n {
            let (wp, needs_retry) = {
                let m = &self.waypoint_matcher.as_ref().unwrap().waypoints[i];
                (m.waypoint, ())
            };
            let _ = needs_retry;
            self.preload_position(wp.ilon, wp.ilat, 12500, 1, false, way)?;
            let m = &self.waypoint_matcher.as_ref().unwrap().waypoints[i];
            if m.crosspoint.is_none() || m.radius > RETRY_RANGE {
                let maxscale = if max_distance < 0.0 { MAX_DYNAMIC_CATCHES } else { 2 };
                self.preload_position(wp.ilon, wp.ilat, 1_000_000 / 32, maxscale, max_distance < 0.0, way)?;
            }
        }
        if self.first_file_access_failed {
            return Err(EngineError::Msg(format!("datafile {} not found", self.first_file_access_name.clone().unwrap_or_default())));
        }
        let wps = &mut self.waypoint_matcher.as_mut().unwrap().waypoints;
        let len = wps.len();
        for i in 0..len {
            let prev_direct = len > 1 && i == len - 1 && wps[i - 1].wpttype == WAYPOINT_TYPE_DIRECT;
            if wps[i].crosspoint.is_none() {
                if prev_direct {
                    wps[i].crosspoint = Some(wps[i].waypoint);
                    wps[i].wpttype = WAYPOINT_TYPE_DIRECT;
                } else {
                    return Ok(false);
                }
            }
            if prev_direct {
                wps[i].crosspoint = Some(wps[i].waypoint);
                wps[i].wpttype = WAYPOINT_TYPE_DIRECT;
            }
        }
        Ok(true)
    }

    fn preload_position(&mut self, ilon: i32, ilat: i32, d: i32, maxscale: i32, dynamic: bool, way: &mut ExprContext) -> Result<(), EngineError> {
        self.first_file_access_failed = false;
        self.first_file_access_name = None;
        self.load_segment_for(ilon, ilat, way)?;
        if self.first_file_access_failed {
            return Err(EngineError::Msg(format!("datafile {} not found", self.first_file_access_name.clone().unwrap_or_default())));
        }
        let mut scale = 1;
        while scale < maxscale {
            for idx_lat in -scale..=scale {
                for idx_lon in -scale..=scale {
                    if idx_lon != 0 || idx_lat != 0 {
                        self.load_segment_for(ilon + d * idx_lon, ilat + d * idx_lat, way)?;
                    }
                }
            }
            if dynamic && self.waypoint_matcher.as_ref().unwrap().has_match(ilon, ilat) {
                break;
            }
            scale += 1;
        }
        Ok(())
    }

    pub fn get_elevation_type(&self, ilon: i32, ilat: i32) -> i32 {
        match self.file_rows.get(&(ilon / 1_000_000, ilat / 1_000_000)) {
            Some(f) => f.elevation_type as i32,
            None => 3,
        }
    }
}
