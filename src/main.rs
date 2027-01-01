// VOE Browser - eigenstaendiger Browser mit Downloader (Rust / WebView2).
// Ein Fenster: oben Toolbar + Tabs + Favoriten, links ausklappbare Downloader-Leiste,
// rechts der Seiteninhalt (eigene Inhalts-WebView). Player-Erkennung per injiziertem Skript.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod decode;
mod extract;
mod download;
mod update;
mod tools;
#[cfg(windows)]
mod hotkey;
#[cfg(target_os = "macos")]
mod mac;

use std::fs;
use std::path::PathBuf;

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::{Rect, WebView, WebViewBuilder};

use download::{Manager, Shared};

fn load_icon() -> Option<tao::window::Icon> {
    let bytes = include_bytes!("../icon.ico");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    tao::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

const UI_HTML: &str = include_str!("../assets/ui.html");
const BLANK: &str = "voe://start";   // Markierung fuer leeren Tab (Startseite)


const DETECT_JS: &str = r#"
(function(){
  if (window.__voeInit) return; window.__voeInit = true;
  window.open = function(u){ if(u) window.ipc.postMessage(JSON.stringify({type:'open',url:String(u)})); return null; };
  document.addEventListener('click', function(e){
    var a = e.target && e.target.closest ? e.target.closest('a[target]') : null;
    if (a && a.target && a.target!=='_self' && a.target!=='_top' && a.target!=='_parent' && a.href){
      e.preventDefault(); e.stopPropagation();
      window.ipc.postMessage(JSON.stringify({type:'open', url:a.href}));
    }
  }, true);
  function scan(){
    try {
      var urls=[]; var add=function(v){ if(typeof v==='string' && v.indexOf('http')===0 && urls.indexOf(v)<0) urls.push(v); };
      document.querySelectorAll('iframe,frame').forEach(function(e){ add(e.src); });
      document.querySelectorAll('video,audio').forEach(function(e){ add(e.currentSrc); add(e.src); });
      document.querySelectorAll('source').forEach(function(e){ add(e.src); });
      window.ipc.postMessage(JSON.stringify({type:'detect', urls:urls, title:document.title, url:location.href}));
    } catch(e){}
  }
  setInterval(scan, 1000); setTimeout(scan, 300);
})();
"#;

const BAR_H: f64 = 108.0;

static RE_URL: Lazy<Regex> = Lazy::new(|| Regex::new(r#"https?://[^\s"'<>]+"#).unwrap());

#[derive(Clone, Serialize, Deserialize)]
struct Fav { url: String, title: String }

struct Tab { id: u64, url: String, title: String, detected: Vec<String> }

#[derive(Clone)]
enum UserEvent { Ui(String), Content(String), Tick, HotkeyDownload, VoeUpdate(String, String) }

fn favs_path() -> PathBuf {
    let mut p = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    p.push("VOE-Browser");
    let _ = fs::create_dir_all(&p);
    p.push("favorites.json");
    p
}
fn load_favs() -> Vec<Fav> {
    fs::read_to_string(favs_path()).ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn save_favs(favs: &[Fav]) {
    if let Ok(s) = serde_json::to_string_pretty(favs) {
        let _ = fs::write(favs_path(), s);
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Startseite eines leeren Tabs: Favoriten als Kacheln.
fn start_html(favs: &[Fav]) -> String {
    let tiles: String = if favs.is_empty() {
        "<p class='hint'>Noch keine Favoriten. Oeffne eine Seite und klicke oben auf den Stern.</p>".into()
    } else {
        favs.iter().map(|f| {
            let u = serde_json::to_string(&f.url).unwrap_or_else(|_| "\"\"".into());
            let name = html_escape(if f.title.trim().is_empty() { &f.url } else { &f.title });
            format!("<div class='tile' onclick='nav({u})'><div class='tn'>{name}</div><div class='tu'>{}</div></div>",
                    html_escape(&f.url))
        }).collect()
    };
    format!(
        "<!doctype html><html lang='de'><head><meta charset='utf-8'><style>         *{{box-sizing:border-box}}body{{margin:0;background:#14161b;color:#eee;font:15px -apple-system,'Segoe UI',sans-serif;padding:40px}}         h1{{font-size:18px;letter-spacing:.5px;color:#fff;margin:0 0 20px}}         .hint{{color:#889}}         .grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(220px,1fr));gap:14px}}         .tile{{background:#1b1d23;border:1px solid #2a2d35;border-radius:12px;padding:16px;cursor:pointer;transition:background .1s,border-color .1s}}         .tile:hover{{background:#22252c;border-color:#7c5cff}}         .tn{{font-weight:600;margin-bottom:6px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}         .tu{{color:#8a93a6;font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}}         </style></head><body><h1>FAVORITEN</h1><div class='grid'>{tiles}</div>         <script>function nav(u){{try{{window.ipc.postMessage(JSON.stringify({{type:'go',url:u}}));}}catch(e){{location.href=u;}}}}</script>         </body></html>"
    )
}

#[derive(Clone, Serialize, Deserialize)]
struct Config {
    output_dir: String,
    workers: usize,
    watch_clip: bool,
    autostart: bool,
    #[serde(default = "default_true")]
    tidy: bool,
    #[serde(default = "default_true")]
    series_folders: bool,
    #[serde(default = "default_true")]
    hotkey_ctrl: bool,
    #[serde(default = "default_true")]
    hotkey_alt: bool,
    #[serde(default)]
    hotkey_shift: bool,
    #[serde(default = "default_hk_key")]
    hotkey_key: String,
    #[serde(default = "default_true")]
    open_downloads_start: bool,
    #[serde(default)]
    start_url: String,
    #[serde(default)]
    voe_dl_seen: String,
}
fn default_true() -> bool { true }
fn default_hk_key() -> String { "V".into() }

fn hotkey_mods(c: &Config) -> u32 {
    let mut m = 0u32;
    if c.hotkey_ctrl { m |= 2; }   // MOD_CONTROL
    if c.hotkey_alt { m |= 1; }    // MOD_ALT
    if c.hotkey_shift { m |= 4; }  // MOD_SHIFT
    m
}
fn hotkey_vk(key: &str) -> u32 {
    let k = key.trim().to_uppercase();
    if k.chars().count() == 1 {
        let ch = k.chars().next().unwrap();
        if ch.is_ascii_alphanumeric() { return ch as u32; }
    }
    if let Some(n) = k.strip_prefix('F') {
        if let Ok(num) = n.parse::<u32>() {
            if (1..=12).contains(&num) { return 0x6F + num; }  // F1=0x70
        }
    }
    0x56 // V
}

fn config_path() -> PathBuf {
    let mut p = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    p.push("VOE-Browser");
    let _ = fs::create_dir_all(&p);
    p.push("config.json");
    p
}
fn load_config() -> Config {
    if let Ok(s) = fs::read_to_string(config_path()) {
        if let Ok(c) = serde_json::from_str::<Config>(&s) {
            return c;
        }
    }
    Config { output_dir: output_dir(), workers: 4, watch_clip: false, autostart: false, tidy: true, series_folders: true,
             hotkey_ctrl: true, hotkey_alt: true, hotkey_shift: false, hotkey_key: "V".into(),
             open_downloads_start: true, start_url: String::new(), voe_dl_seen: String::new() }
}
fn save_config(c: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = fs::write(config_path(), s);
    }
}

#[cfg(windows)]
fn apply_autostart(on: bool) {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut c = std::process::Command::new("reg");
    if on {
        c.args(["add", key, "/v", "VOE Browser", "/t", "REG_SZ", "/d", &exe, "/f"]);
    } else {
        c.args(["delete", key, "/v", "VOE Browser", "/f"]);
    }
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c.creation_flags(0x0800_0000);
    let _ = c.status();
}
#[cfg(target_os = "macos")]
fn apply_autostart(on: bool) { mac::apply_autostart(on) }
#[cfg(not(any(windows, target_os = "macos")))]
fn apply_autostart(_on: bool) {}

fn pick_folder() -> Option<String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let ps = "Add-Type -AssemblyName System.Windows.Forms; $f=New-Object System.Windows.Forms.FolderBrowserDialog; if($f.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK){[Console]::Out.Write($f.SelectedPath)}";
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", ps]);
        c.creation_flags(0x0800_0000);
        if let Ok(o) = c.output() {
            let path = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !path.is_empty() { return Some(path); }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(p) = mac::pick_folder() { return Some(p); }
    None
}

fn sync_config(ui: &WebView, c: &Config) {
    if let Ok(s) = serde_json::to_string(c) {
        let _ = ui.evaluate_script(&format!("window.setConfig({});", s));
    }
}

fn output_dir() -> String {
    let mut p = dirs::download_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")));
    p.push("");
    p.to_string_lossy().trim_end_matches(['/', '\\']).to_string()
}

fn content_rect(win: &tao::window::Window, downloader_open: bool) -> Rect {
    let sf = win.scale_factor();
    let size = win.inner_size();
    let bar = (BAR_H * sf) as i32;
    if downloader_open {
        // Downloader fuellt die Flaeche -> Inhalt unter das Fenster parken (versteckt)
        return Rect {
            position: PhysicalPosition::new(0, size.height as i32).into(),
            size: PhysicalSize::new(size.width.max(1), size.height.max(1)).into(),
        };
    }
    let w = (size.width as i32).max(1);
    let h = (size.height as i32 - bar).max(1);
    Rect {
        position: PhysicalPosition::new(0, bar).into(),
        size: PhysicalSize::new(w as u32, h as u32).into(),
    }
}

fn pick_download(tab: &Tab) -> Option<String> {
    const HOSTERS: [&str; 10] = [
        "voe", "filemoon", "streamtape", "dood", "vidoza",
        "vidmoly", "mixdrop", "upstream", "streamwish", "filelions",
    ];
    // Bekannten Hoster-Embed bevorzugen ...
    if let Some(u) = tab.detected.iter().find(|u| {
        let l = u.to_lowercase();
        HOSTERS.iter().any(|h| l.contains(h))
    }) {
        return Some(u.clone());
    }
    // ... sonst die Seite selbst (yt-dlp findet den Player oft daraus) ...
    if tab.url.starts_with("http") {
        return Some(tab.url.clone());
    }
    // ... sonst irgendeine erkannte Adresse.
    tab.detected.first().cloned()
}

fn sync_ui(ui: &WebView, tabs: &[Tab], active: u64, favs: &[Fav]) {
    let tabs_json: Vec<_> = tabs.iter().map(|t| json!({"id": t.id, "title": t.title})).collect();
    let cur = tabs.iter().find(|t| t.id == active);
    let url = cur.map(|t| if t.url == BLANK { String::new() } else { t.url.clone() }).unwrap_or_default();
    let is_fav = cur.map(|t| favs.iter().any(|f| f.url == t.url)).unwrap_or(false);
    let detected = cur.map(|t| t.detected.len()).unwrap_or(0);
    let js = format!(
        "window.setTabs({},{});window.setFavs({});window.setAddress({});window.setStar({});window.setDetected({});",
        serde_json::to_string(&tabs_json).unwrap(), active,
        serde_json::to_string(favs).unwrap(),
        serde_json::to_string(&url).unwrap(), is_fav, detected
    );
    let _ = ui.evaluate_script(&js);
}

fn push_jobs(ui: &WebView, manager: &Shared) {
    let jobs = { manager.lock().unwrap().jobs.clone() };
    if let Ok(s) = serde_json::to_string(&jobs) {
        let _ = ui.evaluate_script(&format!("window.setJobs({});", s));
    }
}

fn open_path(path: &str) {
    #[cfg(windows)]
    { let _ = std::process::Command::new("explorer").arg("/select,").arg(path).spawn(); }
    #[cfg(target_os = "macos")]
    { let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn(); }
}
fn open_folder(path: &str) {
    #[cfg(windows)]
    { let _ = std::process::Command::new("explorer").arg(path).spawn(); }
    #[cfg(target_os = "macos")]
    { let _ = std::process::Command::new("/usr/bin/open").arg(path).spawn(); }
}

fn main() -> wry::Result<()> {
    #[cfg(target_os = "macos")]
    mac::fix_path();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("VOE Browser")
        .with_inner_size(tao::dpi::LogicalSize::new(1280.0, 820.0))
        .with_window_icon(load_icon())
        .build(&event_loop)
        .unwrap();

    #[cfg(target_os = "macos")]
    let _menu = mac::menu().expect("Menue");

    let mut config = load_config();
    let manager = Manager::new(config.output_dir.clone());
    {
        let mut m = manager.lock().unwrap();
        m.workers = config.workers.max(1);
        m.tidy = config.tidy;
        m.series_folders = config.series_folders;
    }
    let watch_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(config.watch_clip));
    #[cfg(windows)]
    {
        hotkey::start(manager.clone(), proxy.clone(), hotkey_mods(&config), hotkey_vk(&config.hotkey_key));
        hotkey::watch_clipboard(manager.clone(), watch_flag.clone());
    }
    #[cfg(target_os = "macos")]
    mac::watch_clipboard(manager.clone(), watch_flag.clone());
    #[cfg(target_os = "macos")]
    mac::start_hotkey(manager.clone(), proxy.clone(), hotkey_mods(&config), &config.hotkey_key);
    update::check(proxy.clone());
    download::update_ytdlp();   // yt-dlp im Hintergrund aktuell halten
    tools::ensure_tools();      // yt-dlp + ffmpeg bei Bedarf selbst nachladen
    let mut pending_update = String::new();
    let mut tabs: Vec<Tab> = vec![Tab { id: 1, url: BLANK.into(), title: "Neuer Tab".into(), detected: vec![] }];
    let mut active: u64 = 1;
    let mut next_tab: u64 = 2;
    let mut favs = load_favs();
    let mut downloader_open = config.open_downloads_start;

    // UI-WebView (Toolbar + Leiste), fuellt das Fenster
    let proxy_ui = proxy.clone();
    let ui = WebViewBuilder::new()
        .with_html(UI_HTML)
        .with_ipc_handler(move |req| { let _ = proxy_ui.send_event(UserEvent::Ui(req.into_body())); })
        .build(&window)?;

    // Inhalts-WebView als Kind, rechts/unterhalb der Leiste
    let proxy_ct = proxy.clone();
    let content = WebViewBuilder::new();
    // Manche Seiten lehnen den nackten WKWebView-Kennzeichner ab.
    #[cfg(target_os = "macos")]
    let content = content.with_user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15");
    let content = content
        .with_html(start_html(&favs))
        .with_initialization_script(DETECT_JS)
        .with_bounds(content_rect(&window, downloader_open))
        .with_ipc_handler(move |req| { let _ = proxy_ct.send_event(UserEvent::Content(req.into_body())); })
        .build_as_child(&window)?;
    let _ = content.set_bounds(content_rect(&window, downloader_open));

    // Ticker: regelmaessig Jobliste in die UI schieben
    let tick_proxy = proxy.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(700));
        if tick_proxy.send_event(UserEvent::Tick).is_err() { break; }
    });

    sync_ui(&ui, &tabs, active, &favs);
    sync_config(&ui, &config);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *control_flow = ControlFlow::Exit,
            Event::WindowEvent { event: WindowEvent::Resized(_), .. } => {
                let _ = content.set_bounds(content_rect(&window, downloader_open));
            }
            Event::UserEvent(UserEvent::Tick) => push_jobs(&ui, &manager),
            Event::UserEvent(UserEvent::VoeUpdate(sha, date)) => {
                if config.voe_dl_seen.is_empty() {
                    config.voe_dl_seen = sha;   // erster Start: still merken
                    save_config(&config);
                } else if sha != config.voe_dl_seen {
                    pending_update = sha;
                    let _ = ui.evaluate_script(&format!("window.showUpdate({});", serde_json::to_string(&date).unwrap()));
                }
            }
            Event::UserEvent(UserEvent::HotkeyDownload) => {
                if let Some(tab) = tabs.iter().find(|t| t.id == active) {
                    if let Some(u) = pick_download(tab) {
                        download::enqueue(&manager, u);
                        push_jobs(&ui, &manager);
                    }
                }
            }
            Event::UserEvent(UserEvent::Content(body)) => {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                    match v.get("type").and_then(|x| x.as_str()) {
                        Some("detect") => {
                            if let Some(tab) = tabs.iter_mut().find(|t| t.id == active) {
                                if let Some(arr) = v.get("urls").and_then(|x| x.as_array()) {
                                    tab.detected = arr.iter().filter_map(|u| u.as_str().map(String::from)).collect();
                                }
                                if let Some(t) = v.get("title").and_then(|x| x.as_str()) {
                                    if !t.is_empty() { tab.title = t.to_string(); }
                                }
                                if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                                    if u.starts_with("http") { tab.url = u.to_string(); }
                                }
                            }
                            sync_ui(&ui, &tabs, active, &favs);
                        }
                        Some("go") => {
                            if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                                if let Some(tab) = tabs.iter_mut().find(|t| t.id == active) { tab.url = u.into(); tab.detected.clear(); }
                                let _ = content.load_url(u);
                                sync_ui(&ui, &tabs, active, &favs);
                            }
                        }
                        Some("open") => {
                            if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                                let id = next_tab; next_tab += 1;
                                tabs.push(Tab { id, url: u.into(), title: u.into(), detected: vec![] });
                                active = id;
                                let _ = content.load_url(u);
                                sync_ui(&ui, &tabs, active, &favs);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Event::UserEvent(UserEvent::Ui(body)) => {
                let v: serde_json::Value = match serde_json::from_str(&body) { Ok(v) => v, Err(_) => return };
                let cmd = v.get("cmd").and_then(|x| x.as_str()).unwrap_or("");
                match cmd {
                    "nav" => {
                        match v.get("action").and_then(|x| x.as_str()) {
                            Some("back") => { let _ = content.evaluate_script("history.back()"); }
                            Some("forward") => { let _ = content.evaluate_script("history.forward()"); }
                            Some("reload") => { let _ = content.evaluate_script("location.reload()"); }
                            _ => {}
                        }
                    }
                    "go" => {
                        if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                            if let Some(tab) = tabs.iter_mut().find(|t| t.id == active) { tab.url = u.into(); tab.detected.clear(); }
                            let _ = content.load_url(u);
                            sync_ui(&ui, &tabs, active, &favs);
                        }
                    }
                    "newtab" => {
                        let id = next_tab; next_tab += 1;
                        if config.start_url.starts_with("http") {
                            tabs.push(Tab { id, url: config.start_url.clone(), title: config.start_url.clone(), detected: vec![] });
                            active = id;
                            let _ = content.load_url(&config.start_url);
                        } else {
                            tabs.push(Tab { id, url: BLANK.into(), title: "Neuer Tab".into(), detected: vec![] });
                            active = id;
                            let _ = content.load_html(&start_html(&favs));
                        }
                        sync_ui(&ui, &tabs, active, &favs);
                    }
                    "switchtab" => {
                        if let Some(id) = v.get("id").and_then(|x| x.as_u64()) {
                            if tabs.iter().any(|t| t.id == id) {
                                active = id;
                                let url = tabs.iter().find(|t| t.id == id).unwrap().url.clone();
                                if url.starts_with("http") { let _ = content.load_url(&url); } else { let _ = content.load_html(&start_html(&favs)); }
                                sync_ui(&ui, &tabs, active, &favs);
                            }
                        }
                    }
                    "closetab" => {
                        if let Some(id) = v.get("id").and_then(|x| x.as_u64()) {
                            if tabs.len() > 1 {
                                let idx = tabs.iter().position(|t| t.id == id);
                                if let Some(i) = idx {
                                    tabs.remove(i);
                                    if active == id {
                                        let ni = i.min(tabs.len() - 1);
                                        active = tabs[ni].id;
                                        let url = tabs[ni].url.clone();
                                        if url.starts_with("http") { let _ = content.load_url(&url); } else { let _ = content.load_html(&start_html(&favs)); }
                                    }
                                    sync_ui(&ui, &tabs, active, &favs);
                                }
                            }
                        }
                    }
                    "toggleside" => {
                        downloader_open = v.get("open").and_then(|x| x.as_bool()).unwrap_or(!downloader_open);
                        let _ = content.set_bounds(content_rect(&window, downloader_open));
                    }
                    "fav" => {
                        if let Some(tab) = tabs.iter().find(|t| t.id == active) {
                            if tab.url.starts_with("http") {
                                if let Some(pos) = favs.iter().position(|f| f.url == tab.url) { favs.remove(pos); }
                                else { favs.push(Fav { url: tab.url.clone(), title: tab.title.clone() }); }
                                save_favs(&favs);
                                if tabs.iter().find(|t| t.id == active).map(|t| t.url == BLANK).unwrap_or(false) {
                                    let _ = content.load_html(&start_html(&favs));
                                }
                                sync_ui(&ui, &tabs, active, &favs);
                            }
                        }
                    }
                    "unfav" => {
                        if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                            favs.retain(|f| f.url != u);
                            save_favs(&favs);
                            if tabs.iter().find(|t| t.id == active).map(|t| t.url == BLANK).unwrap_or(false) {
                                let _ = content.load_html(&start_html(&favs));
                            }
                            sync_ui(&ui, &tabs, active, &favs);
                        }
                    }
                    "download" => {
                        if let Some(tab) = tabs.iter().find(|t| t.id == active) {
                            if let Some(u) = pick_download(tab) {
                                download::enqueue(&manager, u);
                                push_jobs(&ui, &manager);
                            }
                        }
                    }
                    "addlinks" => {
                        if let Some(text) = v.get("text").and_then(|x| x.as_str()) {
                            let mut seen = std::collections::HashSet::new();
                            for m in RE_URL.find_iter(text) {
                                let u = m.as_str().trim_end_matches([')', '.', ',', ';', ']']).to_string();
                                if seen.insert(u.clone()) { download::enqueue(&manager, u); }
                            }
                            push_jobs(&ui, &manager);
                        }
                    }
                    "clear" => { manager.lock().unwrap().clear_done(); push_jobs(&ui, &manager); }
                    "folder" => { let dir = manager.lock().unwrap().output_dir.clone(); open_folder(&dir); }
                    "setfolder" => {
                        if let Some(dir) = pick_folder() {
                            manager.lock().unwrap().output_dir = dir.clone();
                            config.output_dir = dir;
                            save_config(&config);
                            sync_config(&ui, &config);
                        }
                    }
                    "setworkers" => {
                        if let Some(n) = v.get("n").and_then(|x| x.as_u64()) {
                            let n = (n as usize).max(1);
                            manager.lock().unwrap().workers = n;
                            config.workers = n;
                            save_config(&config);
                            download::pump(&manager);
                        }
                    }
                    "setwatch" => {
                        let on = v.get("on").and_then(|x| x.as_bool()).unwrap_or(false);
                        watch_flag.store(on, std::sync::atomic::Ordering::Relaxed);
                        config.watch_clip = on;
                        save_config(&config);
                    }
                    "setautostart" => {
                        let on = v.get("on").and_then(|x| x.as_bool()).unwrap_or(false);
                        apply_autostart(on);
                        config.autostart = on;
                        save_config(&config);
                    }
                    "settidy" => {
                        let on = v.get("on").and_then(|x| x.as_bool()).unwrap_or(true);
                        manager.lock().unwrap().tidy = on;
                        config.tidy = on;
                        save_config(&config);
                    }
                    "setseries" => {
                        let on = v.get("on").and_then(|x| x.as_bool()).unwrap_or(true);
                        manager.lock().unwrap().series_folders = on;
                        config.series_folders = on;
                        save_config(&config);
                    }
                    "sethotkey" => {
                        config.hotkey_ctrl = v.get("ctrl").and_then(|x| x.as_bool()).unwrap_or(true);
                        config.hotkey_alt = v.get("alt").and_then(|x| x.as_bool()).unwrap_or(true);
                        config.hotkey_shift = v.get("shift").and_then(|x| x.as_bool()).unwrap_or(false);
                        if let Some(k) = v.get("key").and_then(|x| x.as_str()) {
                            if !k.trim().is_empty() { config.hotkey_key = k.trim().to_string(); }
                        }
                        save_config(&config);
                        sync_config(&ui, &config);
                    }
                    "setstartpage" => {
                        if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                            config.start_url = u.trim().to_string();
                            save_config(&config);
                        }
                    }
                    "setopenstart" => {
                        let on = v.get("on").and_then(|x| x.as_bool()).unwrap_or(true);
                        config.open_downloads_start = on;
                        save_config(&config);
                    }
                    "markseen" => {
                        if !pending_update.is_empty() {
                            config.voe_dl_seen = pending_update.clone();
                            save_config(&config);
                        }
                        let _ = ui.evaluate_script("window.hideUpdate();");
                    }
                    "job" => {
                        let id = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                        match v.get("op").and_then(|x| x.as_str()) {
                            Some("stop") => { manager.lock().unwrap().stop(id); }
                            Some("remove") => { manager.lock().unwrap().remove(id); }
                            Some("retry") => {
                                let url = manager.lock().unwrap().jobs.iter().find(|j| j.id == id).map(|j| j.url.clone());
                                if let Some(u) = url { manager.lock().unwrap().remove(id); download::enqueue(&manager, u); }
                            }
                            Some("open") => {
                                let path = manager.lock().unwrap().jobs.iter().find(|j| j.id == id).and_then(|j| j.path.clone());
                                match path { Some(p) => open_path(&p), None => { let dir = manager.lock().unwrap().output_dir.clone(); open_folder(&dir); } }
                            }
                            Some("rename") => {
                                if let Some(name) = v.get("name").and_then(|x| x.as_str()) {
                                    manager.lock().unwrap().rename(id, name);
                                }
                            }
                            _ => {}
                        }
                        push_jobs(&ui, &manager);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    });
}
