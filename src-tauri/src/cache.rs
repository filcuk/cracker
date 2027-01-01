//! Last good figures and backoff state per account, saved to
//! `<app cache dir>/usage.json` so a restart can show them right away and
//! doesn't poll again too soon (which can get the account rate limited).
//! Holds no tokens.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::usage::Usage;

pub const FILE: &str = "usage.json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Cache {
    /// Keyed by account id (folder path).
    pub accounts: HashMap<String, CachedAccount>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CachedAccount {
    pub usage: Option<Usage>,
    pub updated_at: Option<DateTime<Utc>>,
    /// Last request to the usage endpoint, successful or not. Older files
    /// lack it; `updated_at` stands in.
    pub fetched_at: Option<DateTime<Utc>>,
    /// Don't poll before this (after errors or a rate limit).
    pub retry_at: Option<DateTime<Utc>>,
    pub failures: u32,
    pub rate_limited: bool,
    /// Rate-limit cooldown steps left (see `poller::COOLDOWN_STEPS`).
    pub penalty: u32,
}

/// Missing or invalid files give an empty cache.
pub fn load(path: &Path) -> Cache {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
            log::warn!("ignoring invalid cache file {}: {e}", path.display());
            Cache::default()
        }),
        Err(_) => Cache::default(),
    }
}

pub fn save(path: &Path, cache: &Cache) {
    if let Err(e) = crate::settings::write_json(path, cache) {
        log::warn!("failed to save cache to {}: {e}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Window;

    #[test]
    fn round_trip_and_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join(FILE);
        assert_eq!(load(&path), Cache::default());

        let cache = Cache {
            accounts: HashMap::from([(
                "/home/x/.claude".into(),
                CachedAccount {
                    usage: Some(Usage {
                        session: Some(Window {
                            percent: 12.5,
                            resets_at: Some(Utc::now()),
                        }),
                        week: None,
                        extra: Vec::new(),
                        week_elsewhere: None,
                    }),
                    updated_at: Some(Utc::now()),
                    fetched_at: Some(Utc::now()),
                    retry_at: None,
                    failures: 2,
                    rate_limited: true,
                    penalty: 3,
                },
            )]),
        };
        save(&path, &cache);
        assert_eq!(load(&path), cache);

        std::fs::write(&path, "not json").unwrap();
        assert_eq!(load(&path), Cache::default());
    }
}
