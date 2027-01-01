//! The usage reading Claude Code saves in `.claude.json`
//! (`cachedUsageUtilization`), so Cracker can show it instead of asking the
//! usage endpoint again. Claude Code calls the same endpoint with the same
//! login, and both share its rate limit. Read only; the field is
//! undocumented, so anything unexpected means "no reading" and Cracker
//! fetches as usual.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;

use crate::accounts::DEFAULT_DIR;
use crate::usage::{self, Usage};

const FILE: &str = ".claude.json";
const FIELD: &str = "cachedUsageUtilization";
/// Readings stamped further ahead than this are ignored (clock skew).
const MAX_AHEAD: TimeDelta = TimeDelta::minutes(1);

/// Where Claude Code keeps `.claude.json` for a config folder: inside it
/// (with `CLAUDE_CONFIG_DIR`), and for the default `~/.claude` next to it,
/// at `~/.claude.json`.
pub fn claude_json_paths(dir: &Path, home: &Path) -> Vec<PathBuf> {
    let mut paths = vec![dir.join(FILE)];
    if dir == home.join(DEFAULT_DIR) {
        paths.push(home.join(FILE));
    }
    paths
}

/// Parsed `.claude.json` files, kept until the file's modification time or
/// size changes (the file can be large and is read for every account on
/// every pass).
static PARSED: LazyLock<Mutex<Parsed>> = LazyLock::new(Mutex::default);

/// Per file: when it was parsed (modification time and size) and the result.
type Parsed = HashMap<PathBuf, (Stamp, Arc<Value>)>;
/// A file's modification time and size.
type Stamp = (SystemTime, u64);

/// The parts of a `.claude.json` Cracker uses (`oauthAccount` and the usage
/// reading), parsed again only when the file changed. `None` if it's missing
/// or unreadable.
pub fn load(path: &Path) -> Option<Arc<Value>> {
    let meta = std::fs::metadata(path).ok()?;
    let stamp = meta.modified().ok().map(|t| (t, meta.len()));
    if let Some(stamp) = stamp
        && let Some((seen, json)) = PARSED.lock().unwrap().get(path)
        && *seen == stamp
    {
        return Some(json.clone());
    }
    let parsed = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .map(|full| {
            let mut kept = serde_json::Map::new();
            for key in ["oauthAccount", FIELD] {
                if let Some(v) = full.get(key) {
                    kept.insert(key.to_owned(), v.clone());
                }
            }
            Arc::new(Value::Object(kept))
        });
    let mut cache = PARSED.lock().unwrap();
    match (&parsed, stamp) {
        (Some(json), Some(stamp)) => {
            cache.insert(path.to_owned(), (stamp, json.clone()));
        }
        _ => {
            cache.remove(path);
        }
    }
    parsed
}

/// A usage reading Claude Code made.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub fetched_at: DateTime<Utc>,
    pub usage: Usage,
}

/// The newest valid reading for the folder, if any.
pub fn read(dir: &Path, home: &Path, now: DateTime<Utc>) -> Option<Reading> {
    claude_json_paths(dir, home)
        .iter()
        .filter_map(|p| read_file(p, now))
        .max_by_key(|r| r.fetched_at)
}

fn read_file(path: &Path, now: DateTime<Utc>) -> Option<Reading> {
    let json = load(path)?;
    parse(&json, now)
}

fn parse(json: &Value, now: DateTime<Utc>) -> Option<Reading> {
    let cached = json.get(FIELD)?;
    let fetched_at = fetched_at(cached)?;
    if fetched_at > now + MAX_AHEAD {
        return None;
    }
    // A reading for another login (switched accounts) doesn't count.
    let owner = cached.get("accountUuid").and_then(Value::as_str);
    let account = json
        .pointer("/oauthAccount/accountUuid")
        .and_then(Value::as_str);
    if let (Some(a), Some(b)) = (owner, account)
        && a != b
    {
        return None;
    }
    let utilization = cached.get("utilization").filter(|u| u.is_object())?;
    let usage = usage::parse(utilization);
    // Nothing we show: treat as no reading.
    if usage.session.is_none() && usage.week.is_none() {
        return None;
    }
    Some(Reading { fetched_at, usage })
}

fn fetched_at(cached: &Value) -> Option<DateTime<Utc>> {
    let ms = cached.get("fetchedAtMs")?;
    let ms = ms.as_i64().or_else(|| ms.as_f64().map(|f| f as i64))?;
    DateTime::from_timestamp_millis(ms)
}

/// Spots new Claude Code readings between poll passes: re-reads a file only
/// when its modification time changed.
#[derive(Debug, Default)]
pub struct Watch {
    /// Per file: modification time and reading time last seen.
    seen: HashMap<PathBuf, (SystemTime, Option<DateTime<Utc>>)>,
}

impl Watch {
    /// Whether any of these folders has a reading newer than when last
    /// checked (a file seen for the first time doesn't count: the poll pass
    /// reads it anyway).
    pub fn changed<'a>(&mut self, dirs: impl IntoIterator<Item = &'a Path>, home: &Path) -> bool {
        let mut changed = false;
        let mut keep = Vec::new();
        for dir in dirs {
            for path in claude_json_paths(dir, home) {
                let Some(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()).ok() else {
                    continue;
                };
                keep.push(path.clone());
                let prev = self.seen.get(&path).copied();
                if prev.is_some_and(|(t, _)| t == mtime) {
                    continue;
                }
                let at = load(&path)
                    .as_ref()
                    .and_then(|j| j.get(FIELD))
                    .and_then(fetched_at);
                if let Some((_, before)) = prev
                    && at.is_some()
                    && at > before
                {
                    changed = true;
                }
                self.seen.insert(path, (mtime, at));
            }
        }
        self.seen.retain(|p, _| keep.contains(p));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn load_keeps_a_parse_until_the_file_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE);
        let email = |v: &Value| v.pointer("/oauthAccount/emailAddress").cloned();
        std::fs::write(
            &path,
            r#"{"oauthAccount":{"emailAddress":"a@x"},"projects":{"big":1}}"#,
        )
        .unwrap();
        let first = load(&path).unwrap();
        assert_eq!(email(&first), Some(json!("a@x")));
        // Only the used parts are kept.
        assert!(first.get("projects").is_none());
        assert!(Arc::ptr_eq(&first, &load(&path).unwrap()));

        std::fs::write(&path, r#"{"oauthAccount":{"emailAddress":"bb@x"}}"#).unwrap();
        assert_eq!(email(&load(&path).unwrap()), Some(json!("bb@x")));
        std::fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(load(&path).is_none());
    }

    const NOW_MS: i64 = 1_797_579_017_291;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp_millis(NOW_MS).unwrap()
    }

    fn file(fetched_ms: i64, owner: &str, account: &str) -> Value {
        json!({
            "oauthAccount": {"accountUuid": account, "emailAddress": "me@example.com"},
            "cachedUsageUtilization": {
                "fetchedAtMs": fetched_ms,
                "accountUuid": owner,
                "utilization": {
                    "five_hour": {"utilization": 11, "utilization_precise": 10.1,
                                  "resets_at": "2026-12-18T12:10:00+00:00"},
                    "seven_day": {"utilization": 41, "resets_at": "2026-12-23T00:00:00+00:00"},
                    "limits": [{"kind": "session"}],
                    "meter": {"warning": 75}
                }
            }
        })
    }

    #[test]
    fn reads_a_matching_reading() {
        let r = parse(&file(NOW_MS - 60_000, "a", "a"), now()).unwrap();
        assert_eq!(r.fetched_at.timestamp_millis(), NOW_MS - 60_000);
        assert_eq!(r.usage.session.unwrap().percent, 11.0);
        assert_eq!(r.usage.week.unwrap().percent, 41.0);
    }

    #[test]
    fn rejects_other_logins_future_times_and_odd_shapes() {
        assert!(parse(&file(NOW_MS, "a", "b"), now()).is_none());
        assert!(parse(&file(NOW_MS + 5 * 60_000, "a", "a"), now()).is_none());
        // Missing owner or login: accepted.
        let mut j = file(NOW_MS, "a", "a");
        j["oauthAccount"] = Value::Null;
        assert!(parse(&j, now()).is_some());
        for bad in [
            json!({}),
            json!({"cachedUsageUtilization": null}),
            json!({"cachedUsageUtilization": {"fetchedAtMs": "soon", "utilization": {}}}),
            json!({"cachedUsageUtilization": {"fetchedAtMs": NOW_MS, "utilization": 5}}),
            json!({"cachedUsageUtilization": {"fetchedAtMs": NOW_MS, "utilization": {"five_hour": null}}}),
        ] {
            assert!(parse(&bad, now()).is_none(), "{bad}");
        }
    }

    #[test]
    fn default_folder_reads_the_home_file() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(DEFAULT_DIR);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(
            home.path().join(FILE),
            file(NOW_MS - 1000, "a", "a").to_string(),
        )
        .unwrap();
        // An older one inside the folder loses.
        std::fs::write(dir.join(FILE), file(NOW_MS - 9000, "a", "a").to_string()).unwrap();
        let r = read(&dir, home.path(), now()).unwrap();
        assert_eq!(r.fetched_at.timestamp_millis(), NOW_MS - 1000);

        // Another folder only reads its own file.
        let other = home.path().join(".claude-work");
        std::fs::create_dir(&other).unwrap();
        assert!(read(&other, home.path(), now()).is_none());
    }

    #[test]
    fn watch_reports_only_newer_readings() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude-work");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join(FILE);
        let write = |ms: i64, mtime_secs: u64| {
            std::fs::write(&path, file(ms, "a", "a").to_string()).unwrap();
            let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(mtime_secs);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(t)
                .unwrap();
        };
        let mut w = Watch::default();
        let dirs = [dir.as_path()];
        write(1000, 10);
        assert!(!w.changed(dirs, home.path()), "first sight");
        assert!(!w.changed(dirs, home.path()), "unchanged");
        write(1000, 20);
        assert!(!w.changed(dirs, home.path()), "same reading, other write");
        write(2000, 30);
        assert!(w.changed(dirs, home.path()));
        assert!(!w.changed(dirs, home.path()));
    }
}
