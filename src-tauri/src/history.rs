//! Usage history: every successful fetch is appended to an SQLite database
//! (`<app data dir>/history.sqlite3`), for later use such as charts. Rows older
//! than the retention setting are pruned; 0 days keeps everything. Holds no
//! tokens. If the database can't be opened, history is skipped (logged) and
//! the app works as normal. See DESIGN.md ("Usage history").

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::usage::{Usage, Window};

pub const FILE: &str = "history.sqlite3";
/// Stored in `PRAGMA user_version`; bump with a migration when the schema changes.
/// v2 only added tables, which `SCHEMA` creates on an older file.
const SCHEMA_VERSION: i64 = 2;

/// Window kinds for the session and weekly limits; extra windows use their
/// field name in the usage response (e.g. `seven_day_opus`).
const SESSION: &str = "session";
const WEEK: &str = "week";

/// A window whose `resets_at` moves by less than this is the same window
/// (the endpoint's reset times jitter by fractions of a second).
const SAME_WINDOW_MS: i64 = 60_000;

/// Times are Unix milliseconds (UTC); percentages 0–100. A missing window
/// (e.g. no weekly figure) is `NULL`. `account` is the account id (its
/// Claude config folder path), the same key as settings and the cache.
///
/// - `usage`: session and weekly figures, one row per successful fetch.
/// - `usage_windows`: other limit windows in the same fetch, one row each.
/// - `window_peaks`: the highest % a window reached, written once it has reset.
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

    CREATE TABLE IF NOT EXISTS usage_windows (
        account    TEXT    NOT NULL,
        fetched_at INTEGER NOT NULL,
        kind       TEXT    NOT NULL,
        percent    REAL    NOT NULL,
        resets_at  INTEGER
    );
    CREATE INDEX IF NOT EXISTS usage_windows_account_kind_time
        ON usage_windows (account, kind, fetched_at);
    CREATE INDEX IF NOT EXISTS usage_windows_time ON usage_windows (fetched_at);

    CREATE TABLE IF NOT EXISTS window_peaks (
        account      TEXT    NOT NULL,
        kind         TEXT    NOT NULL,
        resets_at    INTEGER NOT NULL,
        peak_percent REAL    NOT NULL,
        recorded_at  INTEGER NOT NULL
    );
    CREATE INDEX IF NOT EXISTS window_peaks_account_time ON window_peaks (account, resets_at);
    CREATE INDEX IF NOT EXISTS window_peaks_time ON window_peaks (resets_at);
";

/// Tables and the time column retention prunes them by.
const PRUNED: [(&str, &str); 3] = [
    ("usage", "fetched_at"),
    ("usage_windows", "fetched_at"),
    ("window_peaks", "resets_at"),
];

/// The window currently being watched for one account and kind.
#[derive(Debug, Clone, Copy, PartialEq)]
struct OpenWindow {
    resets_at: i64,
    peak: f64,
}

pub struct History {
    conn: Mutex<Option<Connection>>,
    /// Days to keep; 0 = forever.
    retention_days: AtomicU32,
    /// Record figures from the usage endpoint (Settings: *Track usage*).
    track_usage: AtomicBool,
    /// Record local Claude Code session data (Settings: *Track sessions*).
    track_sessions: AtomicBool,
    /// Per `(account, kind)`; seeded from the database on first use.
    windows: Mutex<HashMap<(String, String), OpenWindow>>,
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
            windows: Mutex::new(HashMap::new()),
        };
        history.prune(Utc::now());
        history
    }

    /// Appends one fetch (session, week and any extra windows), records the
    /// peak of each window that has reset since the last fetch, and drops rows
    /// past the retention period. Does nothing while usage tracking is off.
    pub fn record(&self, account: &str, fetched_at: DateTime<Utc>, usage: &Usage) {
        if !self.track_usage.load(Ordering::Relaxed) {
            return;
        }
        let at = fetched_at.timestamp_millis();
        let (sp, sr) = columns(usage.session.as_ref());
        let (wp, wr) = columns(usage.week.as_ref());
        let windows = [
            (SESSION, usage.session.as_ref()),
            (WEEK, usage.week.as_ref()),
        ]
        .into_iter()
        .filter_map(|(k, w)| Some((k, w?)))
        .chain(usage.extra.iter().map(|(k, w)| (k.as_str(), w)));
        self.with_conn("record usage history", |c| {
            let tx = c.unchecked_transaction()?;
            // Peaks first: seeding reads the rows from before this fetch.
            for (kind, w) in windows {
                self.track_peak(&tx, account, kind, w, at)?;
            }
            tx.execute(
                "INSERT INTO usage (account, fetched_at, session_percent, session_resets_at,
                                    week_percent, week_resets_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![account, at, sp, sr, wp, wr],
            )?;
            for (kind, w) in &usage.extra {
                let (p, r) = columns(Some(w));
                tx.execute(
                    "INSERT INTO usage_windows (account, fetched_at, kind, percent, resets_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![account, at, kind, p, r],
                )?;
            }
            tx.commit()
        });
        self.prune(fetched_at);
    }

    /// Follows one window: a later `resets_at` means the previous window
    /// ended, so its peak is written; otherwise the peak is raised.
    fn track_peak(
        &self,
        c: &Connection,
        account: &str,
        kind: &str,
        w: &Window,
        at: i64,
    ) -> rusqlite::Result<()> {
        let Some(resets_at) = w.resets_at.map(|t| t.timestamp_millis()) else {
            return Ok(());
        };
        let mut windows = self.windows.lock().unwrap();
        let key = (account.to_owned(), kind.to_owned());
        let current = match windows.get(&key) {
            Some(open) => Some(*open),
            None => last_window(c, account, kind)?,
        };
        let next = match current {
            Some(open) if resets_at > open.resets_at + SAME_WINDOW_MS => {
                c.execute(
                    "INSERT INTO window_peaks (account, kind, resets_at, peak_percent, recorded_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![account, kind, open.resets_at, open.peak, at],
                )?;
                OpenWindow {
                    resets_at,
                    peak: w.percent,
                }
            }
            Some(open) => OpenWindow {
                peak: open.peak.max(w.percent),
                ..open
            },
            None => OpenWindow {
                resets_at,
                peak: w.percent,
            },
        };
        windows.insert(key, next);
        Ok(())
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
            for (table, column) in PRUNED {
                c.execute(
                    &format!("DELETE FROM {table} WHERE {column} < ?1"),
                    params![cutoff.timestamp_millis()],
                )?;
            }
            Ok(())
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

/// The last recorded window of this kind and its peak so far, so a restart
/// carries on watching it. Rows within `SAME_WINDOW_MS` of its reset time
/// count as the same window.
fn last_window(c: &Connection, account: &str, kind: &str) -> rusqlite::Result<Option<OpenWindow>> {
    use rusqlite::types::Value;
    let mut args = vec![Value::Text(account.to_owned())];
    let (table, percent, resets_at, filter) = match kind {
        SESSION => ("usage", "session_percent", "session_resets_at", ""),
        WEEK => ("usage", "week_percent", "week_resets_at", ""),
        _ => {
            args.push(Value::Text(kind.to_owned()));
            ("usage_windows", "percent", "resets_at", "AND kind = ?2")
        }
    };
    let last: Option<i64> = c
        .query_row(
            &format!(
                "SELECT {resets_at} FROM {table}
                 WHERE account = ?1 {filter} AND {resets_at} IS NOT NULL
                 ORDER BY fetched_at DESC LIMIT 1"
            ),
            rusqlite::params_from_iter(&args),
            |r| r.get(0),
        )
        .optional()?;
    let Some(last) = last else {
        return Ok(None);
    };
    args.push(Value::Integer(last));
    let n = args.len();
    let peak: Option<f64> = c.query_row(
        &format!(
            "SELECT MAX({percent}) FROM {table}
             WHERE account = ?1 {filter}
               AND {resets_at} BETWEEN ?{n} - {SAME_WINDOW_MS} AND ?{n} + {SAME_WINDOW_MS}"
        ),
        rusqlite::params_from_iter(&args),
        |r| r.get(0),
    )?;
    Ok(peak.map(|peak| OpenWindow {
        resets_at: last,
        peak,
    }))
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
            extra: Vec::new(),
        }
    }

    fn window(percent: f64, resets_at: DateTime<Utc>) -> Option<Window> {
        Some(Window {
            percent,
            resets_at: Some(resets_at),
        })
    }

    fn peaks(dir: &std::path::Path) -> Vec<(String, String, i64, f64)> {
        let conn = Connection::open(dir.join(FILE)).unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT account, kind, resets_at, peak_percent FROM window_peaks ORDER BY rowid",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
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
    fn records_extra_windows() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let u = Usage {
            extra: vec![("seven_day_opus".into(), window(30.0, now).unwrap())],
            ..usage(1.0)
        };
        History::open(Some(dir.path().into()), 90).record("/a", now, &u);

        let conn = Connection::open(dir.path().join(FILE)).unwrap();
        let row: (String, i64, String, f64, i64) = conn
            .query_row(
                "SELECT account, fetched_at, kind, percent, resets_at FROM usage_windows",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        let ms = now.timestamp_millis();
        assert_eq!(row, ("/a".into(), ms, "seven_day_opus".into(), 30.0, ms));
    }

    #[test]
    fn writes_a_peak_when_a_window_resets_but_not_on_jitter() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::open(Some(dir.path().into()), 0);
        let t0 = Utc::now();
        let reset = t0 + TimeDelta::hours(5);
        let next_reset = reset + TimeDelta::hours(5);
        let fetch = |session: f64, resets: DateTime<Utc>, opus: f64| Usage {
            session: window(session, resets),
            week: None,
            extra: vec![("seven_day_opus".into(), window(opus, resets).unwrap())],
        };

        h.record("/a", t0, &fetch(10.0, reset, 1.0));
        let jitter = reset + TimeDelta::milliseconds(500);
        h.record("/a", t0 + TimeDelta::minutes(1), &fetch(60.0, jitter, 2.0));
        h.record("/a", t0 + TimeDelta::minutes(2), &fetch(55.0, reset, 2.0));
        assert!(peaks(dir.path()).is_empty(), "same window, jitter ignored");

        h.record(
            "/a",
            reset + TimeDelta::minutes(1),
            &fetch(3.0, next_reset, 0.5),
        );
        let ms = reset.timestamp_millis();
        assert_eq!(
            peaks(dir.path()),
            [
                ("/a".into(), "session".into(), ms, 60.0),
                ("/a".into(), "seven_day_opus".into(), ms, 2.0),
            ]
        );
    }

    #[test]
    fn peak_tracking_carries_on_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let t0 = Utc::now();
        let reset = t0 + TimeDelta::hours(5);
        let week_reset = t0 + TimeDelta::days(3);
        let u = |session: f64, resets: DateTime<Utc>| Usage {
            session: window(session, resets),
            week: window(session / 2.0, week_reset),
            extra: Vec::new(),
        };
        let h = History::open(Some(dir.path().into()), 0);
        h.record("/a", t0, &u(40.0, reset));
        h.record("/a", t0 + TimeDelta::minutes(1), &u(20.0, reset));
        drop(h);

        let h = History::open(Some(dir.path().into()), 0);
        let later = reset + TimeDelta::hours(5);
        h.record("/a", reset + TimeDelta::minutes(1), &u(1.0, later));
        let p = peaks(dir.path());
        assert_eq!(p.len(), 1, "only the session window reset: {p:?}");
        assert_eq!(p[0].1, "session");
        assert_eq!(p[0].3, 40.0);
    }

    #[test]
    fn opens_a_version_1_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE usage (account TEXT NOT NULL, fetched_at INTEGER NOT NULL,
                    session_percent REAL, session_resets_at INTEGER,
                    week_percent REAL, week_resets_at INTEGER);
                 INSERT INTO usage VALUES ('/a', 1, 5.0, NULL, NULL, NULL);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        History::open(Some(dir.path().into()), 0).record("/a", Utc::now(), &usage(9.0));

        let c = Connection::open(&path).unwrap();
        let version: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(rows(dir.path()).len(), 2, "old rows kept");
        let tables: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
                 AND name IN ('usage_windows', 'window_peaks')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tables, 2);
    }

    #[test]
    fn without_a_folder_records_nothing() {
        let h = History::open(None, 90);
        h.record("/a", Utc::now(), &usage(1.0)); // no panic, no file
    }
}
