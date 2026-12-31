//! Demo mode for UI testing and product screenshots: with `CRACKER_DEMO=<file>`
//! the poller shows accounts from a JSON file instead of real ones. No
//! credentials are read, nothing is fetched and the cache isn't touched.
//!
//! Times are minutes relative to when the file is loaded, so the burn trend
//! looks the same on every launch. *Refresh now* reloads the file.
//! See `demo/two-accounts.json` for an example.

use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use serde::Deserialize;

use crate::accounts::Source;
use crate::poller::{AccountUsage, Snapshot, Status};
use crate::sessions::SessionCounts;
use crate::usage::{Usage, Window};

pub const ENV: &str = "CRACKER_DEMO";

/// The demo file, if demo mode is on.
pub fn path_from_env() -> Option<PathBuf> {
    std::env::var_os(ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DemoFile {
    accounts: Vec<DemoAccount>,
}

#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DemoAccount {
    label: String,
    plan: Option<String>,
    /// Marks an `error` account as rate limited (amber refresh button).
    rate_limited: bool,
    status: Status,
    message: Option<String>,
    session: Option<DemoWindow>,
    week: Option<DemoWindow>,
    sessions: DemoSessions,
    /// How old the figures are, e.g. for `cached`/`error` "as of" notes.
    updated_mins_ago: i64,
    /// Weekly % per session % (normally from the history), for the
    /// unreachable-usage hatch on the week bar.
    week_per_session: Option<f64>,
}

impl Default for DemoAccount {
    fn default() -> Self {
        Self {
            label: "demo@example.com".into(),
            plan: Some("Pro".into()),
            rate_limited: false,
            status: Status::Ok,
            message: None,
            session: None,
            week: None,
            sessions: DemoSessions::default(),
            updated_mins_ago: 0,
            week_per_session: None,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DemoWindow {
    percent: f64,
    resets_in_mins: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct DemoSessions {
    active: u32,
    waiting: u32,
    idle: u32,
}

/// Reads the demo file into a snapshot anchored at `now`. Errors become a
/// single account showing the problem, so a typo is visible in the widget.
pub fn snapshot(path: &Path, now: DateTime<Utc>) -> Snapshot {
    let accounts = match std::fs::read_to_string(path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str::<DemoFile>(&t).map_err(|e| e.to_string()))
    {
        Ok(file) => file
            .accounts
            .into_iter()
            .enumerate()
            .map(|(i, a)| to_account(i, a, now))
            .collect(),
        Err(e) => {
            log::warn!("demo file {}: {e}", path.display());
            vec![AccountUsage {
                id: "demo-error".into(),
                label: "Demo file error".into(),
                dir: path.to_string_lossy().into_owned(),
                source: Source::Manual,
                status: Status::Error,
                message: Some(e),
                usage: None,
                updated_at: None,
                plan: None,
                rate_limited: false,
                week_per_session: None,
                sessions: SessionCounts::default(),
            }]
        }
    };
    Snapshot {
        accounts,
        polled_at: Some(now),
        next_fetches: Vec::new(),
    }
}

fn to_account(i: usize, a: DemoAccount, now: DateTime<Utc>) -> AccountUsage {
    let window = |w: Option<DemoWindow>| {
        w.map(|w| Window {
            percent: w.percent,
            resets_at: w.resets_in_mins.and_then(|m| minutes_from(now, m)),
        })
    };
    let has_usage = a.session.is_some() || a.week.is_some();
    AccountUsage {
        id: format!("demo-{i}"),
        label: a.label,
        dir: format!("demo account {}", i + 1),
        source: Source::Detected,
        status: a.status,
        message: a.message,
        usage: has_usage.then(|| Usage {
            session: window(a.session),
            week: window(a.week),
            extra: Vec::new(),
            week_elsewhere: None,
        }),
        updated_at: has_usage
            .then(|| minutes_from(now, a.updated_mins_ago.saturating_neg()))
            .flatten(),
        plan: a.plan,
        rate_limited: a.rate_limited,
        week_per_session: a.week_per_session,
        sessions: SessionCounts {
            active: a.sessions.active,
            waiting: a.sessions.waiting,
            idle: a.sessions.idle,
        },
    }
}

/// `now` plus `mins` (negative: earlier); `None` when out of range, so a
/// typo in the demo file can't crash the app (`panic = "abort"`).
fn minutes_from(now: DateTime<Utc>, mins: i64) -> Option<DateTime<Utc>> {
    now.checked_add_signed(TimeDelta::try_minutes(mins)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_snapshot_relative_to_now() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.json");
        std::fs::write(
            &path,
            r#"{"accounts": [
                {"label": "a@example.com", "sessions": {"active": 2, "waiting": 3, "idle": 1},
                 "session": {"percent": 60, "resetsInMins": 150}, "unknown": 1},
                {"status": "cached", "updatedMinsAgo": 5, "week": {"percent": 10}},
                {"status": "loggedOut", "message": "Not logged in"}
            ]}"#,
        )
        .unwrap();
        let now = Utc::now();
        let snap = snapshot(&path, now);
        let [a, b, c] = &snap.accounts[..] else {
            panic!("expected 3 accounts")
        };

        assert_eq!(a.label, "a@example.com");
        assert_eq!(a.status, Status::Ok);
        assert_eq!(
            a.sessions,
            SessionCounts {
                active: 2,
                waiting: 3,
                idle: 1
            }
        );
        let session = a.usage.as_ref().unwrap().session.as_ref().unwrap();
        assert_eq!(session.percent, 60.0);
        assert_eq!(session.resets_at, Some(now + TimeDelta::minutes(150)));
        assert_eq!(a.updated_at, Some(now));

        assert_eq!(b.label, "demo@example.com");
        assert_eq!(b.status, Status::Cached);
        assert_eq!(b.updated_at, Some(now - TimeDelta::minutes(5)));
        assert!(
            b.usage
                .as_ref()
                .unwrap()
                .week
                .as_ref()
                .unwrap()
                .resets_at
                .is_none()
        );

        assert!(c.usage.is_none() && c.updated_at.is_none());
        assert_eq!(c.message.as_deref(), Some("Not logged in"));
    }

    #[test]
    fn bad_file_shows_error_account() {
        let dir = tempfile::tempdir().unwrap();
        let snap = snapshot(&dir.path().join("missing.json"), Utc::now());
        assert_eq!(snap.accounts.len(), 1);
        assert_eq!(snap.accounts[0].status, Status::Error);
    }

    #[test]
    fn out_of_range_minutes_are_dropped() {
        let now = Utc::now();
        assert_eq!(minutes_from(now, 5), Some(now + TimeDelta::minutes(5)));
        assert_eq!(minutes_from(now, i64::MAX), None);
        assert_eq!(minutes_from(now, i64::MIN.saturating_neg()), None);
    }
}
