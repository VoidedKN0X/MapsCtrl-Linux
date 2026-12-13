//! `RoutingEngine`: waypoint matching, island checks, the multi-pass A* search,
//! alternatives, track compilation and post-processing.

use crate::EngineError;
use crate::graph::{NONE, NodeId};
use crate::nodes_cache::NodesCache;
use crate::path::{MessageData, NamedNode, OsmPath, PathElement, PathRef, PeRef, RoutingContext};
use crate::track::OsmTrack;
use crate::util::{SortedHeap, calc_distance, parse_java_double};
use crate::waypoint::{MatchedWaypoint, NodePairSet, Pos, WAYPOINT_TYPE_DIRECT};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const MAXNODES_ISLAND_CHECK: i32 = 500;
const MAX_DYNAMIC_RANGE: f64 = 60000.0;
/// Graph size (live node slots) from which unreachable nodes are reclaimed.
const GC_MIN_NODES: usize = 200_000;

/// A requested waypoint (`OsmNodeNamed`).
#[derive(Clone)]
pub struct WaypointIn {
    pub pos: Pos,
    pub name: String,
    pub wpttype: u8,
}

pub struct Engine {
    segment_dir: PathBuf,
    pub rc: RoutingContext,
    nodes_cache: Option<NodesCache>,
    open_set: SortedHeap<PathRef>,
    waypoints: Vec<WaypointIn>,
    matched_waypoints: Option<Vec<MatchedWaypoint>>,
    island_node_pairs: NodePairSet,
    node_limit: i32,
    air_distance_cost_factor: f64,
    last_air_distance_cost_factor: f64,
    guide_track: Option<OsmTrack>,
    match_path: Option<PeRef>,
    start_time: Instant,
    max_running_time_ms: u64,
    cancel: Arc<AtomicBool>,
    maxmem: i64,
    pub profile_name: String,
}

fn push_path(open_set: &mut SortedHeap<PathRef>, path: PathRef, air: f64) {
    let (cost, ad) = {
        let p = path.borrow();
        (p.cost, p.airdistance)
    };
    if cost >= 0 {
        open_set.add(cost + (ad as f64 * air) as i32, path);
    }
}

impl Engine {
    pub fn new(segment_dir: PathBuf, waypoints: Vec<WaypointIn>, rc: RoutingContext, max_running_time_ms: u64, cancel: Arc<AtomicBool>) -> Engine {
        Engine {
            segment_dir,
            rc,
            nodes_cache: None,
            open_set: SortedHeap::new(),
            waypoints,
            matched_waypoints: None,
            island_node_pairs: NodePairSet::new(MAXNODES_ISLAND_CHECK as usize),
            node_limit: 0,
            air_distance_cost_factor: 0.0,
            last_air_distance_cost_factor: 0.0,
            guide_track: None,
            match_path: None,
            start_time: Instant::now(),
            max_running_time_ms,
            cancel,
            maxmem: 64 * 1024 * 1024,
            profile_name: String::new(),
        }
    }

    /// `doRouting`: computes alternatives 0..=alternativeIdx and returns the requested one.
    pub fn do_routing(&mut self) -> Result<OsmTrack, EngineError> {
        if self.waypoints.len() < 2 {
            return Err(EngineError::Msg("we need two lat/lon points at least!".into()));
        }
        self.start_time = Instant::now();
        let nsections = self.waypoints.len() - 1;
        let mut ref_tracks: Vec<Option<OsmTrack>> = (0..nsections).map(|_| None).collect();
        let mut last_tracks: Vec<Option<OsmTrack>> = (0..nsections).map(|_| None).collect();
        let want = self.rc.get_alternative_idx(0, 3);
        let mut i = 0;
        loop {
            let track = self.find_track_with_island_retry(&mut ref_tracks, &mut last_tracks)?;
            let mut track = track.ok_or_else(|| EngineError::Msg("no track found".into()))?;
            track.name = format!("brouter_{}_{}", self.profile_name(), i);
            if i == want {
                return Ok(track);
            }
            i += 1;
        }
    }

    fn profile_name(&self) -> String {
        self.profile_name.clone()
    }

    fn find_track_with_island_retry(&mut self, ref_tracks: &mut [Option<OsmTrack>], last_tracks: &mut [Option<OsmTrack>]) -> Result<Option<OsmTrack>, EngineError> {
        loop {
            match self.try_find_track(ref_tracks, last_tracks) {
                Err(EngineError::Island) => {
                    if self.rc.use_dynamic_distance
                        && let Some(mw) = &self.matched_waypoints
                    {
                        for mwp in mw {
                            if mwp.name.contains("_add")
                                && let (Some(n1), Some(n2)) = (mwp.node1, mwp.node2)
                            {
                                self.island_node_pairs.add_temp_pair(n1.id(), n2.id());
                            }
                        }
                    }
                    self.island_node_pairs.freeze_temp_pairs();
                    if let Some(nc) = &mut self.nodes_cache {
                        nc.clean(true);
                    }
                    self.matched_waypoints = None;
                }
                other => return other,
            }
        }
    }

    fn try_find_track(&mut self, ref_tracks: &mut [Option<OsmTrack>], last_tracks: &mut [Option<OsmTrack>]) -> Result<Option<OsmTrack>, EngineError> {
        let mut totaltrack = OsmTrack::default();
        let n_unmatched = self.waypoints.len();
        let mut has_direct_routing = self.waypoints.iter().any(|w| w.wpttype == WAYPOINT_TYPE_DIRECT);

        if self.matched_waypoints.is_none() {
            let mut mw: Vec<MatchedWaypoint> = self.waypoints[..n_unmatched].iter().map(|w| MatchedWaypoint::new(w.pos, &w.name, w.wpttype)).collect();
            let start_size = mw.len();
            self.match_waypoints_to_nodes(&mut mw)?;
            if start_size < mw.len() {
                has_direct_routing = true;
            }
            self.matched_waypoints = Some(mw.clone());
            // detect target islands: restricted search in inverse direction
            self.rc.inverse_direction = !self.rc.inverse_routing;
            self.air_distance_cost_factor = 0.0;
            for i in 0..mw.len() - 1 {
                self.node_limit = MAXNODES_ISLAND_CHECK;
                if mw[i].wpttype == WAYPOINT_TYPE_DIRECT {
                    continue;
                }
                if self.rc.inverse_routing {
                    let seg = self.find_track("start-island-check", &mw[i], &mw[i + 1], None, None)?;
                    if seg.is_none() && self.node_limit > 0 {
                        return Err(EngineError::Msg(format!("start island detected for section {i}")));
                    }
                } else {
                    let seg = self.find_track("target-island-check", &mw[i + 1], &mw[i], None, None)?;
                    if seg.is_none() && self.node_limit > 0 {
                        return Err(EngineError::Msg(format!("target island detected for section {i}")));
                    }
                }
            }
            self.rc.inverse_direction = false;
            self.node_limit = 0;
        }
        let mut mw = self.matched_waypoints.clone().unwrap();
        self.rc.has_direct_routing = has_direct_routing;

        for i in 0..mw.len() - 1 {
            if let Some(lt) = &last_tracks[i] {
                let rt = ref_tracks[i].get_or_insert_with(OsmTrack::default);
                rt.add_nodes(lt);
            }
            let seg;
            let wpt_index;
            if self.rc.inverse_routing {
                self.rc.inverse_direction = true;
                seg = self.search_track(&mw[i + 1], &mw[i], ref_tracks[i].as_ref());
                self.rc.inverse_direction = false;
                wpt_index = i + 1;
            } else {
                seg = self.search_track(&mw[i], &mw[i + 1], ref_tracks[i].as_ref());
                wpt_index = i;
            }
            let Some(seg) = seg? else { return Ok(None) };
            if wpt_index > 0 {
                mw[wpt_index].index_in_track = totaltrack.nodes.len() as i32 - 1;
            }
            totaltrack.append_track(&seg);
            last_tracks[i] = Some(seg);
        }
        self.post_elevation_check(&mut totaltrack);
        self.recalc_track(&mut totaltrack);
        let last = mw.len() - 1;
        mw[last].index_in_track = totaltrack.nodes.len() as i32 - 1;
        self.matched_waypoints = Some(mw.clone());
        totaltrack.matched_waypoints = mw;
        totaltrack.process_voice_hints(&self.rc);
        totaltrack.show_time = self.rc.show_time;
        Ok(Some(totaltrack))
    }

    fn reset_cache(&mut self, detailed: bool) {
        let old = self.nodes_cache.take();
        self.nodes_cache = Some(NodesCache::new(self.segment_dir.clone(), &mut self.rc.way, self.rc.lookup_version, self.maxmem, old, detailed));
        self.island_node_pairs.clear_temp_pairs();
    }

    fn match_waypoints_to_nodes(&mut self, unmatched: &mut Vec<MatchedWaypoint>) -> Result<(), EngineError> {
        self.reset_cache(false);
        let use_dynamic_distance = self.rc.use_dynamic_distance;
        let range = self.rc.waypoint_catching_range;
        let nc = self.nodes_cache.as_mut().unwrap();
        let (res, wps) = nc.match_waypoints_to_nodes(std::mem::take(unmatched), range, &self.island_node_pairs, &mut self.rc.way);
        *unmatched = wps;
        let mut ok = res?;
        if !ok && use_dynamic_distance {
            self.reset_cache(false);
            let idx: Vec<usize> = (0..unmatched.len())
                .filter(|&i| unmatched[i].crosspoint.is_none() || unmatched[i].radius >= self.rc.waypoint_catching_range)
                .collect();
            let tmp: Vec<MatchedWaypoint> = idx.iter().map(|&i| unmatched[i].clone()).collect();
            let nc = self.nodes_cache.as_mut().unwrap();
            let (res, wps) = nc.match_waypoints_to_nodes(tmp, -MAX_DYNAMIC_RANGE, &self.island_node_pairs, &mut self.rc.way);
            for (k, w) in idx.into_iter().zip(wps) {
                unmatched[k] = w;
            }
            ok = res?;
        }
        if !ok {
            for mwp in unmatched.iter() {
                if mwp.crosspoint.is_none() {
                    return Err(EngineError::Msg(format!("{}-position not mapped in existing datafile", mwp.name)));
                }
            }
        }
        // (add_beeline is false in all bundled profiles: no beeline points are added)
        Ok(())
    }

    fn search_track(&mut self, start: &MatchedWaypoint, end: &MatchedWaypoint, ref_track: Option<&OsmTrack>) -> Result<Option<OsmTrack>, EngineError> {
        let r = self.search_routed_track(start, end, ref_track);
        self.rc.restore_nogo_list();
        r.map(Some)
    }

    fn search_routed_track(&mut self, start: &MatchedWaypoint, end: &MatchedWaypoint, ref_track: Option<&OsmTrack>) -> Result<OsmTrack, EngineError> {
        let mut track: Option<OsmTrack> = None;
        let factors = [self.rc.pass1coefficient, self.rc.pass2coefficient];
        for cfi in 0..factors.len() {
            if cfi > 0 {
                self.last_air_distance_cost_factor = factors[cfi - 1];
            }
            self.air_distance_cost_factor = factors[cfi];
            if self.air_distance_cost_factor < 0.0 {
                continue;
            }
            let mut t = self.find_track(if cfi == 0 { "pass0" } else { "pass1" }, start, end, track.as_ref(), ref_track)?;
            if t.is_none()
                && let (Some(tr), Some(mp)) = (&track, &self.match_path)
            {
                t = Some(merge_track(mp, tr));
            }
            match t {
                Some(t) => track = Some(t),
                None => return Err(EngineError::Msg(format!("no track found at pass={cfi}"))),
            }
        }
        let Some(track) = track else { return Err(EngineError::Msg("no track found".into())) };
        // final run for verbose log info and detail nodes
        self.air_distance_cost_factor = 0.0;
        self.last_air_distance_cost_factor = 0.0;
        self.guide_track = Some(track);
        self.start_time = Instant::now();
        let tt = self.find_track("re-tracking", start, end, None, ref_track);
        self.guide_track = None;
        tt?.ok_or_else(|| EngineError::Msg("error re-tracking track".into()))
    }

    fn find_track(&mut self, op: &str, start: &MatchedWaypoint, end: &MatchedWaypoint, cost_cutting: Option<&OsmTrack>, ref_track: Option<&OsmTrack>) -> Result<Option<OsmTrack>, EngineError> {
        let wpts2 = [(start.waypoint.ilon, start.waypoint.ilat), (end.waypoint.ilon, end.waypoint.ilat)];
        self.rc.clean_nogo_list(&wpts2);
        let detailed = self.guide_track.is_some();
        self.reset_cache(detailed);
        let ctr = self.rc.consider_turn_restrictions;
        self.nodes_cache.as_mut().unwrap().graph.cleanup_mode = if detailed { 0 } else if ctr { 2 } else { 1 };
        let store_len = self.rc.nogo_store.len();
        let r = self.find_track_inner(op, start, end, cost_cutting, ref_track);
        self.rc.nogo_store.truncate(store_len);
        self.rc.restore_nogo_list();
        self.open_set.clear();
        if let Some(nc) = &mut self.nodes_cache {
            nc.clean(false);
        }
        r
    }

    fn check_abort(&self, op: &str) -> Result<(), EngineError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        if self.max_running_time_ms > 0 {
            let timeout = self.max_running_time_ms;
            if self.start_time.elapsed().as_millis() as u64 > timeout {
                return Err(EngineError::Timeout(format!("{op} timeout after {} seconds", timeout / 1000)));
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn get_start_path(&mut self, n1: NodeId, n2: NodeId, mwp: &MatchedWaypoint, end_pos: Option<usize>, same_segment_search: bool) -> Option<PathRef> {
        if let Some(ep) = end_pos {
            self.rc.nogo_store[ep].radius = 1.5;
        }
        let cp = mwp.crosspoint.unwrap_or(mwp.waypoint);
        let wp = self.rc.add_nogo_node(NamedNode::new(cp.ilon, cp.ilat));
        let p = self.get_start_path2(n1, n2, wp, end_pos, same_segment_search);
        if let Some(p) = &p {
            let mut b = p.borrow_mut();
            if b.cost >= 0 && same_segment_search && end_pos.is_some_and(|ep| self.rc.nogo_store[ep].radius < 1.5) {
                b.treedepth = 0;
            }
        }
        p
    }

    fn get_start_path2(&mut self, n1: NodeId, n2: NodeId, wp: usize, end_pos: Option<usize>, same_segment_search: bool) -> Option<PathRef> {
        self.rc.set_waypoint(wp, if same_segment_search { end_pos } else { None }, false);
        let detail = self.guide_track.is_some();
        let nc = self.nodes_cache.as_mut().unwrap();
        let g = &mut nc.graph;
        let start_link = g.new_link(NONE, n1);
        let start_path = Rc::new(RefCell::new(OsmPath::new_start(start_link, &self.rc, g)));
        g.add_link_holder(start_link, start_path.clone(), NONE);
        let mut best: Option<PathRef> = None;
        let mut best_link = NONE;
        let mut minradius = 1e10;
        let mut l = g.node(n1).firstlink;
        while l != NONE {
            let next_node = g.get_target(l, n1);
            let skip = g.is_hollow(next_node) || g.node(next_node).firstlink == NONE || next_node == n1 || next_node != n2;
            if !skip {
                self.rc.nogo_store[wp].radius = 1.5;
                let mut test = OsmPath::create(&start_path, l, None, detail, &mut self.rc, g);
                test.airdistance = match end_pos {
                    None => 0,
                    Some(ep) => {
                        let e = &self.rc.nogo_store[ep];
                        let nn = g.node(next_node);
                        calc_distance(nn.ilon, nn.ilat, e.ilon, e.ilat)
                    }
                };
                if self.rc.nogo_store[wp].radius < minradius {
                    best = Some(Rc::new(RefCell::new(test)));
                    minradius = self.rc.nogo_store[wp].radius;
                    best_link = l;
                }
            }
            l = g.get_next(l, n1);
        }
        if best_link != NONE {
            g.add_link_holder(best_link, best.clone().unwrap(), n1);
        }
        if let Some(b) = &best {
            b.borrow_mut().treedepth = 1;
        }
        self.rc.unset_waypoint();
        best
    }

    fn find_track_inner(&mut self, op: &str, start_wp: &MatchedWaypoint, end_wp: &MatchedWaypoint, cost_cutting: Option<&OsmTrack>, ref_track: Option<&OsmTrack>) -> Result<Option<OsmTrack>, EngineError> {
        let verbose_guide = self.guide_track.is_some();
        let mut max_total_cost = match &self.guide_track {
            Some(g) => g.cost + 5000,
            None => 1_000_000_000,
        };
        let mut first_match_cost = 1_000_000_000;
        self.match_path = None;
        let mut nodes_visited = 0;

        let (s1, s2) = (start_wp.node1.unwrap_or_default(), start_wp.node2.unwrap_or_default());
        let (e1, e2) = (end_wp.node1.unwrap_or_default(), end_wp.node2.unwrap_or_default());
        let start_node_id1 = s1.id();
        let start_node_id2 = s2.id();
        let end_node_id1 = e1.id();
        let end_node_id2 = e2.id();

        let (start1, start2, same_segment_search) = {
            let nc = self.nodes_cache.as_mut().unwrap();
            let start1 = nc.get_graph_node(s1.ilon, s1.ilat);
            let start2 = nc.get_graph_node(s2.ilon, s2.ilat);
            let end1 = nc.get_graph_node(e1.ilon, e1.ilat);
            let end2 = nc.get_graph_node(e2.ilon, e2.ilat);
            nc.graph.end_node1 = end1;
            nc.graph.end_node2 = end2;
            let same = (start1 == end1 && start2 == end2) || (start1 == end2 && start2 == end1);
            (start1, start2, same)
        };
        let cp = end_wp.crosspoint.unwrap_or(end_wp.waypoint);
        let end_pos = self.rc.add_nogo_node(NamedNode::new(cp.ilon, cp.ilat));
        let end_pos_xy = (cp.ilon, cp.ilat);

        {
            let nc = self.nodes_cache.as_mut().unwrap();
            if !nc.obtain_non_hollow_node(start1, &mut self.rc.way)? {
                return Ok(None);
            }
            nc.expand_hollow_link_targets(start1, &mut self.rc.way)?;
            if !nc.obtain_non_hollow_node(start2, &mut self.rc.way)? {
                return Ok(None);
            }
            nc.expand_hollow_link_targets(start2, &mut self.rc.way)?;
        }
        self.rc.start_direction_valid = self.rc.force_use_start_direction && self.rc.start_direction.is_some() && !self.rc.inverse_direction;

        let start_path1 = self.get_start_path(start1, start2, start_wp, Some(end_pos), same_segment_search);
        let start_path2 = self.get_start_path(start2, start1, start_wp, Some(end_pos), same_segment_search);

        if let Some(cc) = cost_cutting {
            if let (Some(pe1), Some(sp1)) = (cc.get_link(start_node_id1, start_node_id2), &start_path1) {
                let c = (sp1.borrow().cost - pe1.borrow().cost).max(0);
                if c < first_match_cost {
                    first_match_cost = c;
                }
            }
            if let (Some(pe2), Some(sp2)) = (cc.get_link(start_node_id2, start_node_id1), &start_path2) {
                let c = (sp2.borrow().cost - pe2.borrow().cost).max(0);
                if c < first_match_cost {
                    first_match_cost = c;
                }
            }
        }
        let (Some(start_path1), Some(start_path2)) = (start_path1, start_path2) else { return Ok(None) };

        let air = self.air_distance_cost_factor;
        let last_air = self.last_air_distance_cost_factor;
        self.open_set.clear();
        push_path(&mut self.open_set, start_path1, air);
        push_path(&mut self.open_set, start_path2, air);

        let mut open_border_list: Vec<PathRef> = Vec::new();
        let mut memory_panic_mode = false;
        let mut need_non_panic_processing = false;
        let consider_tr = self.rc.consider_turn_restrictions;
        let ti_mode = self.rc.turn_instruction_mode;
        let inverse_routing = self.rc.inverse_routing;
        let mut iter: u32 = 0;

        let mut gc_threshold = GC_MIN_NODES;
        loop {
            iter = iter.wrapping_add(1);
            if iter & 63 == 0 {
                self.check_abort(op)?;
                let g = &mut self.nodes_cache.as_mut().unwrap().graph;
                if g.live_nodes() > gc_threshold {
                    g.collect_garbage(self.open_set.values().chain(open_border_list.iter()));
                    gc_threshold = (5 * g.live_nodes() / 2).max(GC_MIN_NODES);
                }
            }
            let Some(path) = self.open_set.pop_lowest() else {
                if open_border_list.is_empty() {
                    break;
                }
                for p in open_border_list.drain(..) {
                    let (c, a) = {
                        let b = p.borrow();
                        (b.cost, b.airdistance)
                    };
                    self.open_set.add(c + (a as f64 * air) as i32, p);
                }
                memory_panic_mode = false;
                need_non_panic_processing = true;
                continue;
            };
            if path.borrow().airdistance == -1 {
                continue;
            }
            let nc = self.nodes_cache.as_mut().unwrap();
            let target = path.borrow().target_node;
            if nc.has_hollow_link_targets(target) {
                if !memory_panic_mode && !nc.graph.is_in_memory_bounds(self.open_set.size(), false) {
                    nc.graph.collect_outreachers();
                    while let Some(p3) = self.open_set.pop_lowest() {
                        let (ad, t3) = {
                            let b = p3.borrow();
                            (b.airdistance, b.target_node)
                        };
                        if ad != -1 && nc.graph.can_escape(t3) {
                            open_border_list.push(p3);
                        }
                    }
                    nc.graph.clear_temp();
                    for p in open_border_list.drain(..) {
                        let (c, a) = {
                            let b = p.borrow();
                            (b.cost, b.airdistance)
                        };
                        self.open_set.add(c + (a as f64 * air) as i32, p);
                    }
                    if !nc.graph.is_in_memory_bounds(self.open_set.size(), true) {
                        if max_total_cost < 1_000_000_000 || need_non_panic_processing {
                            return Err(EngineError::Msg("memory limit reached".into()));
                        }
                        memory_panic_mode = true;
                    }
                }
                if memory_panic_mode {
                    open_border_list.push(path);
                    continue;
                }
            }
            need_non_panic_processing = false;

            if self.node_limit > 0 {
                self.node_limit -= 1;
                if self.node_limit == 0 {
                    return Ok(None);
                }
            }
            nodes_visited += 1;

            let (current_link, source_node, current_node, treedepth, pcost) = {
                let p = path.borrow();
                (p.link, p.source_node, p.target_node, p.treedepth, p.cost)
            };
            let g = &mut nc.graph;
            if g.is_link_unused(current_link) {
                continue;
            }
            let current_node_id = g.id_from_pos(current_node);
            let source_node_id = g.id_from_pos(source_node);
            if !path.borrow().did_enter_destination_area() {
                self.island_node_pairs.add_temp_pair(source_node_id, current_node_id);
            }
            if treedepth != 1 {
                if treedepth == 0 {
                    path.borrow_mut().treedepth = 1;
                }
                if (source_node_id == end_node_id1 && current_node_id == end_node_id2) || (source_node_id == end_node_id2 && current_node_id == end_node_id1) {
                    let mut t = self.compile_track(&path);
                    t.showspeed = self.rc.showspeed;
                    t.show_speed_profile = self.rc.show_speed_profile;
                    return Ok(Some(t));
                }
                if let Some(cc) = cost_cutting
                    && let Some(pe) = cc.get_link(source_node_id, current_node_id)
                {
                    let pe_cost = pe.borrow().cost;
                    let p = path.borrow();
                    let mut parentcost = p.origin_element.as_ref().map(|e| e.borrow().cost).unwrap_or(0);
                    let c = p.cost - parentcost - pe_cost;
                    if c > 0 {
                        parentcost += c;
                    }
                    if parentcost < first_match_cost {
                        first_match_cost = parentcost;
                    }
                    let cost_estimate = p.cost + p.elevation_correction() + (cc.cost - pe_cost);
                    if cost_estimate <= max_total_cost {
                        self.match_path = Some(PathElement::from_path(&p, g));
                    }
                    if cost_estimate < max_total_cost {
                        max_total_cost = cost_estimate;
                    }
                }
            }
            let _ = first_match_cost;

            let first_link_holder = g.get_first_link_holder(current_link, source_node);
            {
                let mut lh = first_link_holder.clone();
                while let Some(h) = lh {
                    h.borrow_mut().airdistance = -1;
                    lh = h.borrow().next_for_link.clone();
                }
            }
            let treedepth = path.borrow().treedepth;
            if treedepth > 1 {
                let is_bidir = g.is_bidirectional(current_link);
                g.unlink_link(source_node, current_link);
                if is_bidir && !g.has_first_link_holder(current_link, current_node) && !consider_tr {
                    g.unlink_link(current_node, current_link);
                }
            }

            let add_diff = 100;
            let pair = path.borrow().airdistance; // the holder loop above may have set it to -1
            if pcost + pair > max_total_cost + add_diff {
                continue;
            }
            g.current_max_cost = max_total_cost;
            g.current_path_cost = pcost;
            g.destination = Some(end_pos_xy);

            // pre-paths (kinematic model only)
            self.rc.pre_paths.clear();
            if self.rc.kin.is_some() {
                let mut l = nc.graph.node(current_node).firstlink;
                while l != NONE {
                    let next_node = nc.graph.get_target(l, current_node);
                    if nc.obtain_non_hollow_node(next_node, &mut self.rc.way)? && nc.graph.node(next_node).firstlink != NONE && next_node != source_node {
                        let pb = path.borrow();
                        if let Some(pp) = self.rc.create_pre_path(&pb, l, &nc.graph) {
                            self.rc.pre_paths.push(pp);
                        }
                    }
                    l = nc.graph.get_next(l, current_node);
                }
            } else {
                // StdModel creates no pre-paths, but Java still loads the neighbours here
                let mut l = nc.graph.node(current_node).firstlink;
                while l != NONE {
                    let next_node = nc.graph.get_target(l, current_node);
                    nc.obtain_non_hollow_node(next_node, &mut self.rc.way)?;
                    l = nc.graph.get_next(l, current_node);
                }
            }

            let mut l = nc.graph.node(current_node).firstlink;
            while l != NONE {
                let link = l;
                let next_node = nc.graph.get_target(link, current_node);
                let ok = nc.obtain_non_hollow_node(next_node, &mut self.rc.way)? && nc.graph.node(next_node).firstlink != NONE && next_node != source_node;
                if !ok {
                    l = nc.graph.get_next(link, current_node);
                    continue;
                }
                let g = &nc.graph;
                let next_id = g.id_from_pos(next_node);
                if let Some(guide) = &mut self.guide_track {
                    let gidx = treedepth as usize + 1;
                    if gidx >= guide.nodes.len() {
                        l = g.get_next(link, current_node);
                        continue;
                    }
                    let gi = if inverse_routing { guide.nodes.len() - 1 - gidx } else { gidx };
                    let guide_id = guide.nodes[gi].borrow().id();
                    if next_id != guide_id {
                        if ti_mode > 0 {
                            let detour = OsmPath::create(&path, link, ref_track, true, &mut self.rc, g);
                            if detour.cost >= 0 && next_id != start_node_id1 && next_id != start_node_id2 {
                                guide.register_detour_for_id(current_node_id, PathElement::from_path(&detour, g));
                            }
                        }
                        l = g.get_next(link, current_node);
                        continue;
                    }
                }
                let mut best: Option<OsmPath> = None;
                let mut is_final_link = false;
                if (current_node_id == end_node_id1 || current_node_id == end_node_id2) && (next_id == end_node_id1 || next_id == end_node_id2) {
                    is_final_link = true;
                }
                let mut lh = first_link_holder.clone();
                while let Some(other) = lh {
                    if is_final_link {
                        self.rc.nogo_store[end_pos].radius = 1.5;
                        self.rc.set_waypoint(end_pos, None, true);
                    }
                    let test = OsmPath::create(&other, link, ref_track, verbose_guide, &mut self.rc, g);
                    if test.cost >= 0 && best.as_ref().is_none_or(|b| test.cost < b.cost) && g.id_from_pos(test.source_node) != g.id_from_pos(test.target_node) {
                        best = Some(test);
                    }
                    if is_final_link {
                        self.rc.unset_waypoint();
                    }
                    lh = other.borrow().next_for_link.clone();
                }
                if let Some(mut bp) = best {
                    bp.airdistance = if is_final_link {
                        0
                    } else {
                        let nn = g.node(next_node);
                        calc_distance(nn.ilon, nn.ilat, end_pos_xy.0, end_pos_xy.1)
                    };
                    let limit = if last_air != 0.0 { max_total_cost as f64 * last_air } else { max_total_cost as f64 } + add_diff as f64;
                    if is_final_link || ((bp.cost + bp.airdistance) as f64) <= limit {
                        let mut dominated = false;
                        let mut dom = g.get_first_link_holder(link, current_node);
                        while let Some(d) = dom {
                            let db = d.borrow();
                            if db.airdistance != -1 && bp.definitly_worse_than(&db) {
                                dominated = true;
                                break;
                            }
                            dom = db.next_for_link.clone();
                        }
                        if !dominated {
                            bp.treedepth = treedepth + 1;
                            let bref = Rc::new(RefCell::new(bp));
                            nc.graph.add_link_holder(link, bref.clone(), current_node);
                            push_path(&mut self.open_set, bref, air);
                        }
                    }
                }
                l = nc.graph.get_next(link, current_node);
            }
        }
        if nodes_visited < MAXNODES_ISLAND_CHECK && self.island_node_pairs.freeze_count() < 5 {
            return Err(EngineError::Island);
        }
        Ok(None)
    }

    fn compile_track(&mut self, path: &PathRef) -> OsmTrack {
        let g = &self.nodes_cache.as_ref().unwrap().graph;
        let mut element = PathElement::from_path(&path.borrow(), g);
        let guide = self.guide_track.is_some();
        if guide {
            let o = element.borrow().origin.clone();
            if let Some(o) = o {
                element = o;
            }
        }
        let total_time = element.borrow().get_time();
        let total_energy = element.borrow().get_energy();
        let mut track = OsmTrack { cost: path.borrow().cost, energy: path.borrow().get_total_energy() as i32, ..Default::default() };
        let mut distance = 0;
        let mut nodes: Vec<PeRef> = Vec::new();
        let mut cur = Some(element);
        while let Some(e) = cur {
            if guide && e.borrow().message.is_none() {
                e.borrow_mut().message = Some(MessageData::new_ref());
            }
            let next = e.borrow().origin.clone();
            if let Some(n) = &next
                && n.borrow().position_equals(&e.borrow())
            {
                cur = next;
                continue;
            }
            if self.rc.inverse_routing {
                let b = e.borrow();
                let t = b.get_time();
                b.set_time(total_time - t);
                let en = b.get_energy();
                b.set_energy(total_energy - en);
            }
            nodes.push(e.clone());
            if let Some(n) = &next {
                let nb = n.borrow();
                distance += e.borrow().calc_distance_to(nb.ilon, nb.ilat);
            }
            cur = next;
        }
        if !self.rc.inverse_routing {
            nodes.reverse();
        }
        track.nodes = nodes;
        track.distance = distance;
        track.build_map();
        if let Some(gt) = &self.guide_track {
            track.copy_detours(gt);
        }
        track
    }

    fn elevation_filter(&self, ilon: i32, ilat: i32) -> f64 {
        if let Some(nc) = &self.nodes_cache
            && nc.get_elevation_type(ilon, ilat) == 1
        {
            return -5.0;
        }
        -10.0
    }

    fn recalc_track(&mut self, t: &mut OsmTrack) {
        let mut totaldist = 0;
        let mut lasttime = 0f32;
        let mut speed_min = 9999f32;
        let mut direct_map: std::collections::BTreeMap<usize, i32> = std::collections::BTreeMap::new();
        let mut ascend = 0f64;
        let mut ehb = 0f64;
        let our_size = t.nodes.len();
        let mut ele_start = i16::MIN;
        let mut ele_end = i16::MIN;
        let ele_factor = if self.rc.inverse_routing { 0.25 } else { -0.25 };
        for i in 0..our_size {
            {
                let mut b = t.nodes[i].borrow_mut();
                if b.message.is_none() {
                    b.message = Some(MessageData::new_ref());
                }
            }
            let n = t.nodes[i].clone();
            let (angle, dist, n_last) = if i == 0 {
                (0.0, 0, None)
            } else if i == 1 {
                let nl = t.nodes[0].clone();
                let d = {
                    let (a, b) = (nl.borrow(), n.borrow());
                    a.calc_distance_to(b.ilon, b.ilat)
                };
                (0.0, d, Some(nl))
            } else {
                let p0 = t.nodes[i - 2].borrow();
                let p1 = t.nodes[i - 1].borrow();
                let p2 = n.borrow();
                let angle = self.rc.anglemeter.calc_angle(p0.ilon, p0.ilat, p1.ilon, p1.ilat, p2.ilon, p2.ilat);
                let d = p1.calc_distance_to(p2.ilon, p2.ilat);
                (angle, d, Some(t.nodes[i - 1].clone()))
            };
            let nb = n.borrow();
            {
                let mut m = nb.message.as_ref().unwrap().borrow_mut();
                m.linkdist = dist;
                m.turnangle = angle as f32;
            }
            totaldist += dist;
            let tmptime = nb.get_time() - lasttime;
            if dist > 0 {
                let speed = dist as f32 / tmptime * 3.6f32;
                speed_min = if speed_min.is_nan() || speed.is_nan() { f32::NAN } else { speed_min.min(speed) };
            }
            if tmptime == 1.0 {
                direct_map.insert(i, dist);
            }
            lasttime = nb.get_time();
            let ele = nb.selev;
            if ele != i16::MIN {
                ele_end = ele;
            }
            if ele_start == i16::MIN {
                ele_start = ele;
            }
            if let Some(nl) = n_last {
                let ele_last = nl.borrow().selev;
                if ele_last != i16::MIN {
                    ehb += (ele_last as i32 - ele as i32) as f64 * ele_factor;
                }
                let filter = self.elevation_filter(nb.ilon, nb.ilat);
                if ehb > 0.0 {
                    ascend += ehb;
                    ehb = 0.0;
                } else if ehb < filter {
                    ehb = filter;
                }
            }
        }
        t.ascend = ascend as i32;
        t.plain_ascend = ((ele_start as i32 - ele_end as i32) as f64 * ele_factor + 0.5) as i32;
        t.distance = totaldist;
        for (&key, &value) in &direct_map {
            let add_time = value as f32 / (speed_min / 3.6f32);
            let mut add_energy = 0.0;
            if key > 0 {
                let (a, b) = (t.nodes[key - 1].borrow(), t.nodes[key].borrow());
                let incline = if a.selev == i16::MIN || b.selev == i16::MIN { 0.0 } else { (a.selev as f64 / 4.0 - b.selev as f64 / 4.0) / value as f64 };
                let f_roll = self.rc.total_mass * 9.81 * (self.rc.default_c_r + incline);
                let spd = speed_min as f64 / 3.6;
                add_energy = value as f64 * (self.rc.s_c_x * spd * spd + f_roll);
            }
            for j in key..our_size {
                let b = t.nodes[j].borrow();
                let tt = b.get_time();
                b.set_time(tt + add_time);
                let e = b.get_energy();
                b.set_energy(e + add_energy as f32);
            }
        }
        t.energy = t.nodes.last().map(|n| n.borrow().get_energy()).unwrap_or(0.0) as i32;
    }

    fn post_elevation_check(&mut self, track: &mut OsmTrack) {
        let nodes = &track.nodes;
        let our_size = nodes.len();
        let mut last_pt: Option<PeRef> = None;
        let mut start_pt: Option<PeRef> = None;
        let mut last_elev = i16::MIN;
        let mut start_elev = i16::MIN;
        let mut end_elev;
        let mut start_idx: usize = 0;
        let mut dist: i32 = 0;
        let sel = |i: usize| nodes[i].borrow().selev;
        let dist_between = |a: &PeRef, b: &Option<PeRef>| -> i32 {
            match b {
                Some(b) => {
                    let bb = b.borrow();
                    a.borrow().calc_distance_to(bb.ilon, bb.ilat)
                }
                None => 0,
            }
        };
        for idx in 0..our_size {
            let n = nodes[idx].clone();
            let n_sel = sel(idx);
            if n_sel == i16::MIN && last_elev != i16::MIN && idx < our_size - 1 {
                if idx > 1 {
                    start_elev = sel(idx - 2);
                }
                if start_elev == i16::MIN {
                    start_elev = last_elev;
                }
                start_idx = idx;
                start_pt = last_pt.clone();
                dist = 0;
                if last_pt.is_some() {
                    dist += dist_between(&n, &last_pt);
                }
            } else if n_sel != i16::MIN && last_elev == i16::MIN && start_elev != i16::MIN {
                end_elev = if idx + 1 < our_size { sel(idx + 1) } else { i16::MIN };
                if end_elev == i16::MIN {
                    end_elev = n_sel;
                }
                let end_idx = idx;
                let tmp_idx = if start_idx > 1 { start_idx - 2 } else { start_idx.wrapping_sub(1) };
                if tmp_idx >= our_size {
                    last_elev = sel(idx);
                    last_pt = Some(n);
                    continue;
                }
                let mut tmp_pt = nodes[tmp_idx].clone();
                let diff_elev = end_elev as i32 - start_elev as i32;
                dist += dist_between(&tmp_pt, &start_pt);
                dist += dist_between(&n, &last_pt);
                let mut dist_rest = dist;
                let mut incline = diff_elev as f64 / (dist as f64 / 100.0);
                let mut last_msg = String::new();
                let mut tmpincline = 0.0;
                let mut startincline = 0.0;
                let mut selev = sel(tmp_idx) as f64;
                let mut has_incline_tags = false;
                for i in (start_idx - 1)..(end_idx + 1) {
                    let tmp = nodes[i].clone();
                    let msg_opt = tmp.borrow().message.as_ref().map(|m| m.borrow().way_key_values.clone().unwrap_or_default());
                    if let Some(msg) = msg_opt {
                        if msg != last_msg {
                            let revers = msg.contains("reversedirection=yes");
                            if let Some(pos) = msg.find("incline=") {
                                has_incline_tags = true;
                                let mut s = &msg[pos + 8..];
                                if let Some(p) = s.find(' ') {
                                    s = &s[..p];
                                }
                                if !s.is_empty() {
                                    let mut s2 = s;
                                    if let Some(ind) = s2.find('%') {
                                        s2 = &s2[..ind];
                                    }
                                    if let Some(ind) = s2.find('°') {
                                        s2 = &s2[..ind];
                                    }
                                    tmpincline = match parse_java_double(s2.trim()) {
                                        Some(v) => {
                                            if revers { -v } else { v }
                                        }
                                        None => 0.0,
                                    };
                                }
                            } else {
                                tmpincline = 0.0;
                            }
                            if startincline == 0.0 {
                                startincline = tmpincline;
                            } else if startincline < 0.0 && tmpincline > 0.0 {
                                let diff = end_elev as f64 - selev;
                                tmpincline = diff / (dist_rest as f64 / 100.0);
                            }
                        }
                        last_msg = msg;
                    }
                    let tmpdist = {
                        let tp = tmp_pt.borrow();
                        tmp.borrow().calc_distance_to(tp.ilon, tp.ilat)
                    };
                    dist_rest -= tmpdist;
                    if has_incline_tags {
                        incline = tmpincline;
                    }
                    selev += tmpdist as f64 / 100.0 * incline;
                    let s16 = (selev as i32) as i16;
                    {
                        let mut tb = tmp.borrow_mut();
                        tb.selev = s16;
                        if let Some(m) = &tb.message {
                            m.borrow_mut().ele = s16;
                        }
                    }
                    tmp_pt = tmp;
                }
                dist = 0;
            } else if n_sel != i16::MIN && last_elev == i16::MIN && start_idx == 0 {
                for i in 0..idx {
                    nodes[i].borrow_mut().selev = n_sel;
                }
            } else if n_sel == i16::MIN && idx == our_size - 1 {
                start_idx = idx;
                for node in nodes.iter().skip(start_idx) {
                    node.borrow_mut().selev = last_elev;
                }
            } else if n_sel == i16::MIN && last_pt.is_some() {
                dist += dist_between(&n, &last_pt);
            }
            last_elev = sel(idx);
            last_pt = Some(n);
        }
    }
}

/// `mergeTrack`
fn merge_track(m: &PeRef, old: &OsmTrack) -> OsmTrack {
    let mut track = OsmTrack { cost: old.cost, ..Default::default() };
    let mut chain = Vec::new();
    let mut e = Some(m.clone());
    while let Some(x) = e {
        let o = x.borrow().origin.clone();
        chain.push(x);
        e = o;
    }
    chain.reverse();
    track.nodes = chain;
    let mut last_id = 0i64;
    let id1 = m.borrow().id();
    let id0 = m.borrow().origin.as_ref().map(|o| o.borrow().id()).unwrap_or(0);
    let mut appending = false;
    for n in &old.nodes {
        if appending {
            track.nodes.push(n.clone());
        }
        let id = n.borrow().id();
        if id == id1 && last_id == id0 {
            appending = true;
        }
        last_id = id;
    }
    track.build_map();
    track
}
