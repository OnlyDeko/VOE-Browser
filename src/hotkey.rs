//! Globales Tastenkuerzel Strg+Alt+V (Windows): holt die Adresse aus dem
//! Vordergrund-Browser (Edge/Chrome/...) ueber die Zwischenablage und startet den Download.
use std::ptr::null_mut;

use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{keybd_event, RegisterHotKey, KEYEVENTF_KEYUP, MOD_NOREPEAT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageW, GetWindowTextW, MSG, WM_HOTKEY,
};
use tao::event_loop::EventLoopProxy;

use crate::download::{self, Shared};
use crate::UserEvent;

const VK_CONTROL: u8 = 0x11;
const VK_MENU: u8 = 0x12;   // Alt
const VK_SHIFT: u8 = 0x10;
const VK_LWIN: u8 = 0x5B;
const VK_L: u8 = 0x4C;
const VK_C: u8 = 0x43;
const CF_UNICODETEXT: u32 = 13;

pub fn start(manager: Shared, proxy: EventLoopProxy<UserEvent>, modifiers: u32, vk: u32) {
    std::thread::spawn(move || unsafe { run(manager, proxy, modifiers, vk) });
}

unsafe fn is_our_window() -> bool {
    let hwnd = GetForegroundWindow();
    if hwnd.is_null() {
        return false;
    }
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if n <= 0 {
        return false;
    }
    String::from_utf16_lossy(&buf[..n as usize]).starts_with("VOE Browser")
}

unsafe fn run(manager: Shared, proxy: EventLoopProxy<UserEvent>, modifiers: u32, vk: u32) {
    // hwnd = NULL: WM_HOTKEY geht an diesen Thread. id = 1.
    if RegisterHotKey(null_mut(), 1, modifiers | MOD_NOREPEAT, vk) == 0 {
        return; // Kombination evtl. schon belegt
    }
    let mut msg: MSG = std::mem::zeroed();
    loop {
        let r = GetMessageW(&mut msg, null_mut(), 0, 0);
        if r <= 0 {
            break;
        }
        if msg.message == WM_HOTKEY {
            if is_our_window() {
                // Eigenes Fenster vorne: aktuellen Tab laden (wie der Download-Knopf)
                let _ = proxy.send_event(UserEvent::HotkeyDownload);
            } else if let Some(url) = grab_url() {
                if url.starts_with("http") {
                    download::enqueue(&manager, url);
                }
            }
        }
    }
}

unsafe fn key(vk: u8, up: bool) {
    keybd_event(vk, 0, if up { KEYEVENTF_KEYUP } else { 0 }, 0);
}

unsafe fn combo(modk: u8, k: u8) {
    key(modk, false);
    key(k, false);
    key(k, true);
    key(modk, true);
}

/// Adressleiste fokussieren (Strg+L) und kopieren (Strg+C), dann Zwischenablage lesen.
unsafe fn grab_url() -> Option<String> {
    // Vom Hotkey evtl. noch gedrueckte Modifier freigeben, sonst verfaelschen sie Strg+L/Strg+C.
    for vk in [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN] {
        key(vk, true);
    }
    std::thread::sleep(std::time::Duration::from_millis(70));
    combo(VK_CONTROL, VK_L);
    std::thread::sleep(std::time::Duration::from_millis(150));
    combo(VK_CONTROL, VK_C);
    std::thread::sleep(std::time::Duration::from_millis(170));
    read_clipboard()
}

unsafe fn read_clipboard() -> Option<String> {
    if OpenClipboard(null_mut()) == 0 {
        return None;
    }
    let h = GetClipboardData(CF_UNICODETEXT);
    let mut out = None;
    if !h.is_null() {
        let ptr = GlobalLock(h) as *const u16;
        if !ptr.is_null() {
            let mut len = 0usize;
            while *ptr.add(len) != 0 {
                len += 1;
            }
            out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len)));
            GlobalUnlock(h);
        }
    }
    CloseClipboard();
    out.map(|s| s.trim().to_string())
}

/// Ueberwacht die Zwischenablage: neue VOE-Links werden automatisch als Download angelegt,
/// solange `enabled` true ist.
pub fn watch_clipboard(manager: Shared, enabled: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::Ordering;
    std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            if !enabled.load(Ordering::Relaxed) {
                continue;
            }
            let txt = unsafe { read_clipboard() }.unwrap_or_default();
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
