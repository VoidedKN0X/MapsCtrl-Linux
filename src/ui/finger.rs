// SPDX-License-Identifier: GPL-3.0-only
//! The panels over the map are made anew with every position. Under a finger that would lose the press or the scroll, so they
//! wait: until it is lifted and nothing scrolls on, and never longer than ten seconds.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

const MOST: Duration = Duration::from_secs(10);
/// So long after its last step a scroll counts as going on, and a button pressed with a key or by a screen reader as pressed (GTK
/// lets go of that one after 250 ms, and only then it does something).
const STEP: Duration = Duration::from_millis(350);

thread_local! {
    static FINGERS: Cell<u32> = const { Cell::new(0) };
    static SCROLLED: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Since when the panels wait.
    static WAITING: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn scrolled() {
    SCROLLED.with(|s| s.set(Some(Instant::now())));
}

/// The buttons in [panel] pressed without a finger.
pub fn keys(panel: &gtk::Widget) {
    if let Some(b) = panel.downcast_ref::<gtk::Button>() {
        b.connect_activate(|_| scrolled());
    }
    let mut child = panel.first_child();
    while let Some(c) = child {
        keys(&c);
        child = c.next_sibling();
    }
}

fn lifted() {
    FINGERS.with(|f| f.set(0));
}

/// Watches the window for fingers (and the mouse button) on one of the panels [on_panel] knows.
pub fn watch(win: &adw::ApplicationWindow, on_panel: impl Fn(&gtk::Widget) -> bool + 'static) {
    use gtk::gdk::EventType as E;
    let all = gtk::EventControllerLegacy::new();
    all.set_propagation_phase(gtk::PropagationPhase::Capture);
    let w = win.clone();
    all.connect_event(move |_, e| {
        match e.event_type() {
            E::TouchBegin | E::ButtonPress => {
                let (dx, dy) = w.surface_transform();
                let at = e.position().and_then(|(x, y)| w.pick(x - dx, y - dy, gtk::PickFlags::DEFAULT));
                if at.is_some_and(|at| on_panel(&at)) {
                    FINGERS.with(|f| f.set(f.get() + 1));
                }
            }
            E::TouchEnd | E::TouchCancel | E::ButtonRelease => FINGERS.with(|f| f.set(f.get().saturating_sub(1))),
            E::GrabBroken => lifted(),
            _ => {}
        }
        glib::Propagation::Proceed
    });
    win.add_controller(all);
    win.connect_is_active_notify(|w| {
        if !w.is_active() {
            lifted();
        }
    });
}

/// Whether the panels have to wait now. [then] is called once, when they needn't any more: however many positions came
/// meanwhile, only the newest is shown.
pub fn wait(then: impl Fn() + 'static) -> bool {
    let busy = || FINGERS.with(Cell::get) > 0 || SCROLLED.with(Cell::get).is_some_and(|s| s.elapsed() < STEP);
    if !busy() {
        return false;
    }
    if WAITING.with(Cell::get).is_none() {
        WAITING.with(|w| w.set(Some(Instant::now())));
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let since = WAITING.with(Cell::get);
            if busy() && since.is_some_and(|s| s.elapsed() < MOST) {
                return glib::ControlFlow::Continue;
            }
            // (After the longest wait the finger may still be down: it doesn't hold them up a second time.)
            lifted();
            SCROLLED.with(|s| s.set(None));
            WAITING.with(|w| w.set(None));
            then();
            glib::ControlFlow::Break
        });
    }
    true
}
