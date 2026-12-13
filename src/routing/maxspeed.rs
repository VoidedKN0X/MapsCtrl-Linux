// SPDX-License-Identifier: GPL-3.0-only
//! Speed limits from OpenStreetMap's maxspeed tag (Maxspeed.kt).

use std::collections::BTreeMap;

/// `kmh` None: no limit ("none"). `sign_mph`: the sign itself is in mph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpeedLimit {
    pub kmh: Option<i32>,
    pub sign_mph: bool,
}

impl SpeedLimit {
    /// The number on the sign.
    pub fn sign_value(&self) -> Option<i32> {
        self.kmh.map(|k| if self.sign_mph { (k as f64 / 1.609344).round() as i32 } else { k })
    }
}

fn implicit(key: &str) -> Option<Option<i32>> {
    let v = match key {
        "AT:urban" => Some(50), "AT:rural" => Some(100), "AT:trunk" => Some(100), "AT:motorway" => Some(130),
        "BE:urban" => Some(50), "BE-BRU:urban" => Some(30), "BE-VLG:urban" => Some(50), "BE-WAL:urban" => Some(50),
        "BE:rural" => Some(90), "BE-VLG:rural" => Some(70), "BE-WAL:rural" => Some(90), "BE:trunk" => Some(120), "BE:motorway" => Some(120),
        "CH:urban" => Some(50), "CH:rural" => Some(80), "CH:trunk" => Some(100), "CH:motorway" => Some(120),
        "CZ:urban" => Some(50), "CZ:rural" => Some(90), "CZ:trunk" => Some(110), "CZ:motorway" => Some(130),
        "DE:urban" => Some(50), "DE:rural" => Some(100), "DE:bicycle_road" => Some(30), "DE:motorway" => None, "DE:trunk" => None,
        "DE:zone30" => Some(30), "DE:zone:30" => Some(30), "DE:zone20" => Some(20), "DE:zone:20" => Some(20),
        "DK:urban" => Some(50), "DK:rural" => Some(80), "DK:motorway" => Some(130),
        "ES:urban" => Some(50), "ES:rural" => Some(90), "ES:trunk" => Some(100), "ES:motorway" => Some(120),
        "FI:urban" => Some(50), "FI:rural" => Some(80), "FI:motorway" => Some(120),
        "FR:urban" => Some(50), "FR:rural" => Some(80), "FR:trunk" => Some(110), "FR:motorway" => Some(130), "FR:zone30" => Some(30),
        "GB:nsl_single" => Some(97), "GB:nsl_dual" => Some(113), "GB:motorway" => Some(113),
        "UK:nsl_single" => Some(97), "UK:nsl_dual" => Some(113), "UK:motorway" => Some(113),
        "HU:urban" => Some(50), "HU:rural" => Some(90), "HU:trunk" => Some(110), "HU:motorway" => Some(130),
        "IE:urban" => Some(50), "IE:rural" => Some(80), "IE:national" => Some(100), "IE:motorway" => Some(120),
        "IT:urban" => Some(50), "IT:rural" => Some(90), "IT:trunk" => Some(110), "IT:motorway" => Some(130),
        "LU:urban" => Some(50), "LU:rural" => Some(90), "LU:motorway" => Some(130),
        "NL:urban" => Some(50), "NL:rural" => Some(80), "NL:trunk" => Some(100), "NL:motorway" => Some(100),
        "NO:urban" => Some(50), "NO:rural" => Some(80), "NO:motorway" => Some(110),
        "PL:urban" => Some(50), "PL:rural" => Some(90), "PL:expressway" => Some(120), "PL:motorway" => Some(140),
        "PT:urban" => Some(50), "PT:rural" => Some(90), "PT:trunk" => Some(100), "PT:motorway" => Some(120),
        "SE:urban" => Some(50), "SE:rural" => Some(70), "SE:motorway" => Some(110),
        "SK:urban" => Some(50), "SK:rural" => Some(90), "SK:motorway" => Some(130),
        "SI:urban" => Some(50), "SI:rural" => Some(90), "SI:trunk" => Some(110), "SI:motorway" => Some(130),
        "RO:urban" => Some(50), "RO:rural" => Some(90), "RO:trunk" => Some(100), "RO:motorway" => Some(130),
        "RU:urban" => Some(60), "RU:rural" => Some(90), "RU:motorway" => Some(110),
        "UA:urban" => Some(50), "UA:rural" => Some(90), "UA:motorway" => Some(130),
        "GR:urban" => Some(50), "GR:rural" => Some(90), "GR:motorway" => Some(130),
        "HR:urban" => Some(50), "HR:rural" => Some(90), "HR:motorway" => Some(130),
        _ => return None,
    };
    Some(v)
}

/// Parses one maxspeed value: "50", "50 km/h", "30 mph", "none", "walk", "DE:urban", "50;70" (the lowest).
pub fn parse(raw: Option<&str>) -> Option<SpeedLimit> {
    let v = raw?.trim();
    if v.is_empty() {
        return None;
    }
    if v.contains(';') {
        return v.split(';').filter_map(|p| parse(Some(p))).filter(|l| l.kmh.is_some()).min_by_key(|l| l.kmh.unwrap());
    }
    let lower = v.to_lowercase();
    match lower.as_str() {
        "none" | "unlimited" => return Some(SpeedLimit { kmh: None, sign_mph: false }),
        "walk" => return Some(SpeedLimit { kmh: Some(6), sign_mph: false }),
        "signals" | "variable" | "unknown" | "no" | "yes" => return None,
        _ => {}
    }
    let re = regex_lite::Regex::new(r"^(\d+(?:\.\d+)?)\s*(km/h|kmh|kph|mph|knots)?$").unwrap();
    if let Some(m) = re.captures(&lower) {
        let n: f64 = m[1].parse().ok()?;
        return Some(match m.get(2).map(|x| x.as_str()) {
            Some("mph") => SpeedLimit { kmh: Some((n * 1.609344).round() as i32), sign_mph: true },
            Some("knots") => SpeedLimit { kmh: Some((n * 1.852).round() as i32), sign_mph: false },
            _ => SpeedLimit { kmh: Some(n.round() as i32), sign_mph: false },
        });
    }
    let re = regex_lite::Regex::new(r"^(\d+)_mph$").unwrap();
    if let Some(m) = re.captures(&lower) {
        let n: f64 = m[1].parse().ok()?;
        return Some(SpeedLimit { kmh: Some((n * 1.609344).round() as i32), sign_mph: true });
    }
    if let Some(i) = v.find(':') {
        let key = format!("{}:{}", v[..i].to_uppercase(), v[i + 1..].to_lowercase());
        if let Some(kmh) = implicit(&key) {
            let mph = key.starts_with("GB:") || key.starts_with("UK:");
            return Some(SpeedLimit { kmh, sign_mph: mph });
        }
        let re = regex_lite::Regex::new(r"zone:?(\d+)").unwrap();
        if let Some(m) = re.captures(&lower) {
            return Some(SpeedLimit { kmh: m[1].parse().ok(), sign_mph: false });
        }
    }
    None
}

/// The limit for a way as BRouter describes it, using maxspeed:forward/backward for the direction of travel.
pub fn for_way(tags: &BTreeMap<String, String>) -> Option<SpeedLimit> {
    let reverse = tags.get("reversedirection").map(|s| s == "yes").unwrap_or(false);
    let directional = if reverse { tags.get("maxspeed:backward") } else { tags.get("maxspeed:forward") };
    parse(directional.map(|s| s.as_str()))
        .or_else(|| parse(tags.get("maxspeed").map(|s| s.as_str())))
        .or_else(|| parse(tags.get("zone:maxspeed").map(|s| s.as_str())))
        .or_else(|| parse(tags.get("source:maxspeed").filter(|s| s.contains(':')).map(|s| s.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits() {
        assert_eq!(parse(Some("50")).unwrap().kmh, Some(50));
        assert_eq!(parse(Some("30 mph")).unwrap().sign_value(), Some(30));
        assert_eq!(parse(Some("BE-VLG:rural")).unwrap().kmh, Some(70));
        assert_eq!(parse(Some("DE:motorway")).unwrap().kmh, None);
        assert_eq!(parse(Some("50;70")).unwrap().kmh, Some(50));
        assert_eq!(parse(Some("FR:zone30")).unwrap().kmh, Some(30));
        assert!(parse(Some("signals")).is_none());
    }
}
