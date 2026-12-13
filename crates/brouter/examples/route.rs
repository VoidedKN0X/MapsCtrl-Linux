//! Command line test driver: `route <profile.brf> <segmentDir> <lon,lat|lon,lat...> <altIdx> [key=value ...]`
//! prints the route as FormatJson-style GeoJSON (or `ERROR: ...`).
use std::sync::{Arc, atomic::AtomicBool};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("usage: route <profile.brf> <segmentDir> <lon,lat|lon,lat...> <altIdx> [key=value ...]");
        std::process::exit(2);
    }
    let waypoints = a[3]
        .split('|')
        .map(|p| {
            let mut it = p.split(',').map(|x| x.parse::<f64>().unwrap());
            let lon = it.next().unwrap();
            let lat = it.next().unwrap();
            (lat, lon)
        })
        .collect();
    let profile_params = a[5..]
        .iter()
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect();
    let req = brouter::RouteRequest {
        waypoints,
        profile: a[1].clone().into(),
        segment_dir: a[2].clone().into(),
        profile_params,
        alternative_idx: a[4].parse().unwrap(),
        timeout: std::time::Duration::from_secs(120),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let t0 = std::time::Instant::now();
    let r = brouter::route(&req);
    eprintln!("time_ms={}", t0.elapsed().as_millis());
    if let Ok(st) = std::fs::read_to_string("/proc/self/status") {
        for l in st.lines().filter(|l| l.starts_with("VmHWM")) {
            eprintln!("{}", l.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    match r {
        Ok(t) => print!("{}", brouter::to_geojson(&t)),
        Err(e) => println!("ERROR: {e:?}"),
    }
}
