//! Portierung von voe_dl/decoding.py (rot13, Muster entfernen, Shift, Base64).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

pub fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| {
            let o = c as u32;
            if (65..=90).contains(&o) {
                char::from_u32((o - 65 + 13) % 26 + 65).unwrap_or(c)
            } else if (97..=122).contains(&o) {
                char::from_u32((o - 97 + 13) % 26 + 97).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

pub fn replace_patterns(txt: &str) -> String {
    let mut s = txt.to_string();
    for pat in ["@$", "^^", "~@", "%?", "*~", "!!", "#&"] {
        s = s.replace(pat, "");
    }
    s
}

/// chr(ord(c) - shift) pro Zeichen (Dekodierung).
pub fn shift_chars(text: &str, shift: u32) -> String {
    text.chars()
        .map(|c| char::from_u32((c as u32).wrapping_sub(shift)).unwrap_or(c))
        .collect()
}

/// Base64 mit sicherem Padding, utf-8 mit Ersatzzeichen (wie Python errors="replace").
pub fn safe_b64_decode(s: &str) -> Option<String> {
    let mut s = s.to_string();
    let pad = s.len() % 4;
    if pad != 0 {
        s.push_str(&"=".repeat(4 - pad));
    }
    let bytes = STANDARD.decode(s.as_bytes()).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Entfernt Backslashes, fuegt Padding hinzu (wie clean_base64 in Python).
pub fn clean_base64(s: &str) -> Option<String> {
    let mut s = s.replace('\\', "");
    let pad = s.len() % 4;
    if pad != 0 {
        s.push_str(&"=".repeat(4 - pad));
    }
    // Gueltigkeit pruefen
    if STANDARD.decode(s.as_bytes()).is_err() {
        return None;
    }
    Some(s)
}

fn reverse_str(s: &str) -> String {
    s.chars().rev().collect()
}

/// deobfuscate_embedded_json: arr[0] aus JSON-Array, dann mehrstufig entschluesseln.
/// Gibt den entschluesselten String zurueck (JSON oder Klartext), Aufrufer parst weiter.
pub fn deobfuscate_embedded_json(raw_json: &str) -> Option<String> {
    let arr: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    let obf = arr.as_array()?.first()?.as_str()?;

    let step1 = rot13(obf);
    let step2 = replace_patterns(&step1);
    let step3 = safe_b64_decode(&step2)?;
    let step4 = shift_chars(&step3, 3);
    let step5 = reverse_str(&step4);
    let step6 = safe_b64_decode(&step5)?;
    Some(step6)
}
