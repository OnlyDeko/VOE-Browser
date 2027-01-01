//! macOS-Teile: Menue (fuer Cmd+C/V), PATH, Zwischenablage, Autostart.
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use muda::{Menu, PredefinedMenuItem as P, Submenu};

use crate::download::{self, Shared};

/// Apps aus dem Finder kennen den Homebrew-Pfad nicht (yt-dlp, ffmpeg).
pub fn fix_path() {
    let old = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("/opt/homebrew/bin:/usr/local/bin:{old}"));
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
