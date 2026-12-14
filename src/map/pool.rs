// SPDX-License-Identifier: GPL-3.0-only
//! The worker threads that make map tiles. A few threads only (libshumate renders on its own pool of
//! one thread per core but one), newest request first (that's where the map is now), the map's own
//! tiles before hillshading, and work for tiles the map no longer shows is skipped.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

type Job = (Arc<AtomicBool>, Box<dyn FnOnce(bool) + Send>);

#[derive(Default)]
struct Queues {
    map: VecDeque<Job>,
    shade: VecDeque<Job>,
}

struct Pool {
    q: Mutex<Queues>,
    cv: Condvar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Map,
    Shade,
}

fn pool() -> &'static Pool {
    static P: OnceLock<Pool> = OnceLock::new();
    P.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).div_ceil(2).clamp(2, 4);
        for i in 0..n {
            let _ = std::thread::Builder::new().name(format!("mapsctrl-tiles{i}")).spawn(work);
        }
        Pool { q: Mutex::new(Queues::default()), cv: Condvar::new() }
    })
}

fn work() {
    let p = pool();
    loop {
        let (wanted, job) = {
            let mut q = p.q.lock().unwrap();
            loop {
                if let Some(j) = q.map.pop_back().or_else(|| q.shade.pop_back()) {
                    break j;
                }
                q = p.cv.wait(q).unwrap();
            }
        };
        // Cancelled jobs still run, told so, to answer their requests.
        job(wanted.load(Ordering::Relaxed));
    }
}

/// Queues `job`; it gets whether its result is still `wanted` when its turn comes.
pub fn spawn(kind: Kind, wanted: Arc<AtomicBool>, job: impl FnOnce(bool) + Send + 'static) {
    let p = pool();
    let mut q = p.q.lock().unwrap();
    match kind {
        Kind::Map => q.map.push_back((wanted, Box::new(job))),
        Kind::Shade => q.shade.push_back((wanted, Box::new(job))),
    }
    p.cv.notify_one();
}

/// A data source's requests, on the main thread: answered from a small cache of finished tiles when it
/// can, several requests for one tile (libshumate asks for the same data tile for every deeper tile it
/// draws from it) share one job, and the job is skipped when every request for it was cancelled.
pub struct Requests {
    kind: Kind,
    budget: usize,
    inner: std::cell::RefCell<State>,
}

type Key = (u64, i32, i32, i32);

struct Pending {
    waiters: Vec<(shumate::DataSourceRequest, Option<gtk::gio::Cancellable>)>,
    wanted: Arc<AtomicBool>,
}

#[derive(Default)]
struct State {
    cache: std::collections::HashMap<Key, (gtk::glib::Bytes, u64)>,
    used: usize,
    tick: u64,
    pending: std::collections::HashMap<Key, Pending>,
}

impl Requests {
    pub fn new(kind: Kind, budget: usize) -> std::rc::Rc<Self> {
        std::rc::Rc::new(Requests { kind, budget, inner: Default::default() })
    }

    /// Answers a request for tile (x, y, zoom) of data `version`; `make` makes the data on a worker.
    pub fn start(self: &std::rc::Rc<Self>, version: u64, x: i32, y: i32, zoom: i32, c: Option<gtk::gio::Cancellable>, make: impl FnOnce() -> gtk::glib::Bytes + Send + 'static) -> shumate::DataSourceRequest {
        use gtk::prelude::*;
        use shumate::prelude::*;
        let req = shumate::DataSourceRequest::new(x, y, zoom);
        let key = (version, x, y, zoom);
        let mut s = self.inner.borrow_mut();
        s.tick += 1;
        let tick = s.tick;
        if let Some((b, t)) = s.cache.get_mut(&key) {
            *t = tick;
            let b = b.clone();
            drop(s);
            req.emit_data(&b, true);
            return req;
        }
        if let Some(c) = &c {
            let this = std::rc::Rc::downgrade(self);
            c.connect_cancelled_local(move |_| {
                if let Some(this) = this.upgrade() {
                    // Called right away for an already cancelled request: after the borrow below ends.
                    gtk::glib::idle_add_local_once(move || this.cancelled(key));
                }
            });
        }
        if let Some(p) = s.pending.get_mut(&key) {
            p.waiters.push((req.clone(), c));
            p.wanted.store(true, Ordering::Relaxed);
            return req;
        }
        let wanted = Arc::new(AtomicBool::new(true));
        s.pending.insert(key, Pending { waiters: vec![(req.clone(), c)], wanted: wanted.clone() });
        drop(s);
        let this = gtk::glib::thread_guard::ThreadGuard::new(self.clone());
        spawn(self.kind, wanted, move |go| {
            let data = go.then(make);
            gtk::glib::MainContext::default().invoke(move || this.get_ref().finish(key, data));
        });
        req
    }

    fn cancelled(&self, key: Key) {
        use gtk::prelude::*;
        if let Some(p) = self.inner.borrow().pending.get(&key) {
            if p.waiters.iter().all(|(_, c)| c.as_ref().is_some_and(|c| c.is_cancelled())) {
                p.wanted.store(false, Ordering::Relaxed);
            }
        }
    }

    fn finish(&self, key: Key, data: Option<gtk::glib::Bytes>) {
        use shumate::prelude::*;
        let waiters = {
            let mut s = self.inner.borrow_mut();
            let Some(p) = s.pending.remove(&key) else { return };
            if let Some(b) = &data {
                s.tick += 1;
                let tick = s.tick;
                s.used += b.len();
                s.cache.insert(key, (b.clone(), tick));
                // Least recently used out first.
                while s.used > self.budget && s.cache.len() > 1 {
                    let Some(old) = s.cache.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| *k) else { break };
                    if let Some((b, _)) = s.cache.remove(&old) {
                        s.used -= b.len();
                    }
                }
            }
            p.waiters
        };
        for (r, _) in waiters {
            match &data {
                Some(b) => r.emit_data(b, true),
                None => r.emit_error(&gtk::glib::Error::new(gtk::gio::IOErrorEnum::Cancelled, "cancelled")),
            }
        }
    }
}
