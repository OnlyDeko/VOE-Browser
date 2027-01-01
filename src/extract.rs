//! Portierung der VOE-Quellenerkennung (voe_dl/sources/*, bait.py, naming-Teile).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};

use crate::decode;

#[derive(Debug, Clone)]
pub enum Source {
    Mp4(String),
    Hls(String),
}

static BAIT_FILES: [&str; 3] = ["bigbuckbunny", "big_buck_bunny_1080_10s_5mb", "bbb.mp4"];
static BAIT_DOMAINS: [&str; 3] = ["test-videos.co.uk", "sample-videos.com", "commondatastorage.googleapis.com"];

pub fn is_bait(src: &str) -> bool {
    let low = src.to_lowercase();
    if BAIT_FILES.iter().any(|f| low.contains(f)) {
        return true;
    }
    BAIT_DOMAINS.iter().any(|d| low.contains(d))
}

static RE_MP4: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(https?://[^\s"']+\.mp4[^\s"']*)"#).unwrap());
static RE_M3U8: Lazy<Regex> = Lazy::new(|| Regex::new(r#"(https?://[^\s"']+\.m3u8[^\s"']*)"#).unwrap());

fn url_from_text(text: &str) -> Option<Source> {
    if let Some(m) = RE_MP4.find(text) {
        if !is_bait(m.as_str()) {
            return Some(Source::Mp4(m.as_str().to_string()));
        }
    }
    if let Some(m) = RE_M3U8.find(text) {
        if !is_bait(m.as_str()) {
            return Some(Source::Hls(m.as_str().to_string()));
        }
    }
    None
}

/// Aus einem JSON-Objekt die Quelle ziehen (direct_access_url / source / mp4 / hls).
fn source_from_json(v: &serde_json::Value) -> Option<Source> {
    let obj = v.as_object()?;
    let allowed = obj.get("direct_access_allowed").and_then(|x| x.as_bool());
    if allowed != Some(false) {
        if let Some(d) = obj.get("direct_access_url").and_then(|x| x.as_str()) {
            if !d.trim().is_empty() {
                return Some(Source::Mp4(d.trim().to_string()));
            }
        }
    }
    if let Some(s) = obj.get("source").and_then(|x| x.as_str()) {
        if !s.trim().is_empty() {
            return Some(Source::Hls(s.trim().to_string()));
        }
    }
    if let Some(m) = obj.get("mp4").and_then(|x| x.as_str()) {
        if !m.trim().is_empty() {
            return Some(Source::Mp4(m.trim().to_string()));
        }
    }
    if let Some(h) = obj.get("hls").and_then(|x| x.as_str()) {
        if !h.trim().is_empty() {
            return Some(Source::Hls(h.trim().to_string()));
        }
    }
    None
}

// ----- Methode 8: obfuskiertes JSON in <script type="application/json"> -----
fn method8(doc: &Html) -> Option<Source> {
    let sel = Selector::parse(r#"script[type="application/json"]"#).ok()?;
    for el in doc.select(&sel) {
        let raw = el.text().collect::<String>();
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some(decoded) = decode::deobfuscate_embedded_json(raw) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded) {
                if let Some(s) = source_from_json(&v) {
                    return Some(s);
                }
            }
            if let Some(s) = url_from_text(&decoded) {
                return Some(s);
            }
        }
    }
    None
}

// ----- Methode 1: "var sources = {...}" -----
fn method1(html: &str) -> Option<Source> {
    let start = html.find("var sources")?;
    let rest = &html[start..];
    let end = rest.find(';')?;
    let mut src = rest[..end].to_string();
    src = src.replace("var sources = ", "");
    src = src.replace('\'', "\"");
    src = src.replace("\\n", "");
    src = src.replace('\\', "");
    if is_bait(&src) {
        return None;
    }
    // letzte Komma entfernen (Python rsplit(",",1))
    if let Some(pos) = src.rfind(',') {
        src.replace_range(pos..pos + 1, "");
    }
    let v: serde_json::Value = serde_json::from_str(&src).ok()?;
    source_from_json(&v)
}

// ----- Methode 2: Script-Tags mit sources-Objekt (Klammern zaehlen) -----
fn method2(doc: &Html) -> Option<Source> {
    let sel = Selector::parse("script").ok()?;
    let patterns = ["var sources", "sources =", "sources:", "\"sources\":", "'sources':"];
    for el in doc.select(&sel) {
        let text = el.text().collect::<String>();
        if text.is_empty() {
            continue;
        }
        for pat in patterns {
            if let Some(start_idx) = text.find(pat) {
                if let Some(brace_idx) = text[start_idx..].find('{').map(|i| i + start_idx) {
                    let bytes = text.as_bytes();
                    let mut depth = 1i32;
                    let mut end = brace_idx + 1;
                    while depth > 0 && end < bytes.len() {
                        match bytes[end] {
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                        end += 1;
                    }
                    if depth == 0 {
                        let json_str = text[brace_idx..end].replace('\'', "\"");
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&json_str) {
                            if let Some(s) = source_from_json(&v) {
                                return Some(s);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

// ----- Methode 3: <video> / <source> Tags -----
fn method3(doc: &Html) -> Option<Source> {
    let vsel = Selector::parse("video").ok()?;
    let ssel = Selector::parse("source").ok()?;
    for video in doc.select(&vsel) {
        if let Some(src) = video.value().attr("src") {
            if !is_bait(src) {
                return Some(Source::Mp4(src.to_string()));
            }
        }
        for s in video.select(&ssel) {
            if let Some(src) = s.value().attr("src") {
                if is_bait(src) {
                    continue;
                }
                let ty = s.value().attr("type").unwrap_or("");
                if ty.contains("m3u8") || ty.contains("hls") {
                    return Some(Source::Hls(src.to_string()));
                }
                return Some(Source::Mp4(src.to_string()));
            }
        }
    }
    None
}

// ----- Methode 4: direkte m3u8/mp4 im HTML -----
fn method4(html: &str) -> Option<Source> {
    url_from_text(html)
}

// ----- Methode 5: base64-Blobs -----
static RE_B64: Lazy<Regex> = Lazy::new(|| Regex::new(r"base64[,:]([A-Za-z0-9+/=]+)").unwrap());
fn method5(html: &str) -> Option<Source> {
    for cap in RE_B64.captures_iter(html) {
        if let Ok(bytes) = STANDARD.decode(cap[1].as_bytes()) {
            if let Ok(decoded) = String::from_utf8(bytes) {
                if decoded.contains(".mp4") {
                    return Some(Source::Mp4(decoded));
                } else if decoded.contains(".m3u8") {
                    return Some(Source::Hls(decoded));
                }
            }
        }
    }
    None
}

// ----- Methode 6: a168c -----
static RE_A168C: Lazy<Regex> = Lazy::new(|| Regex::new(r"a168c\s*=\s*'([^']+)'").unwrap());
fn method6(html: &str) -> Option<Source> {
    let cap = RE_A168C.captures(html)?;
    let cleaned = decode::clean_base64(&cap[1])?;
    let bytes = STANDARD.decode(cleaned.as_bytes()).ok()?;
    let decoded: String = String::from_utf8(bytes).ok()?.chars().rev().collect();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded) {
        if let Some(s) = source_from_json(&v) {
            return Some(s);
        }
    }
    url_from_text(&decoded)
}

// ----- Methode 7: MKGMa -----
static RE_MKGMA: Lazy<Regex> = Lazy::new(|| Regex::new(r#"MKGMa="(.*?)""#).unwrap());
fn method7(html: &str) -> Option<Source> {
    let cap = RE_MKGMA.captures(html)?;
    let step1 = decode::rot13(&cap[1]);
    let step2 = step1.replace('_', "");
    let step3 = String::from_utf8(STANDARD.decode(step2.as_bytes()).ok()?).ok()?;
    let step4 = decode::shift_chars(&step3, 3);
    let step5: String = step4.chars().rev().collect();
    let decoded = String::from_utf8(STANDARD.decode(step5.as_bytes()).ok()?).ok()?;
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&decoded) {
        if let Some(s) = source_from_json(&v) {
            return Some(s);
        }
    }
    url_from_text(&decoded)
}

/// Fuehrt alle Methoden in der Reihenfolge von SOURCE_METHODS aus.
pub fn find_sources(html: &str) -> Option<Source> {
    let doc = Html::parse_document(html);
    method8(&doc)
        .or_else(|| method1(html))
        .or_else(|| method2(&doc))
        .or_else(|| method3(&doc))
        .or_else(|| method4(html))
        .or_else(|| method5(html))
        .or_else(|| method6(html))
        .or_else(|| method7(html))
}

/// Titel aus meta og:title / twitter:title / title oder <title>.
pub fn extract_name(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    for key in ["og:title", "twitter:title", "title"] {
        if let Ok(sel) = Selector::parse(&format!(r#"meta[property="{}"]"#, key)) {
            if let Some(el) = doc.select(&sel).next() {
                if let Some(c) = el.value().attr("content") {
                    if !c.trim().is_empty() {
                        return Some(c.trim().to_string());
                    }
                }
            }
        }
        if let Ok(sel) = Selector::parse(&format!(r#"meta[name="{}"]"#, key)) {
            if let Some(el) = doc.select(&sel).next() {
                if let Some(c) = el.value().attr("content") {
                    if !c.trim().is_empty() {
                        return Some(c.trim().to_string());
                    }
                }
            }
        }
    }
    if let Ok(sel) = Selector::parse("title") {
        if let Some(el) = doc.select(&sel).next() {
            let t = el.text().collect::<String>();
            if !t.trim().is_empty() {
                return Some(t.trim().to_string());
            }
        }
    }
    None
}

/// Erster brauchbarer iframe (fuer Fallback-Rekursion), absolut gemacht.
pub fn find_iframe_url(html: &str, base: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("iframe").ok()?;
    for el in doc.select(&sel) {
        let raw = el.value().attr("src").unwrap_or("").trim();
        if raw.is_empty() {
            continue;
        }
        let low = raw.to_lowercase();
        if low.starts_with("about:") || low.starts_with("javascript:")
            || low.starts_with("data:") || low.starts_with("blob:") || low.starts_with('#')
        {
            continue;
        }
        let abs = crate::download::join_url(base, raw);
        if abs.starts_with("http") {
            return Some(abs);
        }
    }
    None
}
