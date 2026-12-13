//! Compares our reader with dumps made by the Java mapsforge-map-reader 0.25 (see
//! `MAPSFORGE_JAVA_DUMPS`, default `<scratchpad>/java/out`, files `<map>-<lang|->.txt` written by
//! `Dump.java`). Skips when the dumps or maps are missing.

mod common;

use std::fmt::Write;
use std::path::PathBuf;

use mapsforge::{MapFile, TileData};

fn dumps_dir() -> PathBuf {
    std::env::var_os("MAPSFORGE_JAVA_DUMPS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/claude-1000/s/844160031733/scratchpad/java/out"))
}

/// Java's `%.7f`: rounds the shortest decimal representation half-up (Rust rounds the exact
/// binary value, which differs on ties like 7.55834575).
fn f(d: f64) -> String {
    let s = format!("{}", d.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let mut digits: Vec<u8> = int.bytes().chain(frac.bytes().chain(std::iter::repeat(b'0')).take(8)).map(|b| b - b'0').collect();
    let round_up = digits.pop().unwrap() >= 5;
    if round_up {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, 1);
                break;
            }
            i -= 1;
            if digits[i] == 9 {
                digits[i] = 0;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let n = digits.len();
    let txt: String = digits.iter().map(|d| (b'0' + d) as char).collect();
    let sign = if d < 0.0 && txt.bytes().any(|b| b != b'0') { "-" } else { "" };
    format!("{sign}{}.{}", &txt[..n - 7], &txt[n - 7..])
}

fn tags(t: &[mapsforge::Tag]) -> String {
    let mut s = String::new();
    for g in t {
        let _ = write!(s, "{}={};", g.key, g.value);
    }
    s.replace('\n', "\\n").replace('\r', "\\r")
}

fn dump(out: &mut String, z: u8, x: u32, y: u32, sel: &str, r: std::io::Result<TileData>) {
    match r {
        Err(_) => {
            let _ = writeln!(out, "TILE {z} {x} {y} {sel} null");
        }
        Ok(r) => {
            let _ = writeln!(out, "TILE {z} {x} {y} {sel} {} {}", r.pois.len(), r.ways.len());
            for p in &r.pois {
                let _ = writeln!(out, "P {} {} {} {}", p.layer, f(p.lat), f(p.lon), tags(&p.tags));
            }
            for w in &r.ways {
                let mut s = format!("W {} ", w.layer);
                match w.label_position {
                    None => s.push('-'),
                    Some((a, b)) => {
                        let _ = write!(s, "{},{}", f(a), f(b));
                    }
                }
                let _ = write!(s, " {}", tags(&w.tags));
                for ring in &w.rings {
                    s.push_str(" |");
                    for &(a, b) in ring {
                        let _ = write!(s, " {},{}", f(a), f(b));
                    }
                }
                let _ = writeln!(out, "{s}");
            }
        }
    }
}

fn compare(map: &str, lang: &str) {
    compare_file(map, lang, &format!("{map}-{lang}.txt"));
}

fn compare_file(map: &str, lang: &str, file: &str) {
    let Some(path) = common::map_path(&format!("{map}.map")) else { return };
    let dump_file = dumps_dir().join(file);
    let Ok(java) = std::fs::read_to_string(&dump_file) else {
        eprintln!("skipping: {} not found", dump_file.display());
        return;
    };
    let m = MapFile::open(&path, if lang == "-" { None } else { Some(lang) }).unwrap();
    let mut ours = String::new();
    let mut tiles = 0;
    for line in java.lines().filter(|l| l.starts_with("TILE ")) {
        let p: Vec<&str> = line.split(' ').collect();
        let (z, x, y) = (p[1].parse::<u8>().unwrap(), p[2].parse::<u32>().unwrap(), p[3].parse::<u32>().unwrap());
        let r = match p[4] {
            "all" => m.read_tile(x, y, z),
            "named" => m.read_named_items(x, y, z),
            _ => m.read_poi_data(x, y, z),
        };
        dump(&mut ours, z, x, y, p[4], r);
        tiles += 1;
    }
    let jl: Vec<&str> = java.lines().collect();
    let ol: Vec<&str> = ours.lines().collect();
    let mut diffs = 0;
    for (i, (a, b)) in jl.iter().zip(ol.iter()).enumerate() {
        if a != b {
            if diffs < 5 {
                eprintln!("line {}:\n java: {a}\n ours: {b}", i + 1);
            }
            diffs += 1;
        }
    }
    eprintln!("{file}: {tiles} tile queries, {} java lines, {} ours, {diffs} differing", jl.len(), ol.len());
    assert_eq!(jl.len(), ol.len(), "line count differs");
    assert_eq!(diffs, 0);
}

#[test]
fn java_monaco_default() {
    compare("monaco", "-");
}
#[test]
fn java_monaco_en() {
    compare("monaco", "en");
}
#[test]
fn java_monaco_de() {
    compare("monaco", "de");
}
#[test]
fn java_liechtenstein_default() {
    compare("liechtenstein", "-");
}
#[test]
fn java_liechtenstein_en() {
    compare("liechtenstein", "en");
}
#[test]
fn java_liechtenstein_de() {
    compare("liechtenstein", "de");
}

/// Whole-bbox grids (`Dump map - grid <zoom> <step>`), selector "all".
#[test]
fn java_grids() {
    for (map, z) in [
        ("liechtenstein", 7),
        ("liechtenstein", 11),
        ("liechtenstein", 13),
        ("liechtenstein", 14),
        ("liechtenstein", 16),
        ("liechtenstein", 19),
        ("monaco", 15),
        ("monaco", 17),
    ] {
        compare_file(map, "-", &format!("{map}-grid{z}.txt"));
    }
}
