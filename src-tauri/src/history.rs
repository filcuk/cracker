//! Usage history: every successful fetch is appended to an SQLite database
//! (`<app data dir>/history.sqlite3`), for later use such as charts. Rows older
//! than the retention setting are pruned; 0 days keeps everything. Holds no
//! tokens. If the database can't be opened, history is skipped (logged) and
//! the app works as normal.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, params};

use crate::usage::{Usage, Window};

pub const FILE: &str = "history.sqlite3";
/// Stored in `PRAGMA user_version`; bump with a migration when the schema changes.
const SCHEMA_VERSION: i64 = 1;

/// Times are Unix milliseconds (UTC); percentages 0–100. A missing window
/// (e.g. no weekly figure) is `NULL`. `account` is the account id (its
/// Claude config folder path), the same key as settings and the cache.
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS usage (
        account           TEXT    NOT NULL,
        fetched_at        INTEGER NOT NULL,
        session_percent   REAL,
        session_resets_at INTEGER,
        week_percent      REAL,
        week_resets_at    INTEGER
    );
    CREATE INDEX IF NOT EXISTS usage_account_time ON usage (account, fetched_at);
    CREATE INDEX IF NOT EXISTS usage_time ON usage (fetched_at);
";

pub struct History {
    conn: Mutex<Option<Connection>>,
    /// Days to keep; 0 = forever.
    retention_days: AtomicU32,
    /// Record figures from the usage endpoint (Settings: *Track usage*).
    track_usage: AtomicBool,
    /// Record local Claude Code session data (Settings: *Track sessions*).
    track_sessions: AtomicBool,
}

impl History {
    /// Opens (or creates) `dir/history.sqlite3` and prunes it. `None` or an
    /// error gives a history that records nothing.
    pub fn open(dir: Option<PathBuf>, retention_days: u32) -> Self {
        let conn = dir.and_then(|dir| {
            let path = dir.join(FILE);
            open_db(&path)
                .inspect_err(|e| log::warn!("usage history disabled ({}): {e}", path.display()))
                .ok()
        });
        let history = Self {
            conn: Mutex::new(conn),
            retention_days: AtomicU32::new(retention_days),
            track_usage: AtomicBool::new(true),
            track_sessions: AtomicBool::new(true),
        };
        history.prune(Utc::now());
        history
    }

    /// Appends one fetch and drops rows past the retention period. Does
    /// nothing while usage tracking is off.
    pub fn record(&self, account: &str, fetched_at: DateTime<Utc>, usage: &Usage) {
        if !self.track_usage.load(Ordering::Relaxed) {
            return;
        }
        let (sp, sr) = columns(usage.session.as_ref());
        let (wp, wr) = columns(usage.week.as_ref());
        self.with_conn("record usage history", |c| {
            c.execute(
                "INSERT INTO usage (account, fetched_at, session_percent, session_resets_at,
                                    week_percent, week_resets_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![account, fetched_at.timestamp_millis(), sp, sr, wp, wr],
            )
            .map(drop)
        });
        self.prune(fetched_at);
    }

    /// New retention from settings; applied right away.
    pub fn set_retention(&self, days: u32) {
        self.retention_days.store(days, Ordering::Relaxed);
        self.prune(Utc::now());
    }

    /// Which groups to record, from settings; applied right away. Turning one
    /// off keeps what was already recorded (retention still prunes it).
    pub fn set_tracking(&self, usage: bool, sessions: bool) {
        self.track_usage.store(usage, Ordering::Relaxed);
        self.track_sessions.store(sessions, Ordering::Relaxed);
    }

    fn prune(&self, now: DateTime<Utc>) {
        let days = self.retention_days.load(Ordering::Relaxed);
        if days == 0 {
            return;
        }
        let Some(cutoff) = now.checked_sub_signed(TimeDelta::days(i64::from(days))) else {
            return;
        };
        self.with_conn("prune usage history", |c| {
            c.execute(
                "DELETE FROM usage WHERE fetched_at < ?1",
                params![cutoff.timestamp_millis()],
            )
            .map(drop)
        });
    }

    fn with_conn(&self, what: &str, f: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
        if let Some(conn) = self.conn.lock().unwrap().as_ref()
            && let Err(e) = f(conn)
        {
            log::warn!("failed to {what}: {e}");
        }
    }
}

fn open_db(path: &std::path::Path) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(conn)
}

fn columns(w: Option<&Window>) -> (Option<f64>, Option<i64>) {
    (
        w.map(|w| w.percent),
        w.and_then(|w| w.resets_at).map(|t| t.timestamp_millis()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(session: f64) -> Usage {
        Usage {
            session: Some(Window {
                percent: session,
                resets_at: Some(Utc::now()),
            }),
            week: None,
        }
    }

    fn rows(dir: &std::path::Path) -> Vec<(String, i64, Option<f64>, Option<f64>)> {
        let conn = Connection::open(dir.join(FILE)).unwrap();
        let mut stmt = conn
            .prepare("SELECT account, fetched_at, session_percent, week_percent FROM usage ORDER BY fetched_at")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn records_and_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested");
        let now = Utc::now();
        History::open(Some(path.clone()), 90).record("/a", now, &usage(12.5));
        History::open(Some(path.clone()), 90).record(
            "/b",
            now + TimeDelta::seconds(1),
            &usage(40.0),
        );

        let r = rows(&path);
        assert_eq!(r.len(), 2);
        assert_eq!(
            r[0],
            ("/a".into(), now.timestamp_millis(), Some(12.5), None)
        );
        assert_eq!(r[1].0, "/b");
    }

    #[test]
    fn prunes_past_retention_and_zero_keeps_all() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let h = History::open(Some(dir.path().into()), 0);
        h.record("/a", now - TimeDelta::days(400), &usage(1.0));
        h.record("/a", now - TimeDelta::days(30), &usage(2.0));
        assert_eq!(rows(dir.path()).len(), 2, "0 keeps everything");

        h.set_retention(90);
        h.record("/a", now, &usage(3.0));
        let kept: Vec<_> = rows(dir.path()).into_iter().map(|r| r.2).collect();
        assert_eq!(kept, [Some(2.0), Some(3.0)]);
    }

    #[test]
    fn usage_tracking_off_records_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::open(Some(dir.path().into()), 90);
        h.set_tracking(false, true);
        h.record("/a", Utc::now(), &usage(1.0));
        assert!(rows(dir.path()).is_empty());

        h.set_tracking(true, false);
        h.record("/a", Utc::now(), &usage(2.0));
        assert_eq!(rows(dir.path()).len(), 1);
    }

    #[test]
    fn without_a_folder_records_nothing() {
        let h = History::open(None, 90);
        h.record("/a", Utc::now(), &usage(1.0)); // no panic, no file
    }
}
