//! `OsmTrack`, `VoiceHint`, `VoiceHintList` and `VoiceHintProcessor`.

use crate::path::{MessageData, MsgRef, PeRef, RoutingContext};
use crate::waypoint::{MatchedWaypoint, WAYPOINT_TYPE_DIRECT};

pub const C: i32 = 1;
pub const TL: i32 = 2;
pub const TSLL: i32 = 3;
pub const TSHL: i32 = 4;
pub const TR: i32 = 5;
pub const TSLR: i32 = 6;
pub const TSHR: i32 = 7;
pub const KL: i32 = 8;
pub const KR: i32 = 9;
pub const TLU: i32 = 10;
pub const TRU: i32 = 11;
pub const OFFR: i32 = 12;
pub const RNDB: i32 = 13;
pub const RNLB: i32 = 14;
pub const TU: i32 = 15;
pub const BL: i32 = 16;
pub const EL: i32 = 17;
pub const ER: i32 = 18;
pub const END: i32 = 100;

pub const TRANS_MODE_FOOT: i32 = 1;
pub const TRANS_MODE_BIKE: i32 = 2;
pub const TRANS_MODE_CAR: i32 = 3;

#[derive(Clone)]
pub struct VoiceHint {
    pub cmd: i32,
    pub old_way: Option<MsgRef>,
    pub good_way: Option<MsgRef>,
    pub bad_ways: Option<Vec<MsgRef>>,
    pub distance_to_next: f64,
    pub index_in_track: i32,
    pub angle: f32,
    pub lower_bad_way_angle: f32,
    pub higher_bad_way_angle: f32,
    pub turn_angle_consumed: bool,
    pub needs_real_turn: bool,
    pub max_bad_prio: i32,
    pub roundabout_exit: i32,
}

impl Default for VoiceHint {
    fn default() -> Self {
        VoiceHint {
            cmd: 0,
            old_way: None,
            good_way: None,
            bad_ways: None,
            distance_to_next: 0.0,
            index_in_track: 0,
            angle: f32::MAX,
            lower_bad_way_angle: -181.0,
            higher_bad_way_angle: 181.0,
            turn_angle_consumed: false,
            needs_real_turn: false,
            max_bad_prio: -1,
            roundabout_exit: 0,
        }
    }
}

fn is_180_deg_angle(angle: f32) -> bool {
    angle.abs() <= 180.0 && angle.abs() >= 179.0
}

impl VoiceHint {
    fn good(&self) -> std::cell::Ref<'_, MessageData> {
        self.good_way.as_ref().expect("goodWay").borrow()
    }
    fn old(&self) -> std::cell::Ref<'_, MessageData> {
        self.old_way.as_ref().expect("oldWay").borrow()
    }
    fn is_roundabout(&self) -> bool {
        self.roundabout_exit != 0
    }
    fn add_bad_way(&mut self, bad_way: Option<MsgRef>) {
        if let Some(b) = bad_way {
            self.bad_ways.get_or_insert_with(Vec::new).push(b);
        }
    }

    fn calc_command(&mut self) {
        if let Some(bad_ways) = &self.bad_ways {
            let good_angle = self.good().turnangle;
            for bw in bad_ways {
                let bw = bw.borrow();
                if bw.is_bad_oneway() {
                    continue;
                }
                if self.lower_bad_way_angle < bw.turnangle && bw.turnangle < good_angle {
                    self.lower_bad_way_angle = bw.turnangle;
                }
                if self.higher_bad_way_angle > bw.turnangle && bw.turnangle > good_angle {
                    self.higher_bad_way_angle = bw.turnangle;
                }
            }
        }
        let mut cmd_angle = self.angle;
        if self.angle == f32::MAX {
            cmd_angle = self.good().turnangle;
        }
        if self.cmd == BL {
            return;
        }
        let (lo, hi) = (self.lower_bad_way_angle, self.higher_bad_way_angle);
        self.cmd = if self.roundabout_exit > 0 {
            RNDB
        } else if self.roundabout_exit < 0 {
            RNLB
        } else if is_180_deg_angle(cmd_angle) && cmd_angle <= -179.0 && hi == 181.0 && lo == -181.0 {
            TU
        } else if cmd_angle < -159.0 {
            TLU
        } else if cmd_angle < -135.0 {
            TSHL
        } else if cmd_angle < -45.0 {
            if cmd_angle < -95.0 && hi < -30.0 && lo < -180.0 {
                TSHL
            } else if cmd_angle > -85.0 && lo > -180.0 && hi > -10.0 {
                TSLL
            } else if cmd_angle < -110.0 {
                TSHL
            } else if cmd_angle > -60.0 {
                TSLL
            } else {
                TL
            }
        } else if cmd_angle < -21.0 {
            if self.cmd != KR { TSLL } else { self.cmd }
        } else if cmd_angle < -5.0 {
            if lo < -100.0 && hi < 45.0 {
                TSLL
            } else if lo >= -100.0 && hi < 45.0 {
                KL
            } else if lo > -35.0 && hi > 55.0 {
                KR
            } else {
                C
            }
        } else if cmd_angle < 5.0 {
            if lo > -30.0 {
                KR
            } else if hi < 30.0 {
                KL
            } else {
                C
            }
        } else if cmd_angle < 21.0 {
            if lo > -45.0 && hi > 100.0 {
                TSLR
            } else if lo > -45.0 && hi <= 100.0 {
                KR
            } else if lo < -55.0 && hi < 35.0 {
                KL
            } else {
                C
            }
        } else if cmd_angle < 45.0 {
            TSLR
        } else if cmd_angle < 135.0 {
            if cmd_angle < 85.0 && hi < 180.0 && lo < 10.0 {
                TSLR
            } else if cmd_angle > 95.0 && lo > 30.0 && hi > 180.0 {
                TSHR
            } else if cmd_angle as f64 > 110.0 {
                TSHR
            } else if (cmd_angle as f64) < 60.0 {
                TSLR
            } else {
                TR
            }
        } else if cmd_angle < 159.0 {
            TSHR
        } else if is_180_deg_angle(cmd_angle) && cmd_angle >= 179.0 && hi == 181.0 && lo == -181.0 {
            TU
        } else {
            TRU
        };
    }

    fn has_give_way(&self) -> bool {
        let Some(ow) = &self.old_way else { return false };
        let ow = ow.borrow();
        let Some(nkv) = &ow.node_key_values else { return false };
        let wkv = ow.way_key_values.as_deref().unwrap_or("");
        let gw = nkv.contains("highway=give_way") || nkv.contains("highway=stop");
        if wkv.contains("reversedirection=yes") { gw && nkv.contains("direction=backward") } else { gw && !nkv.contains("direction=backward") }
    }
}

pub struct VoiceHintList {
    pub transport_mode: i32,
    pub turn_instruction_mode: i32,
    pub list: Vec<VoiceHint>,
}

/// Holder chains of `CompactLongMap<OsmPathElementHolder>`
type ElementMap = crate::util::FxHashMap<i64, Vec<PeRef>>;

#[derive(Default)]
pub struct OsmTrack {
    pub nodes: Vec<PeRef>,
    pub(crate) nodes_map: Option<ElementMap>,
    pub(crate) detour_map: Option<ElementMap>,
    pub voice_hints: Option<VoiceHintList>,
    pub distance: i32,
    pub ascend: i32,
    pub plain_ascend: i32,
    pub cost: i32,
    pub energy: i32,
    pub showspeed: bool,
    pub show_speed_profile: bool,
    pub show_time: bool,
    pub name: String,
    pub matched_waypoints: Vec<MatchedWaypoint>,
}

impl OsmTrack {
    pub fn add_node(&mut self, n: PeRef) {
        self.nodes.insert(0, n);
    }

    pub fn register_detour_for_id(&mut self, id: i64, detour: PeRef) {
        self.detour_map.get_or_insert_with(Default::default).entry(id).or_default().push(detour);
    }

    pub fn copy_detours(&mut self, source: &OsmTrack) {
        self.detour_map = source.detour_map.clone();
    }

    fn add_detours(&mut self, source: &OsmTrack) {
        if let Some(dm) = &mut self.detour_map
            && let Some(sdm) = &source.detour_map
        {
            for (id, v) in sdm {
                if !dm.contains_key(id) && source.contains_node(*id) {
                    dm.insert(*id, v.clone());
                }
            }
        }
    }

    pub fn build_map(&mut self) {
        let mut m: ElementMap = Default::default();
        for n in &self.nodes {
            let id = n.borrow().id();
            m.entry(id).or_default().push(n.clone());
        }
        self.nodes_map = Some(m);
    }

    pub fn add_nodes(&mut self, t: &OsmTrack) {
        for n in &t.nodes {
            self.add_node(n.clone());
        }
        self.build_map();
    }

    pub fn contains_node(&self, id: i64) -> bool {
        self.nodes_map.as_ref().is_some_and(|m| m.contains_key(&id))
    }

    /// `getLink(n1, n2)`
    pub fn get_link(&self, n1: i64, n2: i64) -> Option<PeRef> {
        let m = self.nodes_map.as_ref()?;
        for h in m.get(&n2)? {
            let b = h.borrow();
            if let Some(e1) = &b.origin
                && e1.borrow().id() == n1
            {
                return Some(h.clone());
            }
        }
        None
    }

    /// `aggregateMessages`: returns the tab separated rows.
    pub fn aggregate_messages(&self) -> Vec<MessageData> {
        let mut res = Vec::new();
        let mut current: Option<MessageData> = None;
        for n in &self.nodes {
            let b = n.borrow();
            let Some(m) = &b.message else { continue };
            let m = m.borrow();
            if m.way_key_values.is_none() {
                continue;
            }
            let mut md = m.clone();
            if let Some(cur) = current.take() {
                if cur.node_key_values.is_some() || cur.way_key_values != md.way_key_values {
                    res.push(cur);
                } else {
                    md.add(&cur);
                }
            }
            current = Some(md);
        }
        if let Some(c) = current {
            res.push(c);
        }
        res
    }

    pub fn append_track(&mut self, t: &OsmTrack) {
        let our_size = self.nodes.len();
        if our_size > 0 && t.nodes.len() > 1 {
            t.nodes[1].borrow_mut().origin = Some(self.nodes[our_size - 1].clone());
        }
        let t0 = if our_size > 0 { self.nodes[our_size - 1].borrow().get_time() } else { 0.0 };
        let e0 = if our_size > 0 { self.nodes[our_size - 1].borrow().get_energy() } else { 0.0 };
        let c0 = if our_size > 0 { self.nodes[our_size - 1].borrow().cost } else { 0 };
        for (i, e) in t.nodes.iter().enumerate() {
            if i == 0 && our_size > 0 && self.nodes[our_size - 1].borrow().selev == i16::MIN {
                let s = e.borrow().selev;
                self.nodes[our_size - 1].borrow_mut().selev = s;
            }
            if i > 0 || our_size == 0 {
                {
                    let mut b = e.borrow_mut();
                    let tt = b.get_time();
                    b.set_time(tt + t0);
                    let ee = b.get_energy();
                    b.set_energy(ee + e0);
                    b.cost += c0;
                    if let Some(m) = &b.message {
                        let mut m = m.borrow_mut();
                        if !(m.lon == b.ilon && m.lat == b.ilat) {
                            m.lon = b.ilon;
                            m.lat = b.ilat;
                        }
                    }
                }
                self.nodes.push(e.clone());
            }
        }
        if let Some(vh) = &t.voice_hints {
            let mut list = vh.list.clone();
            if our_size > 0 {
                for h in list.iter_mut() {
                    h.index_in_track += our_size as i32 - 1;
                }
            }
            match &mut self.voice_hints {
                None => self.voice_hints = Some(VoiceHintList { transport_mode: vh.transport_mode, turn_instruction_mode: vh.turn_instruction_mode, list }),
                Some(v) => v.list.extend(list),
            }
        } else if self.detour_map.is_none() {
            self.detour_map = t.detour_map.clone();
        } else {
            self.add_detours(t);
        }
        self.distance += t.distance;
        self.ascend += t.ascend;
        self.plain_ascend += t.plain_ascend;
        self.cost += t.cost;
        self.energy = self.nodes.last().map(|n| n.borrow().get_energy()).unwrap_or(0.0) as i32;
        self.showspeed |= t.showspeed;
        self.show_speed_profile |= t.show_speed_profile;
    }

    pub fn get_total_seconds(&self) -> i32 {
        let s = if self.nodes.len() < 2 { 0.0 } else { self.nodes[self.nodes.len() - 1].borrow().get_time() - self.nodes[0].borrow().get_time() };
        (s + 0.5) as i32
    }

    fn get_matched_waypoint(&self, idx: i32) -> Option<&MatchedWaypoint> {
        self.matched_waypoints.iter().find(|w| w.index_in_track == idx)
    }

    fn get_min_distance(&self) -> f64 {
        match &self.voice_hints {
            Some(v) => match v.transport_mode {
                TRANS_MODE_CAR => 20.0,
                TRANS_MODE_FOOT => 3.0,
                _ => 5.0,
            },
            None => 2.0,
        }
    }

    pub fn process_voice_hints(&mut self, rc: &RoutingContext) {
        let transport_mode = if rc.car_mode {
            TRANS_MODE_CAR
        } else if rc.bike_mode {
            TRANS_MODE_BIKE
        } else {
            TRANS_MODE_FOOT
        };
        self.voice_hints = Some(VoiceHintList { transport_mode, turn_instruction_mode: rc.turn_instruction_mode, list: Vec::new() });
        if self.detour_map.is_none() && !rc.has_direct_routing {
            return;
        }
        let mut node_nr = self.nodes.len() as i32 - 1;
        let mut node = Some(self.nodes[node_nr as usize].clone());
        let mut inputs: Vec<VoiceHint> = Vec::new();
        while let Some(nd) = node {
            let origin = nd.borrow().origin.clone();
            if let Some(origin) = &origin {
                let nb = nd.borrow();
                if node_nr == self.nodes.len() as i32 - 1 {
                    let input = VoiceHint {
                        good_way: nb.message.clone(),
                        old_way: nb.message.clone(),
                        index_in_track: self.nodes.len() as i32 - 1,
                        cmd: END,
                        ..Default::default()
                    };
                    inputs.insert(0, input);
                }
                let ob = origin.borrow();
                node_nr -= 1;
                let mut input = VoiceHint {
                    index_in_track: node_nr,
                    good_way: nb.message.clone(),
                    old_way: if ob.message.is_none() { nb.message.clone() } else { ob.message.clone() },
                    ..Default::default()
                };
                if matches!(rc.turn_instruction_mode, 2 | 4 | 8 | 9)
                    && let Some(mwpt) = self.get_matched_waypoint(node_nr)
                    && mwpt.wpttype == WAYPOINT_TYPE_DIRECT
                {
                    input.cmd = BL;
                    let src = if node_nr == 0 { &ob.message } else { &nb.message };
                    input.angle = src.as_ref().map(|m| m.borrow().turnangle).unwrap_or(0.0);
                    input.distance_to_next = crate::util::calc_distance(nb.ilon, nb.ilat, ob.ilon, ob.ilat) as f64;
                }
                if let Some(dm) = &self.detour_map
                    && node_nr >= 0
                    && let Some(detours) = dm.get(&ob.id())
                {
                    for e in detours {
                        input.add_bad_way(start_section(e, ob.ilon, ob.ilat));
                    }
                }
                inputs.push(input);
            }
            node = origin;
        }
        let vproc = VoiceHintProcessor { explicit_roundabouts: rc.turn_instruction_roundabouts, transport_mode };
        let results = vproc.process(inputs);
        let min_distance = self.get_min_distance();
        let results_last = vproc.post_process(results, rc.turn_instruction_catching_range, min_distance);
        self.voice_hints.as_mut().unwrap().list.extend(results_last);
    }
}

fn start_section(element: &PeRef, root_lon: i32, root_lat: i32) -> Option<MsgRef> {
    let mut e = element.clone();
    let mut cnt = 0;
    loop {
        let origin = e.borrow().origin.clone();
        let Some(o) = origin else { return None };
        let (olon, olat) = (o.borrow().ilon, o.borrow().ilat);
        if olat == root_lat && olon == root_lon {
            return e.borrow().message.clone();
        }
        e = o;
        cnt += 1;
        if cnt == 1_000_001 {
            return None;
        }
    }
}

// ---------------------------------------------------------------- VoiceHintProcessor

const SIGNIFICANT_ANGLE: f64 = 22.5;
const INTERNAL_CATCHING_RANGE_NEAR: f64 = 2.0;
const INTERNAL_CATCHING_RANGE_WIDE: f64 = 10.0;

struct VoiceHintProcessor {
    explicit_roundabouts: bool,
    transport_mode: i32,
}

fn sum_non_consumed_within_catching_range(inputs: &mut [VoiceHint], offset: usize, range: f64) -> f32 {
    let mut distance = 0.0;
    let mut angle = 0f32;
    let mut offset = offset as i64;
    while offset >= 0 && distance < range {
        let input = &mut inputs[offset as usize];
        offset -= 1;
        if input.turn_angle_consumed || input.cmd == BL || input.cmd == END {
            break;
        }
        let (ta, ld) = {
            let g = input.good();
            (g.turnangle, g.linkdist)
        };
        angle += ta;
        distance += ld as f64;
        input.turn_angle_consumed = true;
    }
    angle
}

impl VoiceHintProcessor {
    /// inputs are in reverse order; the result is in travel direction (indices into `inputs`
    /// are not needed afterwards, so hints are moved out).
    fn process(&self, mut inputs: Vec<VoiceHint>) -> Vec<VoiceHint> {
        let mut results: Vec<usize> = Vec::new();
        let mut distance = 0.0;
        let mut round_about_turn_angle = 0f32;
        let mut roundabout_exit = 0;
        let mut roundabout_start_idx: i64 = -1;

        for hint_idx in 0..inputs.len() {
            if inputs[hint_idx].cmd == BL {
                results.push(hint_idx);
                continue;
            }
            let (turn_angle, current_prio, good_link, good_linkdist) = {
                let g = inputs[hint_idx].good();
                (g.turnangle, g.get_prio(), g.is_link_type(), g.linkdist)
            };
            if hint_idx != 0 {
                distance += good_linkdist as f64;
            }
            let (old_prio, old_link, old_roundabout) = {
                let o = inputs[hint_idx].old();
                (o.get_prio(), o.is_link_type(), o.is_roundabout())
            };
            let min_prio = old_prio.min(current_prio);
            let is_link2_highway = old_link && !good_link;
            let is_highway2_link = !old_link && good_link;

            if self.explicit_roundabouts && old_roundabout {
                if roundabout_start_idx == -1 {
                    roundabout_start_idx = hint_idx as i64;
                }
                round_about_turn_angle += sum_non_consumed_within_catching_range(&mut inputs, hint_idx, INTERNAL_CATCHING_RANGE_NEAR);
                let input = &inputs[hint_idx];
                if roundabout_start_idx == hint_idx as i64
                    && let Some(bws) = &input.bad_ways
                {
                    round_about_turn_angle -= input.good().turnangle;
                    for bw in bws {
                        let bw = bw.borrow();
                        if !bw.is_bad_oneway() {
                            round_about_turn_angle += bw.turnangle;
                        }
                    }
                }
                let mut is_exit = roundabout_exit == 0;
                if let Some(bws) = &input.bad_ways {
                    for bw in bws {
                        let bw = bw.borrow();
                        if !bw.is_bad_oneway() && bw.is_good_for_cars() {
                            is_exit = true;
                            break;
                        }
                    }
                }
                if is_exit {
                    roundabout_exit += 1;
                }
                continue;
            }
            if roundabout_exit > 0 {
                {
                    let input = &mut inputs[hint_idx];
                    input.angle = round_about_turn_angle;
                    input.good_way.as_ref().unwrap().borrow_mut().turnangle = round_about_turn_angle;
                    input.distance_to_next = distance;
                    input.turn_angle_consumed = true;
                    input.roundabout_exit = if round_about_turn_angle < 0.0 { roundabout_exit } else { -roundabout_exit };
                }
                let mut tmpangle = 0f32;
                let mut tmp_bad: Vec<MsgRef> = Vec::new();
                let mut i = hint_idx as i64 - 1;
                while i > roundabout_start_idx {
                    let vh = &inputs[i as usize];
                    let (g_ta, g_ld, g_prio) = {
                        let g = vh.good();
                        (g.turnangle, g.linkdist, g.priorityclassifier)
                    };
                    tmpangle += g_ta;
                    if let Some(bws) = &vh.bad_ways {
                        for bw in bws {
                            if !bw.borrow().is_bad_oneway() {
                                let md = MessageData { linkdist: g_ld, priorityclassifier: g_prio, turnangle: tmpangle, ..Default::default() };
                                tmp_bad.push(std::rc::Rc::new(std::cell::RefCell::new(md)));
                            }
                        }
                    }
                    i -= 1;
                }
                distance = 0.0;
                inputs[hint_idx].bad_ways = Some(tmp_bad);
                results.push(hint_idx);
                round_about_turn_angle = 0.0;
                roundabout_exit = 0;
                roundabout_start_idx = -1;
                continue;
            }

            let next_give_way = hint_idx + 1 < inputs.len() && inputs[hint_idx + 1].has_give_way();
            let input = &mut inputs[hint_idx];
            let mut max_prio_all = -1;
            let mut max_prio_candidates = -1;
            let mut max_angle = -180f32;
            let mut min_angle = 180f32;
            let mut min_abs_ange_raw = 180f32;
            let mut is_badway_link = false;
            if let Some(bws) = input.bad_ways.clone() {
                for bw in &bws {
                    let bw = bw.borrow();
                    let bad_prio = bw.get_prio();
                    let bad_turn = bw.turnangle;
                    if bw.is_link_type() {
                        is_badway_link = true;
                    }
                    if bad_prio > max_prio_all {
                        max_prio_all = bad_prio;
                        input.max_bad_prio = input.max_bad_prio.max(bad_prio);
                    }
                    if bw.is_bad_oneway() {
                        if min_abs_ange_raw == 180.0 {
                            min_abs_ange_raw = turn_angle.abs();
                        }
                        continue;
                    }
                    if bad_turn.abs() - turn_angle.abs() > 80.0 {
                        if min_abs_ange_raw == 180.0 {
                            min_abs_ange_raw = turn_angle.abs();
                        }
                        continue;
                    }
                    if bw.costfactor < 20.0 && bad_turn.abs() < min_abs_ange_raw {
                        min_abs_ange_raw = bad_turn.abs();
                    }
                    if bad_prio > max_prio_candidates {
                        max_prio_candidates = bad_prio;
                        input.max_bad_prio = input.max_bad_prio.max(bad_prio);
                    }
                    if bad_turn > max_angle {
                        max_angle = bad_turn;
                    }
                    if bad_turn < min_angle {
                        min_angle = bad_turn;
                    }
                }
            }
            let has_bad = input.bad_ways.is_some();
            let has_something_more_straight = turn_angle.abs() > 35.0 && has_bad;
            let no_link_but_bad_way_prio = max_prio_all > min_prio && !is_link2_highway;
            let bad_way_has_prio = max_prio_candidates > current_prio;
            let is_u_turn = is_180_deg_angle(turn_angle);
            let is_bad_way_link_but_no_link = !is_highway2_link && is_badway_link && turn_angle.abs() > 5.0;
            let is_link_but_no_bad_way_link = is_highway2_link && !is_badway_link && turn_angle.abs() < 5.0;
            let same_prio_small_bad_angle =
                current_prio == old_prio && (min_prio - max_prio_all <= 2) && !is_badway_link && min_abs_ange_raw != 180.0 && min_abs_ange_raw < 35.0;
            let must_give_way = self.transport_mode != TRANS_MODE_FOOT && has_bad && !bad_way_has_prio && (input.has_give_way() || next_give_way);
            let unconditional_trigger = has_something_more_straight
                || no_link_but_bad_way_prio
                || bad_way_has_prio
                || is_u_turn
                || is_bad_way_link_but_no_link
                || is_link_but_no_bad_way_link
                || same_prio_small_bad_angle
                || must_give_way;
            let conditional_trigger = max_prio_candidates >= min_prio;

            if unconditional_trigger || conditional_trigger {
                input.angle = turn_angle;
                input.calc_command();
                let is_straight = input.cmd == C;
                input.needs_real_turn = !unconditional_trigger && is_straight;
                if turn_angle.abs() > 5.0 {
                    if max_angle < turn_angle && max_angle > turn_angle - 45.0 - turn_angle.max(0.0) {
                        input.cmd = KR;
                    }
                    if min_angle > turn_angle && min_angle < turn_angle + 45.0 - turn_angle.min(0.0) {
                        input.cmd = KL;
                    }
                }
                if self.explicit_roundabouts {
                    let a = sum_non_consumed_within_catching_range(&mut inputs, hint_idx, INTERNAL_CATCHING_RANGE_WIDE);
                    inputs[hint_idx].angle = a;
                } else {
                    inputs[hint_idx].turn_angle_consumed = true;
                }
                inputs[hint_idx].distance_to_next = distance;
                distance = 0.0;
                results.push(hint_idx);
            }
            if !results.is_empty() && distance < INTERNAL_CATCHING_RANGE_NEAR {
                let add = sum_non_consumed_within_catching_range(&mut inputs, hint_idx, INTERNAL_CATCHING_RANGE_NEAR);
                let last = *results.last().unwrap();
                inputs[last].angle += add;
            }
        }

        // reverse order (= travel direction), filter
        let mut results2: Vec<usize> = Vec::new();
        let mut i = results.len();
        while i > 0 {
            i -= 1;
            let mut hint = results[i];
            if inputs[hint].cmd == 0 {
                inputs[hint].calc_command();
            }
            if inputs[hint].cmd == END {
                results2.push(hint);
                continue;
            }
            if !(inputs[hint].needs_real_turn && (inputs[hint].cmd == C || inputs[hint].cmd == BL)) {
                let mut dist = inputs[hint].distance_to_next;
                while dist < INTERNAL_CATCHING_RANGE_NEAR && i > 0 {
                    let h2 = results[i - 1];
                    dist = inputs[h2].distance_to_next;
                    inputs[hint].distance_to_next += dist;
                    let ha = inputs[hint].angle;
                    inputs[hint].angle = ha + inputs[h2].angle;
                    i -= 1;
                    if inputs[h2].is_roundabout() {
                        inputs[h2].angle = inputs[hint].angle;
                        hint = h2;
                        break;
                    }
                }
                if !self.explicit_roundabouts {
                    inputs[hint].roundabout_exit = 0;
                }
                inputs[hint].calc_command();
                results2.push(hint);
            } else if inputs[hint].cmd == BL {
                results2.push(hint);
            } else if let Some(&last) = results2.last() {
                let d = inputs[hint].distance_to_next;
                inputs[last].distance_to_next += d;
            }
        }
        results2.into_iter().map(|i| inputs[i].clone()).collect()
    }

    fn post_process(&self, mut inputs: Vec<VoiceHint>, catching_range: f64, min_range: f64) -> Vec<VoiceHint> {
        let mut results: Vec<usize> = Vec::new();
        let mut input_last: Option<usize> = None;
        let mut input_last_saved: Option<usize> = None;
        let mut hint_idx = 0usize;
        while hint_idx < inputs.len() {
            let input = hint_idx;
            let next_input = if hint_idx + 1 < inputs.len() { Some(hint_idx + 1) } else { None };
            if inputs[input].cmd == BL {
                results.push(input);
                hint_idx += 1;
                continue;
            }
            let cmd = inputs[input].cmd;
            let is_ckk = cmd == C || cmd == KR || cmd == KL;
            let good_link = inputs[input].good().is_link_type();
            let good_prio = inputs[input].good().get_prio();
            match next_input {
                None => {
                    if cmd == END {
                        hint_idx += 1;
                        continue;
                    } else if is_ckk && !good_link {
                        if self.check_straight_hold(&inputs[input], input_last_saved.map(|i| &inputs[i]), min_range) {
                            results.push(input);
                        } else {
                            if let Some(l) = input_last {
                                let d = inputs[input].distance_to_next;
                                inputs[l].distance_to_next += d;
                            }
                            hint_idx += 1;
                            continue;
                        }
                    } else {
                        results.push(input);
                    }
                }
                Some(next) => {
                    let last_saved_far = input_last_saved.is_some_and(|l| inputs[l].distance_to_next > catching_range);
                    if last_saved_far || inputs[input].distance_to_next > catching_range {
                        if is_ckk {
                            if self.check_straight_hold(&inputs[input], input_last_saved.map(|i| &inputs[i]), min_range) {
                                results.push(input);
                                input_last_saved = Some(input);
                            } else if let Some(l) = input_last_saved {
                                let d = inputs[input].distance_to_next;
                                inputs[l].distance_to_next += d;
                            }
                        } else if good_prio == 29 && inputs[input].max_bad_prio == 30 && check_for_next_none_motorway(&inputs, hint_idx, 3) {
                            if cmd == KR || cmd == TSLR {
                                inputs[input].cmd = ER;
                            } else if cmd == KL || cmd == TSLL {
                                inputs[input].cmd = EL;
                            }
                            results.push(input);
                            input_last_saved = Some(input);
                        } else {
                            let h = &inputs[input];
                            if (good_prio != 28 && good_prio != 30 && good_prio != 26)
                                || h.is_roundabout()
                                || h.angle.abs() > 21.0
                                || (h.angle.abs() - h.lower_bad_way_angle) < 21.0
                            {
                                results.push(input);
                                input_last_saved = Some(input);
                            } else if let Some(l) = input_last_saved {
                                let d = inputs[input].distance_to_next;
                                inputs[l].distance_to_next += d;
                            }
                        }
                    } else if inputs[input].distance_to_next < catching_range {
                        let mut _dist = inputs[input].distance_to_next;
                        let mut angles = inputs[input].angle;
                        let mut save = false;
                        _dist += inputs[next].distance_to_next;
                        angles += inputs[next].angle;
                        if is_ckk && !good_link {
                            if good_prio < inputs[input].max_bad_prio {
                                if let Some(ls) = input_last_saved
                                    && inputs[ls].cmd != C
                                    && inputs[ls].distance_to_next > min_range
                                    && self.transport_mode != TRANS_MODE_CAR
                                {
                                    save = true;
                                    let next_c = inputs[next].cmd == C && !inputs[next].good().is_link_type();
                                    if next_c {
                                        let d = inputs[next].distance_to_next;
                                        inputs[input].distance_to_next += d;
                                        hint_idx += 1;
                                    }
                                }
                            } else if let Some(l) = input_last_saved {
                                let d = inputs[input].distance_to_next;
                                inputs[l].distance_to_next += d;
                            }
                        } else if good_prio == 29 && inputs[input].max_bad_prio == 30 {
                            if cmd == KR || cmd == TSLR {
                                inputs[input].cmd = ER;
                            } else if cmd == KL || cmd == TSLL {
                                inputs[input].cmd = EL;
                            }
                            save = true;
                        } else if is_180_deg_angle(inputs[input].angle) {
                            save = true;
                        } else if self.transport_mode == TRANS_MODE_CAR && (angles.abs() as f64) > 180.0 - SIGNIFICANT_ANGLE {
                            inputs[input].angle = angles;
                            inputs[input].calc_command();
                            let d = inputs[next].distance_to_next;
                            inputs[input].distance_to_next += d;
                            save = true;
                            hint_idx += 1;
                        } else if (angles.abs() as f64) < SIGNIFICANT_ANGLE && inputs[input].distance_to_next < min_range {
                            inputs[input].angle = angles;
                            inputs[input].calc_command();
                            let d = inputs[next].distance_to_next;
                            inputs[input].distance_to_next += d;
                            save = true;
                            hint_idx += 1;
                        } else if (inputs[input].angle.abs() as f64) > SIGNIFICANT_ANGLE {
                            save = true;
                        } else if (inputs[input].angle.abs() as f64) < SIGNIFICANT_ANGLE {
                            // not saved
                        } else {
                            let d = inputs[input].distance_to_next;
                            inputs[next].distance_to_next += d;
                            save = false;
                        }
                        if save {
                            results.push(input);
                            input_last_saved = Some(input);
                        }
                    } else {
                        results.push(input);
                        input_last_saved = Some(input);
                    }
                }
            }
            input_last = Some(input);
            hint_idx += 1;
        }
        if let Some(&last) = results.last()
            && inputs[last].cmd == END
        {
            results.pop();
        }
        results.into_iter().map(|i| inputs[i].clone()).collect()
    }

    fn check_straight_hold(&self, input: &VoiceHint, input_last_saved: Option<&VoiceHint>, min_range: f64) -> bool {
        if input.index_in_track == 0 {
            return false;
        }
        let bad_one_way = input.bad_ways.as_ref().is_some_and(|b| b.iter().any(|m| m.borrow().is_bad_oneway()));
        if bad_one_way && input.lower_bad_way_angle == -181.0 && input.higher_bad_way_angle == 181.0 {
            return false;
        }
        if (input.lower_bad_way_angle != -181.0 && input.lower_bad_way_angle.abs() > 135.0 && input.higher_bad_way_angle.abs() > 35.0)
            || (input.higher_bad_way_angle != 181.0 && input.higher_bad_way_angle > 135.0 && input.lower_bad_way_angle.abs() > 35.0)
        {
            return false;
        }
        let gp = input.good().get_prio();
        ((input.lower_bad_way_angle.abs() < 35.0 || input.higher_bad_way_angle < 35.0) || gp < input.max_bad_prio || gp > input.old().get_prio())
            && input_last_saved.is_none_or(|l| l.distance_to_next > min_range)
            && input.distance_to_next > min_range
    }
}

fn check_for_next_none_motorway(inputs: &[VoiceHint], offset: usize, testsize: usize) -> bool {
    let mut i = 1;
    while i < testsize + 1 && offset + i < inputs.len() {
        let prio = inputs[offset + i].good().get_prio();
        if prio < 29 {
            return true;
        }
        if prio == 30 {
            return false;
        }
        i += 1;
    }
    false
}
