// SPDX-License-Identifier: GPL-3.0-only
//! Directory listings of download.mapsforge.org (Apache tables) and brouter.de (nginx <pre>), DirectoryIndex.kt.

#[derive(Clone, Debug)]
pub struct IndexEntry {
    pub name: String,
    pub is_dir: bool,
    pub bytes: Option<u64>,
    pub modified: Option<String>,
}

pub fn parse(html: &str) -> Vec<IndexEntry> {
    let lower = html.to_lowercase();
    let rows: Vec<(String, String, String)> = if lower.contains("<pre>") && !lower.contains("<table") {
        let re = regex_lite::Regex::new(r#"(?i)<a href="([^"]+)">[^<]*</a>[ \t]+(\S+[ \t]+\S+)[ \t]+(\S+)"#).unwrap();
        re.captures_iter(html).map(|c| (c[1].to_string(), c[2].to_string(), c[3].to_string())).collect()
    } else {
        let re = regex_lite::Regex::new(r#"(?i)<tr>.*?<a href="([^"]+)">[^<]*</a>\s*</td>\s*<td[^>]*>([^<]*)</td>\s*<td[^>]*>([^<]*)</td>"#).unwrap();
        re.captures_iter(html).map(|c| (c[1].to_string(), c[2].to_string(), c[3].to_string())).collect()
    };
    rows.into_iter().filter_map(|(h, d, s)| entry(&h, &d, &s)).collect()
}

fn entry(raw: &str, date: &str, size: &str) -> Option<IndexEntry> {
    let href = raw.replace("&amp;", "&");
    if href.starts_with('?') || href.starts_with('/') || href.starts_with("..") || href.contains("://") || href.contains("..") {
        return None;
    }
    let is_dir = href.ends_with('/');
    let name = crate::geo::percent_decode(href.trim_end_matches('/'), false);
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let date = date.trim();
    Some(IndexEntry { name, is_dir, bytes: if is_dir { None } else { parse_size(size.trim()) }, modified: (!date.is_empty()).then(|| date.to_string()) })
}

/// "43M" -> 43 MiB, "776K", "1.9G", "12241667" -> exact, "-" -> None.
pub fn parse_size(s: &str) -> Option<u64> {
    if s.is_empty() || s == "-" {
        return None;
    }
    if let Ok(n) = s.parse::<u64>() {
        return Some(n);
    }
    let re = regex_lite::Regex::new(r"(?i)^([0-9]+(?:\.[0-9]+)?)\s*([KMGT])B?$").unwrap();
    let m = re.captures(s)?;
    let n: f64 = m[1].parse().ok()?;
    let mult = match m[2].to_uppercase().as_str() {
        "K" => 1024.0,
        "M" => 1024.0 * 1024.0,
        "G" => 1024.0 * 1024.0 * 1024.0,
        _ => 1024.0f64.powi(4),
    };
    Some((n * mult) as u64)
}

/// "czech-republic" -> "Czech Republic", "ireland-and-northern-ireland" -> "Ireland and Northern Ireland".
pub fn display_name(file: &str) -> String {
    let base = match file.rfind('.') {
        Some(i) if i > 0 => &file[..i],
        _ => file,
    };
    const SMALL: [&str; 13] = ["and", "of", "the", "de", "la", "del", "da", "do", "das", "dos", "di", "du", "y"];
    base.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .enumerate()
        .map(|(i, w)| {
            if i > 0 && SMALL.contains(&w) {
                w.to_string()
            } else {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listing() {
        let apache = r#"<table><tr><td valign="top"><img src="/icons/folder.gif"></td><td><a href="europe/">europe/</a></td><td align="right">2026-08-21 15:48  </td><td align="right">  - </td></tr>
<tr><td><img></td><td><a href="monaco.map">monaco.map</a></td><td align="right">2026-08-21 15:48  </td><td align="right">776K</td></tr></table>"#;
        let e = parse(apache);
        assert_eq!(e.len(), 2);
        assert!(e[0].is_dir && e[0].name == "europe");
        assert_eq!(e[1].bytes, Some(776 * 1024));
        let nginx = "<pre><a href=\"../\">../</a>\n<a href=\"E5_N45.rd5\">E5_N45.rd5</a>     12-Nov-2026 03:14    12241667\n</pre>";
        let e = parse(nginx);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].bytes, Some(12241667));
        assert_eq!(display_name("ireland-and-northern-ireland"), "Ireland and Northern Ireland");
    }
}
