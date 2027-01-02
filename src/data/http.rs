// SPDX-License-Identifier: GPL-3.0-only
//! The only network code (Http.kt): plain HTTPS GETs for downloads you start, transit routes you ask for,
//! and the optional ntfy POST. No cookies, no tracking headers; the User-Agent names only the app.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use futures_util::StreamExt;

pub fn user_agent() -> String {
    format!("MapsCtrl/{}", env!("CARGO_PKG_VERSION"))
}

fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            // (No Referer: after a redirect it would give the full address here to the other server.)
            .referer(false)
            .user_agent(user_agent())
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(30))
            // Always https; only a test build pointed at a stand-in server on this device may use http.
            .https_only(crate::hook!("MAPSCTRL_MAPS_BASE").is_err())
            .build()
            .expect("http client")
    })
}

/// An HTTP error status.
#[derive(Debug)]
pub struct StatusError(pub u16);
impl std::fmt::Display for StatusError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}", self.0)
    }
}
impl std::error::Error for StatusError {}

pub async fn get_text(url: &str) -> Result<String> {
    let r = client().get(url).send().await?;
    if !r.status().is_success() {
        return Err(StatusError(r.status().as_u16()).into());
    }
    Ok(r.text().await?)
}

/// A GET for an API answer (Transitous): JSON only, the given User-Agent, at most `max` bytes, within `deadline`.
pub async fn get_json_capped(url: &str, ua: &str, max: usize, deadline: Duration) -> Result<String> {
    let start = Instant::now();
    let c = reqwest::Client::builder().referer(false).user_agent(ua).connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(20)).redirect(reqwest::redirect::Policy::none()).https_only(true).build()?;
    let r = c.get(url).header("Accept", "application/json").send().await?;
    if !r.status().is_success() {
        return Err(StatusError(r.status().as_u16()).into());
    }
    if r.content_length().is_some_and(|l| l as usize > max) {
        bail!("Response too large");
    }
    let mut out = vec![];
    let mut s = r.bytes_stream();
    while let Some(chunk) = s.next().await {
        if start.elapsed() > deadline {
            bail!("Timed out");
        }
        let chunk = chunk?;
        if out.len() + chunk.len() > max {
            bail!("Response too large");
        }
        out.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// A HEAD request: the status and the size (-1 when unknown).
pub async fn head(url: &str) -> Result<(u16, i64)> {
    let r = client().head(url).send().await?;
    let len = r.headers().get(reqwest::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok()).unwrap_or(-1);
    Ok((r.status().as_u16(), len))
}

pub fn part_file(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part", dest.display()))
}
fn version_file(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.part.v", dest.display()))
}
pub fn discard_partial(dest: &Path) {
    let _ = std::fs::remove_file(part_file(dest));
    let _ = std::fs::remove_file(version_file(dest));
}
pub fn is_partial(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    n.ends_with(".part") || n.ends_with(".part.v")
}

/// What to send as If-Range later: a strong ETag, else Last-Modified.
pub fn validator(etag: Option<&str>, last_modified: Option<&str>) -> Option<String> {
    if let Some(e) = etag.map(str::trim).filter(|e| !e.is_empty() && !e.starts_with("W/") && e.len() <= 200 && e.bytes().all(|c| (0x21..=0x7e).contains(&c))) {
        return Some(e.to_string());
    }
    last_modified.map(str::trim).filter(|m| !m.is_empty() && m.len() <= 100 && m.bytes().all(|c| (0x20..=0x7e).contains(&c))).map(str::to_string)
}

/// A 206 answer's Content-Range starts where the partial file ends.
pub fn range_starts_at(content_range: Option<&str>, have: u64) -> bool {
    let Some(cr) = content_range else { return false };
    let re = regex_lite::Regex::new(r"^\s*bytes\s+(\d+)-\d+/(\d+|\*)\s*$").unwrap();
    re.captures(cr).and_then(|m| m[1].parse::<u64>().ok()) == Some(have)
}


/// Downloads `url` to `dest` through "<dest>.part", continuing a partial file only when the server's
/// version is the same (If-Range). `progress` gets (bytes so far, total or -1).
pub async fn download(url: &str, dest: &Path, cancel: &AtomicBool, progress: &(dyn Fn(u64, i64) + Send + Sync)) -> Result<()> {
    download_inner(url, dest, cancel, progress, false).await
}

async fn download_inner(url: &str, dest: &Path, cancel: &AtomicBool, progress: &(dyn Fn(u64, i64) + Send + Sync), retried: bool) -> Result<()> {
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d)?;
    }
    let part = part_file(dest);
    let meta = version_file(dest);
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let v = if have > 0 { std::fs::read_to_string(&meta).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) } else { None };
    if have > 0 && v.is_none() {
        let _ = std::fs::remove_file(&part);
        have = 0;
    }
    let mut req = client().get(url);
    if let (true, Some(v)) = (have > 0, &v) {
        req = req.header("Range", format!("bytes={have}-")).header("If-Range", v.as_str());
    }
    let r = req.send().await?;
    let code = r.status().as_u16();
    let cr = r.headers().get("content-range").and_then(|v| v.to_str().ok()).map(str::to_string);
    if code == 416 || (code == 206 && !range_starts_at(cr.as_deref(), have)) {
        discard_partial(dest);
        if retried {
            bail!("HTTP {code}");
        }
        return Box::pin(download_inner(url, dest, cancel, progress, true)).await;
    }
    if !(200..300).contains(&code) {
        return Err(StatusError(code).into());
    }
    if code != 206 {
        have = 0;
        let h = r.headers();
        match validator(h.get("etag").and_then(|v| v.to_str().ok()), h.get("last-modified").and_then(|v| v.to_str().ok())) {
            Some(v) => std::fs::write(&meta, v)?,
            None => {
                let _ = std::fs::remove_file(&meta);
            }
        }
    }
    let total = r.content_length().map(|l| (l + have) as i64).unwrap_or(-1);
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&part)?;
    file.set_len(have)?;
    use std::io::Seek;
    file.seek(std::io::SeekFrom::Start(have))?;
    let mut file = std::io::BufWriter::with_capacity(256 * 1024, file);
    let mut done = have;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut s = r.bytes_stream();
    while let Some(chunk) = s.next().await {
        if cancel.load(Ordering::Relaxed) {
            return Err(anyhow!(CancelledError));
        }
        let chunk = chunk?;
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        if last.elapsed() > Duration::from_millis(150) {
            progress(done, total);
            last = Instant::now();
        }
    }
    file.flush()?;
    drop(file);
    if total > 0 && done as i64 != total {
        bail!("Incomplete download");
    }
    progress(done, total);
    let _ = std::fs::remove_file(dest);
    std::fs::rename(&part, dest)?;
    let _ = std::fs::remove_file(&meta);
    Ok(())
}

#[derive(Debug)]
pub struct CancelledError;
impl std::fmt::Display for CancelledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cancelled")
    }
}
impl std::error::Error for CancelledError {}

pub fn is_cancelled(e: &anyhow::Error) -> bool {
    e.downcast_ref::<CancelledError>().is_some()
}

/// POSTs a short text message (ntfy). Returns the status.
pub async fn post_text(url: &str, body: &str, headers: &[(&str, &str)]) -> Result<u16> {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    let c = C.get_or_init(|| poster().https_only(true).build().expect("http client"));
    post_with(c, url, body, headers).await
}

/// For messages: a 301, 302 or 303 would turn the message into a plain read of another page, which then counts as
/// sent. Those are the answer themselves; only 307 and 308
/// send the message on, and only within the same server: where you are and when you arrive is for nobody else.
fn poster() -> reqwest::ClientBuilder {
    reqwest::Client::builder().referer(false).user_agent(user_agent()).connect_timeout(Duration::from_secs(20)).read_timeout(Duration::from_secs(30)).redirect(reqwest::redirect::Policy::custom(|a| {
        let same = a.previous().first().is_some_and(|first| first.origin() == a.url().origin());
        if !same || a.previous().len() > 5 || !matches!(a.status().as_u16(), 307 | 308) { a.stop() } else { a.follow() }
    }))
}

async fn post_with(client: &reqwest::Client, url: &str, body: &str, headers: &[(&str, &str)]) -> Result<u16> {
    let mut r = client.post(url).header("Content-Type", "text/plain; charset=utf-8").body(body.to_string());
    for (k, v) in headers {
        r = r.header(*k, *v);
    }
    Ok(r.send().await?.status().as_u16())
}

/// A short error text for the screen.
pub fn describe(e: &anyhow::Error) -> String {
    if let Some(s) = e.downcast_ref::<StatusError>() {
        return s.to_string();
    }
    if let Some(r) = e.downcast_ref::<reqwest::Error>() {
        if r.is_timeout() {
            return crate::i18n::t("The server didn't answer").into();
        }
        if r.is_connect() {
            return crate::i18n::t("no connection").into();
        }
    }
    let s = crate::plain::cause(&format!("{e:#}"));
    s.chars().take(120).collect()
}

#[cfg(test)]
#[tokio::test]
async fn a_message_sent_on_as_a_read_isnt_sent() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let port = l.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let s2 = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = l.accept().await {
            let mut b = vec![0; 4096];
            let n = c.read(&mut b).await.unwrap_or(0);
            let line = String::from_utf8_lossy(&b[..n]).lines().next().unwrap_or("").to_string();
            let code = line.split('/').nth(1).and_then(|x| x.split(' ').next()).unwrap_or("").to_string();
            // (The same listener under another name counts as another server.)
            let to = if line.contains("/away") { format!("http://localhost:{port}/there") } else { "/there".into() };
            s2.lock().unwrap().push(line);
            let a = if code == "there" { "HTTP/1.1 200 OK\r\n".into() } else { format!("HTTP/1.1 {code} Moved\r\nLocation: {to}\r\n") };
            let _ = c.write_all(format!("{a}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
        }
    });
    let c = poster().no_proxy().build().unwrap();
    for code in [301, 302, 303] {
        assert_eq!(post_with(&c, &format!("{base}/{code}"), "x", &[]).await.unwrap(), code);
    }
    assert_eq!(post_with(&c, &format!("{base}/308"), "x", &[]).await.unwrap(), 200);
    for code in [307, 308] {
        assert_eq!(post_with(&c, &format!("{base}/{code}/away"), "x", &[]).await.unwrap(), code);
    }
    let seen = seen.lock().unwrap();
    assert!(seen.iter().all(|l| l.starts_with("POST")), "{seen:?}");
    assert_eq!(seen.len(), 7);
}
