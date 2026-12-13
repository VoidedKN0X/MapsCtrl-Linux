// SPDX-License-Identifier: GPL-3.0-only
//! The common forms of OpenStreetMap's opening_hours tag, read offline (OpeningHours.kt). Anything it can't
//! read (months, dates, week numbers, sunrise, open ends, comments, fallbacks) gives None.

struct Rule {
    days: Option<Vec<u32>>,
    spans: Option<Vec<(u32, u32)>>,
    additive: bool,
    holiday_only: bool,
}

const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// True when open at `minute` (of the day) on `weekday` (0 = Monday), false when closed, None when unreadable.
pub fn is_open(spec: Option<&str>, weekday: u32, minute: u32) -> Option<bool> {
    let text = spec?.trim();
    if text.is_empty() {
        return None;
    }
    if text == "24/7" {
        return Some(true);
    }
    if text.contains("||") || text.contains('"') {
        return None;
    }
    let additional = regex_lite::Regex::new(r",\s*((?:Mo|Tu|We|Th|Fr|Sa|Su|PH|SH)\b)").unwrap();
    let mut rules = vec![];
    for part in text.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        // Split at ", <day>" when it follows a digit, "off" or "closed".
        let mut pieces = vec![];
        let mut last = 0;
        for m in additional.find_iter(part) {
            let before = &part[..m.start()];
            if before.ends_with(|c: char| c.is_ascii_digit()) || before.ends_with("off") || before.ends_with("closed") {
                pieces.push(&part[last..m.start()]);
                let day_start = m.start() + m.as_str().find(|c: char| c.is_ascii_alphabetic()).unwrap_or(0);
                last = day_start;
            }
        }
        pieces.push(&part[last..]);
        for (i, r) in pieces.iter().enumerate() {
            rules.push(parse(r.trim(), i > 0)?);
        }
    }
    if rules.is_empty() {
        return None;
    }
    let yesterday = (weekday + 6) % 7;
    if spans_for(&rules, weekday).iter().any(|&(a, b)| minute >= a && minute < b) {
        return Some(true);
    }
    if spans_for(&rules, yesterday).iter().any(|&(a, b)| b > 1440 && minute + 1440 >= a && minute + 1440 < b) {
        return Some(true);
    }
    Some(false)
}

fn spans_for(rules: &[Rule], day: u32) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = vec![];
    for r in rules {
        if r.holiday_only {
            continue;
        }
        if let Some(d) = &r.days {
            if !d.contains(&day) {
                continue;
            }
        }
        let spans = r.spans.clone().unwrap_or_else(|| vec![(0, 1440)]);
        if r.additive { out.extend(spans) } else { out = spans }
    }
    out
}

fn parse(rule: &str, additive: bool) -> Option<Rule> {
    let rule = regex_lite::Regex::new(r",\s+(\d)").unwrap().replace_all(rule, ",$1").to_string();
    let tokens: Vec<&str> = rule.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let (mut i, mut days, mut holiday_only) = (0, None, false);
    if looks_like_days(tokens[0]) {
        let (d, hol) = parse_days(tokens[0])?;
        holiday_only = d.is_empty() && hol;
        days = Some(d);
        i = 1;
    }
    let rest = &tokens[i..];
    let spans = match rest {
        [] => {
            days.as_ref()?;
            None
        }
        ["off"] | ["closed"] => Some(vec![]),
        ["open"] => None,
        [t] => Some(times(t)?),
        _ => return None,
    };
    Some(Rule { days, spans, additive, holiday_only })
}

fn looks_like_days(t: &str) -> bool {
    t.split([',', '-']).all(|x| DAYS.contains(&x) || x == "PH" || x == "SH")
}

fn parse_days(t: &str) -> Option<(Vec<u32>, bool)> {
    let mut out = vec![];
    let mut hol = false;
    for item in t.split(',') {
        if item == "PH" || item == "SH" {
            hol = true;
            continue;
        }
        let ends: Vec<&str> = item.split('-').collect();
        let idx = |s: &str| DAYS.iter().position(|d| *d == s).map(|p| p as u32);
        match ends.len() {
            1 => out.push(idx(ends[0])?),
            2 => {
                let (a, b) = (idx(ends[0])?, idx(ends[1])?);
                let mut d = a;
                loop {
                    out.push(d);
                    if d == b {
                        break;
                    }
                    d = (d + 1) % 7;
                }
            }
            _ => return None,
        }
    }
    Some((out, hol))
}

fn times(t: &str) -> Option<Vec<(u32, u32)>> {
    let re = regex_lite::Regex::new(r"^(\d{1,2}):(\d{2})-(\d{1,2}):(\d{2})$").unwrap();
    t.split(',')
        .map(|span| {
            let m = re.captures(span)?;
            let (h1, m1, h2, m2): (u32, u32, u32, u32) = (m[1].parse().ok()?, m[2].parse().ok()?, m[3].parse().ok()?, m[4].parse().ok()?);
            let start = h1 * 60 + m1;
            let mut end = h2 * 60 + m2;
            if start >= 1440 || m1 > 59 || m2 > 59 || end > 48 * 60 {
                return None;
            }
            if end <= start {
                end += 1440;
            }
            Some((start, end))
        })
        .collect()
}

/// Now, in the phone's time zone: (weekday 0 = Monday, minute of the day).
pub fn now() -> (u32, u32) {
    let d = gtk::glib::DateTime::now_local().unwrap();
    ((d.day_of_week() - 1) as u32, (d.hour() * 60 + d.minute()) as u32)
}

pub fn is_open_now(spec: Option<&str>) -> Option<bool> {
    let (d, m) = now();
    is_open(spec, d, m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hours() {
        assert_eq!(is_open(Some("24/7"), 0, 0), Some(true));
        assert_eq!(is_open(Some("Mo-Fr 08:00-12:00,13:30-18:00"), 0, 9 * 60), Some(true));
        assert_eq!(is_open(Some("Mo-Fr 08:00-12:00,13:30-18:00"), 0, 12 * 60 + 30), Some(false));
        assert_eq!(is_open(Some("Mo-Fr 08:00-18:00; Sa off"), 5, 10 * 60), Some(false));
        assert_eq!(is_open(Some("Fr 18:00-02:00"), 5, 60), Some(true));
        assert_eq!(is_open(Some("Mo-Fr 08:00-12:00, Sa 10:00-12:00"), 5, 11 * 60), Some(true));
        assert_eq!(is_open(Some("Jan-Mar 08:00-12:00"), 0, 9 * 60), None);
        assert_eq!(is_open(Some("Mo-Fr 08:00-18:00; PH off"), 1, 9 * 60), Some(true));
    }
}
