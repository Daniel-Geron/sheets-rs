//! "A new version is out": asks GitHub for the latest release, at most once a day.
//! The request carries nothing about you: no account, no spreadsheet, just the app's name.

use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/Daniel-Geron/sheets-rs/releases/latest";
const RELEASES: &str = "https://github.com/Daniel-Geron/sheets-rs/releases/";

/// A release newer than this build: (version tag, release page).
pub fn latest() -> Option<(String, String)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("sheets-rs")
        .build()
        .into();
    let mut resp = agent.get(LATEST).header("Accept", "application/vnd.github+json").call().ok()?;
    if resp.status() != 200 {
        return None;
    }
    let body = resp.body_mut().with_config().limit(1024 * 1024).read_to_string().ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let tag = v["tag_name"].as_str()?.to_string();
    // only ever open this project's own release pages
    let url = v["html_url"].as_str().filter(|u| u.starts_with(RELEASES)).unwrap_or(RELEASES).to_string();
    newer(env!("CARGO_PKG_VERSION"), &tag).then_some((tag, url))
}

/// Is `tag` ("v0.2.0") a later version than `current` ("0.1.1")? Pre-releases ("-beta") don't count.
pub fn newer(current: &str, tag: &str) -> bool {
    let parse = |s: &str| -> Option<Vec<u64>> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        if s.contains('-') {
            return None;
        }
        s.split('.').map(|p| p.parse().ok()).collect()
    };
    match (parse(current), parse(tag)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            b > a
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::newer;

    #[test]
    fn versions() {
        assert!(newer("0.1.1", "v0.2.0"));
        assert!(newer("0.1.1", "v0.1.10"));
        assert!(newer("0.1", "0.1.1"));
        assert!(!newer("0.1.1", "v0.1.1"));
        assert!(!newer("0.2.0", "v0.1.9"));
        assert!(!newer("0.1.1", "v0.3.0-beta"));
        assert!(!newer("0.1.1", "nightly"));
    }
}
