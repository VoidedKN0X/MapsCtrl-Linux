//! `RoutingContext`, `OsmPath` with its two models (`StdPath`, `KinematicPath`),
//! `KinematicModel`, `KinematicPrePath`, `MessageData` and `OsmPathElement`.

use crate::expr::ExprContext;
use crate::graph::{Graph, LinkId, NONE, NodeId, decode_geometry, is_turn_forbidden};
use crate::track::OsmTrack;
use crate::util::{AngleMeter, DEG_TO_RAD, distance as cheap_distance, java_round, lon_lat_to_meter_scales};
use std::cell::RefCell;
use std::rc::Rc;

pub type PathRef = Rc<RefCell<OsmPath>>;
pub type PeRef = Rc<RefCell<PathElement>>;
pub type MsgRef = Rc<RefCell<MessageData>>;

// ---------------------------------------------------------------- MessageData

#[derive(Clone, Debug)]
pub struct MessageData {
    pub linkdist: i32,
    pub linkelevationcost: i32,
    pub linkturncost: i32,
    pub linknodecost: i32,
    pub linkinitcost: i32,
    pub costfactor: f32,
    pub priorityclassifier: i32,
    pub classifiermask: i32,
    pub turnangle: f32,
    pub way_key_values: Option<String>,
    pub node_key_values: Option<String>,
    pub lon: i32,
    pub lat: i32,
    pub ele: i16,
    pub time: f32,
    pub energy: f32,
    pub vmax_explicit: i32,
    pub vmax: i32,
    pub vmin: i32,
    pub vnode0: i32,
    pub vnode1: i32,
    pub extra_time: i32,
}

impl Default for MessageData {
    fn default() -> Self {
        MessageData {
            linkdist: 0,
            linkelevationcost: 0,
            linkturncost: 0,
            linknodecost: 0,
            linkinitcost: 0,
            costfactor: 0.0,
            priorityclassifier: 0,
            classifiermask: 0,
            turnangle: 0.0,
            way_key_values: None,
            node_key_values: None,
            lon: 0,
            lat: 0,
            ele: 0,
            time: 0.0,
            energy: 0.0,
            vmax_explicit: -1,
            vmax: -1,
            vmin: -1,
            vnode0: 999,
            vnode1: 999,
            extra_time: 0,
        }
    }
}

impl MessageData {
    pub fn new_ref() -> MsgRef {
        Rc::new(RefCell::new(MessageData::default()))
    }
    pub fn add(&mut self, d: &MessageData) {
        self.linkdist += d.linkdist;
        self.linkelevationcost += d.linkelevationcost;
        self.linkturncost += d.linkturncost;
        self.linknodecost += d.linknodecost;
        self.linkinitcost += d.linkinitcost;
    }
    pub fn get_prio(&self) -> i32 {
        self.priorityclassifier
    }
    pub fn is_bad_oneway(&self) -> bool {
        self.classifiermask & 1 != 0
    }
    pub fn is_roundabout(&self) -> bool {
        self.classifiermask & 4 != 0
    }
    pub fn is_link_type(&self) -> bool {
        self.classifiermask & 8 != 0
    }
    pub fn is_good_for_cars(&self) -> bool {
        self.classifiermask & 16 != 0
    }
}

// ---------------------------------------------------------------- OsmPathElement

pub struct PathElement {
    pub ilon: i32,
    pub ilat: i32,
    pub selev: i16,
    pub message: Option<MsgRef>,
    pub cost: i32,
    pub origin: Option<PeRef>,
}

impl Drop for PathElement {
    fn drop(&mut self) {
        // unlink long origin chains iteratively (avoids deep recursion)
        let mut cur = self.origin.take();
        while let Some(rc) = cur {
            match Rc::try_unwrap(rc) {
                Ok(cell) => {
                    let mut pe = cell.into_inner();
                    cur = pe.origin.take();
                }
                Err(_) => break,
            }
        }
    }
}

impl PathElement {
    pub fn create(ilon: i32, ilat: i32, selev: i16, origin: Option<PeRef>) -> PeRef {
        Rc::new(RefCell::new(PathElement { ilon, ilat, selev, message: None, cost: 0, origin }))
    }
    pub fn from_path(p: &OsmPath, g: &Graph) -> PeRef {
        let n = g.node(p.target_node);
        let pe = Self::create(n.ilon, n.ilat, n.selev, p.origin_element.clone());
        {
            let mut b = pe.borrow_mut();
            b.cost = p.cost;
            b.message = p.message.clone();
        }
        pe
    }
    pub fn id(&self) -> i64 {
        crate::graph::pos_id(self.ilon, self.ilat)
    }
    pub fn get_time(&self) -> f32 {
        self.message.as_ref().map(|m| m.borrow().time).unwrap_or(0.0)
    }
    pub fn set_time(&self, t: f32) {
        if let Some(m) = &self.message {
            m.borrow_mut().time = t;
        }
    }
    pub fn get_energy(&self) -> f32 {
        self.message.as_ref().map(|m| m.borrow().energy).unwrap_or(0.0)
    }
    pub fn set_energy(&self, e: f32) {
        if let Some(m) = &self.message {
            m.borrow_mut().energy = e;
        }
    }
    pub fn calc_distance_to(&self, ilon: i32, ilat: i32) -> i32 {
        crate::util::calc_distance(self.ilon, self.ilat, ilon, ilat)
    }
    pub fn position_equals(&self, o: &PathElement) -> bool {
        self.ilat == o.ilat && self.ilon == o.ilon
    }
}

// ---------------------------------------------------------------- nogo / waypoint pseudo nodes

/// `OsmNodeNamed` as used in the nogo list (also the temporary waypoint "nogos").
#[derive(Clone, Debug)]
pub struct NamedNode {
    pub ilon: i32,
    pub ilat: i32,
    pub radius: f64,
    pub nogo_weight: f64,
    pub is_nogo: bool,
}

impl NamedNode {
    pub fn new(ilon: i32, ilat: i32) -> Self {
        NamedNode { ilon, ilat, radius: 0.0, nogo_weight: 0.0, is_nogo: false }
    }

    fn distance_within_radius(&self, lon1: i32, lat1: i32, lon2: i32, lat2: i32, total_segment_length: f64) -> f64 {
        let (mut lon1, mut lat1, mut lon2, mut lat2) = (lon1, lat1, lon2, lat2);
        let lonlat2m = lon_lat_to_meter_scales((lat1 + lat2) >> 1);
        let mut first_in = cheap_distance(lon1, lat1, self.ilon, self.ilat) < self.radius;
        let mut last_in = cheap_distance(lon2, lat2, self.ilon, self.ilat) < self.radius;
        if first_in {
            if last_in {
                return total_segment_length;
            }
            std::mem::swap(&mut lon1, &mut lon2);
            std::mem::swap(&mut lat1, &mut lat2);
            last_in = first_in;
            first_in = false;
        }
        let _ = first_in;
        let initial_to_project = ((lon2 - lon1) as f64 * (self.ilon - lon1) as f64 * lonlat2m[0] * lonlat2m[0]
            + (lat2 - lat1) as f64 * (self.ilat - lat1) as f64 * lonlat2m[1] * lonlat2m[1])
            / total_segment_length;
        let initial_to_center = cheap_distance(self.ilon, self.ilat, lon1, lat1);
        let half = (self.radius * self.radius - (initial_to_center * initial_to_center - initial_to_project * initial_to_project)).sqrt();
        if last_in {
            return half + (total_segment_length - initial_to_project);
        }
        2.0 * half
    }
}

// ---------------------------------------------------------------- KinematicModel

pub struct KinematicModel {
    pub turn_angle_decay_time: f64,
    pub f_roll: f64,
    pub f_air: f64,
    pub f_recup: f64,
    pub p_standby: f64,
    pub outside_temp: f64,
    pub recup_efficiency: f64,
    pub totalweight: f64,
    pub vmax: f64,
    pub left_way_speed: f64,
    pub right_way_speed: f64,
    pub pw: f64,
    pub cost0: f64,
    way_idx_maxspeed: usize,
    way_idx_maxspeed_explicit: usize,
    way_idx_minspeed: usize,
    node_idx_maxspeed: usize,
    last_effective_limit: f64,
    last_breaking_speed: f64,
}

impl KinematicModel {
    pub fn new(way: &mut ExprContext, node: &mut ExprContext, params: &[(String, String)]) -> Result<Self, String> {
        let way_idx_maxspeed = way.get_output_variable_index("maxspeed", false)?;
        let way_idx_maxspeed_explicit = way.get_output_variable_index("maxspeed_explicit", false)?;
        let way_idx_minspeed = way.get_output_variable_index("minspeed", false)?;
        let node_idx_maxspeed = node.get_output_variable_index("maxspeed", false)?;
        let get = |name: &str, def: f32| -> f64 {
            if let Some((_, v)) = params.iter().find(|(k, _)| k == name)
                && let Some(f) = crate::util::parse_java_float(v)
            {
                return f as f64;
            }
            way.get_variable_value(name, def) as f64
        };
        let turn_angle_decay_time = get("turnAngleDecayTime", 5.0);
        let f_roll = get("f_roll", 232.0);
        let f_air = get("f_air", 0.4);
        let f_recup = get("f_recup", 400.0);
        let p_standby = get("p_standby", 250.0);
        let outside_temp = get("outside_temp", 20.0);
        let recup_efficiency = get("recup_efficiency", 0.7);
        let totalweight = get("totalweight", 1640.0);
        let vmax = get("vmax", 80.0) / 3.6;
        let left_way_speed = get("leftWaySpeed", 12.0) / 3.6;
        let right_way_speed = get("rightWaySpeed", 12.0) / 3.6;
        let pw = 2.0 * f_air * vmax * vmax * vmax - p_standby;
        let cost0 = (pw + p_standby) / vmax + f_roll + f_air * vmax * vmax;
        Ok(KinematicModel {
            turn_angle_decay_time,
            f_roll,
            f_air,
            f_recup,
            p_standby,
            outside_temp,
            recup_efficiency,
            totalweight,
            vmax,
            left_way_speed,
            right_way_speed,
            pw,
            cost0,
            way_idx_maxspeed,
            way_idx_maxspeed_explicit,
            way_idx_minspeed,
            node_idx_maxspeed,
            last_effective_limit: 0.0,
            last_breaking_speed: 0.0,
        })
    }

    fn get_way_maxspeed(&self, way: &ExprContext) -> f32 {
        way.get_build_in_variable(self.way_idx_maxspeed) / 3.6f32
    }
    fn get_way_maxspeed_explicit(&self, way: &ExprContext) -> f32 {
        way.get_build_in_variable(self.way_idx_maxspeed_explicit) / 3.6f32
    }
    fn get_way_minspeed(&self, way: &ExprContext) -> f32 {
        way.get_build_in_variable(self.way_idx_minspeed) / 3.6f32
    }
    fn get_node_maxspeed(&self, node: &ExprContext) -> f32 {
        node.get_build_in_variable(self.node_idx_maxspeed) / 3.6f32
    }
    fn get_effective_speed_limit(&self, way: &ExprContext) -> f64 {
        let minspeed = self.get_way_minspeed(way) as f64;
        let espeed = if minspeed > self.vmax { minspeed } else { self.vmax };
        let maxspeed = self.get_way_maxspeed(way) as f64;
        if maxspeed < espeed { maxspeed } else { espeed }
    }
    fn get_breaking_speed(&mut self, vl: f64) -> f64 {
        if vl == self.last_effective_limit {
            return self.last_breaking_speed;
        }
        let mut v = vl * 0.8;
        let pw2 = self.pw + self.p_standby;
        let e = self.recup_efficiency;
        let x0 = pw2 / vl + self.f_air * e * vl * vl + (1.0 - e) * self.f_roll;
        for _ in 0..5 {
            let v2 = v * v;
            let x = pw2 / v + self.f_air * e * v2 - x0;
            let dx = 2.0 * e * self.f_air * v - pw2 / v2;
            v -= x / dx;
        }
        self.last_effective_limit = vl;
        self.last_breaking_speed = v;
        v
    }
}

// ---------------------------------------------------------------- RoutingContext

/// `KinematicPrePath`
#[derive(Clone, Copy)]
pub struct PrePath {
    pub angle: f64,
    pub priorityclassifier: i32,
    pub classifiermask: i32,
}

pub struct RoutingContext {
    pub way: ExprContext,
    pub node: ExprContext,
    pub kin: Option<KinematicModel>,
    pub lookup_version: i16,
    pub alternative_idx: i32,
    pub key_values: Vec<(String, String)>,
    pub car_mode: bool,
    pub bike_mode: bool,
    pub foot_mode: bool,
    pub consider_turn_restrictions: bool,
    pub process_unused_tags: bool,
    pub pass1coefficient: f64,
    pub pass2coefficient: f64,
    pub elevationpenaltybuffer: i32,
    pub elevationmaxbuffer: i32,
    pub elevationbufferreduce: i32,
    pub waypoint_catching_range: f64,
    pub correct_misplaced_via_points: bool,
    pub continue_straight: bool,
    pub use_dynamic_distance: bool,
    pub build_beeline_on_range: bool,
    pub showspeed: bool,
    pub show_speed_profile: bool,
    pub inverse_routing: bool,
    pub show_time: bool,
    pub turn_instruction_mode: i32,
    pub turn_instruction_catching_range: f64,
    pub turn_instruction_roundabouts: bool,
    pub total_mass: f64,
    pub max_speed: f64,
    pub s_c_x: f64,
    pub default_c_r: f64,
    pub biker_power: f64,
    pub consider_crossing: bool,
    pub crossing_prio_h: i32,
    pub crossing_prio_l: i32,
    pub cost_to_left: [i32; 6],
    pub cost_to_right: [i32; 6],

    // nogo machinery (the waypoint matching of start/end uses it, too)
    pub nogo_store: Vec<NamedNode>,
    pub nogopoints: Option<Vec<usize>>,
    nogopoints_all: Option<Vec<usize>>,
    keepnogopoints: Option<Vec<usize>>,
    pending_endpoint: Option<usize>,

    pub anglemeter: AngleMeter,
    pub nogo_cost: f64,
    pub is_endpoint: bool,
    pub shortestmatch: bool,
    pub wayfraction: f64,
    pub ilatshortest: i32,
    pub ilonshortest: i32,
    pub inverse_direction: bool,
    pub start_direction: Option<i32>,
    pub start_direction_valid: bool,
    pub force_use_start_direction: bool,
    pub has_direct_routing: bool,
    pub pre_paths: Vec<PrePath>,
}

impl RoutingContext {
    pub fn new(way: ExprContext, node: ExprContext, lookup_version: i16) -> Self {
        RoutingContext {
            way,
            node,
            kin: None,
            lookup_version,
            alternative_idx: 0,
            key_values: Vec::new(),
            car_mode: false,
            bike_mode: false,
            foot_mode: false,
            consider_turn_restrictions: false,
            process_unused_tags: false,
            pass1coefficient: 0.0,
            pass2coefficient: 0.0,
            elevationpenaltybuffer: 0,
            elevationmaxbuffer: 0,
            elevationbufferreduce: 0,
            waypoint_catching_range: 0.0,
            correct_misplaced_via_points: false,
            continue_straight: false,
            use_dynamic_distance: false,
            build_beeline_on_range: false,
            showspeed: false,
            show_speed_profile: false,
            inverse_routing: false,
            show_time: false,
            turn_instruction_mode: 0,
            turn_instruction_catching_range: 0.0,
            turn_instruction_roundabouts: false,
            total_mass: 0.0,
            max_speed: 0.0,
            s_c_x: 0.0,
            default_c_r: 0.0,
            biker_power: 0.0,
            consider_crossing: false,
            crossing_prio_h: 0,
            crossing_prio_l: 0,
            cost_to_left: [0; 6],
            cost_to_right: [0; 6],
            nogo_store: Vec::new(),
            nogopoints: None,
            nogopoints_all: None,
            keepnogopoints: None,
            pending_endpoint: None,
            anglemeter: AngleMeter::default(),
            nogo_cost: 0.0,
            is_endpoint: false,
            shortestmatch: false,
            wayfraction: 0.0,
            ilatshortest: 0,
            ilonshortest: 0,
            inverse_direction: false,
            start_direction: None,
            start_direction_valid: false,
            force_use_start_direction: false,
            has_direct_routing: false,
            pre_paths: Vec::new(),
        }
    }

    pub fn get_alternative_idx(&self, min: i32, max: i32) -> i32 {
        self.alternative_idx.clamp(min, max)
    }

    /// `readGlobalConfig` (+ `setModel`/`initModel`)
    pub fn read_global_config(&mut self) -> Result<(), String> {
        let g = |s: &Self, n: &str, d: f32| s.way.get_variable_value(n, d);
        self.car_mode = g(self, "validForCars", 0.0) != 0.0;
        self.bike_mode = g(self, "validForBikes", 0.0) != 0.0;
        self.foot_mode = g(self, "validForFoot", 0.0) != 0.0;
        self.consider_crossing = g(self, "consider_crossing", 0.0) != 0.0;
        self.crossing_prio_h = g(self, "crossing_Prio_H", 0.0) as i32;
        self.crossing_prio_l = g(self, "crossing_Prio_L", 0.0) as i32;
        for i in 0..6 {
            self.cost_to_left[i] = g(self, &format!("cost_ToLeft_from_H_class{}", i + 1), 0.0) as i32;
            self.cost_to_right[i] = g(self, &format!("cost_ToRight_from_H_class{}", i + 1), 0.0) as i32;
        }
        self.waypoint_catching_range = g(self, "waypointCatchingRange", 250.0) as f64;
        self.consider_turn_restrictions = g(self, "considerTurnRestrictions", if self.foot_mode { 0.0 } else { 1.0 }) != 0.0;
        self.correct_misplaced_via_points = g(self, "correctMisplacedViaPoints", 0.0) != 0.0;
        self.continue_straight = g(self, "continueStraight", 0.0) != 0.0;
        self.process_unused_tags = g(self, "processUnusedTags", 0.0) != 0.0;
        self.pass1coefficient = g(self, "pass1coefficient", 1.5) as f64;
        self.pass2coefficient = g(self, "pass2coefficient", 0.0) as f64;
        self.elevationpenaltybuffer = (g(self, "elevationpenaltybuffer", 5.0) * 1_000_000f32) as i32;
        self.elevationmaxbuffer = (g(self, "elevationmaxbuffer", 10.0) * 1_000_000f32) as i32;
        self.elevationbufferreduce = (g(self, "elevationbufferreduce", 0.0) * 10_000f32) as i32;
        self.showspeed = g(self, "showspeed", 0.0) != 0.0;
        self.show_speed_profile = g(self, "showSpeedProfile", 0.0) != 0.0;
        self.inverse_routing = g(self, "inverseRouting", 0.0) != 0.0;
        self.show_time = g(self, "showtime", 0.0) != 0.0;
        let ti_mode = g(self, "turnInstructionMode", 0.0) as i32;
        if ti_mode != 1 {
            self.turn_instruction_mode = ti_mode;
        }
        self.turn_instruction_catching_range = g(self, "turnInstructionCatchingRange", 40.0) as f64;
        self.turn_instruction_roundabouts = g(self, "turnInstructionRoundabouts", if self.foot_mode { 0.0 } else { 1.0 }) != 0.0;
        self.total_mass = g(self, "totalMass", 90.0) as f64;
        self.max_speed = if self.foot_mode { g(self, "maxSpeed", 6.0) as f64 / 3.6 } else { g(self, "maxSpeed", 45.0) as f64 / 3.6 };
        self.s_c_x = g(self, "S_C_x", 0.5f32 * 0.45f32) as f64;
        self.default_c_r = g(self, "C_r", 0.01) as f64;
        self.biker_power = g(self, "bikerPower", 100.0) as f64;
        self.use_dynamic_distance = g(self, "use_dynamic_range", 1.0) == 1.0;
        self.build_beeline_on_range = g(self, "add_beeline", 0.0) == 1.0;
        let test = g(self, "check_start_way", 1.0) == 1.0;
        if !test {
            self.way.free_no_ways();
        }
        // setModel / initModel
        let model = self.way.model_class.clone();
        self.kin = match model.as_deref() {
            None => None,
            Some(m) if m.ends_with("KinematicModel") => Some(KinematicModel::new(&mut self.way, &mut self.node, &self.key_values)?),
            Some(m) if m.ends_with("StdModel") => None,
            Some(m) => return Err(format!("Cannot create path-model: unsupported model {m}")),
        };
        Ok(())
    }

    // ---- nogo list handling

    pub fn add_nogo_node(&mut self, n: NamedNode) -> usize {
        self.nogo_store.push(n);
        self.nogo_store.len() - 1
    }

    pub fn restore_nogo_list(&mut self) {
        self.nogopoints = self.nogopoints_all.clone();
    }

    /// `cleanNogoList` (nogos with a waypoint inside are dropped for this search)
    pub fn clean_nogo_list(&mut self, waypoints: &[(i32, i32)]) {
        self.nogopoints_all = self.nogopoints.clone();
        let Some(list) = self.nogopoints.clone() else { return };
        let nogos: Vec<usize> = list
            .into_iter()
            .filter(|&i| {
                let ng = &self.nogo_store[i];
                !waypoints.iter().any(|&(lon, lat)| (crate::util::calc_distance(lon, lat, ng.ilon, ng.ilat) as f64) < ng.radius)
            })
            .collect();
        self.nogopoints = if nogos.is_empty() { None } else { Some(nogos) };
    }

    pub fn set_waypoint(&mut self, wp: usize, pending_endpoint: Option<usize>, endpoint: bool) {
        self.keepnogopoints = self.nogopoints.clone();
        let mut l = vec![wp];
        if let Some(k) = &self.keepnogopoints {
            l.extend(k.iter().copied());
        }
        self.nogopoints = Some(l);
        self.is_endpoint = endpoint;
        self.pending_endpoint = pending_endpoint;
    }

    pub fn check_pending_endpoint(&mut self) -> bool {
        if let Some(p) = self.pending_endpoint.take() {
            self.is_endpoint = true;
            if let Some(l) = self.nogopoints.as_mut() {
                l[0] = p;
            }
            return true;
        }
        false
    }

    pub fn unset_waypoint(&mut self) {
        self.nogopoints = self.keepnogopoints.clone();
        self.pending_endpoint = None;
        self.is_endpoint = false;
    }

    /// `calcDistance`, including the nogo / shortest match logic.
    pub fn calc_distance(&mut self, lon1: i32, lat1: i32, lon2: i32, lat2: i32) -> i32 {
        let (mut lon1, mut lat1, mut lon2, mut lat2) = (lon1, lat1, lon2, lat2);
        let s = lon_lat_to_meter_scales((lat1 + lat2) >> 1);
        let (dlon2m, dlat2m) = (s[0], s[1]);
        let mut dx = (lon2 - lon1) as f64 * dlon2m;
        let mut dy = (lat2 - lat1) as f64 * dlat2m;
        let mut d = (dy * dy + dx * dx).sqrt();
        self.shortestmatch = false;
        if let Some(list) = self.nogopoints.clone()
            && !list.is_empty()
            && d > 0.0
        {
            for idx in list {
                let (nlon, nlat, nradius, is_nogo, weight) = {
                    let n = &self.nogo_store[idx];
                    (n.ilon, n.ilat, n.radius, n.is_nogo, n.nogo_weight)
                };
                let x1 = (lon1 - nlon) as f64 * dlon2m;
                let y1 = (lat1 - nlat) as f64 * dlat2m;
                let x2 = (lon2 - nlon) as f64 * dlon2m;
                let y2 = (lat2 - nlat) as f64 * dlat2m;
                let r12 = x1 * x1 + y1 * y1;
                let r22 = x2 * x2 + y2 * y2;
                let mut radius = (if r12 < r22 { y1 * dx - x1 * dy } else { y2 * dx - x2 * dy }).abs() / d;
                if radius < nradius {
                    let mut s1 = x1 * dx + y1 * dy;
                    let mut s2 = x2 * dx + y2 * dy;
                    if s1 < 0.0 {
                        s1 = -s1;
                        s2 = -s2;
                    }
                    if s2 > 0.0 {
                        radius = (if s1 < s2 { r12 } else { r22 }).sqrt();
                        if radius > nradius {
                            continue;
                        }
                    }
                    if is_nogo {
                        if weight.is_nan() {
                            self.nogo_cost = -1.0;
                        } else {
                            self.nogo_cost = self.nogo_store[idx].distance_within_radius(lon1, lat1, lon2, lat2, d) * weight;
                        }
                    } else {
                        self.shortestmatch = true;
                        self.nogo_store[idx].radius = radius;
                        if s2 < 0.0 {
                            self.wayfraction = -s2 / (d * d);
                            let xm = x2 - self.wayfraction * dx;
                            let ym = y2 - self.wayfraction * dy;
                            self.ilonshortest = (xm / dlon2m + nlon as f64) as i32;
                            self.ilatshortest = (ym / dlat2m + nlat as f64) as i32;
                        } else if s1 > s2 {
                            self.wayfraction = 0.0;
                            self.ilonshortest = lon2;
                            self.ilatshortest = lat2;
                        } else {
                            self.wayfraction = 1.0;
                            self.ilonshortest = lon1;
                            self.ilatshortest = lat1;
                        }
                        if self.is_endpoint {
                            self.wayfraction = 1.0 - self.wayfraction;
                            lon2 = self.ilonshortest;
                            lat2 = self.ilatshortest;
                        } else {
                            self.nogo_cost = 0.0;
                            lon1 = self.ilonshortest;
                            lat1 = self.ilatshortest;
                        }
                        dx = (lon2 - lon1) as f64 * dlon2m;
                        dy = (lat2 - lat1) as f64 * dlat2m;
                        d = (dy * dy + dx * dx).sqrt();
                    }
                }
            }
        }
        java_round(d).max(1) as i32
    }

    /// `KinematicPrePath.initPrePath`
    pub fn create_pre_path(&mut self, origin: &OsmPath, link: LinkId, g: &Graph) -> Option<PrePath> {
        self.kin.as_ref()?;
        let source = origin.target_node;
        let target = g.get_target(link, source);
        let l = g.link(link);
        let description: Rc<[u8]> = match &l.description {
            Some(d) => d.clone(),
            None => match &g.link(g.node(target).own_link).description {
                Some(d) => d.clone(),
                None => Rc::from(&[0u8, 1, 0][..]),
            },
        };
        let (lon0, lat0) = (origin.origin_lon, origin.origin_lat);
        let (lon1, lat1) = (g.node(source).ilon, g.node(source).ilat);
        let is_reverse = g.is_reverse(link, source);
        self.way.evaluate(self.inverse_direction ^ is_reverse, &description, None);
        let (lon2, lat2) = match &l.geometry {
            Some(geom) => {
                let tn = g.node(target);
                let sn = g.node(source);
                let start = if is_reverse { (tn.ilon, tn.ilat, tn.selev) } else { (sn.ilon, sn.ilat, sn.selev) };
                match decode_geometry(geom, start, is_reverse).first() {
                    Some(t) => (t.0, t.1),
                    None => (tn.ilon, tn.ilat),
                }
            }
            None => (g.node(target).ilon, g.node(target).ilat),
        };
        let _dist = self.calc_distance(lon1, lat1, lon2, lat2);
        let angle = self.anglemeter.calc_angle(lon0, lat0, lon1, lat1, lon2, lat2);
        Some(PrePath { angle, priorityclassifier: self.way.get_priority_classifier() as i32, classifiermask: self.way.get_classifier_mask() as i32 })
    }
}

// ---------------------------------------------------------------- OsmPath

#[derive(Clone, Copy, Default)]
pub struct StdState {
    ehbd: i32,
    ehbu: i32,
    total_time: f32,
    total_energy: f32,
    elevation_buffer: f32,
    uphillcostdiv: i32,
    downhillcostdiv: i32,
}

#[derive(Clone, Copy, Default)]
pub struct KinState {
    ekin: f64,
    total_time: f64,
    total_energy: f64,
    floating_angle_left: f32,
    floating_angle_right: f32,
}

#[derive(Clone, Copy)]
pub enum ModelState {
    Std(StdState),
    Kin(KinState),
}

const PATH_START_BIT: i32 = 1;
const CAN_LEAVE_DESTINATION_BIT: i32 = 2;
const IS_ON_DESTINATION_BIT: i32 = 4;
const HAD_DESTINATION_START_BIT: i32 = 8;

pub struct OsmPath {
    pub cost: i32,
    pub selev: i16,
    pub airdistance: i32,
    pub source_node: NodeId,
    pub target_node: NodeId,
    pub link: LinkId,
    pub origin_element: Option<PeRef>,
    pub my_element: Option<PeRef>,
    pub next_for_link: Option<PathRef>,
    pub treedepth: i32,
    pub origin_lon: i32,
    pub origin_lat: i32,
    last_classifier: f32,
    last_initial_cost: f32,
    priorityclassifier: i32,
    bitfield: i32,
    pub message: Option<MsgRef>,
    state: ModelState,
    pub(crate) gc_mark: u32,
}

#[inline]
fn java_min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        return f32::NAN;
    }
    if a <= b { a } else { b }
}

#[inline]
fn java_max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        return f32::NAN;
    }
    if a >= b { a } else { b }
}

pub fn interpolate_ele(e1: i16, e2: i16, fraction: f64) -> i16 {
    if e1 == i16::MIN || e2 == i16::MIN {
        return i16::MIN;
    }
    ((e1 as f64 * (1.0 - fraction) + e2 as f64 * fraction) as i32) as i16
}

impl OsmPath {
    fn blank(kin: bool) -> OsmPath {
        OsmPath {
            cost: 0,
            selev: 0,
            airdistance: 0,
            source_node: NONE,
            target_node: NONE,
            link: NONE,
            origin_element: None,
            my_element: None,
            next_for_link: None,
            treedepth: 0,
            origin_lon: 0,
            origin_lat: 0,
            last_classifier: 0.0,
            last_initial_cost: 0.0,
            priorityclassifier: 0,
            bitfield: PATH_START_BIT,
            message: None,
            state: if kin { ModelState::Kin(KinState::default()) } else { ModelState::Std(StdState::default()) },
            gc_mark: 0,
        }
    }

    /// `createPath(OsmLink link)` -> `init(link)`
    pub fn new_start(link: LinkId, rc: &RoutingContext, g: &Graph) -> OsmPath {
        let mut p = Self::blank(rc.kin.is_some());
        p.link = link;
        p.target_node = g.get_target(link, NONE);
        p.selev = g.node(p.target_node).selev;
        p.origin_lon = -1;
        p.origin_lat = -1;
        p
    }

    fn get_bit(&self, mask: i32) -> bool {
        self.bitfield & mask != 0
    }
    fn set_bit(&mut self, mask: i32, bit: bool) {
        if self.get_bit(mask) != bit {
            self.bitfield ^= mask;
        }
    }
    pub fn did_enter_destination_area(&self) -> bool {
        !self.get_bit(HAD_DESTINATION_START_BIT) && self.get_bit(IS_ON_DESTINATION_BIT)
    }

    /// `createPath(OsmPath origin, OsmLink link, OsmTrack refTrack, boolean detailMode)`
    pub fn create(origin: &PathRef, link: LinkId, ref_track: Option<&OsmTrack>, detail_mode: bool, rc: &mut RoutingContext, g: &Graph) -> OsmPath {
        {
            let mut o = origin.borrow_mut();
            if o.my_element.is_none() {
                o.my_element = Some(PathElement::from_path(&o, g));
            }
        }
        let o = origin.borrow();
        let mut p = Self::blank(rc.kin.is_some());
        p.origin_element = o.my_element.clone();
        p.link = link;
        p.source_node = o.target_node;
        p.target_node = g.get_target(link, p.source_node);
        p.cost = o.cost;
        p.last_classifier = o.last_classifier;
        p.last_initial_cost = o.last_initial_cost;
        p.bitfield = o.bitfield;
        p.priorityclassifier = o.priorityclassifier;
        p.state = match o.state {
            ModelState::Std(s) => ModelState::Std(StdState { uphillcostdiv: 0, downhillcostdiv: 0, ..s }),
            ModelState::Kin(k) => ModelState::Kin(k),
        };
        let (olon, olat, oselev) = (o.origin_lon, o.origin_lat, o.selev);
        drop(o);
        p.add_additional_penalty(ref_track, detail_mode, olon, olat, oselev, link, rc, g);
        p
    }

    fn reset_state(&mut self) {
        self.state = match self.state {
            ModelState::Std(_) => ModelState::Std(StdState::default()),
            ModelState::Kin(_) => ModelState::Kin(KinState::default()),
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn add_additional_penalty(&mut self, ref_track: Option<&OsmTrack>, detail_mode: bool, origin_lon: i32, origin_lat: i32, origin_selev: i16, link: LinkId, rc: &mut RoutingContext, g: &Graph) {
        let description = match &g.link(link).description {
            Some(d) => d.clone(),
            None => {
                // could be a beeline path
                let mut m = MessageData::default();
                let t = g.node(self.target_node);
                m.time = 1.0;
                m.lon = t.ilon;
                m.lat = t.ilat;
                m.ele = i16::MIN;
                m.linkdist = g.calc_distance(self.source_node, self.target_node);
                m.way_key_values = Some("direct_segment=1".to_string());
                self.message = Some(Rc::new(RefCell::new(m)));
                return;
            }
        };
        let record_transfer_nodes = detail_mode;
        rc.nogo_cost = 0.0;
        let mut lon0 = origin_lon;
        let mut lat0 = origin_lat;
        let mut lon1 = g.node(self.source_node).ilon;
        let mut lat1 = g.node(self.source_node).ilat;
        let mut ele1 = origin_selev;
        let mut linkdisttotal = 0;
        self.message = if detail_mode { Some(MessageData::new_ref()) } else { None };
        let is_reverse = g.is_reverse(link, self.source_node);
        rc.way.evaluate(rc.inverse_direction ^ is_reverse, &description, None);

        let costfactor = rc.way.get_costfactor();
        let is_traffic_backbone = self.cost == 0 && rc.way.get_is_traffic_backbone() > 0.0;
        let lastpriorityclassifier = self.priorityclassifier;
        self.priorityclassifier = rc.way.get_priority_classifier() as i32;

        let new_classifier = rc.way.get_initial_classifier();
        let new_initial_cost = rc.way.get_initialcost();
        let classifier_diff = new_classifier - self.last_classifier;
        if new_classifier != 0.0 && self.last_classifier != 0.0 && ((classifier_diff as f64) > 0.0005 || (classifier_diff as f64) < -0.0005) {
            let initialcost = if rc.inverse_direction { self.last_initial_cost } else { new_initial_cost };
            if initialcost >= 1_000_000.0 {
                self.cost = -1;
                return;
            }
            let iicost = initialcost as i32;
            if let Some(m) = &self.message {
                m.borrow_mut().linkinitcost += iicost;
            }
            self.cost += iicost;
        }
        self.last_classifier = new_classifier;
        self.last_initial_cost = new_initial_cost;

        let classifiermask = rc.way.get_classifier_mask() as i32;
        let new_destination = classifiermask & 64 != 0;
        let old_destination = self.get_bit(IS_ON_DESTINATION_BIT);
        if self.get_bit(PATH_START_BIT) {
            self.set_bit(PATH_START_BIT, false);
            self.set_bit(CAN_LEAVE_DESTINATION_BIT, new_destination);
            self.set_bit(HAD_DESTINATION_START_BIT, new_destination);
        } else if old_destination && !new_destination {
            if self.get_bit(CAN_LEAVE_DESTINATION_BIT) {
                self.set_bit(CAN_LEAVE_DESTINATION_BIT, false);
            } else {
                self.cost = -1;
                return;
            }
        }
        self.set_bit(IS_ON_DESTINATION_BIT, new_destination);

        let transfer: Vec<(i32, i32, i16)> = match &g.link(link).geometry {
            Some(geom) => {
                let sn = g.node(self.source_node);
                let tn = g.node(self.target_node);
                let start = if is_reverse { (tn.ilon, tn.ilat, tn.selev) } else { (sn.ilon, sn.ilat, sn.selev) };
                decode_geometry(geom, start, is_reverse)
            }
            None => Vec::new(),
        };
        let mut ti = 0usize;
        let source_restrictions: &[crate::graph::TurnRestriction] = g.node(self.source_node).restrictions.as_deref().map(|v| &v[..]).unwrap_or(&[]);

        let mut nsection = 0;
        loop {
            self.origin_lon = lon1;
            self.origin_lat = lat1;
            let has_transfer = ti < transfer.len();
            let (lon2, lat2, origin_ele2) = if has_transfer {
                transfer[ti]
            } else {
                let t = g.node(self.target_node);
                (t.ilon, t.ilat, t.selev)
            };
            let mut ele2 = origin_ele2;
            let mut is_startpoint = lon0 == -1 && lat0 == -1;

            if nsection == 0 && rc.consider_turn_restrictions && !detail_mode && !is_startpoint {
                let bm = rc.bike_mode || rc.foot_mode;
                let forbidden = if rc.inverse_direction {
                    is_turn_forbidden(source_restrictions, lon2, lat2, lon0, lat0, bm, rc.car_mode)
                } else {
                    is_turn_forbidden(source_restrictions, lon0, lat0, lon2, lat2, bm, rc.car_mode)
                };
                if forbidden {
                    self.cost = -1;
                    return;
                }
            }

            if let Some(m) = &self.message
                && m.borrow().way_key_values.is_some()
            {
                if let Some(oe) = &self.origin_element {
                    oe.borrow_mut().message = Some(m.clone());
                }
                self.message = Some(MessageData::new_ref());
            }

            let mut dist = rc.calc_distance(lon1, lat1, lon2, lat2);
            let mut stop_at_endpoint = false;
            if rc.shortestmatch {
                if rc.is_endpoint {
                    stop_at_endpoint = true;
                    ele2 = interpolate_ele(ele1, ele2, rc.wayfraction);
                } else {
                    self.cost = 0;
                    self.reset_state();
                    lon0 = -1;
                    lat0 = -1;
                    is_startpoint = true;
                    if record_transfer_nodes {
                        if rc.wayfraction > 0.0 {
                            ele1 = interpolate_ele(ele1, ele2, 1.0 - rc.wayfraction);
                            self.origin_element = Some(PathElement::create(rc.ilonshortest, rc.ilatshortest, ele1, None));
                        } else {
                            self.origin_element = None;
                        }
                    }
                    if rc.check_pending_endpoint() {
                        dist = rc.calc_distance(rc.ilonshortest, rc.ilatshortest, lon2, lat2);
                        if rc.shortestmatch {
                            stop_at_endpoint = true;
                            ele2 = interpolate_ele(ele1, ele2, rc.wayfraction);
                        }
                    }
                }
            }

            if let Some(m) = &self.message {
                m.borrow_mut().linkdist += dist;
            }
            linkdisttotal += dist;

            if is_startpoint {
                if rc.start_direction_valid {
                    let dir = rc.start_direction.unwrap_or(0) as f64 * DEG_TO_RAD;
                    let s = lon_lat_to_meter_scales((lon0 + lat1) >> 1);
                    lon0 = lon1 - (1000.0 * dir.sin() / s[0]) as i32;
                    lat0 = lat1 - (1000.0 * dir.cos() / s[1]) as i32;
                } else {
                    lon0 = lon1 - (lon2 - lon1);
                    lat0 = lat1 - (lat2 - lat1);
                }
            }
            let angle = rc.anglemeter.calc_angle(lon0, lat0, lon1, lat1, lon2, lat2);
            let cosangle = rc.anglemeter.cosangle;

            let mut delta_h = 0.0;
            if ele2 == i16::MIN {
                ele2 = ele1;
            }
            if ele1 != i16::MIN {
                delta_h = (ele2 as i32 - ele1 as i32) as f64 / 4.0;
                if rc.inverse_direction {
                    delta_h = -delta_h;
                }
            }
            let elevation = if ele2 == i16::MIN { 100.0 } else { ele2 as f64 / 4.0 };

            let mut section_cost = self.process_way_section(rc, g, dist as f64, delta_h, elevation, angle, cosangle, is_startpoint, nsection, lastpriorityclassifier);
            if (section_cost < 0.0 || (costfactor > 9998.0 && !detail_mode)) || section_cost + self.cost as f64 >= 2_000_000_000.0 {
                self.cost = -1;
                return;
            }
            if is_traffic_backbone {
                section_cost = 0.0;
            }
            self.cost += section_cost as i32;

            self.compute_kinematic(rc, dist as f64, delta_h, detail_mode);

            if let Some(m) = &self.message {
                let mut m = m.borrow_mut();
                m.turnangle = angle as f32;
                m.time = self.get_total_time() as f32;
                m.energy = self.get_total_energy() as f32;
                m.priorityclassifier = self.priorityclassifier;
                m.classifiermask = classifiermask;
                m.lon = lon2;
                m.lat = lat2;
                m.ele = origin_ele2;
                m.way_key_values = Some(rc.way.get_key_value_description(is_reverse, &description));
            }

            if stop_at_endpoint {
                if record_transfer_nodes {
                    let oe = PathElement::create(rc.ilonshortest, rc.ilatshortest, origin_ele2, self.origin_element.take());
                    {
                        let mut b = oe.borrow_mut();
                        b.cost = self.cost;
                        if let Some(m) = &self.message {
                            b.message = Some(m.clone());
                        }
                    }
                    self.origin_element = Some(oe);
                }
                if rc.nogo_cost < 0.0 {
                    self.cost = -1;
                } else {
                    self.cost = (self.cost as f64 + rc.nogo_cost) as i32;
                }
                return;
            }

            if !has_transfer {
                if let Some(rt) = ref_track
                    && rt.contains_node(g.id_from_pos(self.target_node))
                    && rt.contains_node(g.id_from_pos(self.source_node))
                {
                    self.cost += linkdisttotal;
                }
                self.selev = ele2;
                break;
            }
            ti += 1;
            if record_transfer_nodes {
                let oe = PathElement::create(lon2, lat2, origin_ele2, self.origin_element.take());
                oe.borrow_mut().cost = self.cost;
                self.origin_element = Some(oe);
            }
            lon0 = lon1;
            lat0 = lat1;
            lon1 = lon2;
            lat1 = lat2;
            ele1 = ele2;
            nsection += 1;
        }

        if rc.nogo_cost < 0.0 {
            self.cost = -1;
            return;
        }
        self.cost = (self.cost as f64 + rc.nogo_cost) as i32;

        let target_cost = self.process_target_node(rc, g);
        if target_cost < 0.0 || target_cost + self.cost as f64 >= 2_000_000_000.0 {
            self.cost = -1;
            return;
        }
        self.cost += target_cost as i32;
    }

    #[allow(clippy::too_many_arguments)]
    fn process_way_section(
        &mut self,
        rc: &mut RoutingContext,
        g: &Graph,
        dist: f64,
        delta_h: f64,
        elevation: f64,
        angle: f64,
        cosangle: f64,
        is_startpoint: bool,
        nsection: i32,
        lastpriorityclassifier: i32,
    ) -> f64 {
        match self.state {
            ModelState::Std(_) => self.std_process_way_section(rc, g, dist, delta_h, angle, cosangle, nsection, lastpriorityclassifier),
            ModelState::Kin(_) => self.kin_process_way_section(rc, dist, delta_h, elevation, angle, cosangle, is_startpoint, nsection, lastpriorityclassifier),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn std_process_way_section(&mut self, rc: &mut RoutingContext, g: &Graph, distance: f64, delta_h: f64, angle: f64, cosangle: f64, nsection: i32, lastpriorityclassifier: i32) -> f64 {
        let ModelState::Std(mut st) = self.state else { unreachable!() };
        let w = &rc.way;
        let turncostbase = w.get_turncost();
        let uphillcutoff = w.get_uphillcutoff() * 10000f32;
        let downhillcutoff = w.get_downhillcutoff() * 10000f32;
        let uphillmaxslope = w.get_uphillmaxslope() * 10000f32;
        let downhillmaxslope = w.get_downhillmaxslope() * 10000f32;
        let mut cfup = w.get_uphill_costfactor();
        let mut cfdown = w.get_downhill_costfactor();
        let cf = w.get_costfactor();
        cfup = if cfup == 0.0 { cf } else { cfup };
        cfdown = if cfdown == 0.0 { cf } else { cfdown };

        st.downhillcostdiv = w.get_downhillcost() as i32;
        if st.downhillcostdiv > 0 {
            st.downhillcostdiv = 1_000_000 / st.downhillcostdiv;
        }
        let mut downhillmaxslopecostdiv = w.get_downhillmaxslopecost() as i32;
        if downhillmaxslopecostdiv > 0 {
            downhillmaxslopecostdiv = 1_000_000 / downhillmaxslopecostdiv;
        } else {
            downhillmaxslopecostdiv = st.downhillcostdiv;
        }
        st.uphillcostdiv = w.get_uphillcost() as i32;
        if st.uphillcostdiv > 0 {
            st.uphillcostdiv = 1_000_000 / st.uphillcostdiv;
        }
        let mut uphillmaxslopecostdiv = w.get_uphillmaxslopecost() as i32;
        if uphillmaxslopecostdiv > 0 {
            uphillmaxslopecostdiv = 1_000_000 / uphillmaxslopecostdiv;
        } else {
            uphillmaxslopecostdiv = st.uphillcostdiv;
        }

        let dist = distance as i32;
        let mut turncost = ((1.0 - cosangle) * turncostbase as f64 + 0.2) as i32;
        let new_prio = w.get_priority_classifier() as i32;
        let old_prio = lastpriorityclassifier;
        if rc.bike_mode && rc.consider_crossing && old_prio > 0 && nsection == 0 && old_prio >= rc.crossing_prio_h && new_prio <= rc.crossing_prio_l && angle != 0.0 {
            let src = g.node(self.source_node);
            if let Some(desc) = src.node_description.clone() {
                let node_access_granted = rc.way.get_node_access_granted() != 0.0;
                let node_tags = rc.node.get_key_value_description(node_access_granted, &desc);
                if let Some(ci) = node_tags.find("estimated_crossing_class=") {
                    let cls = node_tags.get(ci + 25..ci + 26).unwrap_or("");
                    let table = if angle < 0.0 { &rc.cost_to_left } else { &rc.cost_to_right };
                    if let Ok(k) = cls.parse::<usize>()
                        && (1..=6).contains(&k)
                    {
                        turncost += table[k - 1];
                    }
                }
            }
        }
        if let Some(m) = &self.message {
            let mut m = m.borrow_mut();
            m.linkturncost += turncost;
            m.turnangle = angle as f32;
        }
        let mut section_cost = turncost as f64;

        let delta_h_micros = (1_000_000.0 * delta_h) as i32;
        st.ehbd = (st.ehbd as f32 + ((delta_h_micros.wrapping_neg()) as f32 - dist as f32 * downhillcutoff)) as i32;
        st.ehbu = (st.ehbu as f32 + (delta_h_micros as f32 - dist as f32 * uphillcutoff)) as i32;

        let mut downweight = 0f32;
        if st.ehbd > rc.elevationpenaltybuffer {
            downweight = 1.0;
            let mut excess = st.ehbd - rc.elevationpenaltybuffer;
            let mut reduce = dist.wrapping_mul(rc.elevationbufferreduce);
            if reduce > excess {
                downweight = excess as f32 / reduce as f32;
                reduce = excess;
            }
            excess = st.ehbd - rc.elevationmaxbuffer;
            if reduce < excess {
                reduce = excess;
            }
            st.ehbd -= reduce;
            let mut elevation_cost = 0f32;
            if st.downhillcostdiv > 0 {
                elevation_cost += java_min_f32(reduce as f32, dist as f32 * downhillmaxslope) / st.downhillcostdiv as f32;
            }
            if downhillmaxslopecostdiv > 0 {
                elevation_cost += java_max_f32(0.0, reduce as f32 - dist as f32 * downhillmaxslope) / downhillmaxslopecostdiv as f32;
            }
            if elevation_cost > 0.0 {
                section_cost += elevation_cost as f64;
                if let Some(m) = &self.message {
                    let mut m = m.borrow_mut();
                    m.linkelevationcost = (m.linkelevationcost as f32 + elevation_cost) as i32;
                }
            }
        } else if st.ehbd < 0 {
            st.ehbd = 0;
        }

        let mut upweight = 0f32;
        if st.ehbu > rc.elevationpenaltybuffer {
            upweight = 1.0;
            let mut excess = st.ehbu - rc.elevationpenaltybuffer;
            let mut reduce = dist.wrapping_mul(rc.elevationbufferreduce);
            if reduce > excess {
                upweight = excess as f32 / reduce as f32;
                reduce = excess;
            }
            excess = st.ehbu - rc.elevationmaxbuffer;
            if reduce < excess {
                reduce = excess;
            }
            st.ehbu -= reduce;
            let mut elevation_cost = 0f32;
            if st.uphillcostdiv > 0 {
                elevation_cost += java_min_f32(reduce as f32, dist as f32 * uphillmaxslope) / st.uphillcostdiv as f32;
            }
            if uphillmaxslopecostdiv > 0 {
                elevation_cost += java_max_f32(0.0, reduce as f32 - dist as f32 * uphillmaxslope) / uphillmaxslopecostdiv as f32;
            }
            if elevation_cost > 0.0 {
                section_cost += elevation_cost as f64;
                if let Some(m) = &self.message {
                    let mut m = m.borrow_mut();
                    m.linkelevationcost = (m.linkelevationcost as f32 + elevation_cost) as i32;
                }
            }
        } else if st.ehbu < 0 {
            st.ehbu = 0;
        }

        let costfactor = cfup * upweight + cf * (1.0f32 - upweight - downweight) + cfdown * downweight;
        if let Some(m) = &self.message {
            m.borrow_mut().costfactor = costfactor;
        }
        section_cost += (dist as f32 * costfactor + 0.5f32) as f64;
        self.state = ModelState::Std(st);
        section_cost
    }

    fn compute_kinematic(&mut self, rc: &RoutingContext, dist: f64, delta_h: f64, detail_mode: bool) {
        let ModelState::Std(mut st) = self.state else { return };
        if !detail_mode {
            return;
        }
        st.elevation_buffer = (st.elevation_buffer as f64 + delta_h) as f32;
        // calcIncline
        let min_delta = 3.0;
        let mut shift = 0.0;
        if st.elevation_buffer as f64 > min_delta {
            shift = -min_delta;
        } else if (st.elevation_buffer as f64) < -min_delta {
            shift = min_delta;
        }
        let decay_factor = (-dist / 100.0).exp();
        let new_elevation_buffer = ((st.elevation_buffer as f64 + shift) * decay_factor - shift) as f32;
        let incline = (st.elevation_buffer - new_elevation_buffer) as f64 / dist;
        st.elevation_buffer = new_elevation_buffer;

        let mut max_speed = rc.max_speed;
        let speed_limit = (rc.way.get_maxspeed() / 3.6f32) as f64;
        if speed_limit > 0.0 {
            max_speed = max_speed.min(speed_limit);
        }
        let mut speed = max_speed;
        let f_roll = rc.total_mass * 9.81 * (rc.default_c_r + incline);
        if rc.foot_mode {
            speed = rc.max_speed * (-3.5 * (incline + 0.05).abs()).exp();
        } else if rc.bike_mode {
            speed = solve_cubic(rc.s_c_x, f_roll, rc.biker_power);
            speed = speed.min(max_speed);
        }
        let dt = (dist / speed) as f32;
        st.total_time += dt;
        let energy = dist * (rc.s_c_x * speed * speed + f_roll);
        if energy > 0.0 {
            st.total_energy = (st.total_energy as f64 + energy) as f32;
        }
        self.state = ModelState::Std(st);
    }

    #[allow(clippy::too_many_arguments)]
    fn kin_process_way_section(&mut self, rc: &mut RoutingContext, dist: f64, delta_h: f64, elevation: f64, angle: f64, cosangle: f64, is_startpoint: bool, nsection: i32, lastpriorityclassifier: i32) -> f64 {
        let ModelState::Kin(mut ks) = self.state else { unreachable!() };
        let mut km = rc.kin.take().expect("kinematic model");
        let mut cost = 0.0;
        let mut extra_time = 0.0;
        if is_startpoint {
            if !rc.inverse_direction {
                extra_time = 0.5 * (1.0 - cosangle) * 40.0;
            }
        } else {
            let mut turnspeed = 999.0;
            if km.turn_angle_decay_time != 0.0 {
                if angle < 0.0 {
                    ks.floating_angle_left -= angle as f32;
                } else {
                    ks.floating_angle_right += angle as f32;
                }
                let aa = java_max_f32(ks.floating_angle_left, ks.floating_angle_right);
                let curve_speed = if aa as f64 > 10.0 { 200.0 / aa as f64 } else { 20.0 };
                let distance_time = dist / curve_speed;
                let decay_factor = (-distance_time / km.turn_angle_decay_time).exp();
                ks.floating_angle_left = (ks.floating_angle_left as f64 * decay_factor) as f32;
                ks.floating_angle_right = (ks.floating_angle_right as f64 * decay_factor) as f32;
                if curve_speed < 20.0 {
                    turnspeed = curve_speed;
                }
            }
            if nsection == 0 {
                let mut junctionspeed = 999.0;
                let classifiermask = rc.way.get_classifier_mask() as i32;
                let mut has_left_way = false;
                let mut has_right_way = false;
                let mut has_residential = false;
                for pp in &rc.pre_paths {
                    if ((pp.classifiermask ^ classifiermask) & 8) != 0 {
                        continue;
                    }
                    if pp.classifiermask & 32 != 0 {
                        has_residential = true;
                    }
                    if pp.priorityclassifier > self.priorityclassifier || (pp.priorityclassifier == self.priorityclassifier && self.priorityclassifier < 20) {
                        let diff = pp.angle - angle;
                        if diff < -40.0 && diff > -140.0 {
                            has_left_way = true;
                        }
                        if diff > 40.0 && diff < 140.0 {
                            has_right_way = true;
                        }
                    }
                }
                let residential_speed = 13.0;
                if has_left_way && junctionspeed > km.left_way_speed {
                    junctionspeed = km.left_way_speed;
                }
                if has_right_way && junctionspeed > km.right_way_speed {
                    junctionspeed = km.right_way_speed;
                }
                if has_residential && junctionspeed > residential_speed {
                    junctionspeed = residential_speed;
                }
                if (lastpriorityclassifier < 20) ^ (self.priorityclassifier < 20) {
                    extra_time += 10.0;
                    junctionspeed = 0.0;
                }
                if lastpriorityclassifier != self.priorityclassifier && (classifiermask & 8) != 0 {
                    extra_time += 2.0;
                }
                turnspeed = if turnspeed > junctionspeed { junctionspeed } else { turnspeed };
                if let Some(m) = &self.message {
                    m.borrow_mut().vnode0 = (junctionspeed * 3.6 + 0.5) as i32;
                }
            }
            cut_ekin(&mut ks, km.totalweight, turnspeed);
        }
        let tcorr = (20.0 - km.outside_temp) * 0.0035;
        let ecorr = 0.0001375 * (elevation - 100.0);
        let f_air = km.f_air * (1.0 + tcorr - ecorr);
        let distance_cost = evolve_distance(&mut ks, &mut km, &rc.way, dist, delta_h, f_air);
        let cf = rc.way.get_costfactor();
        if let Some(m) = &self.message {
            let mut m = m.borrow_mut();
            m.costfactor = (distance_cost / dist) as f32;
            m.vmax = (km.get_way_maxspeed(&rc.way) as f64 * 3.6 + 0.5) as i32;
            m.vmax_explicit = (km.get_way_maxspeed_explicit(&rc.way) as f64 * 3.6 + 0.5) as i32;
            m.vmin = (km.get_way_minspeed(&rc.way) as f64 * 3.6 + 0.5) as i32;
            m.extra_time = (extra_time * 1000.0) as i32;
        }
        cost += dist * cf as f64 + 0.5;
        cost += extra_time * km.pw / km.cost0;
        ks.total_time += extra_time;
        cost += distance_cost;
        rc.kin = Some(km);
        self.state = ModelState::Kin(ks);
        cost
    }

    fn process_target_node(&mut self, rc: &mut RoutingContext, g: &Graph) -> f64 {
        let Some(desc) = g.node(self.target_node).node_description.clone() else { return 0.0 };
        match self.state {
            ModelState::Std(_) => {
                let node_access_granted = rc.way.get_node_access_granted() != 0.0;
                rc.node.evaluate(node_access_granted, &desc, Some(&rc.way));
                let initialcost = rc.node.get_initialcost();
                if initialcost >= 1_000_000.0 {
                    return -1.0;
                }
                if let Some(m) = &self.message {
                    let kv = rc.node.get_key_value_description(node_access_granted, &desc);
                    let mut m = m.borrow_mut();
                    m.linknodecost += initialcost as i32;
                    m.node_key_values = Some(kv);
                }
                initialcost as f64
            }
            ModelState::Kin(mut ks) => {
                rc.node.evaluate(false, &desc, Some(&rc.way));
                let initialcost = rc.node.get_initialcost();
                if initialcost >= 1_000_000.0 {
                    return -1.0;
                }
                let km = rc.kin.as_ref().unwrap();
                let node_max = km.get_node_maxspeed(&rc.node) as f64;
                cut_ekin(&mut ks, km.totalweight, node_max);
                self.state = ModelState::Kin(ks);
                if let Some(m) = &self.message {
                    let kv = rc.node.get_key_value_description(false, &desc);
                    let mut m = m.borrow_mut();
                    m.linknodecost += initialcost as i32;
                    m.node_key_values = Some(kv);
                    m.vnode1 = (node_max * 3.6 + 0.5) as i32;
                }
                initialcost as f64
            }
        }
    }

    pub fn elevation_correction(&self) -> i32 {
        match self.state {
            ModelState::Std(s) => {
                (if s.downhillcostdiv > 0 { s.ehbd / s.downhillcostdiv } else { 0 }) + (if s.uphillcostdiv > 0 { s.ehbu / s.uphillcostdiv } else { 0 })
            }
            ModelState::Kin(_) => 0,
        }
    }

    pub fn definitly_worse_than(&self, p: &OsmPath) -> bool {
        match (self.state, p.state) {
            (ModelState::Std(s), ModelState::Std(ps)) => {
                let mut c = p.cost;
                if ps.downhillcostdiv > 0 {
                    let delta = ps.ehbd / ps.downhillcostdiv - (if s.downhillcostdiv > 0 { s.ehbd / s.downhillcostdiv } else { 0 });
                    if delta > 0 {
                        c += delta;
                    }
                }
                if ps.uphillcostdiv > 0 {
                    let delta = ps.ehbu / ps.uphillcostdiv - (if s.uphillcostdiv > 0 { s.ehbu / s.uphillcostdiv } else { 0 });
                    if delta > 0 {
                        c += delta;
                    }
                }
                self.cost > c
            }
            _ => self.cost > p.cost + 100,
        }
    }

    pub fn get_total_time(&self) -> f64 {
        match self.state {
            ModelState::Std(s) => s.total_time as f64,
            ModelState::Kin(k) => k.total_time,
        }
    }

    pub fn get_total_energy(&self) -> f64 {
        match self.state {
            ModelState::Std(s) => s.total_energy as f64,
            ModelState::Kin(k) => k.total_energy,
        }
    }
}

fn cut_ekin(ks: &mut KinState, weight: f64, speed: f64) {
    let e = 0.5 * weight * speed * speed;
    if ks.ekin > e {
        ks.ekin = e;
    }
}

fn evolve_distance(ks: &mut KinState, km: &mut KinematicModel, way: &ExprContext, dist: f64, delta_h: f64, f_air: f64) -> f64 {
    let fh = delta_h * km.totalweight * 9.81 / dist;
    let effective_speed_limit = km.get_effective_speed_limit(way);
    let emax = 0.5 * km.totalweight * effective_speed_limit * effective_speed_limit;
    if emax <= 0.0 {
        return -1.0;
    }
    let vb = km.get_breaking_speed(effective_speed_limit);
    let elow = 0.5 * km.totalweight * vb * vb;
    let mut elapsed_time = 0.0;
    let mut dissipated_energy = 0.0;
    let mut v = (2.0 * ks.ekin / km.totalweight).sqrt();
    let mut d = dist;
    while d > 0.0 {
        let slow = ks.ekin < elow;
        let fast = ks.ekin >= emax;
        let etarget = if slow { elow } else { emax };
        let mut f = km.f_roll + f_air * v * v + fh;
        let f_recup = java_max_f64(0.0, if fast { -f } else { (if slow { km.f_recup } else { 0.0 }) - fh });
        f += f_recup;
        let mut delta_ekin;
        let time_step;
        let mut x;
        if fast {
            x = d;
            delta_ekin = x * f;
            time_step = x / v;
            ks.ekin = etarget;
        } else {
            delta_ekin = etarget - ks.ekin;
            let b = 2.0 * f_air / km.totalweight;
            let x0 = delta_ekin / f;
            let x0b = x0 * b;
            x = x0 * (1.0 - x0b * (0.5 + x0b * (0.333333333 - x0b * 0.25)));
            let maxstep = java_min_f64(50.0, d);
            if x >= maxstep {
                x = maxstep;
                let xb = x * b;
                delta_ekin = x * f * (1.0 + xb * (0.5 + xb * (0.166666667 + xb * 0.0416666667)));
                ks.ekin += delta_ekin;
            } else {
                ks.ekin = etarget;
            }
            let v2 = (2.0 * ks.ekin / km.totalweight).sqrt();
            let a = f / km.totalweight;
            time_step = (v2 - v) / a;
            v = v2;
        }
        d -= x;
        elapsed_time += time_step;
        dissipated_energy += delta_ekin - x * (fh + f_recup * km.recup_efficiency);
        let ie_recup = x * f_recup * (1.0 - km.recup_efficiency);
        let eaux = time_step * km.p_standby;
        dissipated_energy -= java_max_f64(ie_recup, eaux) * 0.5;
    }
    dissipated_energy += elapsed_time * km.p_standby;
    ks.total_time += elapsed_time;
    ks.total_energy += dissipated_energy + dist * fh;
    (km.pw * elapsed_time + dissipated_energy) / km.cost0
}

#[inline]
fn java_max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a >= b { a } else { b }
}

#[inline]
fn java_min_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a <= b { a } else { b }
}

fn solve_cubic(a: f64, c: f64, d: f64) -> f64 {
    let mut v = 8.0;
    let mut finding_startvalue = true;
    for _ in 0..10 {
        let y = (a * v * v + c) * v - d;
        if y < 0.1 {
            if finding_startvalue {
                v *= 2.0;
                continue;
            }
            break;
        }
        finding_startvalue = false;
        let y_prime = 3.0 * a * v * v + c;
        v -= y / y_prime;
    }
    v
}
