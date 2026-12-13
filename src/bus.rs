// SPDX-License-Identifier: GPL-3.0-only
//! A tiny change bus between the app's state and its screens (the StateFlows of the Android app):
//! state modules `emit` a topic after a change (from any thread); widgets `watch` topics while they live.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    Settings,
    Maps,
    Downloads,
    Segments,
    Terrain,
    Saved,
    Location,
    Plan,
    Transit,
    Nav,
    Recorder,
}

type Watcher = (gtk::glib::WeakRef<gtk::Widget>, Topic, Rc<dyn Fn()>);

thread_local! {
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

/// Calls `f` on the main thread after every `topic` change while `owner` is alive.
pub fn watch(owner: &impl IsA<gtk::Widget>, topic: Topic, f: impl Fn() + 'static) {
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    WATCHERS.with(|w| w.borrow_mut().push((weak, topic, Rc::new(f))));
}

/// Like [watch] for several topics.
pub fn watch_all(owner: &impl IsA<gtk::Widget>, topics: &[Topic], f: impl Fn() + 'static) {
    let f: Rc<dyn Fn()> = Rc::new(f);
    for &t in topics {
        let f = f.clone();
        watch(owner, t, move || f());
    }
}

fn run(topic: Topic) {
    let list: Vec<Rc<dyn Fn()>> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, _, _)| r.upgrade().is_some());
        w.iter().filter(|(_, t, _)| *t == topic).map(|(_, _, f)| f.clone()).collect()
    });
    for f in list {
        f();
    }
}

thread_local! {
    static PENDING: RefCell<Vec<Topic>> = const { RefCell::new(Vec::new()) };
}

fn schedule(topic: Topic) {
    let first = PENDING.with(|p| {
        let mut p = p.borrow_mut();
        let first = p.is_empty();
        if !p.contains(&topic) {
            p.push(topic);
        }
        first
    });
    if first {
        gtk::glib::idle_add_local_once(|| {
            let topics = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
            for t in topics {
                run(t);
            }
        });
    }
}

/// Tells the watchers of `topic`, soon, on the main loop; from any thread. Changes coming in quick
/// succession are told once.
pub fn emit(topic: Topic) {
    let ctx = gtk::glib::MainContext::default();
    if ctx.is_owner() {
        schedule(topic);
    } else {
        ctx.invoke(move || schedule(topic));
    }
}
