//! Richtet den Browser selbst ein: laedt yt-dlp und ffmpeg beim ersten Start in
//! einen eigenen Ordner (%LOCALAPPDATA%\VOE-Browser\bin), damit nichts im PATH liegen muss.
use std::fs;
use std::path::{Path, PathBuf};

pub fn bin_dir() -> PathBuf {
    let mut p = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    p.push("VOE-Browser");
    p.push("bin");
    let _ = fs::create_dir_all(&p);
    p
}
pub fn ytdlp_path() -> PathBuf { bin_dir().join("yt-dlp.exe") }
pub fn ffmpeg_path() -> PathBuf { bin_dir().join("ffmpeg.exe") }
pub fn ffprobe_path() -> PathBuf { bin_dir().join("ffprobe.exe") }

fn download_to(url: &str, dst: &Path) -> bool {
    let cl = match reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(900))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let mut resp = match cl.get(url).header("User-Agent", "VOE-Browser").send() {
        Ok(r) => r,
        Err(_) => return false,
    };
    if !resp.status().is_success() {
        return false;
    }
    let tmp = dst.with_extension("part");
    let mut f = match fs::File::create(&tmp) {
        Ok(f) => f,
        Err(_) => return false,
    };
    if std::io::copy(&mut resp, &mut f).is_err() {
        return false;
    }
    drop(f);
    fs::rename(&tmp, dst).is_ok()
}

/// Im Hintergrund fehlende Werkzeuge nachladen. Stoert den Start nicht.
#[cfg(windows)]
pub fn ensure_tools() {
    std::thread::spawn(|| {
        let yt = ytdlp_path();
        if !yt.exists() {
            let _ = download_to(
                "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
                &yt,
            );
        }
        if !ffmpeg_path().exists() || !ffprobe_path().exists() {
            let _ = fetch_ffmpeg();
        }
    });
}
#[cfg(not(windows))]
pub fn ensure_tools() {}

/// ffmpeg.exe und ffprobe.exe aus dem BtbN-Release-Zip ziehen.
#[cfg(windows)]
fn fetch_ffmpeg() -> bool {
    let url = "https://github.com/BtbN/FFmpeg-Builds/releases/latest/download/ffmpeg-master-latest-win64-gpl.zip";
    let zip_tmp = bin_dir().join("ffmpeg.zip");
    if !download_to(url, &zip_tmp) {
        return false;
    }
    let file = match fs::File::open(&zip_tmp) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut archive = match zip::ZipArchive::new(file) {
        Ok(z) => z,
        Err(_) => return false,
    };
    let mut ok = false;
    for i in 0..archive.len() {
        let mut entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().replace('\\', "/");
        let target = if name.ends_with("/bin/ffmpeg.exe") {
            Some(ffmpeg_path())
        } else if name.ends_with("/bin/ffprobe.exe") {
            Some(ffprobe_path())
        } else {
            None
        };
        if let Some(t) = target {
            if let Ok(mut out) = fs::File::create(&t) {
                if std::io::copy(&mut entry, &mut out).is_ok() {
                    ok = true;
                }
            }
        }
    }
    let _ = fs::remove_file(&zip_tmp);
    ok
}
