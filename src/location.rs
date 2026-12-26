// SPDX-License-Identifier: GPL-3.0-only
//! Your position (LocationSource.kt) from the GeoClue service over D-Bus: GPS from the modem, Wi-Fi and
//! the other sources the phone has. Several users (map, navigation, track recording) share one client.
//! The position stays on the phone.

use std::cell::RefCell;
use std::collections::BTreeSet;

use gio::prelude::*;
use gtk::glib;

use crate::bus::{emit, Topic};
use crate::geo::LatLon;

#[derive(Clone, Copy, Debug)]
pub struct Fix {
    pub point: LatLon,
    pub accuracy: f32,
    /// Degrees, 0 = north, when known.
    pub bearing: Option<f32>,
    /// m/s, when known.
    pub speed: Option<f32>,
    /// Epoch millis.
    pub time: i64,
}

#[derive(Default)]
struct State {
    fix: Option<Fix>,
    users: BTreeSet<&'static str>,
    client: Option<gio::DBusProxy>,
    starting: bool,
    denied: bool,
    signal: Option<glib::SignalHandlerId>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

pub fn fix() -> Option<Fix> {
    STATE.with(|s| s.borrow().fix)
}

/// GeoClue refused us (no agent approval, or switched off in the phone's privacy settings).
pub fn denied() -> bool {
    STATE.with(|s| s.borrow().denied)
}

/// Whether the app may use the position. On Phosh it's granted through GeoClue's agent when asked.
pub fn has_permission() -> bool {
    !denied()
}

/// Starts updates for `user` ("map", "nav", "track").
pub fn start(user: &'static str) {
    if FAKE.with(|f| f.get()) {
        test_users(user, true);
        return;
    }
    let go = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.users.insert(user);
        s.client.is_none() && !s.starting
    });
    if go {
        STATE.with(|s| s.borrow_mut().starting = true);
        glib::MainContext::default().spawn_local(async {
            let r = connect().await;
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.starting = false;
                match r {
                    Ok(c) => {
                        s.denied = false;
                        if s.users.is_empty() {
                            let _ = c.call_sync("Stop", None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE);
                        } else {
                            s.client = Some(c);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("geoclue: {e}");
                        s.denied = true;
                    }
                }
            });
            emit(Topic::Location);
        });
    }
}

/// In a test with a made-up position: who follows it now (nothing is asked of the phone).
fn test_users(user: &'static str, on: bool) {
    STATE.with(|s| {
        let u = &mut s.borrow_mut().users;
        if on {
            u.insert(user);
        } else {
            u.remove(user);
        }
        #[cfg(feature = "testhooks")]
        eprintln!("TEST location: {u:?}");
    });
}

/// The map in front of you follows your position; behind the app lock, behind another app or minimised it
/// doesn't. (Navigation and recording a track go on.) A refusal isn't asked again by coming back.
pub fn map_in_front(on: bool) {
    thread_local! { static FRONT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    FRONT.with(|f| f.set(on));
    if on {
        compass_in_front(true);
        if !denied() {
            start("map");
        }
        return;
    }
    // A glance at the notifications or the question for permission doesn't start it all over.
    glib::timeout_add_seconds_local_once(2, || {
        if !FRONT.with(|f| f.get()) {
            stop("map");
            compass_in_front(false);
        }
    });
}

pub fn stop(user: &'static str) {
    if FAKE.with(|f| f.get()) {
        test_users(user, false);
        return;
    }
    let client = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.users.remove(user);
        if s.users.is_empty() { s.client.take() } else { None }
    });
    if let Some(c) = client {
        let _ = c.call_sync("Stop", None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE);
    }
}

/// Starts again for whoever asked before (after the permission changed).
pub fn restart() {
    let users: Vec<&'static str> = STATE.with(|s| s.borrow().users.iter().copied().collect());
    for u in &users {
        stop(u);
    }
    STATE.with(|s| s.borrow_mut().denied = false);
    for u in users {
        start(u);
    }
}

async fn connect() -> Result<gio::DBusProxy, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::System).await?;
    let manager = gio::DBusProxy::for_bus_future(gio::BusType::System, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES, None, "org.freedesktop.GeoClue2", "/org/freedesktop/GeoClue2/Manager", "org.freedesktop.GeoClue2.Manager").await?;
    let r = manager.call_future("GetClient", None, gio::DBusCallFlags::NONE, 10_000).await?;
    let (path,): (glib::variant::ObjectPath,) = r.get().ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "GetClient"))?;
    let path = path.as_str().to_string();
    let client = gio::DBusProxy::for_bus_future(gio::BusType::System, gio::DBusProxyFlags::NONE, None, "org.freedesktop.GeoClue2", &path, "org.freedesktop.GeoClue2.Client").await?;
    let set = |name: &str, v: glib::Variant| {
        bus.call_future(Some("org.freedesktop.GeoClue2"), &path, "org.freedesktop.DBus.Properties", "Set", Some(&("org.freedesktop.GeoClue2.Client", name, v).to_variant()), None, gio::DBusCallFlags::NONE, 5000)
    };
    set("DesktopId", crate::app_id().to_variant()).await?;
    // 8 = exact (GPS).
    set("RequestedAccuracyLevel", 8u32.to_variant()).await?;
    set("DistanceThreshold", 0u32.to_variant()).await?;
    set("TimeThreshold", 1u32.to_variant()).await?;
    let bus2 = bus.clone();
    let id = client.connect_local("g-signal", false, move |args| {
        let name: String = args[2].get().ok()?;
        if name == "LocationUpdated" {
            let params: glib::Variant = args[3].get().ok()?;
            if let Some((_, new)) = params.get::<(glib::variant::ObjectPath, glib::variant::ObjectPath)>() {
                read_location(&bus2, new.as_str().to_string());
            }
        }
        None
    });
    STATE.with(|s| s.borrow_mut().signal = Some(id));
    client.call_future("Start", None, gio::DBusCallFlags::NONE, 15_000).await?;
    Ok(client)
}

fn read_location(bus: &gio::DBusConnection, path: String) {
    let bus = bus.clone();
    glib::MainContext::default().spawn_local(async move {
        let Ok(r) = bus.call_future(Some("org.freedesktop.GeoClue2"), &path, "org.freedesktop.DBus.Properties", "GetAll", Some(&("org.freedesktop.GeoClue2.Location",).to_variant()), None, gio::DBusCallFlags::NONE, 5000).await else { return };
        let Some((props,)) = r.get::<(glib::VariantDict,)>() else { return };
        let num = |k: &str| props.lookup_value(k, None).and_then(|v| v.get::<f64>());
        let (Some(lat), Some(lon)) = (num("Latitude"), num("Longitude")) else { return };
        let accuracy = num("Accuracy").unwrap_or(30.0) as f32;
        let speed = num("Speed").filter(|s| *s >= 0.0).map(|s| s as f32);
        let bearing = num("Heading").filter(|h| *h >= 0.0).map(|h| h as f32);
        let time = props.lookup_value("Timestamp", None).and_then(|v| v.get::<(u64, u64)>()).map(|(s, us)| (s * 1000 + us / 1000) as i64).unwrap_or_else(crate::fmt::now_ms);
        let f = Fix { point: LatLon::new(lat, lon), accuracy, bearing, speed, time };
        publish(f);
    });
}

thread_local! {
    static LISTENERS: RefCell<Vec<std::rc::Rc<dyn Fn(Fix)>>> = const { RefCell::new(Vec::new()) };
}

/// Calls `f` with every new position for as long as the app runs (navigation, track recording).
pub fn subscribe(f: impl Fn(Fix) + 'static) {
    LISTENERS.with(|l| l.borrow_mut().push(std::rc::Rc::new(f)));
}

fn publish(f: Fix) {
    STATE.with(|s| s.borrow_mut().fix = Some(f));
    let list: Vec<_> = LISTENERS.with(|l| l.borrow().clone());
    for l in list {
        l(f);
    }
    emit(Topic::Location);
}

/// For testing on a device without a GPS fix: MAPSCTRL_FAKE_FIX="lat,lon".
pub fn set_fake(f: Fix) {
    FAKE.with(|x| x.set(true));
    publish(f);
}

thread_local! {
    static FAKE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// ---------------------------------------------------------------------------------------------
// The compass (iio-sensor-proxy), for standing still and going slowly; while moving the GPS
// bearing says where you're heading (HeadingGate.kt).

#[derive(Default)]
struct Compass {
    /// Who wants it: "map" (turned with it) and "nav".
    users: BTreeSet<&'static str>,
    /// The window is in front of you.
    front: bool,
    starting: bool,
    proxy: Option<gio::DBusProxy>,
    heading: Option<f32>,
}

impl Compass {
    /// Behind the app lock, behind another app or minimised nobody sees it turn.
    fn wanted(&self) -> bool {
        self.front && !self.users.is_empty()
    }
}

thread_local! {
    static COMPASS: RefCell<Compass> = RefCell::default();
}

/// The compass heading, while it's on and the phone has one.
pub fn compass_heading() -> Option<f32> {
    COMPASS.with(|c| c.borrow().heading)
}

/// `user` wants the compass, or no longer does.
pub fn compass(user: &'static str, on: bool) {
    COMPASS.with(|c| {
        let u = &mut c.borrow_mut().users;
        if on { u.insert(user) } else { u.remove(user) }
    });
    compass_update();
}

fn compass_in_front(on: bool) {
    COMPASS.with(|c| c.borrow_mut().front = on);
    compass_update();
}

/// Claims the compass or lets go of it, as it's wanted now. (Without waiting for the answer to the latter.)
fn compass_update() {
    let (start, stop, on) = COMPASS.with(|c| {
        let mut c = c.borrow_mut();
        let on = c.wanted();
        if on {
            (!c.starting && c.proxy.is_none(), None, on)
        } else {
            // (Coming back it's still the best guess, until the next reading.)
            if c.users.is_empty() {
                c.heading = None;
            }
            (false, c.proxy.take(), on)
        }
    });
    if FAKE.with(|f| f.get()) {
        // In a test with a made-up position nothing is asked of the phone.
        #[cfg(feature = "testhooks")]
        eprintln!("TEST compass: {on}");
        return;
    }
    if let Some(p) = stop {
        release(&p);
    }
    if !start {
        return;
    }
    COMPASS.with(|c| c.borrow_mut().starting = true);
    glib::MainContext::default().spawn_local(async {
        let p = claim().await;
        let late = COMPASS.with(|c| {
            let mut c = c.borrow_mut();
            c.starting = false;
            if c.wanted() {
                c.proxy = p;
                None
            } else {
                p
            }
        });
        if let Some(p) = late {
            release(&p);
        }
    });
}

fn release(p: &gio::DBusProxy) {
    p.call("ReleaseCompass", None, gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE, |_| {});
}

/// None: this phone has no compass, or it can't be used.
async fn claim() -> Option<gio::DBusProxy> {
    let p = gio::DBusProxy::for_bus_future(gio::BusType::System, gio::DBusProxyFlags::NONE, None, "net.hadess.SensorProxy", "/net/hadess/SensorProxy/Compass", "net.hadess.SensorProxy.Compass").await.ok()?;
    if !p.cached_property("HasCompass").and_then(|v| v.get::<bool>()).unwrap_or(false) {
        return None;
    }
    p.call_future("ClaimCompass", None, gio::DBusCallFlags::NONE, 3000).await.ok()?;
    p.connect_local("g-properties-changed", false, |args| {
        let p: gio::DBusProxy = args[0].get().ok()?;
        let h = p.cached_property("CompassHeading").and_then(|v| v.get::<f64>()).filter(|h| *h >= 0.0).map(|h| h as f32);
        let on = COMPASS.with(|c| {
            let mut c = c.borrow_mut();
            let on = c.wanted();
            if on {
                c.heading = h;
            }
            on
        });
        if on {
            emit(Topic::Location);
        }
        None
    });
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::Compass;

    #[test]
    fn the_compass_runs_only_for_somebody_who_looks() {
        let mut c = Compass::default();
        c.users.insert("map");
        assert!(!c.wanted());
        c.front = true;
        assert!(c.wanted());
        // Navigation starts and ends meanwhile: the map keeps it; told twice, once is enough to end it.
        c.users.insert("nav");
        c.users.insert("map");
        c.users.remove("nav");
        assert!(c.wanted());
        c.users.remove("map");
        assert!(!c.wanted());
        c.users.insert("nav");
        assert!(c.wanted());
        c.front = false;
        assert!(!c.wanted());
    }
}
