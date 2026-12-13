// SPDX-License-Identifier: GPL-3.0-only
//! GPX 1.1 and 1.0 (Gpx.kt): waypoints become saved places, tracks and routes become saved tracks.
//! GPX files are untrusted: quick-xml never expands external entities or DTDs.

use quick_xml::events::Event;

use crate::geo::LatLon;

pub struct Waypoint {
    pub point: LatLon,
    pub name: String,
    pub description: Option<String>,
    /// Epoch millis.
    pub time: Option<i64>,
}

pub struct Track {
    pub name: String,
    pub segments: Vec<Vec<LatLon>>,
    pub times: Vec<Vec<Option<i64>>>,
    pub elevations: Vec<Vec<Option<f32>>>,
}

pub struct GpxData {
    pub waypoints: Vec<Waypoint>,
    pub tracks: Vec<Track>,
}

/// A tiny element tree.
#[derive(Default, Debug)]
struct El {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<El>,
}

impl El {
    fn kids<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a El> + 'a {
        self.children.iter().filter(move |c| c.name == n)
    }
    fn text_of(&self, n: &str) -> Option<String> {
        self.kids(n).next().map(|c| c.text.trim().to_string()).filter(|s| !s.is_empty())
    }
    fn attr(&self, n: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str())
    }
}

fn local(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    s.rsplit(':').next().unwrap_or("").to_string()
}

fn parse_tree(text: &str) -> Option<El> {
    let mut r = quick_xml::Reader::from_str(text);
    r.config_mut().trim_text(false);
    let mut stack: Vec<El> = vec![El::default()];
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) => {
                let mut el = El { name: local(e.name().as_ref()), ..Default::default() };
                for a in e.attributes().flatten() {
                    el.attrs.push((local(a.key.as_ref()), a.unescape_value().map(|v| v.to_string()).unwrap_or_default()));
                }
                stack.push(el);
                if stack.len() > 64 {
                    return None;
                }
            }
            Ok(Event::Empty(e)) => {
                let mut el = El { name: local(e.name().as_ref()), ..Default::default() };
                for a in e.attributes().flatten() {
                    el.attrs.push((local(a.key.as_ref()), a.unescape_value().map(|v| v.to_string()).unwrap_or_default()));
                }
                stack.last_mut()?.children.push(el);
            }
            Ok(Event::Text(t)) => {
                if let Ok(s) = t.unescape() {
                    stack.last_mut()?.text.push_str(&s);
                }
            }
            Ok(Event::CData(t)) => stack.last_mut()?.text.push_str(&String::from_utf8_lossy(&t)),
            Ok(Event::End(_)) => {
                let el = stack.pop()?;
                stack.last_mut()?.children.push(el);
            }
            Ok(Event::DocType(_)) => return None,
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    let root = stack.pop()?;
    root.children.into_iter().find(|c| c.name == "gpx")
}

fn point(e: &El) -> Option<LatLon> {
    let p = LatLon::new(e.attr("lat")?.trim().parse().ok()?, e.attr("lon")?.trim().parse().ok()?);
    p.is_valid().then_some(p)
}

fn ele(e: &El) -> Option<f32> {
    e.text_of("ele")?.parse::<f32>().ok().filter(|v| v.is_finite() && *v > -500.0 && *v < 9000.0)
}

fn time(e: &El) -> Option<i64> {
    e.text_of("time").and_then(|t| gtk::glib::DateTime::from_iso8601(&t, None).ok()).map(|d| d.to_unix() * 1000 + (d.microsecond() / 1000) as i64)
}

pub fn read(text: &str) -> Option<GpxData> {
    let root = parse_tree(text)?;
    let waypoints = root
        .kids("wpt")
        .filter_map(|e| {
            let p = point(e)?;
            Some(Waypoint { point: p, name: e.text_of("name").unwrap_or_else(|| p.format()), description: e.text_of("desc").or_else(|| e.text_of("cmt")), time: time(e) })
        })
        .collect();
    let mut tracks = vec![];
    for (i, trk) in root.kids("trk").enumerate() {
        let (mut segs, mut times, mut eles) = (vec![], vec![], vec![]);
        for seg in trk.kids("trkseg") {
            let (mut s, mut t, mut el) = (vec![], vec![], vec![]);
            for pt in seg.kids("trkpt") {
                if let Some(p) = point(pt) {
                    s.push(p);
                    t.push(time(pt));
                    el.push(ele(pt));
                }
            }
            if !s.is_empty() {
                segs.push(s);
                times.push(t);
                eles.push(el);
            }
        }
        if !segs.is_empty() {
            let has_ele = eles.iter().any(|s: &Vec<Option<f32>>| s.iter().any(|e| e.is_some()));
            tracks.push(Track { name: trk.text_of("name").unwrap_or_else(|| crate::i18n::f("Track {n}", &[("n", &(i + 1))])), segments: segs, times, elevations: if has_ele { eles } else { vec![] } });
        }
    }
    for (i, rte) in root.kids("rte").enumerate() {
        let pts: Vec<(LatLon, Option<f32>)> = rte.kids("rtept").filter_map(|e| point(e).map(|p| (p, ele(e)))).collect();
        if !pts.is_empty() {
            let has_ele = pts.iter().any(|p| p.1.is_some());
            tracks.push(Track {
                name: rte.text_of("name").unwrap_or_else(|| crate::i18n::f("Route {n}", &[("n", &(i + 1))])),
                segments: vec![pts.iter().map(|p| p.0).collect()],
                times: vec![],
                elevations: if has_ele { vec![pts.iter().map(|p| p.1).collect()] } else { vec![] },
            });
        }
    }
    Some(GpxData { waypoints, tracks })
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

fn coord(v: f64) -> String {
    let s = format!("{v:.7}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn iso(ms: i64) -> String {
    gtk::glib::DateTime::from_unix_utc(ms.div_euclid(1000))
        .ok()
        .and_then(|d| d.format("%Y-%m-%dT%H:%M:%SZ").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn write(data: &GpxData, creator: &str) -> String {
    let mut o = String::new();
    o.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    o.push_str(&format!("<gpx version=\"1.1\" creator=\"{}\" xmlns=\"http://www.topografix.com/GPX/1/1\">\n", esc(creator)));
    for w in &data.waypoints {
        o.push_str(&format!("  <wpt lat=\"{}\" lon=\"{}\">\n", coord(w.point.lat), coord(w.point.lon)));
        if let Some(t) = w.time {
            o.push_str(&format!("    <time>{}</time>\n", iso(t)));
        }
        o.push_str(&format!("    <name>{}</name>\n", esc(&w.name)));
        if let Some(d) = w.description.as_deref().filter(|d| !d.trim().is_empty()) {
            o.push_str(&format!("    <desc>{}</desc>\n", esc(d)));
        }
        o.push_str("  </wpt>\n");
    }
    for t in &data.tracks {
        o.push_str(&format!("  <trk>\n    <name>{}</name>\n", esc(&t.name)));
        for (si, seg) in t.segments.iter().enumerate() {
            o.push_str("    <trkseg>\n");
            for (pi, p) in seg.iter().enumerate() {
                let time = t.times.get(si).and_then(|s| s.get(pi)).copied().flatten();
                let e = t.elevations.get(si).and_then(|s| s.get(pi)).copied().flatten();
                let mut inner = String::new();
                if let Some(e) = e {
                    inner.push_str(&format!("<ele>{e:.1}</ele>"));
                }
                if let Some(t) = time {
                    inner.push_str(&format!("<time>{}</time>", iso(t)));
                }
                if inner.is_empty() {
                    o.push_str(&format!("      <trkpt lat=\"{}\" lon=\"{}\"/>\n", coord(p.lat), coord(p.lon)));
                } else {
                    o.push_str(&format!("      <trkpt lat=\"{}\" lon=\"{}\">{inner}</trkpt>\n", coord(p.lat), coord(p.lon)));
                }
            }
            o.push_str("    </trkseg>\n");
        }
        o.push_str("  </trk>\n");
    }
    o.push_str("</gpx>\n");
    o
}
