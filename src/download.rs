//! HTTP-Abruf, Quellenaufloesung und Download (MP4 per Streaming, HLS per ffmpeg).
//! Portiert den vorderen Teil von voe_dl/downloader.py.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd;
}
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderValue};
use reqwest::Url;
use serde::Serialize;

use crate::extract::{self, Source};

const USER_AGENTS: [&str; 5] = [
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.2 Safari/605.1.15",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
];

fn pick_ua() -> &'static str {
    let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().subsec_nanos() as usize;
    USER_AGENTS[n % USER_AGENTS.len()]
}

fn headers_for(url: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert("User-Agent", HeaderValue::from_static(pick_ua()));
    h.insert("Accept", HeaderValue::from_static(
        "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8"));
    h.insert("Accept-Language", HeaderValue::from_static("en-US,en;q=0.9"));
    h.insert("Upgrade-Insecure-Requests", HeaderValue::from_static("1"));
    if let Ok(u) = Url::parse(url) {
        if let Some(host) = u.host_str() {
            let referer = format!("{}://{}/", u.scheme(), host);
            if let Ok(v) = HeaderValue::from_str(&referer) {
                h.insert("Referer", v);
            }
        }
    }
    h
}

pub fn join_url(base: &str, rel: &str) -> String {
    match Url::parse(base).and_then(|b| b.join(rel)) {
        Ok(u) => u.to_string(),
        Err(_) => rel.to_string(),
    }
}

pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "\\/*?:\"<>|".contains(c) { '_' } else { c })
        .collect();
    cleaned.trim_matches(|c| c == ' ' || c == '.').to_string()
}

fn client() -> Client {
    Client::builder()
        .gzip(true)
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .expect("HTTP-Client")
}

static RE_VOE_ID: Lazy<Regex> = Lazy::new(|| Regex::new(r"^/(?:e/)?[a-z0-9]{12}/[^/]+/?$").unwrap());
static REDIRECT_PATTERNS: [&str; 6] = [
    "window.location.href = '", "window.location = '", "location.href = '",
    "window.location.replace('", "window.location.assign('", "window.location.href=\"",
];

/// Laedt eine Seite und loest rekursiv die VOE-Quelle auf.
/// Gibt (Quelle, optionaler Titel) zurueck.
fn resolve(cl: &Client, url: &str, depth: u32) -> Result<(Source, Option<String>, HeaderMap), String> {
    if depth > 5 {
        return Err("Zu viele Weiterleitungen".into());
    }
    let headers = headers_for(url);
    let resp = cl.get(url).headers(headers.clone()).send().map_err(|e| format!("Abruf: {e}"))?;
    let status = resp.status();

    // 404 bei voe.sx mit Dateinamen -> mit der kurzen ID erneut
    if status.as_u16() == 404 {
        if let Ok(u) = Url::parse(url) {
            let is_voe = matches!(u.host_str(), Some("voe.sx") | Some("www.voe.sx"));
            if is_voe {
                if let Some(cap) = RE_VOE_ID.captures(u.path()) {
                    let _ = cap;
                    // kurze ID: erster Pfadabschnitt (ggf. mit e/)
                    let mut short = u.clone();
                    let segs: Vec<&str> = u.path().trim_matches('/').split('/').collect();
                    let new_path = if segs.first() == Some(&"e") && segs.len() >= 2 {
                        format!("/e/{}", segs[1])
                    } else {
                        format!("/{}", segs[0])
                    };
                    short.set_path(&new_path);
                    short.set_fragment(None);
                    return resolve(cl, short.as_str(), depth + 1);
                }
            }
        }
    }
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }

    let html = resp.text().map_err(|e| format!("Text: {e}"))?;

    // JS-Weiterleitung (window.location = '...')
    for pat in REDIRECT_PATTERNS {
        if let Some(i0) = html.find(pat) {
            let after = &html[i0 + pat.len()..];
            let quote = if pat.ends_with('\'') { '\'' } else { '"' };
            if let Some(i1) = after.find(quote) {
                let target = join_url(url, after[..i1].trim());
                return resolve(cl, &target, depth + 1);
            }
        }
    }

    let name = extract::extract_name(&html);

    if let Some(src) = extract::find_sources(&html) {
        return Ok((src, name, headers));
    }

    // iframe-Fallback: eine Ebene tiefer
    if let Some(iframe) = extract::find_iframe_url(&html, url) {
        return resolve(cl, &iframe, depth + 1);
    }

    Err("Keine Quelle in der Seite gefunden (Seitenstruktur evtl. geaendert)".into())
}

// ---------------------------------------------------------------------------
// Job-Verwaltung
// ---------------------------------------------------------------------------
#[derive(Clone, Serialize)]
pub struct Job {
    pub id: u64,
    pub title: String,
    pub status: String,   // wartet | laeuft | fertig | fehler | abgebrochen
    pub progress: f64,    // 0.0 - 1.0 (bei HLS evtl. 0)
    pub speed: String,    // z. B. "2.4 MB/s"
    pub eta: String,      // z. B. "5:30"
    pub error: String,
    #[serde(skip)]
    pub path: Option<String>,
    pub url: String,
    #[serde(skip)]
    pub retries: u32,
}

pub struct Manager {
    pub jobs: Vec<Job>,
    pub stops: HashMap<u64, Arc<AtomicBool>>,
    pub output_dir: String,
    pub workers: usize,
    pub tidy: bool,
    pub series_folders: bool,
    next_id: u64,
}

pub type Shared = Arc<Mutex<Manager>>;

impl Manager {
    pub fn new(output_dir: String) -> Shared {
        Arc::new(Mutex::new(Manager { jobs: Vec::new(), stops: HashMap::new(), output_dir, workers: 4, tidy: true, series_folders: true, next_id: 1 }))
    }
}

fn set<F: FnOnce(&mut Job)>(shared: &Shared, id: u64, f: F) {
    if let Ok(mut m) = shared.lock() {
        if let Some(j) = m.jobs.iter_mut().find(|j| j.id == id) {
            f(j);
        }
    }
}

/// Neuen Download starten (laeuft in eigenem Thread).
static SE_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(.+?)[._\s-]+[Ss](\d{1,2})[Ee](\d{1,3})").unwrap());
static RE_DOTS: Lazy<Regex> = Lazy::new(|| Regex::new(r"[._]+").unwrap());

fn title_from_path(path: &str) -> String {
    Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
}

/// Datei nach dem Download aufraeumen: "Serie - S01E02" und Unterordner je Serie.
fn tidy_output(path: &str, tidy: bool, series_folders: bool) -> String {
    let p = Path::new(path);
    if !p.exists() {
        return path.to_string();
    }
    let folder = p.parent().map(|x| x.to_path_buf()).unwrap_or_default();
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4").to_string();

    let base_stem = stem.strip_suffix("_SS").unwrap_or(&stem).to_string();
    let mut new_stem = if tidy { base_stem.clone() } else { stem.clone() };
    let mut target_dir = folder.clone();

    if let Some(cap) = SE_RE.captures(&base_stem) {
        let series = RE_DOTS.replace_all(cap.get(1).map(|m| m.as_str()).unwrap_or(""), " ").trim().to_string();
        let sn: u32 = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
        let en: u32 = cap.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
        let tag = format!("S{sn:02}E{en:02}");
        if tidy {
            new_stem = format!("{series} - {tag}");
        }
        if series_folders && !series.is_empty() {
            target_dir = folder.join(sanitize(&series));
        }
    }

    let _ = std::fs::create_dir_all(&target_dir);
    let mut target = target_dir.join(format!("{}.{}", sanitize(&new_stem), ext));
    let mut i = 2;
    while target.exists() && target.as_path() != p {
        target = target_dir.join(format!("{} ({}).{}", sanitize(&new_stem), i, ext));
        i += 1;
    }
    if target.as_path() != p {
        if std::fs::rename(p, &target).is_err() {
            // evtl. ueber Laufwerksgrenze
            if std::fs::copy(p, &target).is_ok() {
                let _ = std::fs::remove_file(p);
            } else {
                return path.to_string();
            }
        }
    }
    target.to_string_lossy().to_string()
}

/// Neuen Download in die Warteschlange legen und den Scheduler anstossen.
pub fn enqueue(shared: &Shared, url: String) -> u64 {
    let id = {
        let mut m = shared.lock().unwrap();
        let id = m.next_id;
        m.next_id += 1;
        m.stops.insert(id, Arc::new(AtomicBool::new(false)));
        m.jobs.push(Job {
            id, title: url.clone(), status: "wartet".into(), progress: 0.0,
            speed: String::new(), eta: String::new(),
            error: String::new(), path: None, url, retries: 0,
        });
        id
    };
    pump(shared);
    id
}

/// Startet so viele wartende Jobs, wie "workers" erlaubt.
pub fn pump(shared: &Shared) {
    let to_start: Vec<(u64, String, String, Arc<AtomicBool>)> = {
        let mut m = shared.lock().unwrap();
        let workers = m.workers.max(1);
        let mut running = m.jobs.iter().filter(|j| j.status == "laeuft").count();
        let mut picks = Vec::new();
        let out = m.output_dir.clone();
        // Indizes der wartenden Jobs sammeln
        let waiting: Vec<u64> = m.jobs.iter().filter(|j| j.status == "wartet").map(|j| j.id).collect();
        for jid in waiting {
            if running >= workers { break; }
            if let Some(stop) = m.stops.get(&jid).cloned() {
                let url = m.jobs.iter().find(|j| j.id == jid).map(|j| j.url.clone()).unwrap_or_default();
                if let Some(j) = m.jobs.iter_mut().find(|j| j.id == jid) { j.status = "laeuft".into(); }
                picks.push((jid, url, out.clone(), stop));
                running += 1;
            }
        }
        picks
    };
    for (id, url, out_dir, stop) in to_start {
        let shared = shared.clone();
        std::thread::spawn(move || run_job(shared, id, url, out_dir, stop));
    }
}

fn run_job(shared: Shared, id: u64, url: String, out_dir: String, stop: Arc<AtomicBool>) {
    // 1) yt-dlp bevorzugen: deckt VOE, Filemoon, Streamtape, Doodstream und viele mehr ab.
    if let Some(yt) = find_ytdlp() {
        match download_with_ytdlp(&yt, &url, &out_dir, &shared, id, &stop) {
            Ok(path) => {
                if stop.load(Ordering::Relaxed) {
                    set(&shared, id, |j| j.status = "abgebrochen".into());
                } else {
                    let (tidy, series_folders) = { let m = shared.lock().unwrap(); (m.tidy, m.series_folders) };
                    let final_path = if path.is_empty() { path } else { tidy_output(&path, tidy, series_folders) };
                    let title = if final_path.is_empty() { String::new() } else { title_from_path(&final_path) };
                    set(&shared, id, |j| {
                        j.status = "fertig".into();
                        j.progress = 1.0;
                        if !title.is_empty() { j.title = title.clone(); }
                        if !final_path.is_empty() { j.path = Some(final_path.clone()); }
                    });
                }
                pump(&shared);
                return;
            }
            Err(e) if e == "__stop__" => {
                set(&shared, id, |j| j.status = "abgebrochen".into());
                pump(&shared);
                return;
            }
            Err(_) => { /* yt-dlp hat es nicht geschafft -> eingebauten VOE-Weg versuchen */ }
        }
    }

    // 2) Fallback: eingebaute VOE-Erkennung
    let cl = client();
    let (source, name, dl_headers) = match resolve(&cl, &url, 0) {
        Ok(v) => v,
        Err(e) => {
            set(&shared, id, |j| { j.status = "fehler".into(); j.error = e; });
            pump(&shared);
            return;
        }
    };
    if let Some(n) = &name {
        let t = sanitize(n);
        set(&shared, id, |j| j.title = t.clone());
    }
    let base = sanitize(&name.unwrap_or_else(|| format!("voe_{id}")));
    let target = format!("{}/{}.mp4", out_dir.trim_end_matches(['/', '\\']), base);

    let result = match source {
        Source::Mp4(link) => download_mp4(&cl, &normalize(&link), &target, &dl_headers, &shared, id, &stop),
        Source::Hls(link) => download_hls(&normalize(&link), &target, &shared, id, &stop),
    };

    match result {
        Ok(()) => {
            if stop.load(Ordering::Relaxed) {
                set(&shared, id, |j| j.status = "abgebrochen".into());
            } else {
                let (tidy, series_folders) = {
                    let m = shared.lock().unwrap();
                    (m.tidy, m.series_folders)
                };
                let final_path = tidy_output(&target, tidy, series_folders);
                let title = title_from_path(&final_path);
                set(&shared, id, |j| {
                    j.status = "fertig".into();
                    j.progress = 1.0;
                    j.title = title.clone();
                    j.path = Some(final_path.clone());
                });
            }
        }
        Err(e) => {
            if stop.load(Ordering::Relaxed) {
                set(&shared, id, |j| j.status = "abgebrochen".into());
            } else {
                let attempt = {
                    shared.lock().unwrap().jobs.iter().find(|j| j.id == id).map(|j| j.retries).unwrap_or(0)
                };
                // Dauerfehler (z. B. ffmpeg fehlt, keine Quelle) nicht endlos wiederholen.
                let permanent = e.contains("nicht gefunden") || e.contains("Keine Quelle");
                if !permanent && attempt < 3 {
                    set(&shared, id, |j| {
                        j.retries += 1;
                        j.status = "wartet".into();
                        j.progress = 0.0;
                        j.speed = String::new();
                        j.eta = String::new();
                        j.error = String::new();
                    });
                    std::thread::sleep(std::time::Duration::from_secs(2 * (attempt as u64 + 1)));
                } else {
                    set(&shared, id, |j| { j.status = "fehler".into(); j.error = e; });
                }
            }
        }
    }
    pump(&shared);
}

fn normalize(link: &str) -> String {
    if link.starts_with("//") {
        format!("https:{link}")
    } else {
        link.to_string()
    }
}

static RE_YT_PCT: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+(?:\.\d+)?)%").unwrap());
static RE_YT_SPEED: Lazy<Regex> = Lazy::new(|| Regex::new(r"at\s+([0-9.]+\s*[KMG]?i?B/s)").unwrap());
static RE_YT_ETA: Lazy<Regex> = Lazy::new(|| Regex::new(r"ETA\s+([0-9:]+)").unwrap());

/// yt-dlp finden: neben der eigenen .exe oder im PATH.
fn ffmpeg_bin() -> String {
    let p = crate::tools::ffmpeg_path();
    if p.exists() { p.to_string_lossy().to_string() } else { "ffmpeg".into() }
}
fn ffprobe_bin() -> String {
    let p = crate::tools::ffprobe_path();
    if p.exists() { p.to_string_lossy().to_string() } else { "ffprobe".into() }
}

fn find_ytdlp() -> Option<String> {
    // eigener Ordner (%LOCALAPPDATA%\VOE-Browser\bin)
    let own = crate::tools::ytdlp_path();
    if own.exists() {
        return Some(own.to_string_lossy().to_string());
    }
    // neben der .exe
    if let Ok(mut p) = std::env::current_exe() {
        p.pop();
        let c = p.join("yt-dlp.exe");
        if c.exists() {
            return Some(c.to_string_lossy().to_string());
        }
    }
    let mut probe = Command::new("yt-dlp");
    probe.arg("--version").stdout(Stdio::null()).stderr(Stdio::null());
    no_window(&mut probe);
    if probe.status().map(|s| s.success()).unwrap_or(false) {
        return Some("yt-dlp".into());
    }
    None
}

/// yt-dlp im Hintergrund aktualisieren (haelt die Hoster-Erkennung aktuell).
pub fn update_ytdlp() {
    std::thread::spawn(|| {
        if let Some(yt) = find_ytdlp() {
            let mut c = Command::new(yt);
            c.arg("-U").stdout(Stdio::null()).stderr(Stdio::null());
            no_window(&mut c);
            let _ = c.status();
        }
    });
}

/// Download ueber yt-dlp (viele Hoster). Gibt den Zielpfad zurueck.
fn download_with_ytdlp(yt: &str, url: &str, out_dir: &str, shared: &Shared, id: u64, stop: &Arc<AtomicBool>) -> Result<String, String> {
    let template = format!("{}/%(title)s.%(ext)s", out_dir.trim_end_matches(['/', '\\']));
    let mut args: Vec<String> = vec![
        "--no-playlist".into(), "--newline".into(), "--no-color".into(), "--no-part".into(),
    ];
    if crate::tools::ffmpeg_path().exists() {
        args.push("--ffmpeg-location".into());
        args.push(crate::tools::bin_dir().to_string_lossy().to_string());
    }
    args.push("-o".into()); args.push(template.clone()); args.push(url.to_string());
    let mut cmd = Command::new(yt);
    cmd.args(&args).stdout(Stdio::piped()).stderr(Stdio::null());
    no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("yt-dlp-Start: {e}"))?;
    let out = child.stdout.take().ok_or("yt-dlp ohne Ausgabe")?;
    let reader = BufReader::new(out);
    let mut final_path = String::new();

    for line in reader.lines() {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Err("__stop__".into());
        }
        let line = match line { Ok(l) => l, Err(_) => break };

        if line.contains("[download]") && line.contains('%') {
            let p = RE_YT_PCT.captures(&line)
                .and_then(|c| c[1].parse::<f64>().ok())
                .map(|x| (x / 100.0).clamp(0.0, 1.0))
                .unwrap_or(0.0);
            let sp = RE_YT_SPEED.captures(&line).map(|c| c[1].trim().to_string()).unwrap_or_default();
            let eta = RE_YT_ETA.captures(&line).map(|c| c[1].to_string()).unwrap_or_default();
            set(shared, id, |j| {
                j.progress = p;
                if !sp.is_empty() { j.speed = sp.clone(); }
                if !eta.is_empty() { j.eta = eta.clone(); }
            });
        }
        if let Some(i) = line.find("[download] Destination: ") {
            final_path = line[i + 24..].trim().to_string();
        }
        if let Some(i) = line.find("Merging formats into \"") {
            let rest = &line[i + 22..];
            if let Some(end) = rest.find('"') {
                final_path = rest[..end].to_string();
            }
        }
        if let Some(i) = line.find("[download] ") {
            if let Some(end) = line.find(" has already been downloaded") {
                final_path = line[i + 11..end].trim().to_string();
            }
        }
    }

    let status = child.wait().map_err(|e| format!("yt-dlp: {e}"))?;
    if !status.success() {
        return Err("yt-dlp konnte die Quelle nicht laden".into());
    }
    Ok(final_path)
}

fn fmt_speed(bps: f64) -> String {
    if bps <= 0.0 { return String::new(); }
    let (v, u) = if bps >= 1_048_576.0 { (bps / 1_048_576.0, "MB/s") }
        else if bps >= 1024.0 { (bps / 1024.0, "KB/s") }
        else { (bps, "B/s") };
    format!("{v:.1} {u}")
}

fn fmt_eta(secs: f64) -> String {
    if secs <= 0.0 || !secs.is_finite() { return String::new(); }
    let s = secs as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60) }
    else { format!("{}:{:02}", s / 60, s % 60) }
}

fn download_mp4(cl: &Client, link: &str, target: &str, headers: &HeaderMap,
                shared: &Shared, id: u64, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let mut resp = cl.get(link).headers(headers.clone()).send().map_err(|e| format!("Start: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(target).map_err(|e| format!("Datei: {e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    let started = std::time::Instant::now();
    let mut last = started;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let n = resp.read(&mut buf).map_err(|e| format!("Lesen: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| format!("Schreiben: {e}"))?;
        done += n as u64;
        // hoechstens ~4x pro Sekunde aktualisieren
        if last.elapsed().as_millis() >= 250 {
            last = std::time::Instant::now();
            let secs = started.elapsed().as_secs_f64().max(0.001);
            let bps = done as f64 / secs;
            let sp = fmt_speed(bps);
            let (p, eta) = if total > 0 {
                let p = done as f64 / total as f64;
                (p, fmt_eta((total - done) as f64 / bps))
            } else {
                (0.0, String::new())
            };
            set(shared, id, |j| { j.progress = p; j.speed = sp.clone(); j.eta = eta.clone(); });
        }
    }
    Ok(())
}

/// Laenge des Streams in Sekunden via ffprobe (0.0, wenn unbekannt).
fn probe_duration(link: &str) -> f64 {
    let mut cmd = Command::new(ffprobe_bin());
    cmd.args(["-v", "quiet", "-headers", "Referer: https://voe.sx/\r\n", "-i", link,
              "-show_entries", "format=duration", "-of", "default=nk=1:nw=1"])
        .stderr(Stdio::null());
    no_window(&mut cmd);
    match cmd.output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().unwrap_or(0.0),
        Err(_) => 0.0,
    }
}

/// HLS per ffmpeg (muss im PATH liegen) mit Fortschritt ueber -progress.
fn download_hls(link: &str, target: &str, shared: &Shared, id: u64, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let mut probe = Command::new(ffmpeg_bin());
    probe.arg("-version").stdout(Stdio::null()).stderr(Stdio::null());
    no_window(&mut probe);
    if probe.status().is_err() {
        return Err("ffmpeg nicht gefunden. Fuer HLS-Streams ffmpeg installieren und in den PATH legen.".into());
    }

    let duration = probe_duration(link);

    let mut cmd = Command::new(ffmpeg_bin());
    cmd.args(["-y", "-headers", "Referer: https://voe.sx/\r\n", "-i", link,
              "-c", "copy", "-bsf:a", "aac_adtstoasc", "-progress", "pipe:1", "-nostats", target])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("ffmpeg-Start: {e}"))?;

    let stdout = child.stdout.take().ok_or("ffmpeg ohne Ausgabe")?;
    let reader = BufReader::new(stdout);
    let started = std::time::Instant::now();
    let mut last_bytes: u64 = 0;
    let mut last_inst = started;

    for line in reader.lines() {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            return Ok(());
        }
        let line = match line { Ok(l) => l, Err(_) => break };
        if let Some(v) = line.strip_prefix("out_time_us=") {
            if let Ok(us) = v.trim().parse::<f64>() {
                let cur = us / 1_000_000.0;
                let p = if duration > 0.0 { (cur / duration).clamp(0.0, 1.0) } else { 0.0 };
                let rate = cur / started.elapsed().as_secs_f64().max(0.001);
                let eta = if duration > 0.0 && rate > 0.0 { fmt_eta((duration - cur) / rate) } else { String::new() };
                set(shared, id, |j| { j.progress = p; j.eta = eta.clone(); });
            }
        } else if let Some(v) = line.strip_prefix("total_size=") {
            if let Ok(bytes) = v.trim().parse::<u64>() {
                let dt = last_inst.elapsed().as_secs_f64();
                if dt >= 0.4 {
                    let bps = (bytes.saturating_sub(last_bytes)) as f64 / dt;
                    last_bytes = bytes;
                    last_inst = std::time::Instant::now();
                    let sp = fmt_speed(bps);
                    set(shared, id, |j| j.speed = sp.clone());
                }
            }
        } else if line.starts_with("progress=end") {
            break;
        }
    }

    match child.wait() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => {
            if stop.load(Ordering::Relaxed) { Ok(()) } else { Err("ffmpeg-Fehler".into()) }
        }
        Err(e) => Err(format!("ffmpeg: {e}")),
    }
}

impl Manager {
    pub fn stop(&mut self, id: u64) {
        if let Some(s) = self.stops.get(&id) {
            s.store(true, Ordering::Relaxed);
        }
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            if j.status == "wartet" {
                j.status = "abgebrochen".into();
            }
        }
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(s) = self.stops.get(&id) {
            s.store(true, Ordering::Relaxed);
        }
        self.stops.remove(&id);
        self.jobs.retain(|j| j.id != id);
    }

    pub fn clear_done(&mut self) {
        let done: Vec<u64> = self.jobs.iter()
            .filter(|j| matches!(j.status.as_str(), "fertig" | "abgebrochen" | "fehler"))
            .map(|j| j.id).collect();
        for id in done {
            self.stops.remove(&id);
        }
        self.jobs.retain(|j| !matches!(j.status.as_str(), "fertig" | "abgebrochen" | "fehler"));
    }

    /// Fertige Datei umbenennen; Endung bleibt erhalten.
    pub fn rename(&mut self, id: u64, new: &str) {
        let (old_path, _) = match self.jobs.iter().find(|j| j.id == id).and_then(|j| j.path.clone()) {
            Some(p) => (p, ()),
            None => return,
        };
        let old = std::path::Path::new(&old_path);
        if !old.exists() {
            return;
        }
        let ext = old.extension().and_then(|e| e.to_str()).unwrap_or("mp4");
        let folder = old.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let mut stem = new.trim().to_string();
        let dotext = format!(".{ext}");
        if stem.to_lowercase().ends_with(&dotext.to_lowercase()) {
            stem.truncate(stem.len() - dotext.len());
        }
        let safe = sanitize(&stem);
        if safe.is_empty() {
            return;
        }
        let target = folder.join(format!("{safe}.{ext}"));
        if target.exists() {
            return;
        }
        if std::fs::rename(old, &target).is_ok() {
            let tp = target.to_string_lossy().to_string();
            if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
                j.title = safe;
                j.path = Some(tp);
            }
        }
    }
}
