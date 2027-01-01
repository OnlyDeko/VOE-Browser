//! macOS-Teile: Menue (fuer Cmd+C/V), PATH, Zwischenablage, Autostart.
use std::ffi::c_void;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};

use muda::{Menu, PredefinedMenuItem as P, Submenu};
use tao::event_loop::EventLoopProxy;

use crate::download::{self, Shared};
use crate::UserEvent;

/// Apps aus dem Finder kennen den Homebrew-Pfad nicht (yt-dlp, ffmpeg).
pub fn fix_path() {
    let old = std::env::var("PATH").unwrap_or_default();
    // Zuerst das mitgelieferte ffmpeg neben der App-Binary.
    let own = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| format!("{}:", d.display())))
        .unwrap_or_default();
    // yt-dlp laeuft als Kopie ausserhalb der App: "yt-dlp -U" darf die signierte App nicht veraendern.
    let tools = install_ytdlp().map(|d| format!("{}:", d.display())).unwrap_or_default();
    std::env::set_var("PATH", format!("{tools}{own}/opt/homebrew/bin:/usr/local/bin:{old}"));
}

/// Kopiert das mitgelieferte yt-dlp nach Application Support, wenn es dort fehlt
/// oder die App neuer ist als die Kopie.
fn install_ytdlp() -> Option<std::path::PathBuf> {
    let bundled = std::env::current_exe().ok()?.parent()?.join("../Resources/yt-dlp");
    let dir = dirs::config_dir()?.join("VOE-Browser/bin");
    let target = dir.join("yt-dlp");
    let modified = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if let Some(new) = modified(&bundled) {
        if modified(&target).map_or(true, |old| new > old) {
            std::fs::create_dir_all(&dir).ok()?;
            // Erst daneben kopieren, dann umbenennen: nie eine halbe Datei. fs::copy behaelt
            // auf macOS die alte Aenderungszeit, deshalb per Lesen/Schreiben.
            let tmp = dir.join("yt-dlp.neu");
            std::io::copy(&mut std::fs::File::open(&bundled).ok()?, &mut std::fs::File::create(&tmp).ok()?).ok()?;
            std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o755)).ok()?;
            std::fs::rename(&tmp, &target).ok()?;
        }
    }
    target.exists().then_some(dir)
}

/// Ohne Menue funktionieren Cmd+C/V/X/A/Q in WKWebView nicht.
pub fn menu() -> muda::Result<Menu> {
    let app = Submenu::with_items("VOE Browser", true, &[
        &P::hide(None), &P::hide_others(None), &P::separator(), &P::quit(None),
    ])?;
    let edit = Submenu::with_items("Bearbeiten", true, &[
        &P::undo(None), &P::redo(None), &P::separator(),
        &P::cut(None), &P::copy(None), &P::paste(None), &P::select_all(None),
    ])?;
    let win = Submenu::with_items("Fenster", true, &[
        &P::minimize(None), &P::fullscreen(None), &P::close_window(None),
    ])?;
    let menu = Menu::with_items(&[&app, &edit, &win])?;
    menu.init_for_nsapp();
    Ok(menu)
}

fn read_clipboard() -> String {
    Command::new("/usr/bin/pbpaste")
        .env("LC_CTYPE", "UTF-8")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Wie unter Windows: neue VOE-Links werden als Download angelegt.
pub fn watch_clipboard(manager: Shared, enabled: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            if !enabled.load(Ordering::Relaxed) {
                continue;
            }
            let txt = read_clipboard();
            if txt.is_empty() || txt == last {
                continue;
            }
            last = txt.clone();
            if txt.starts_with("http") && txt.to_lowercase().contains("voe") {
                download::enqueue(&manager, txt);
            }
        }
    });
}

pub fn apply_autostart(on: bool) {
    let Some(home) = dirs::home_dir() else { return };
    let plist = home.join("Library/LaunchAgents/de.voe.browser.plist");
    if !on {
        let _ = std::fs::remove_file(plist);
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let _ = std::fs::create_dir_all(home.join("Library/LaunchAgents"));
    let _ = std::fs::write(plist, format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <plist version=\"1.0\"><dict>\
         <key>Label</key><string>de.voe.browser</string>\
         <key>ProgramArguments</key><array><string>{exe}</string></array>\
         <key>RunAtLoad</key><true/>\
         </dict></plist>\n"));
}

pub fn pick_folder() -> Option<String> {
    let o = Command::new("/usr/bin/osascript")
        .args(["-e", "POSIX path of (choose folder)"])
        .output()
        .ok()?;
    let path = String::from_utf8_lossy(&o.stdout).trim().trim_end_matches('/').to_string();
    (!path.is_empty()).then_some(path)
}

// ----- Globales Kuerzel (Carbon, braucht keine Bedienungshilfen-Freigabe) -----

static HOTKEY: OnceLock<Sender<()>> = OnceLock::new();

#[repr(C)]
struct EventType { class: u32, kind: u32 }
#[repr(C)]
struct HotKeyId { signature: u32, id: u32 }

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, num: usize, types: *const EventType,
                           data: *mut c_void, out: *mut *mut c_void) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: HotKeyId, target: *mut c_void,
                           options: u32, out: *mut *mut c_void) -> i32;
}

extern "C" fn on_hotkey(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
    if let Some(tx) = HOTKEY.get() {
        let _ = tx.send(());
    }
    0
}

/// macOS-Tastencodes (nach Tastenposition, US-Belegung).
fn keycode(key: &str) -> u32 {
    const KEYS: [(&str, u32); 48] = [
        ("A", 0), ("S", 1), ("D", 2), ("F", 3), ("H", 4), ("G", 5), ("Z", 6), ("X", 7), ("C", 8), ("V", 9),
        ("B", 11), ("Q", 12), ("W", 13), ("E", 14), ("R", 15), ("Y", 16), ("T", 17), ("1", 18), ("2", 19),
        ("3", 20), ("4", 21), ("6", 22), ("5", 23), ("9", 25), ("7", 26), ("8", 28), ("0", 29), ("O", 31),
        ("U", 32), ("I", 34), ("P", 35), ("L", 37), ("J", 38), ("K", 40), ("N", 45), ("M", 46),
        ("F1", 122), ("F2", 120), ("F3", 99), ("F4", 118), ("F5", 96), ("F6", 97), ("F7", 98),
        ("F8", 100), ("F9", 101), ("F10", 109), ("F11", 103), ("F12", 111),
    ];
    let k = key.trim().to_uppercase();
    KEYS.iter().find(|(n, _)| *n == k).map(|(_, c)| *c).unwrap_or(9)
}

fn run(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Liest die Kennung aus der lsappinfo-Ausgabe, z. B. bundleID="com.apple.Safari".
fn bundle_id(info: &str) -> &str {
    info.split('"').find(|s| s.contains('.') && !s.contains(char::is_whitespace)).unwrap_or("")
}

/// Protokoll fuer die Fehlersuche (ohne Adressen): ~/Library/Logs/VOE-Browser.log
fn log(text: &str) {
    use std::io::Write;
    let Some(home) = dirs::home_dir() else { return };
    let path = home.join("Library/Logs/VOE-Browser.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{secs} pid={} {text}", std::process::id());
    }
}

fn notify(text: &str) {
    log(&format!("Mitteilung: {text}"));
    let script = "on run a\ndisplay notification (item 1 of a) with title \"VOE Browser\"\nend run";
    run("/usr/bin/osascript", &["-e", script, text]);
}

/// Adresse des aktiven Tabs im Vordergrund-Browser, sonst der Link aus der Zwischenablage.
fn front_url(bundle: &str) -> Result<String, String> {
    let what = match bundle {
        "com.apple.Safari" => "URL of front document",
        "com.google.Chrome" | "com.microsoft.edgemac" | "com.brave.Browser" => "URL of active tab of front window",
        _ => return Ok(read_clipboard()),
    };
    let script = format!("tell application id \"{bundle}\" to get {what}");
    let o = Command::new("/usr/bin/osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        // -1743: Freigabe unter Datenschutz & Sicherheit > Automation fehlt.
        return Err(if String::from_utf8_lossy(&o.stderr).contains("-1743") {
            "Bitte erlauben: Systemeinstellungen > Datenschutz & Sicherheit > Automation > VOE Browser".into()
        } else {
            "Adresse des Browsers konnte nicht gelesen werden".into()
        });
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// `win_mods` im Windows-Format: Alt = 1, Strg = 2, Umschalt = 4.
pub fn start_hotkey(manager: Shared, proxy: EventLoopProxy<UserEvent>, win_mods: u32, key: &str) {
    let (tx, rx) = channel();
    if HOTKEY.set(tx).is_err() {
        return;
    }
    std::thread::spawn(move || {
        for () in rx {
            let front = run("/usr/bin/lsappinfo", &["front"]);
            let info = run("/usr/bin/lsappinfo", &["info", "-only", "bundleid", &front]);
            let bundle = bundle_id(&info);
            log(&format!("Kuerzel gedrueckt, vorne: {bundle}"));
            if bundle == "de.voe.browser" {
                let _ = proxy.send_event(UserEvent::HotkeyDownload);
                continue;
            }
            match front_url(bundle) {
                Ok(url) if url.starts_with("http") => {
                    download::enqueue(&manager, url);
                    notify("Download gestartet");
                }
                Ok(_) => notify("Kein Link gefunden (Browser-Tab oder Zwischenablage)"),
                Err(e) => notify(&e),
            }
        }
    });
    let mut mods = 0;
    if win_mods & 1 != 0 { mods |= 0x0800; } // Option
    if win_mods & 2 != 0 { mods |= 0x1000; } // Control
    if win_mods & 4 != 0 { mods |= 0x0200; } // Umschalt
    unsafe {
        let target = GetApplicationEventTarget();
        let kind = EventType { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
        let mut handler = std::ptr::null_mut();
        let mut hotkey = std::ptr::null_mut();
        let installed = InstallEventHandler(target, on_hotkey, 1, &kind, std::ptr::null_mut(), &mut handler);
        let id = HotKeyId { signature: u32::from_be_bytes(*b"VOEB"), id: 1 };
        let status = RegisterEventHotKey(keycode(key), mods, id, target, 0, &mut hotkey);
        log(&format!("Kuerzel registriert: Taste {key}, mods {mods:#x}, handler {installed}, status {status}"));
        // Windows-artige Tastaturbelegungen (z. B. Karabiner) machen aus Strg die Command-Taste,
        // deshalb hoert das Kuerzel zusaetzlich auf Command statt Control.
        if win_mods & 2 != 0 {
            let cmd_mods = (mods & !0x1000) | 0x0100;
            let id = HotKeyId { signature: u32::from_be_bytes(*b"VOEB"), id: 2 };
            let mut second = std::ptr::null_mut();
            let status = RegisterEventHotKey(keycode(key), cmd_mods, id, target, 0, &mut second);
            log(&format!("Zweites Kuerzel registriert: mods {cmd_mods:#x}, status {status}"));
        }
    }
}
