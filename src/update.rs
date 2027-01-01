//! Prueft beim Start, ob es im Repo p4ul17/voe-dl einen neueren Commit gibt,
//! und meldet das an die UI. Aendert NICHTS automatisch am Code.
use tao::event_loop::EventLoopProxy;

use crate::UserEvent;

pub fn check(proxy: EventLoopProxy<UserEvent>) {
    std::thread::spawn(move || {
        let cl = match reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let resp = cl
            .get("https://api.github.com/repos/p4ul17/voe-dl/commits?per_page=1")
            .header("User-Agent", "VOE-Browser")
            .header("Accept", "application/vnd.github+json")
            .send();
        if let Ok(r) = resp {
            if let Ok(body) = r.text() {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                    if let Some(c0) = v.get(0) {
                        let sha = c0.get("sha").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let date = c0
                            .get("commit")
                            .and_then(|c| c.get("committer"))
                            .and_then(|c| c.get("date"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !sha.is_empty() {
                            let _ = proxy.send_event(UserEvent::VoeUpdate(sha, date));
                        }
                    }
                }
            }
        }
    });
}
