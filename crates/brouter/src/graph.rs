//! The in-memory routing graph: `OsmNode`, `OsmLink`, `OsmNodesMap` and the
//! `DirectWeaver` that decodes rd5 micro-caches straight into the graph.
//!
//! Java's object graph is kept in index arenas. Like in Java, a node is also a link
//! instance ("technical inheritance"): every node owns one link slot (`own_link`).

use crate::expr::ExprContext;
use crate::path::PathRef;
use crate::util::{BitReader, ByteReader, calc_distance, write_var_length_signed};
use crate::waypoint::WaypointMatcher;
use std::rc::Rc;

pub type NodeId = u32;
pub type LinkId = u32;
pub const NONE: u32 = u32::MAX;
pub const HOLLOW: i16 = -12345;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnRestriction {
    pub is_positive: bool,
    pub exceptions: i16,
    pub from_lon: i32,
    pub from_lat: i32,
    pub to_lon: i32,
    pub to_lat: i32,
}

/// `TurnRestriction.isTurnForbidden`
pub fn is_turn_forbidden(trs: &[TurnRestriction], from_lon: i32, from_lat: i32, to_lon: i32, to_lat: i32, bike_mode: bool, car_mode: bool) -> bool {
    let mut has_any_positive = false;
    let mut has_positive = false;
    let mut has_negative = false;
    for tr in trs {
        if (tr.exceptions & 1 != 0 && bike_mode) || (tr.exceptions & 2 != 0 && car_mode) {
            continue;
        }
        if tr.from_lon == from_lon && tr.from_lat == from_lat {
            if tr.is_positive {
                has_any_positive = true;
            }
            if tr.to_lon == to_lon && tr.to_lat == to_lat {
                if tr.is_positive {
                    has_positive = true;
                } else {
                    has_negative = true;
                }
            }
        }
    }
    !has_positive && (has_any_positive || has_negative)
}

pub struct Node {
    pub ilon: i32,
    pub ilat: i32,
    pub selev: i16,
    pub node_description: Option<Rc<[u8]>>,
    /// newest first, like the Java linked list
    pub restrictions: Option<Box<Vec<TurnRestriction>>>,
    pub visit_id: i32,
    pub firstlink: LinkId,
    pub own_link: LinkId,
}

pub struct Link {
    pub description: Option<Rc<[u8]>>,
    pub geometry: Option<Rc<[u8]>>,
    pub n1: NodeId,
    pub n2: NodeId,
    pub previous: LinkId,
    pub next: LinkId,
    pub reverse_holder: Option<PathRef>,
    pub first_holder: Option<PathRef>,
}

impl Link {
    fn new() -> Self {
        Link { description: None, geometry: None, n1: NONE, n2: NONE, previous: NONE, next: NONE, reverse_holder: None, first_holder: None }
    }
}

/// Emulates `java.util.HashMap<OsmNode,OsmNode>` keyed by position (hash = ilon + ilat),
/// so that iteration order (used by `collectOutreachers`) matches Java.
struct NodeHashMap {
    table: Vec<Vec<(i32, i32, NodeId)>>,
    size: usize,
    threshold: usize,
}

impl NodeHashMap {
    fn new() -> Self {
        NodeHashMap { table: Vec::new(), size: 0, threshold: 4096 }
    }
    #[inline]
    fn index(&self, ilon: i32, ilat: i32) -> usize {
        let h = ilon.wrapping_add(ilat);
        let h = h ^ ((h as u32) >> 16) as i32;
        (h as u32 as usize) & (self.table.len() - 1)
    }
    fn get(&self, ilon: i32, ilat: i32) -> Option<NodeId> {
        if self.table.is_empty() {
            return None;
        }
        self.table[self.index(ilon, ilat)].iter().find(|e| e.0 == ilon && e.1 == ilat).map(|e| e.2)
    }
    fn put(&mut self, ilon: i32, ilat: i32, id: NodeId) -> Option<NodeId> {
        if self.table.is_empty() {
            self.table = vec![Vec::new(); self.threshold];
            self.threshold = self.threshold * 3 / 4;
        }
        let i = self.index(ilon, ilat);
        if let Some(e) = self.table[i].iter_mut().find(|e| e.0 == ilon && e.1 == ilat) {
            let old = e.2;
            e.2 = id;
            return Some(old);
        }
        self.table[i].push((ilon, ilat, id));
        self.size += 1;
        if self.size > self.threshold {
            self.resize();
        }
        None
    }
    fn resize(&mut self) {
        let new_cap = self.table.len() * 2;
        let old = std::mem::replace(&mut self.table, vec![Vec::new(); new_cap]);
        self.threshold = new_cap * 3 / 4;
        for bucket in old {
            for e in bucket {
                let i = self.index(e.0, e.1);
                self.table[i].push(e);
            }
        }
    }
    fn remove(&mut self, ilon: i32, ilat: i32) {
        if self.table.is_empty() {
            return;
        }
        let i = self.index(ilon, ilat);
        if let Some(p) = self.table[i].iter().position(|e| e.0 == ilon && e.1 == ilat) {
            self.table[i].remove(p);
            self.size -= 1;
        }
    }
    fn values(&self) -> Vec<NodeId> {
        self.table.iter().flat_map(|b| b.iter().map(|e| e.2)).collect()
    }
}

/// Graph arena plus the `OsmNodesMap` bookkeeping.
pub struct Graph {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    node_free: Vec<bool>,
    link_free: Vec<bool>,
    free_nodes: Vec<NodeId>,
    free_links: Vec<LinkId>,
    gc_epoch: u32,
    hmap: NodeHashMap,
    pub nodes_created: i32,
    pub maxmem: i64,
    currentmaxmem: i64,
    pub last_visit_id: i32,
    pub base_id: i32,
    pub destination: Option<(i32, i32)>,
    pub current_path_cost: i32,
    pub current_max_cost: i32,
    pub end_node1: NodeId,
    pub end_node2: NodeId,
    pub cleanup_mode: i32,
    nodes2check: Vec<NodeId>,
}

impl Graph {
    pub fn new(maxmem: i64) -> Self {
        Graph {
            nodes: Vec::new(),
            links: Vec::new(),
            node_free: Vec::new(),
            link_free: Vec::new(),
            free_nodes: Vec::new(),
            free_links: Vec::new(),
            gc_epoch: 0,
            hmap: NodeHashMap::new(),
            nodes_created: 0,
            maxmem,
            currentmaxmem: 4_000_000,
            last_visit_id: 1000,
            base_id: 1000,
            destination: None,
            current_path_cost: 0,
            current_max_cost: 1_000_000_000,
            end_node1: NONE,
            end_node2: NONE,
            cleanup_mode: 0,
            nodes2check: Vec::new(),
        }
    }

    pub fn new_node(&mut self, ilon: i32, ilat: i32) -> NodeId {
        let own_link = self.new_link(NONE, NONE);
        let node = Node { ilon, ilat, selev: i16::MIN, node_description: None, restrictions: None, visit_id: 0, firstlink: NONE, own_link };
        if let Some(id) = self.free_nodes.pop() {
            self.nodes[id as usize] = node;
            self.node_free[id as usize] = false;
            return id;
        }
        self.nodes.push(node);
        self.node_free.push(false);
        (self.nodes.len() - 1) as NodeId
    }

    /// A free-standing link (`new OsmLink(source, target)`)
    pub fn new_link(&mut self, n1: NodeId, n2: NodeId) -> LinkId {
        let mut l = Link::new();
        l.n1 = n1;
        l.n2 = n2;
        if let Some(id) = self.free_links.pop() {
            self.links[id as usize] = l;
            self.link_free[id as usize] = false;
            return id;
        }
        self.links.push(l);
        self.link_free.push(false);
        (self.links.len() - 1) as LinkId
    }

    /// Number of node slots in use (Java would have garbage collected the others).
    pub fn live_nodes(&self) -> usize {
        self.nodes.len() - self.free_nodes.len()
    }

    /// Mark & sweep: frees every node and link that is not reachable from the given paths,
    /// the hollow-node map and the end nodes, like the JVM's garbage collector would.
    /// Freed slots are reused by `new_node` / `new_link`.
    pub fn collect_garbage<'a>(&mut self, root_paths: impl Iterator<Item = &'a PathRef>) {
        self.gc_epoch = self.gc_epoch.wrapping_add(1).max(1);
        let epoch = self.gc_epoch;
        let mut node_mark = vec![false; self.nodes.len()];
        let mut link_mark = vec![false; self.links.len()];
        let mut nstack: Vec<NodeId> = self.hmap.values();
        for n in [self.end_node1, self.end_node2] {
            if n != NONE {
                nstack.push(n);
            }
        }
        let mut lstack: Vec<LinkId> = Vec::new();
        let mut pstack: Vec<PathRef> = root_paths.cloned().collect();
        loop {
            if let Some(p) = pstack.pop() {
                let mut b = p.borrow_mut();
                if b.gc_mark == epoch {
                    continue;
                }
                b.gc_mark = epoch;
                for n in [b.source_node, b.target_node] {
                    if n != NONE {
                        nstack.push(n);
                    }
                }
                if b.link != NONE {
                    lstack.push(b.link);
                }
                if let Some(nx) = &b.next_for_link {
                    pstack.push(nx.clone());
                }
                continue;
            }
            if let Some(n) = nstack.pop() {
                if node_mark[n as usize] {
                    continue;
                }
                node_mark[n as usize] = true;
                let nd = &self.nodes[n as usize];
                lstack.push(nd.own_link);
                if nd.firstlink != NONE {
                    lstack.push(nd.firstlink);
                }
                continue;
            }
            if let Some(l) = lstack.pop() {
                if link_mark[l as usize] {
                    continue;
                }
                link_mark[l as usize] = true;
                let k = &self.links[l as usize];
                for n in [k.n1, k.n2] {
                    if n != NONE {
                        nstack.push(n);
                    }
                }
                for x in [k.next, k.previous] {
                    if x != NONE {
                        lstack.push(x);
                    }
                }
                for h in [&k.first_holder, &k.reverse_holder].into_iter().flatten() {
                    pstack.push(h.clone());
                }
                continue;
            }
            break;
        }
        for (i, m) in node_mark.iter().enumerate() {
            if !m && !self.node_free[i] {
                let nd = &mut self.nodes[i];
                nd.node_description = None;
                nd.restrictions = None;
                nd.firstlink = NONE;
                self.node_free[i] = true;
                self.free_nodes.push(i as NodeId);
            }
        }
        for (i, m) in link_mark.iter().enumerate() {
            if !m && !self.link_free[i] {
                self.links[i] = Link::new();
                self.link_free[i] = true;
                self.free_links.push(i as LinkId);
            }
        }
    }

    #[inline]
    pub fn node(&self, n: NodeId) -> &Node {
        &self.nodes[n as usize]
    }
    #[inline]
    pub fn link(&self, l: LinkId) -> &Link {
        &self.links[l as usize]
    }
    #[inline]
    pub fn is_hollow(&self, n: NodeId) -> bool {
        self.nodes[n as usize].selev == HOLLOW
    }
    #[inline]
    pub fn id_from_pos(&self, n: NodeId) -> i64 {
        let nd = &self.nodes[n as usize];
        pos_id(nd.ilon, nd.ilat)
    }
    #[inline]
    pub fn calc_distance(&self, a: NodeId, b: NodeId) -> i32 {
        let (x, y) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        calc_distance(x.ilon, x.ilat, y.ilon, y.ilat)
    }

    // ---- OsmLink

    #[inline]
    pub fn get_target(&self, l: LinkId, source: NodeId) -> NodeId {
        let k = &self.links[l as usize];
        if k.n2 != source && k.n2 != NONE { k.n2 } else { k.n1 }
    }
    #[inline]
    pub fn get_next(&self, l: LinkId, source: NodeId) -> LinkId {
        let k = &self.links[l as usize];
        if k.n2 != source && k.n2 != NONE { k.next } else { k.previous }
    }
    #[inline]
    pub fn is_reverse(&self, l: LinkId, source: NodeId) -> bool {
        let k = &self.links[l as usize];
        k.n1 != source && k.n1 != NONE
    }
    #[inline]
    pub fn is_bidirectional(&self, l: LinkId) -> bool {
        let k = &self.links[l as usize];
        k.n1 != NONE && k.n2 != NONE
    }
    #[inline]
    pub fn is_link_unused(&self, l: LinkId) -> bool {
        let k = &self.links[l as usize];
        k.n1 == NONE && k.n2 == NONE
    }

    fn clear_link(&mut self, l: LinkId, source: NodeId) -> LinkId {
        let k = &mut self.links[l as usize];
        let n;
        if k.n2 != NONE && k.n2 != source {
            n = k.next;
            k.next = NONE;
            k.n2 = NONE;
            k.first_holder = None;
        } else if k.n1 != NONE && k.n1 != source {
            n = k.previous;
            k.previous = NONE;
            k.n1 = NONE;
            k.reverse_holder = None;
        } else {
            panic!("internal error: setNext: unknown source");
        }
        if k.n1 == NONE && k.n2 == NONE {
            k.description = None;
            k.geometry = None;
        }
        n
    }

    pub fn get_first_link_holder(&self, l: LinkId, source: NodeId) -> Option<PathRef> {
        let k = &self.links[l as usize];
        if k.n2 != NONE && k.n2 != source {
            k.first_holder.clone()
        } else if k.n1 != NONE && k.n1 != source {
            k.reverse_holder.clone()
        } else {
            panic!("internal error: getFirstLinkHolder: unknown source");
        }
    }

    pub fn has_first_link_holder(&self, l: LinkId, source: NodeId) -> bool {
        let k = &self.links[l as usize];
        if k.n2 != NONE && k.n2 != source {
            k.first_holder.is_some()
        } else if k.n1 != NONE && k.n1 != source {
            k.reverse_holder.is_some()
        } else {
            panic!("internal error: getFirstLinkHolder: unknown source");
        }
    }

    /// `OsmLink.addLinkHolder`
    pub fn add_link_holder(&mut self, l: LinkId, holder: PathRef, source: NodeId) {
        let k = &mut self.links[l as usize];
        let slot = if k.n2 != NONE && k.n2 != source {
            &mut k.first_holder
        } else if k.n1 != NONE && k.n1 != source {
            &mut k.reverse_holder
        } else {
            panic!("internal error: setFirstLinkHolder: unknown source");
        };
        if let Some(first) = slot.take() {
            holder.borrow_mut().next_for_link = Some(first);
        }
        *slot = Some(holder);
    }

    // ---- OsmNode

    /// `OsmNode.addLink(OsmLink link, boolean isReverse, OsmNode tn)`
    pub fn add_link_to(&mut self, this: NodeId, link: LinkId, is_reverse: bool, tn: NodeId) {
        let this_first = self.nodes[this as usize].firstlink;
        let tn_first = self.nodes[tn as usize].firstlink;
        assert!(link != this_first, "UUUUPS");
        let k = &mut self.links[link as usize];
        if is_reverse {
            k.n1 = tn;
            k.n2 = this;
            k.next = tn_first;
            k.previous = this_first;
        } else {
            k.n1 = this;
            k.n2 = tn;
            k.next = this_first;
            k.previous = tn_first;
        }
        self.nodes[tn as usize].firstlink = link;
        self.nodes[this as usize].firstlink = link;
    }

    /// `OsmNode.addLink(linklon, linklat, description, geometry, hollowNodes, isReverse)`
    fn add_link_ext(&mut self, this: NodeId, linklon: i32, linklat: i32, description: Option<Rc<[u8]>>, geometry: Option<Rc<[u8]>>, is_reverse: bool) {
        let (ilon, ilat) = (self.nodes[this as usize].ilon, self.nodes[this as usize].ilat);
        if linklon == ilon && linklat == ilat {
            return;
        }
        let mut tn = NONE;
        let mut link = NONE;
        let mut l = self.nodes[this as usize].firstlink;
        while l != NONE {
            let t = self.get_target(l, this);
            let tnode = &self.nodes[t as usize];
            if tnode.ilon == linklon && tnode.ilat == linklat {
                tn = t;
                if is_reverse || (self.links[l as usize].description.is_none() && !self.is_reverse(l, this)) {
                    link = l;
                    break;
                }
            }
            l = self.get_next(l, this);
        }
        if tn == NONE {
            tn = self.hollow_get(linklon, linklat);
            if tn == NONE {
                tn = self.new_node(linklon, linklat);
                self.nodes[tn as usize].selev = HOLLOW;
                self.hmap.put(linklon, linklat, tn);
                link = self.nodes[tn as usize].own_link;
                self.add_link_to(this, link, is_reverse, tn);
            }
        }
        if link == NONE {
            link = self.new_link(NONE, NONE);
            self.add_link_to(this, link, is_reverse, tn);
        }
        if !is_reverse {
            let k = &mut self.links[link as usize];
            k.description = description;
            k.geometry = geometry;
        }
    }

    /// `OsmNode.unlinkLink`
    pub fn unlink_link(&mut self, this: NodeId, link: LinkId) {
        let n = self.clear_link(link, this);
        if link == self.nodes[this as usize].firstlink {
            self.nodes[this as usize].firstlink = n;
            return;
        }
        let mut l = self.nodes[this as usize].firstlink;
        while l != NONE {
            let k = &mut self.links[l as usize];
            if k.n1 != this && k.n1 != NONE {
                let nl = k.previous;
                if nl == link {
                    k.previous = n;
                    return;
                }
                l = nl;
            } else if k.n2 != this && k.n2 != NONE {
                let nl = k.next;
                if nl == link {
                    k.next = n;
                    return;
                }
                l = nl;
            } else {
                panic!("unlinkLink: unknown source");
            }
        }
    }

    /// `OsmNode.vanish`
    fn vanish(&mut self, this: NodeId) {
        if self.is_hollow(this) {
            return;
        }
        let mut l = self.nodes[this as usize].firstlink;
        while l != NONE {
            let target = self.get_target(l, this);
            let next_link = self.get_next(l, this);
            if !self.is_hollow(target) {
                self.unlink_link(this, l);
                if !self.is_link_unused(l) {
                    self.unlink_link(target, l);
                }
            }
            l = next_link;
        }
    }

    // ---- OsmNodesMap

    pub fn hollow_get(&self, ilon: i32, ilat: i32) -> NodeId {
        self.hmap.get(ilon, ilat).unwrap_or(NONE)
    }
    pub fn hollow_put(&mut self, n: NodeId) -> NodeId {
        let (ilon, ilat) = (self.nodes[n as usize].ilon, self.nodes[n as usize].ilat);
        self.hmap.put(ilon, ilat, n).unwrap_or(NONE)
    }
    fn hollow_remove(&mut self, n: NodeId) {
        if n != self.end_node1 && n != self.end_node2 {
            let (ilon, ilat) = (self.nodes[n as usize].ilon, self.nodes[n as usize].ilat);
            self.hmap.remove(ilon, ilat);
        }
    }

    fn cleanup_and_count(&mut self, nodes: &[NodeId]) {
        if self.cleanup_mode == 0 {
            for &n in nodes {
                if self.nodes[n as usize].firstlink != NONE {
                    self.nodes_created += 1;
                }
            }
        } else {
            self.base_id = self.last_visit_id;
            self.last_visit_id += 1;
            for &n in nodes {
                if self.nodes[n as usize].firstlink != NONE && self.nodes[n as usize].visit_id == 1 {
                    self.min_visit_id_in_subtree(n);
                }
            }
        }
    }

    /// Iterative version of the recursive `minVisitIdInSubtree(null, n)`.
    fn min_visit_id_in_subtree(&mut self, start: NodeId) -> i32 {
        struct Frame {
            source: NodeId,
            n: NodeId,
            min_id: i32,
            next_l: LinkId,
            pend_l: LinkId,
            pend_t: NodeId,
            saved: i32,
        }
        let enter = |g: &mut Graph, n: NodeId, source: NodeId| -> Frame {
            let nd = &mut g.nodes[n as usize];
            if nd.visit_id == 1 {
                nd.visit_id = g.base_id;
            } else {
                nd.visit_id = g.last_visit_id;
                g.last_visit_id += 1;
            }
            let min_id = nd.visit_id;
            let next_l = nd.firstlink;
            g.nodes_created += 1;
            Frame { source, n, min_id, next_l, pend_l: NONE, pend_t: NONE, saved: 0 }
        };
        let mut stack = vec![enter(self, start, NONE)];
        let mut ret: Option<i32> = None;
        loop {
            let fi = stack.len() - 1;
            if let Some(r) = ret.take() {
                let f = &stack[fi];
                let (n, pl, pt, saved) = (f.n, f.pend_l, f.pend_t, f.saved);
                if r > self.nodes[n as usize].visit_id {
                    self.nodes_created = saved;
                    self.unlink_link(n, pl);
                    self.unlink_link(pt, pl);
                }
                if r < stack[fi].min_id {
                    stack[fi].min_id = r;
                }
            }
            let mut descend: Option<(NodeId, NodeId)> = None;
            while stack[fi].next_l != NONE {
                let (n, source) = (stack[fi].n, stack[fi].source);
                let l = stack[fi].next_l;
                stack[fi].next_l = self.get_next(l, n);
                let t = self.get_target(l, n);
                if t == source || self.is_hollow(t) {
                    continue;
                }
                let mut min_sub = self.nodes[t as usize].visit_id;
                if min_sub == 1 {
                    min_sub = self.base_id;
                } else if min_sub == 0 {
                    stack[fi].saved = self.nodes_created;
                    stack[fi].pend_l = l;
                    stack[fi].pend_t = t;
                    descend = Some((t, n));
                    break;
                } else if min_sub < self.base_id {
                    continue;
                } else if self.cleanup_mode == 2 {
                    min_sub = self.base_id;
                }
                if min_sub < stack[fi].min_id {
                    stack[fi].min_id = min_sub;
                }
            }
            if let Some((t, n)) = descend {
                let f = enter(self, t, n);
                stack.push(f);
                continue;
            }
            let done = stack.pop().unwrap();
            if stack.is_empty() {
                return done.min_id;
            }
            ret = Some(done.min_id);
        }
    }

    pub fn is_in_memory_bounds(&mut self, npaths: usize, extend: bool) -> bool {
        let mut total = self.nodes_created as i64 * 95 + npaths as i64 * 200;
        if extend {
            total += 100000;
            let delta = total + 1_900_000 - self.currentmaxmem;
            if delta > 0 {
                self.currentmaxmem += delta;
                if self.currentmaxmem > self.maxmem {
                    self.currentmaxmem = self.maxmem;
                }
            }
        }
        total <= self.currentmaxmem
    }

    pub fn can_escape(&mut self, n0: NodeId) -> bool {
        let mut saw_low_ids = false;
        self.last_visit_id += 1;
        self.nodes2check.clear();
        self.nodes2check.push(n0);
        while let Some(n) = self.nodes2check.pop() {
            if self.nodes[n as usize].visit_id < self.base_id {
                self.nodes[n as usize].visit_id = self.last_visit_id;
                self.nodes_created += 1;
                let mut l = self.nodes[n as usize].firstlink;
                while l != NONE {
                    let t = self.get_target(l, n);
                    self.nodes2check.push(t);
                    l = self.get_next(l, n);
                }
            } else if self.nodes[n as usize].visit_id < self.last_visit_id {
                saw_low_ids = true;
            }
        }
        if saw_low_ids {
            return true;
        }
        self.nodes2check.push(n0);
        while let Some(n) = self.nodes2check.pop() {
            if self.nodes[n as usize].visit_id == self.last_visit_id {
                self.nodes[n as usize].visit_id = self.last_visit_id;
                self.nodes_created -= 1;
                let mut l = self.nodes[n as usize].firstlink;
                while l != NONE {
                    let t = self.get_target(l, n);
                    self.nodes2check.push(t);
                    l = self.get_next(l, n);
                }
                self.vanish(n);
            }
        }
        false
    }

    pub fn clear_temp(&mut self) {
        self.nodes2check = Vec::new();
    }

    pub fn collect_outreachers(&mut self) {
        let mut stack: Vec<NodeId> = Vec::with_capacity(self.nodes_created.max(0) as usize);
        self.nodes_created = 0;
        for n in self.hmap.values() {
            self.nodes[n as usize].visit_id = self.last_visit_id;
            self.nodes_created += 1;
            stack.push(n);
        }
        self.last_visit_id += 1;
        self.base_id = self.last_visit_id;
        while let Some(n) = stack.pop() {
            self.nodes[n as usize].visit_id = self.last_visit_id;
            let mut l = self.nodes[n as usize].firstlink;
            while l != NONE {
                let t = self.get_target(l, n);
                if self.nodes[t as usize].visit_id != self.last_visit_id {
                    self.nodes[t as usize].visit_id = self.last_visit_id;
                    self.nodes_created += 1;
                    stack.push(t);
                }
                l = self.get_next(l, n);
            }
            if let Some((dlon, dlat)) = self.destination
                && self.current_max_cost < 1_000_000_000
            {
                let nd = &self.nodes[n as usize];
                let distance = calc_distance(nd.ilon, nd.ilat, dlon, dlat);
                if distance > self.current_max_cost - self.current_path_cost + 100 {
                    self.vanish(n);
                }
            }
            if self.nodes[n as usize].firstlink == NONE {
                self.nodes_created -= 1;
            }
        }
        self.nodes2check = stack;
    }
}

#[inline]
pub fn pos_id(ilon: i32, ilat: i32) -> i64 {
    ((ilon as i64) << 32) | (ilat as u32 as i64)
}

/// `GeometryDecoder.decodeGeometry`: the transfer nodes (lon, lat, selev) in travel order.
pub fn decode_geometry(geometry: &[u8], start: (i32, i32, i16), reverse: bool) -> Vec<(i32, i32, i16)> {
    let mut r = ByteReader::new(geometry);
    let (mut olon, mut olat, mut oselev) = (start.0, start.1, start.2 as i32);
    let mut out = Vec::new();
    while r.has_more_data() {
        let ilon = olon + r.read_var_length_signed();
        let ilat = olat + r.read_var_length_signed();
        let selev = (oselev + r.read_var_length_signed()) as i16;
        olon = ilon;
        olat = ilat;
        oselev = selev as i32;
        out.push((ilon, ilat, selev));
    }
    if reverse {
        out.reverse();
    }
    out
}

// ---------------------------------------------------------------- tag value decoder

enum TvNode {
    Branch(u32, u32),
    Leaf(Option<(Rc<[u8]>, i32)>),
}

/// `TagValueCoder` (decoder side): a huffman tree of tag sets.
struct TagValueTree {
    nodes: Vec<TvNode>,
}

impl TagValueTree {
    fn decode(bc: &mut BitReader, validator: Option<&mut ExprContext>) -> TagValueTree {
        let mut t = TagValueTree { nodes: Vec::new() };
        let mut validator = validator;
        t.decode_tree(bc, &mut validator);
        t
    }

    fn decode_tree(&mut self, bc: &mut BitReader, validator: &mut Option<&mut ExprContext>) -> u32 {
        let is_node = bc.decode_bit();
        if is_node {
            let idx = self.nodes.len() as u32;
            self.nodes.push(TvNode::Branch(0, 0));
            let c1 = self.decode_tree(bc, validator);
            let c2 = self.decode_tree(bc, validator);
            self.nodes[idx as usize] = TvNode::Branch(c1, c2);
            return idx;
        }
        let leaf = Self::decode_leaf(bc, validator);
        self.nodes.push(TvNode::Leaf(leaf));
        (self.nodes.len() - 1) as u32
    }

    fn decode_leaf(bc: &mut BitReader, validator: &mut Option<&mut ExprContext>) -> Option<(Rc<[u8]>, i32)> {
        let mut enc = crate::util::BitWriter::default();
        let mut inum = 0;
        let mut last_encoded_inum = 0;
        let mut hasdata = false;
        loop {
            let delta = bc.decode_var_bits();
            if !hasdata && delta == 0 {
                return None;
            }
            if delta == 0 {
                enc.encode_var_bits(0);
                break;
            }
            inum += delta;
            let data = bc.decode_var_bits();
            let used = match validator {
                None => true,
                Some(v) => v.is_lookup_idx_used(inum),
            };
            if used {
                hasdata = true;
                enc.encode_var_bits(inum - last_encoded_inum);
                enc.encode_var_bits(data);
                last_encoded_inum = inum;
            }
        }
        let res: Rc<[u8]> = Rc::from(&enc.out[..]);
        let access_type = match validator {
            None => 2,
            Some(v) => v.access_type(&res),
        };
        if access_type > 0 { Some((res, access_type)) } else { None }
    }

    fn decode_tag_value_set(&self, bc: &mut BitReader) -> Option<(Rc<[u8]>, i32)> {
        let mut node = 0usize;
        loop {
            match &self.nodes[node] {
                TvNode::Branch(c1, c2) => {
                    node = if bc.decode_bit() { *c2 as usize } else { *c1 as usize };
                }
                TvNode::Leaf(v) => return v.clone(),
            }
        }
    }
}

fn noisy_diff_coder(bc: &mut BitReader) -> i32 {
    bc.decode_var_bits()
}

const ID32_TABLE_LEN: usize = 1024;

fn expand_id_part(id32: i32) -> i64 {
    let mut id32 = id32;
    let mut dlon = 0i64;
    let mut dlat = 0i64;
    let mut bm = 1i64;
    while bm < 0x8000 {
        if id32 & 1 != 0 {
            dlon |= bm;
        }
        if id32 & 2 != 0 {
            dlat |= bm;
        }
        id32 >>= 2;
        bm <<= 1;
    }
    (dlon << 32) | dlat
}

struct ExpandTables {
    t00: Vec<i64>,
    t10: Vec<i64>,
    t20: Vec<i64>,
}

static EXPAND: std::sync::OnceLock<ExpandTables> = std::sync::OnceLock::new();

fn expand_tables() -> &'static ExpandTables {
    EXPAND.get_or_init(|| ExpandTables {
        t00: (0..ID32_TABLE_LEN as i32).map(expand_id_part).collect(),
        t10: (0..ID32_TABLE_LEN as i32).map(|i| expand_id_part(i << 10)).collect(),
        t20: (0..ID32_TABLE_LEN as i32).map(|i| expand_id_part(i << 20)).collect(),
    })
}

/// `DirectWeaver`: decode one micro-cache directly into the graph.
pub fn direct_weave(
    bc: &mut BitReader,
    lon_idx: i32,
    lat_idx: i32,
    divisor: i32,
    way_validator: &mut ExprContext,
    mut matcher: Option<&mut WaypointMatcher>,
    g: &mut Graph,
) {
    let cellsize = 1_000_000 / divisor;
    let id64_base = ((lon_idx * cellsize) as i64) << 32 | ((lat_idx * cellsize) as u32 as i64);
    let way_tag_coder = TagValueTree::decode(bc, Some(way_validator));
    let node_tag_coder = TagValueTree::decode(bc, None);
    let node_idx_diff = noisy_diff_coder(bc);
    let node_ele_diff = noisy_diff_coder(bc);
    let ext_lon_diff = noisy_diff_coder(bc);
    let ext_lat_diff = noisy_diff_coder(bc);
    let trans_ele_diff = noisy_diff_coder(bc);

    let size = bc.decode_noisy_number(5);
    let mut faid = vec![0i32; size.max(0) as usize];
    if size > 0 {
        bc.decode_sorted_array(&mut faid, 0, size, 29, 0);
    }
    let et = expand_tables();
    let mut nodes: Vec<NodeId> = Vec::with_capacity(faid.len());
    for &id32 in &faid {
        let id = id64_base + et.t00[(id32 & 1023) as usize] + et.t10[((id32 >> 10) & 1023) as usize] + et.t20[((id32 >> 20) & 1023) as usize];
        let ilon = (id >> 32) as i32;
        let ilat = (id & 0xffff_ffff) as i32;
        let mut node = g.hollow_get(ilon, ilat);
        if node == NONE {
            node = g.new_node(ilon, ilat);
        } else {
            g.nodes[node as usize].visit_id = 1;
            g.hollow_remove(node);
        }
        nodes.push(node);
    }

    let _netdatasize = bc.decode_noisy_number(10);
    let mut selev: i32 = 0;
    let mut buf: Vec<u8> = Vec::with_capacity(256);
    for n in 0..nodes.len() {
        let node = nodes[n];
        let (ilon, ilat) = (g.nodes[node as usize].ilon, g.nodes[node as usize].ilat);
        let mut tr_exceptions: i16 = 0;
        loop {
            let feature_id = bc.decode_var_bits();
            if feature_id == 0 {
                break;
            }
            let bitsize = bc.decode_noisy_number(5);
            if feature_id == 2 {
                tr_exceptions = bc.decode_bounded(1023) as i16;
            } else if feature_id == 1 {
                let exceptions = tr_exceptions;
                tr_exceptions = 0;
                let is_positive = bc.decode_bit();
                let from_lon = ilon + bc.decode_noisy_diff(10);
                let from_lat = ilat + bc.decode_noisy_diff(10);
                let to_lon = ilon + bc.decode_noisy_diff(10);
                let to_lat = ilat + bc.decode_noisy_diff(10);
                g.nodes[node as usize].restrictions.get_or_insert_with(Default::default).insert(0, TurnRestriction { is_positive, exceptions, from_lon, from_lat, to_lon, to_lat });
            } else {
                for _ in 0..bitsize {
                    bc.decode_bit();
                }
            }
        }
        selev += bc.decode_noisy_diff(node_ele_diff);
        g.nodes[node as usize].selev = selev as i16;
        let node_tags = node_tag_coder.decode_tag_value_set(bc);
        g.nodes[node as usize].node_description = node_tags.map(|t| t.0);

        let links = bc.decode_noisy_number(1);
        for _li in 0..links {
            let node_idx = n as i32 + bc.decode_noisy_diff(node_idx_diff);
            let mut dlon_remaining;
            let mut dlat_remaining;
            let mut is_reverse = false;
            if node_idx != n as i32 {
                let t = &g.nodes[nodes[node_idx as usize] as usize];
                dlon_remaining = t.ilon - ilon;
                dlat_remaining = t.ilat - ilat;
            } else {
                is_reverse = bc.decode_bit();
                dlon_remaining = bc.decode_noisy_diff(ext_lon_diff);
                dlat_remaining = bc.decode_noisy_diff(ext_lat_diff);
            }
            let way_tags = way_tag_coder.decode_tag_value_set(bc);
            let linklon = ilon + dlon_remaining;
            let linklat = ilat + dlat_remaining;
            buf.clear();
            let use_matcher = matches!(&way_tags, Some((_, at)) if *at >= 2) && matcher.is_some();
            if !is_reverse {
                let ilontarget = ilon + dlon_remaining;
                let ilattarget = ilat + dlat_remaining;
                let mut active = false;
                if use_matcher {
                    let use_as_start = way_validator.check_start_way(way_tags.as_ref().map(|t| &t.0[..]));
                    active = matcher.as_deref_mut().unwrap().start(ilon, ilat, ilontarget, ilattarget, use_as_start);
                }
                let transcount = bc.decode_var_bits();
                let mut count = transcount + 1;
                for _ in 0..transcount {
                    let dlon = bc.decode_predicted_value(dlon_remaining / count);
                    let dlat = bc.decode_predicted_value(dlat_remaining / count);
                    dlon_remaining -= dlon;
                    dlat_remaining -= dlat;
                    count -= 1;
                    let elediff = bc.decode_noisy_diff(trans_ele_diff);
                    if way_tags.is_some() {
                        write_var_length_signed(&mut buf, dlon);
                        write_var_length_signed(&mut buf, dlat);
                        write_var_length_signed(&mut buf, elediff);
                    }
                    if active {
                        matcher.as_deref_mut().unwrap().transfer_node(ilontarget - dlon_remaining, ilattarget - dlat_remaining);
                    }
                }
                if active {
                    matcher.as_deref_mut().unwrap().end();
                }
            } else if use_matcher {
                let ilontarget = ilon + dlon_remaining;
                let ilattarget = ilat + dlat_remaining;
                let use_as_start = way_validator.check_start_way(way_tags.as_ref().map(|t| &t.0[..]));
                let m = matcher.as_deref_mut().unwrap();
                let mut active = m.start(ilon, ilat, ilontarget, ilattarget, use_as_start);
                let firstlink = g.nodes[node as usize].firstlink;
                if active && firstlink != NONE {
                    let link = &g.links[firstlink as usize];
                    let is_pos = |id: NodeId, lon: i32, lat: i32| id != NONE && g.nodes[id as usize].ilon == lon && g.nodes[id as usize].ilat == lat;
                    // Java: link.geometry != null && (n1==node && n2==target) || (n2==node && n1==target)
                    let cond = (link.geometry.is_some() && is_pos(link.n1, ilon, ilat) && is_pos(link.n2, ilontarget, ilattarget))
                        || (is_pos(link.n2, ilon, ilat) && is_pos(link.n1, ilontarget, ilattarget));
                    if cond {
                        if let Some(geom) = link.geometry.clone() {
                            let start = (ilontarget, ilattarget, i16::MIN);
                            for (lon, lat, _) in decode_geometry(&geom, start, true) {
                                m.transfer_node(lon, lat);
                            }
                        }
                    }
                }
                if active {
                    m.end();
                    active = false;
                }
                let _ = active;
            }
            if let Some((data, _)) = way_tags {
                let geometry: Option<Rc<[u8]>> = if buf.is_empty() { None } else { Some(Rc::from(&buf[..])) };
                if node_idx != n as i32 {
                    let node2 = nodes[node_idx as usize];
                    let own1 = g.nodes[node as usize].own_link;
                    let own2 = g.nodes[node2 as usize].own_link;
                    let link = if g.is_link_unused(own1) {
                        own1
                    } else if g.is_link_unused(own2) {
                        own2
                    } else {
                        g.new_link(NONE, NONE)
                    };
                    g.links[link as usize].description = Some(data);
                    g.links[link as usize].geometry = geometry;
                    g.add_link_to(node, link, is_reverse, node2);
                } else {
                    g.add_link_ext(node, linklon, linklat, Some(data), geometry, is_reverse);
                    g.nodes[node as usize].visit_id = 1;
                }
            }
        }
    }
    g.cleanup_and_count(&nodes);
}
