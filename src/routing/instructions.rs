// SPDX-License-Identifier: GPL-3.0-only
//! Turn instructions in words, for the next-turn card and the voice (Instructions.kt, ResourceWords.kt).

use crate::i18n::{f, t};
use crate::routing::{street_names, TurnHint, TurnKind, Units};

/// The action in lower case, as in the middle of a sentence: "turn left", "take the 2nd exit".
pub fn action(kind: TurnKind, exit: i32) -> String {
    use TurnKind::*;
    match kind {
        Straight => t("continue straight").into(),
        Left => t("turn left").into(),
        SlightLeft => t("bear left").into(),
        SharpLeft => t("turn sharp left").into(),
        Right => t("turn right").into(),
        SlightRight => t("bear right").into(),
        SharpRight => t("turn sharp right").into(),
        KeepLeft => t("keep left").into(),
        KeepRight => t("keep right").into(),
        UTurnLeft | UTurnRight | UTurn => t("make a U-turn").into(),
        OffRoute => t("return to the route").into(),
        Roundabout | RoundaboutLeft => {
            if exit > 0 {
                match exit {
                    1 => t("take the first exit at the roundabout").into(),
                    2 => t("take the second exit at the roundabout").into(),
                    3 => t("take the third exit at the roundabout").into(),
                    4 => t("take the fourth exit at the roundabout").into(),
                    5 => t("take the fifth exit at the roundabout").into(),
                    6 => t("take the sixth exit at the roundabout").into(),
                    n => f("take exit {n} at the roundabout", &[("n", &n)]),
                }
            } else {
                t("enter the roundabout").into()
            }
        }
        Beeline => t("head straight to the destination").into(),
        ExitLeft => t("take the exit on the left").into(),
        ExitRight => t("take the exit on the right").into(),
        Arrive => t("you have arrived").into(),
    }
}

/// The action with the street you turn onto.
pub fn action_onto(kind: TurnKind, exit: i32, street: &str) -> String {
    match kind {
        TurnKind::Roundabout | TurnKind::RoundaboutLeft => {
            if exit > 0 {
                let tmpl = match exit {
                    1 => Some(t("take the 1st exit onto {street}")),
                    2 => Some(t("take the 2nd exit onto {street}")),
                    3 => Some(t("take the 3rd exit onto {street}")),
                    4 => Some(t("take the 4th exit onto {street}")),
                    5 => Some(t("take the 5th exit onto {street}")),
                    6 => Some(t("take the 6th exit onto {street}")),
                    _ => None,
                };
                match tmpl {
                    Some(s) => s.replace("{street}", street),
                    None => f("take exit {n} onto {street}", &[("n", &exit), ("street", &street)]),
                }
            } else {
                f("enter the roundabout towards {street}", &[("street", &street)])
            }
        }
        _ => f("{action} onto {street}", &[("action", &action(kind, exit)), ("street", &street)]),
    }
}

pub fn meters(n: i64) -> String {
    f("{n} m", &[("n", &n)])
}
pub fn kilometers(n: &str) -> String {
    f("{n} km", &[("n", &n)])
}
pub fn feet(n: i64) -> String {
    f("{n} ft", &[("n", &n)])
}
pub fn miles(n: &str) -> String {
    f("{n} mi", &[("n", &n)])
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The action, with the street when it's known.
pub fn phrase(hint: &TurnHint) -> String {
    match hint.street.as_deref().filter(|s| !s.trim().is_empty() && street_names::wants_street(hint.kind)) {
        Some(street) => action_onto(hint.kind, hint.exit, street),
        None => action(hint.kind, hint.exit),
    }
}

/// "Turn left onto Rue Grimaldi" for the next-turn card.
pub fn title(hint: &TurnHint) -> String {
    capitalize(&phrase(hint))
}

/// What the voice says `distance` before a turn; `next` follows within 150 m: "…, then keep right".
pub fn spoken(hint: &TurnHint, distance: f64, units: Units, next: Option<&TurnHint>, next_gap: f64) -> String {
    let act = phrase(hint);
    let first = if distance < 40.0 { capitalize(&act) } else { f("In {distance}, {action}", &[("distance", &voice_distance(distance, units)), ("action", &act)]) };
    if let Some(n) = next {
        if next_gap < 150.0 && n.kind != TurnKind::Straight {
            return format!("{first}, {}", f("then {action}", &[("action", &action(n.kind, n.exit))]));
        }
    }
    first
}

fn round(v: f64) -> i64 {
    v.round() as i64
}

fn one_decimal(v: f64) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r % 1.0 == 0.0 { format!("{}", r as i64) } else { crate::fmt::decimal(r, 1) }
}

/// A distance rounded the way it's spoken.
pub fn voice_distance(m: f64, units: Units) -> String {
    match units {
        Units::Metric => {
            if m < 100.0 {
                meters((round(m / 10.0) * 10).max(10))
            } else if m < 1000.0 {
                meters((round(m / 50.0) * 50).clamp(100, 950))
            } else {
                kilometers(&one_decimal(m / 1000.0))
            }
        }
        Units::Imperial => {
            let ft = m * 3.28084;
            if ft < 1000.0 { feet((round(ft / 50.0) * 50).max(50)) } else { miles(&one_decimal(m / 1609.344)) }
        }
    }
}

/// A distance for the screen: "350 m", "1.2 km", "12 km", "800 ft", "3.4 mi".
pub fn display_distance(m: f64, units: Units) -> String {
    match units {
        Units::Metric => {
            if m < 1000.0 {
                meters(round(m / 10.0) * 10)
            } else if m < 10_000.0 {
                kilometers(&one_decimal(m / 1000.0))
            } else {
                kilometers(&round(m / 1000.0).to_string())
            }
        }
        Units::Imperial => {
            let mi = m / 1609.344;
            if mi < 0.19 {
                feet(round(m * 3.28084 / 10.0) * 10)
            } else if mi < 10.0 {
                miles(&one_decimal(mi))
            } else {
                miles(&round(mi).to_string())
            }
        }
    }
}
