//! Conversion of the internal track to the public [`Track`] and `FormatJson` output.

use crate::path::RoutingContext;
use crate::track::{self, OsmTrack};
use crate::util::{format_0_3, java_double_to_string};
use crate::{MessageRow, Track, TrackPoint, VoiceHintOut};

const MESSAGES_HEADER: [&str; 13] =
    ["Longitude", "Latitude", "Elevation", "Distance", "CostPerKm", "ElevCost", "TurnCost", "NodeCost", "InitialCost", "WayTags", "NodeTags", "Time", "Energy"];

/// `Formatter.getJsonCommandIndex`
fn json_command_index(cmd: i32, timode: i32) -> i32 {
    match cmd {
        track::TLU => 10,
        track::TU => 15,
        track::TSHL => 4,
        track::TL => 2,
        track::TSLL => 3,
        track::KL => 8,
        track::C => 1,
        track::KR => 9,
        track::TSLR => 6,
        track::TR => 5,
        track::TSHR => 7,
        track::TRU => 11,
        track::RNDB => 13,
        track::RNLB => 14,
        track::BL => 16,
        track::EL => {
            if timode == 2 || timode == 9 { 17 } else { 8 }
        }
        track::ER => {
            if timode == 2 || timode == 9 { 18 } else { 9 }
        }
        track::OFFR => 12,
        _ => 1,
    }
}

pub(crate) fn to_api_track(t: &OsmTrack, _rc: &RoutingContext) -> Track {
    let points: Vec<TrackPoint> = t
        .nodes
        .iter()
        .map(|n| {
            let n = n.borrow();
            TrackPoint {
                lat: (n.ilat - 90_000_000) as f64 / 1e6,
                lon: (n.ilon - 180_000_000) as f64 / 1e6,
                ele: if n.selev == i16::MIN { None } else { Some(n.selev as f32 / 4.0) },
                time: n.get_time(),
            }
        })
        .collect();
    let timode = t.voice_hints.as_ref().map(|v| v.turn_instruction_mode).unwrap_or(0);
    let voice_hints = t
        .voice_hints
        .as_ref()
        .map(|v| {
            v.list
                .iter()
                .map(|h| VoiceHintOut {
                    index: h.index_in_track.max(0) as usize,
                    command: json_command_index(h.cmd, timode),
                    exit: h.roundabout_exit,
                    distance: h.distance_to_next,
                    angle: (h.angle as i32) as f64,
                })
                .collect()
        })
        .unwrap_or_default();
    let messages = t
        .aggregate_messages()
        .into_iter()
        .map(|m| MessageRow {
            lon_e6: (m.lon - 180_000_000) as i64,
            lat_e6: (m.lat - 90_000_000) as i64,
            way_tags: m.way_key_values.clone().unwrap_or_default(),
            node_tags: m.node_key_values.clone().unwrap_or_default(),
            elevation: m.ele as i32 / 4,
            distance: m.linkdist,
            cost_per_km: (m.costfactor * 1000f32 + 0.5f32) as i32,
            elev_cost: m.linkelevationcost,
            turn_cost: m.linkturncost,
            node_cost: m.linknodecost,
            initial_cost: m.linkinitcost,
            time: m.time as i32,
            energy: m.energy as i32,
        })
        .collect();
    Track {
        points,
        distance_m: t.distance as f64,
        duration_s: t.get_total_seconds() as f64,
        voice_hints,
        messages,
        ascend: t.ascend,
        plain_ascend: t.plain_ascend,
        energy: t.energy,
        cost: t.cost,
        name: t.name.clone(),
    }
}

/// `Formatter.formatILon/formatILat` for micro-degrees relative to 0.
fn format_pos(p: i64) -> String {
    let neg = p < 0;
    let p = p.unsigned_abs();
    let s = format!("{}.{:06}", p / 1_000_000, p % 1_000_000);
    if neg { format!("-{s}") } else { s }
}

fn json_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn get_total_seconds(t: &Track) -> i32 {
    t.duration_s as i32
}

/// Renders a track as GeoJSON with the same structure as BRouter's `FormatJson`
/// (track properties, voicehints, messages, times, LineString coordinates).
pub fn to_geojson(t: &Track) -> String {
    let mut sb = String::with_capacity(8192 + t.points.len() * 40);
    sb.push_str("{\n");
    sb.push_str("  \"type\": \"FeatureCollection\",\n");
    sb.push_str("  \"features\": [\n");
    sb.push_str("    {\n");
    sb.push_str("      \"type\": \"Feature\",\n");
    sb.push_str("      \"properties\": {\n");
    sb.push_str("        \"creator\": \"BRouter-1.7.11\",\n");
    sb.push_str(&format!("        \"name\": \"{}\",\n", json_escape(&t.name)));
    sb.push_str(&format!("        \"track-length\": \"{}\",\n", t.distance_m as i64));
    sb.push_str(&format!("        \"filtered ascend\": \"{}\",\n", t.ascend));
    sb.push_str(&format!("        \"plain-ascend\": \"{}\",\n", t.plain_ascend));
    sb.push_str(&format!("        \"total-time\": \"{}\",\n", get_total_seconds(t)));
    sb.push_str(&format!("        \"total-energy\": \"{}\",\n", t.energy));
    sb.push_str(&format!("        \"cost\": \"{}\",\n", t.cost));
    if !t.voice_hints.is_empty() {
        sb.push_str("        \"voicehints\": [\n");
        let rows: Vec<String> = t
            .voice_hints
            .iter()
            .map(|h| format!("          [{},{},{},{},{}]", h.index, h.command, h.exit, java_double_to_string(h.distance), h.angle as i64))
            .collect();
        sb.push_str(&rows.join(",\n"));
        sb.push_str("\n        ],\n");
    }
    sb.push_str("        \"messages\": [\n");
    let mut rows: Vec<String> = Vec::with_capacity(t.messages.len() + 1);
    rows.push(format!("          [\"{}\"]", MESSAGES_HEADER.join("\", \"")));
    for m in &t.messages {
        let cols = [
            m.lon_e6.to_string(),
            m.lat_e6.to_string(),
            m.elevation.to_string(),
            m.distance.to_string(),
            m.cost_per_km.to_string(),
            m.elev_cost.to_string(),
            m.turn_cost.to_string(),
            m.node_cost.to_string(),
            m.initial_cost.to_string(),
            json_escape(&m.way_tags),
            json_escape(&m.node_tags),
            m.time.to_string(),
            m.energy.to_string(),
        ];
        rows.push(format!("          [\"{}\"]", cols.join("\", \"")));
    }
    sb.push_str(&rows.join(",\n"));
    sb.push('\n');
    if get_total_seconds(t) > 0 {
        sb.push_str("        ],\n");
        let times: Vec<String> = t.points.iter().map(|p| format_0_3(p.time)).collect();
        sb.push_str(&format!("        \"times\": [{}]\n", times.join(",")));
    } else {
        sb.push_str("        ]\n");
    }
    sb.push_str("      },\n");
    sb.push_str("      \"geometry\": {\n");
    sb.push_str("        \"type\": \"LineString\",\n");
    sb.push_str("        \"coordinates\": [\n");
    let coords: Vec<String> = t
        .points
        .iter()
        .map(|p| {
            let lon = format_pos((p.lon * 1e6).round() as i64);
            let lat = format_pos((p.lat * 1e6).round() as i64);
            match p.ele {
                Some(e) => format!("          [{lon}, {lat}, {}]", java_double_to_string(e as f64)),
                None => format!("          [{lon}, {lat}]"),
            }
        })
        .collect();
    sb.push_str(&coords.join(",\n"));
    sb.push('\n');
    sb.push_str("        ]\n");
    sb.push_str("      }\n");
    sb.push_str("    }\n");
    sb.push_str("  ]\n");
    sb.push_str("}\n");
    sb
}

#[cfg(test)]
mod tests {
    use super::format_pos;

    #[test]
    fn pos_format() {
        assert_eq!(format_pos(7_420_000), "7.420000");
        assert_eq!(format_pos(-1_500), "-0.001500");
        assert_eq!(format_pos(43_000_000), "43.000000");
        assert_eq!(format_pos(0), "0.000000");
    }
}
