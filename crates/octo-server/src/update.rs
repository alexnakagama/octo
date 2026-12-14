//! Asks GitHub for the newest octo release, at most once a day.

use std::fs;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

const RELEASE_URL: &str = "https://api.github.com/repos/alexnakagama/octo/releases/latest";

/// How long an answer, or a failure to get one, is reused. In seconds.
const MAX_AGE: u64 = 24 * 60 * 60;

const TIMEOUT: Duration = Duration::from_secs(5);

/// What the cache file holds, shared by every session.
#[derive(Serialize, Deserialize)]
struct Cache {
    /// Unix time of the last attempt, successful or not.
    checked_at: u64,
    latest: Option<String>,
}

/// The newest released version, from `cache` while it is fresh and from
/// `fetch` otherwise. A failed fetch keeps the previous answer.
pub(crate) fn check(
    cache: &Path,
    now: u64,
    fetch: impl FnOnce() -> Result<String, String>,
) -> Option<String> {
    let old = read(cache);
    if let Some(old) = &old
        && now
            .checked_sub(old.checked_at)
            .is_some_and(|age| age < MAX_AGE)
    {
        return old.latest.clone();
    }
    let latest = match fetch() {
        Ok(latest) => Some(latest),
        Err(error) => {
            tracing::debug!(%error, "release check failed");
            old.and_then(|old| old.latest)
        }
    };
    let new = Cache {
        checked_at: now,
        latest,
    };
    if let Err(error) = write(cache, &new) {
        tracing::debug!(%error, path = %cache.display(), "release cache not saved");
    }
    new.latest
}

/// Fetches the newest release from GitHub. Blocks for up to [`TIMEOUT`].
pub(crate) fn fetch_latest() -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("octo/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let body = agent
        .get(RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .call()
        .and_then(|mut response| response.body_mut().read_to_string())
        .map_err(|error| error.to_string())?;
    parse_latest(&body).ok_or_else(|| "no tag_name in the response".to_string())
}

/// The version named by a GitHub release, without its leading `v`.
fn parse_latest(body: &str) -> Option<String> {
    let release: serde_json::Value = serde_json::from_str(body).ok()?;
    let tag = release.get("tag_name")?.as_str()?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    (!version.is_empty()).then(|| version.to_string())
}

fn read(path: &Path) -> Option<Cache> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write(path: &Path, cache: &Cache) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, serde_json::to_vec(cache)?)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const NOW: u64 = 1_000_000;

    fn cache_with(checked_at: u64, latest: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update.json");
        let cache = Cache {
            checked_at,
            latest: Some(latest.to_string()),
        };
        write(&path, &cache).unwrap();
        (dir, path)
    }

    #[test]
    fn fresh_cache_skips_the_fetch() {
        let (_dir, path) = cache_with(NOW - MAX_AGE + 1, "0.4.0");

        let latest = check(&path, NOW, || panic!("fetched"));

        assert_eq!(latest.as_deref(), Some("0.4.0"));
    }

    #[test]
    fn stale_cache_is_fetched_again() {
        let (_dir, path) = cache_with(NOW - MAX_AGE, "0.4.0");

        let latest = check(&path, NOW, || Ok("0.5.0".to_string()));

        assert_eq!(latest.as_deref(), Some("0.5.0"));
        let saved = read(&path).unwrap();
        assert_eq!(saved.checked_at, NOW);
        assert_eq!(saved.latest.as_deref(), Some("0.5.0"));
    }

    #[test]
    fn a_time_in_the_future_is_stale() {
        let (_dir, path) = cache_with(NOW + 1, "0.4.0");

        let latest = check(&path, NOW, || Ok("0.5.0".to_string()));

        assert_eq!(latest.as_deref(), Some("0.5.0"));
    }

    #[test]
    fn a_failed_fetch_keeps_the_old_answer_and_waits_a_day() {
        let (_dir, path) = cache_with(NOW - MAX_AGE, "0.4.0");

        let latest = check(&path, NOW, || Err("offline".to_string()));

        assert_eq!(latest.as_deref(), Some("0.4.0"));
        let saved = read(&path).unwrap();
        assert_eq!(saved.checked_at, NOW);
        assert_eq!(saved.latest.as_deref(), Some("0.4.0"));
    }

    #[test]
    fn a_corrupt_cache_is_fetched_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("update.json");
        fs::write(&path, "not json").unwrap();

        let latest = check(&path, NOW, || Ok("0.4.0".to_string()));

        assert_eq!(latest.as_deref(), Some("0.4.0"));
        assert!(read(&path).is_some());
    }

    #[test]
    fn a_missing_cache_directory_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("octo").join("update.json");

        check(&path, NOW, || Err("offline".to_string()));

        assert_eq!(read(&path).unwrap().checked_at, NOW);
    }

    #[test]
    fn the_tag_of_a_release_is_its_version() {
        let body = r#"{"tag_name": "v0.4.0", "name": "octo 0.4.0", "draft": false}"#;

        assert_eq!(parse_latest(body).as_deref(), Some("0.4.0"));
        assert_eq!(parse_latest(r#"{"message": "Not Found"}"#), None);
        assert_eq!(parse_latest("<html>"), None);
    }
}
