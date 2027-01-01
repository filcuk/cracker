//! Usage history: every successful fetch is appended to an SQLite database
//! (`<app data dir>/history.sqlite3`), for later use such as charts. Rows older
//! than the retention setting are pruned; 0 days keeps everything. Holds no
//! tokens. If the database can't be opened, history is skipped (logged) and
//! the app works as normal. See DESIGN.md ("Usage history").

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, OptionalExtension, params};

use crate::sessions::SessionCounts;
use crate::transcripts::TokenRow;
use crate::usage::{FetchError, Usage, Window};

pub const FILE: &str = "history.sqlite3";
/// Stored in `PRAGMA user_version`; bump with a migration when the schema changes.
/// v2 only added tables, which `SCHEMA` creates on an older file; v3 added
/// `session_counts.waiting`, v4 `usage.week_elsewhere`, v5
/// `transcript_files.head` (see `migrate`).
const SCHEMA_VERSION: i64 = 5;

/// Window kinds for the session and weekly limits; extra windows use their
/// field name in the usage response (e.g. `seven_day_opus`).
const SESSION: &str = "session";
pub(crate) const WEEK: &str = "week";

/// A window whose `resets_at` moves by less than this is the same window
/// (the endpoint's reset times jitter by fractions of a second).
pub(crate) const SAME_WINDOW_MS: i64 = 60_000;

/// Times are Unix milliseconds (UTC); percentages 0–100. A missing window
/// (e.g. no weekly figure) is `NULL`. `account` is the account id (its
/// Claude config folder path), the same key as settings and the cache.
///
/// - `usage`: session and weekly figures, one row per successful fetch, with
///   the weekly % used outside Claude Code when known.
/// - `usage_windows`: other limit windows in the same fetch, one row each.
/// - `window_peaks`: the highest % a window reached, written once it has reset.
/// - `fetches`: the outcome of every request to the usage endpoint.
/// - `plans`: the account's plan, written when it changes.
/// - `session_counts`: working/waiting/idle Claude Code sessions, written on change.
/// - `tokens`: token counts per API message, from Claude Code's transcripts
///   (`transcripts.rs`); `transcript_files` remembers how far each was read.
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS usage (
        account           TEXT    NOT NULL,
        fetched_at        INTEGER NOT NULL,
        session_percent   REAL,
        session_resets_at INTEGER,
        week_percent      REAL,
        week_resets_at    INTEGER,
        -- Weekly % used outside Claude Code (seven_day_breakdown); NULL if unknown.
        week_elsewhere    REAL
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

    CREATE TABLE IF NOT EXISTS fetches (
        account          TEXT    NOT NULL,
        at               INTEGER NOT NULL,
        outcome          TEXT    NOT NULL,
        http_status      INTEGER,
        retry_after_secs INTEGER
    );
    CREATE INDEX IF NOT EXISTS fetches_account_time ON fetches (account, at);
    CREATE INDEX IF NOT EXISTS fetches_time ON fetches (at);

    CREATE TABLE IF NOT EXISTS plans (
        account           TEXT    NOT NULL,
        at                INTEGER NOT NULL,
        subscription_type TEXT,
        rate_limit_tier   TEXT
    );
    CREATE INDEX IF NOT EXISTS plans_account_time ON plans (account, at);
    CREATE INDEX IF NOT EXISTS plans_time ON plans (at);

    CREATE TABLE IF NOT EXISTS session_counts (
        account TEXT    NOT NULL,
        at      INTEGER NOT NULL,
        active  INTEGER NOT NULL,
        idle    INTEGER NOT NULL,
        waiting INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX IF NOT EXISTS session_counts_account_time ON session_counts (account, at);
    CREATE INDEX IF NOT EXISTS session_counts_time ON session_counts (at);

    CREATE TABLE IF NOT EXISTS tokens (
        account        TEXT    NOT NULL,
        message_id     TEXT    NOT NULL,
        at             INTEGER NOT NULL,
        session_id     TEXT,
        project        TEXT,
        model          TEXT,
        sidechain      INTEGER NOT NULL,
        input          INTEGER NOT NULL,
        output         INTEGER NOT NULL,
        thinking       INTEGER NOT NULL,
        cache_read     INTEGER NOT NULL,
        cache_write_5m INTEGER NOT NULL,
        cache_write_1h INTEGER NOT NULL,
        web_search     INTEGER NOT NULL,
        web_fetch      INTEGER NOT NULL,
        service_tier   TEXT,
        speed          TEXT,
        PRIMARY KEY (account, message_id)
    );
    CREATE INDEX IF NOT EXISTS tokens_account_time ON tokens (account, at);
    CREATE INDEX IF NOT EXISTS tokens_time ON tokens (at);

    CREATE TABLE IF NOT EXISTS transcript_files (
        path    TEXT    PRIMARY KEY,
        account TEXT    NOT NULL,
        offset  INTEGER NOT NULL,
        -- Hash of the file's first line (`transcripts::head`), to spot a
        -- rewritten file; NULL if unknown.
        head    INTEGER
    );
";

/// Tables, the time column retention prunes them by, and rows to keep anyway.
const PRUNED: [(&str, &str, &str); 7] = [
    ("usage", "fetched_at", ""),
    ("usage_windows", "fetched_at", ""),
    ("window_peaks", "resets_at", ""),
    ("fetches", "at", ""),
    ("session_counts", "at", ""),
    ("tokens", "at", ""),
    // Each account's latest plan stays: it's still the current one (same
    // order as `last_plan`).
    (
        "plans",
        "at",
        "AND rowid NOT IN (
            SELECT (SELECT p.rowid FROM plans p WHERE p.account = a.account
                    ORDER BY p.at DESC, p.rowid DESC LIMIT 1)
            FROM (SELECT DISTINCT account FROM plans) a)",
    ),
];
/// Pruning after a write runs at most this often (on open and on a
/// retention change it runs at once).
const PRUNE_EVERY: TimeDelta = TimeDelta::hours(1);

/// How a request to the usage endpoint went (`fetches.outcome`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchOutcome {
    Ok,
    /// 429, with the server's Retry-After if given.
    RateLimited(Option<Duration>),
    /// 401 or 403 (the status): token rejected, or no access to usage.
    Unauthorized(u16),
    /// Other HTTP error status.
    Http(u16),
    /// Didn't reach the server (DNS, connection, timeout).
    Network,
    /// Unreadable response body.
    Parse,
    /// Not sent: the token's `expiresAt` has passed.
    Expired,
    /// Not sent: Claude Code's own reading was newer (`claude_cache`); `at`
    /// is when Claude Code fetched it.
    ClaudeCode,
}

impl FetchOutcome {
    pub fn of(result: &Result<Usage, FetchError>) -> Self {
        match result {
            Ok(_) => Self::Ok,
            Err(FetchError::RateLimited(retry)) => Self::RateLimited(*retry),
            Err(FetchError::Unauthorized) => Self::Unauthorized(401),
            Err(FetchError::Forbidden) => Self::Unauthorized(403),
            Err(FetchError::Http(code)) => Self::Http(*code),
            Err(FetchError::Network(_)) => Self::Network,
            Err(FetchError::Parse) => Self::Parse,
        }
    }

    /// `(outcome, http_status, retry_after_secs)` columns.
    fn columns(self) -> (&'static str, Option<u16>, Option<i64>) {
        match self {
            Self::Ok => ("ok", None, None),
            Self::RateLimited(retry) => (
                "rate_limited",
                Some(429),
                retry.map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX)),
            ),
            Self::Unauthorized(code) => ("unauthorized", Some(code), None),
            Self::Http(code) => ("http", Some(code), None),
            Self::Network => ("network", None, None),
            Self::Parse => ("parse", None, None),
            Self::Expired => ("expired", None, None),
            Self::ClaudeCode => ("claude_code", None, None),
        }
    }
}

/// Raw plan fields from the credentials (`plans` row).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub subscription_type: Option<String>,
    pub rate_limit_tier: Option<String>,
}

/// The window currently being watched for one account and kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OpenWindow {
    pub resets_at: i64,
    pub peak: f64,
}

/// How far a transcript file was read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadTo {
    /// Bytes read (always at a line end).
    pub offset: u64,
    /// Hash of the first line then (`transcripts::head`); `None` if unknown.
    pub head: Option<i64>,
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
    /// Accounts whose last recorded outcome was `Expired`, so an expired
    /// login is written once rather than every pass.
    expired: Mutex<HashSet<String>>,
    /// Last recorded plan per account; seeded from the database on first use.
    plans: Mutex<HashMap<String, Plan>>,
    /// Last recorded session counts per account (this run only).
    sessions: Mutex<HashMap<String, SessionCounts>>,
    /// When rows were last pruned (see `PRUNE_EVERY`).
    pruned_at: Mutex<Option<DateTime<Utc>>>,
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
        let history = Self::with(conn, retention_days);
        history.prune(Utc::now());
        history
    }

    /// A history kept in memory, for demo mode's charts (`demo::history`).
    pub fn in_memory() -> Self {
        let conn = Connection::open_in_memory()
            .and_then(|c| {
                c.execute_batch(SCHEMA)?;
                Ok(c)
            })
            .inspect_err(|e| log::warn!("demo history disabled: {e}"))
            .ok();
        Self::with(conn, 0)
    }

    fn with(conn: Option<Connection>, retention_days: u32) -> Self {
        Self {
            conn: Mutex::new(conn),
            retention_days: AtomicU32::new(retention_days),
            track_usage: AtomicBool::new(true),
            track_sessions: AtomicBool::new(true),
            windows: Mutex::new(HashMap::new()),
            expired: Mutex::new(HashSet::new()),
            plans: Mutex::new(HashMap::new()),
            sessions: Mutex::new(HashMap::new()),
            pruned_at: Mutex::new(None),
        }
    }

    /// Writes rows directly, in one transaction (demo data).
    pub(crate) fn seed(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<()>) {
        self.with_conn("seed demo history", |c| {
            let tx = c.unchecked_transaction()?;
            f(&tx)?;
            tx.commit()
        });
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
            let mut peaks = Vec::new();
            for (kind, w) in windows {
                if let Some(next) = self.track_peak(&tx, account, kind, w, at)? {
                    peaks.push(((account.to_owned(), kind.to_owned()), next));
                }
            }
            tx.execute(
                "INSERT INTO usage (account, fetched_at, session_percent, session_resets_at,
                                    week_percent, week_resets_at, week_elsewhere)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![account, at, sp, sr, wp, wr, usage.week_elsewhere],
            )?;
            for (kind, w) in &usage.extra {
                let (p, r) = columns(Some(w));
                tx.execute(
                    "INSERT INTO usage_windows (account, fetched_at, kind, percent, resets_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![account, at, kind, p, r],
                )?;
            }
            tx.commit()?;
            // Only once committed: a rolled-back peak row must be written again.
            self.windows.lock().unwrap().extend(peaks);
            Ok(())
        });
        self.prune_now_and_then(fetched_at);
    }

    /// Follows one window: a later `resets_at` means the previous window
    /// ended, so its peak is written; otherwise the peak is raised. Returns
    /// the window's new state, for the caller to keep once committed.
    fn track_peak(
        &self,
        c: &Connection,
        account: &str,
        kind: &str,
        w: &Window,
        at: i64,
    ) -> rusqlite::Result<Option<OpenWindow>> {
        let Some(resets_at) = w.resets_at.map(|t| t.timestamp_millis()) else {
            return Ok(None);
        };
        let key = (account.to_owned(), kind.to_owned());
        let known = self.windows.lock().unwrap().get(&key).copied();
        let current = match known {
            Some(open) => Some(open),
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
        Ok(Some(next))
    }

    /// Appends the outcome of one request (or of a skipped one, `Expired`:
    /// only when the previous outcome wasn't). Usage tracking only.
    pub fn record_fetch(&self, account: &str, at: DateTime<Utc>, outcome: FetchOutcome) {
        if !self.track_usage.load(Ordering::Relaxed) {
            return;
        }
        let mut expired = self.expired.lock().unwrap();
        let repeat = if outcome == FetchOutcome::Expired {
            !expired.insert(account.to_owned())
        } else {
            expired.remove(account);
            false
        };
        if repeat {
            return;
        }
        let (name, status, retry) = outcome.columns();
        self.with_conn("record fetch outcome", |c| {
            c.execute(
                "INSERT INTO fetches (account, at, outcome, http_status, retry_after_secs)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![account, at.timestamp_millis(), name, status, retry],
            )
            .map(drop)
        });
        drop(expired);
        self.prune_now_and_then(at);
    }

    /// Appends the account's plan if it differs from the last one recorded
    /// (also across restarts). Usage tracking only.
    pub fn record_plan(&self, account: &str, at: DateTime<Utc>, plan: &Plan) {
        if !self.track_usage.load(Ordering::Relaxed) {
            return;
        }
        let mut plans = self.plans.lock().unwrap();
        if plans.get(account) == Some(plan) {
            return;
        }
        self.with_conn("record plan", |c| {
            if !plans.contains_key(account)
                && let Some(last) = last_plan(c, account)?
            {
                plans.insert(account.to_owned(), last);
                if plans.get(account) == Some(plan) {
                    return Ok(());
                }
            }
            c.execute(
                "INSERT INTO plans (account, at, subscription_type, rate_limit_tier)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    account,
                    at.timestamp_millis(),
                    plan.subscription_type,
                    plan.rate_limit_tier
                ],
            )?;
            plans.insert(account.to_owned(), plan.clone());
            Ok(())
        });
    }

    /// Appends the session counts of each account whose counts changed since
    /// the last row this run (the first after a start is always written,
    /// which marks the gap). Session tracking only.
    pub fn record_sessions<'a>(
        &self,
        at: DateTime<Utc>,
        counts: impl IntoIterator<Item = (&'a str, SessionCounts)>,
    ) {
        if !self.track_sessions.load(Ordering::Relaxed) {
            return;
        }
        let mut last = self.sessions.lock().unwrap();
        let changed: Vec<_> = counts
            .into_iter()
            .filter(|(id, c)| last.get(*id) != Some(c))
            .collect();
        if changed.is_empty() {
            return;
        }
        self.with_conn("record session counts", |c| {
            let tx = c.unchecked_transaction()?;
            for (id, counts) in &changed {
                tx.execute(
                    "INSERT INTO session_counts (account, at, active, idle, waiting)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        id,
                        at.timestamp_millis(),
                        counts.active,
                        counts.idle,
                        counts.waiting
                    ],
                )?;
            }
            tx.commit()?;
            for (id, counts) in changed {
                last.insert(id.to_owned(), counts);
            }
            Ok(())
        });
        drop(last);
        self.prune_now_and_then(at);
    }

    /// Whether usage figures are being recorded now.
    pub fn tracks_usage(&self) -> bool {
        self.track_usage.load(Ordering::Relaxed)
    }

    /// Whether session data is being recorded now.
    pub fn tracks_sessions(&self) -> bool {
        self.track_sessions.load(Ordering::Relaxed)
    }

    /// Rows older than this (Unix ms) are pruned; `None` keeps everything.
    pub fn cutoff_ms(&self) -> Option<i64> {
        self.cutoff(Utc::now()).map(|t| t.timestamp_millis())
    }

    fn cutoff(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self.retention_days.load(Ordering::Relaxed) {
            0 => None,
            days => now.checked_sub_signed(TimeDelta::days(i64::from(days))),
        }
    }

    /// How far each of the account's transcript files has been read (bytes).
    pub fn transcript_offsets(&self, account: &str) -> HashMap<String, ReadTo> {
        let mut out = HashMap::new();
        self.with_conn("read transcript offsets", |c| {
            let mut stmt =
                c.prepare("SELECT path, offset, head FROM transcript_files WHERE account = ?1")?;
            let rows = stmt.query_map(params![account], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                ))
            })?;
            for row in rows {
                let (path, offset, head) = row?;
                let offset = u64::try_from(offset).unwrap_or(0);
                out.insert(path, ReadTo { offset, head });
            }
            Ok(())
        });
        out
    }

    /// Adds the token rows read from one transcript file and its new offset,
    /// in one transaction so a crash can't skip or double-count lines. A
    /// message seen before keeps the larger of each count. Session tracking only.
    pub fn record_transcript(&self, account: &str, path: &str, read: ReadTo, rows: &[TokenRow]) {
        if !self.tracks_sessions() {
            return;
        }
        self.with_conn("record transcript tokens", |c| {
            let tx = c.unchecked_transaction()?;
            {
                let mut insert = tx.prepare_cached(
                    "INSERT INTO tokens (account, message_id, at, session_id, project, model,
                        sidechain, input, output, thinking, cache_read, cache_write_5m,
                        cache_write_1h, web_search, web_fetch, service_tier, speed)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                     ON CONFLICT (account, message_id) DO UPDATE SET
                        session_id = COALESCE(session_id, excluded.session_id),
                        project = COALESCE(project, excluded.project),
                        model = COALESCE(model, excluded.model),
                        service_tier = COALESCE(service_tier, excluded.service_tier),
                        speed = COALESCE(speed, excluded.speed),
                        input = MAX(input, excluded.input),
                        output = MAX(output, excluded.output),
                        thinking = MAX(thinking, excluded.thinking),
                        cache_read = MAX(cache_read, excluded.cache_read),
                        cache_write_5m = MAX(cache_write_5m, excluded.cache_write_5m),
                        cache_write_1h = MAX(cache_write_1h, excluded.cache_write_1h),
                        web_search = MAX(web_search, excluded.web_search),
                        web_fetch = MAX(web_fetch, excluded.web_fetch)",
                )?;
                for r in rows {
                    insert.execute(params![
                        account,
                        r.message_id,
                        r.at,
                        r.session_id,
                        r.project,
                        r.model,
                        r.sidechain,
                        r.input,
                        r.output,
                        r.thinking,
                        r.cache_read,
                        r.cache_write_5m,
                        r.cache_write_1h,
                        r.web_search,
                        r.web_fetch,
                        r.service_tier,
                        r.speed,
                    ])?;
                }
            }
            tx.execute(
                "INSERT INTO transcript_files (path, account, offset, head) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (path) DO UPDATE SET account = excluded.account,
                    offset = excluded.offset, head = excluded.head",
                params![
                    path,
                    account,
                    i64::try_from(read.offset).unwrap_or(i64::MAX),
                    read.head
                ],
            )?;
            tx.commit()
        });
        self.prune_now_and_then(Utc::now());
    }

    /// Forgets the read offsets of transcript files that no longer exist.
    pub fn forget_transcripts(&self, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        self.with_conn("forget removed transcripts", |c| {
            let tx = c.unchecked_transaction()?;
            for path in paths {
                tx.execute(
                    "DELETE FROM transcript_files WHERE path = ?1",
                    params![path],
                )?;
            }
            tx.commit()
        });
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
        if !self.track_sessions.swap(sessions, Ordering::Relaxed) && sessions {
            // Counts may have changed unseen while off: write the next ones.
            self.sessions.lock().unwrap().clear();
        }
    }

    /// Prunes after a write, at most every `PRUNE_EVERY`, so every table
    /// stays within retention whichever kinds of data are being recorded.
    fn prune_now_and_then(&self, now: DateTime<Utc>) {
        let due = self
            .pruned_at
            .lock()
            .unwrap()
            .is_none_or(|t| now - t >= PRUNE_EVERY || now < t);
        if due {
            self.prune(now);
        }
    }

    /// Drops rows past retention, in one transaction.
    fn prune(&self, now: DateTime<Utc>) {
        *self.pruned_at.lock().unwrap() = Some(now);
        let Some(cutoff) = self.cutoff(now) else {
            return;
        };
        self.with_conn("prune usage history", |c| {
            let tx = c.unchecked_transaction()?;
            for (table, column, keep) in PRUNED {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE {column} < ?1 {keep}"),
                    params![cutoff.timestamp_millis()],
                )?;
            }
            tx.commit()
        });
    }

    /// Runs a read on the connection (`None`: no database, or it failed,
    /// which is logged). For charts (`charts.rs`).
    pub fn read<T>(
        &self,
        what: &str,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let conn = self.conn.lock().unwrap();
        let conn = conn.as_ref()?;
        f(conn)
            .inspect_err(|e| log::warn!("failed to {what}: {e}"))
            .ok()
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
pub(crate) fn last_window(
    c: &Connection,
    account: &str,
    kind: &str,
) -> rusqlite::Result<Option<OpenWindow>> {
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

fn last_plan(c: &Connection, account: &str) -> rusqlite::Result<Option<Plan>> {
    c.query_row(
        "SELECT subscription_type, rate_limit_tier FROM plans
         WHERE account = ?1 ORDER BY at DESC, rowid DESC LIMIT 1",
        params![account],
        |r| {
            Ok(Plan {
                subscription_type: r.get(0)?,
                rate_limit_tier: r.get(1)?,
            })
        },
    )
    .optional()
}

fn open_db(path: &std::path::Path) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        // Stamping it back would make the newer build re-run its migration.
        return Err(format!(
            "written by a newer cracker (schema {version}, this one knows {SCHEMA_VERSION})"
        )
        .into());
    }
    // WAL: writes don't block reads and need fewer syncs; NORMAL is safe
    // with WAL (a power cut can lose the last writes, not corrupt the file).
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch(SCHEMA)?;
    migrate(&conn, version)?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(conn)
}

/// Brings tables that `SCHEMA` found already there up to date (it only
/// creates missing ones). Old rows get the column default.
fn migrate(conn: &Connection, version: i64) -> rusqlite::Result<()> {
    if version < 3 && !has_column(conn, "session_counts", "waiting")? {
        conn.execute_batch(
            "ALTER TABLE session_counts ADD COLUMN waiting INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if version < 4 && !has_column(conn, "usage", "week_elsewhere")? {
        conn.execute_batch("ALTER TABLE usage ADD COLUMN week_elsewhere REAL")?;
    }
    if version < 5 && !has_column(conn, "transcript_files", "head")? {
        conn.execute_batch("ALTER TABLE transcript_files ADD COLUMN head INTEGER")?;
    }
    Ok(())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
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
            week_elsewhere: None,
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
            week_elsewhere: None,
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
            week_elsewhere: None,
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
    fn adds_week_elsewhere_to_a_version_3_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE usage (account TEXT NOT NULL, fetched_at INTEGER NOT NULL,
                    session_percent REAL, session_resets_at INTEGER,
                    week_percent REAL, week_resets_at INTEGER);
                 INSERT INTO usage VALUES ('/a', 1, 5.0, NULL, 10.0, NULL);
                 PRAGMA user_version = 3;",
            )
            .unwrap();
        }
        let h = History::open(Some(dir.path().into()), 0);
        let mut u = usage(7.0);
        u.week_elsewhere = Some(2.5);
        h.record("/a", Utc::now(), &u);

        let c = Connection::open(&path).unwrap();
        let version: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let mut stmt = c
            .prepare("SELECT session_percent, week_elsewhere FROM usage ORDER BY rowid")
            .unwrap();
        let rows: Vec<(f64, Option<f64>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [(5.0, None), (7.0, Some(2.5))],
            "old row kept as unknown"
        );
    }

    #[test]
    fn adds_head_to_a_version_4_transcript_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE transcript_files (path TEXT PRIMARY KEY, account TEXT NOT NULL,
                    offset INTEGER NOT NULL);
                 INSERT INTO transcript_files VALUES ('/t.jsonl', '/a', 40);
                 PRAGMA user_version = 4;",
            )
            .unwrap();
        }
        let h = History::open(Some(dir.path().into()), 0);
        let read = ReadTo {
            offset: 40,
            head: None,
        };
        assert_eq!(h.transcript_offsets("/a")["/t.jsonl"], read);
        let read = ReadTo {
            offset: 80,
            head: Some(-5),
        };
        h.record_transcript("/a", "/t.jsonl", read, &[]);
        assert_eq!(h.transcript_offsets("/a")["/t.jsonl"], read);
    }

    #[test]
    fn adds_waiting_to_a_version_2_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE session_counts (account TEXT NOT NULL, at INTEGER NOT NULL,
                    active INTEGER NOT NULL, idle INTEGER NOT NULL);
                 INSERT INTO session_counts VALUES ('/a', 1, 2, 3);
                 PRAGMA user_version = 2;",
            )
            .unwrap();
        }
        let h = History::open(Some(dir.path().into()), 0);
        h.set_tracking(false, true);
        let c = SessionCounts {
            active: 1,
            waiting: 1,
            idle: 0,
        };
        h.record_sessions(Utc::now(), [("/a", c)]);

        let c = Connection::open(&path).unwrap();
        let version: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let mut stmt = c
            .prepare("SELECT active, idle, waiting FROM session_counts ORDER BY rowid")
            .unwrap();
        let rows: Vec<(u32, u32, u32)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [(2, 3, 0), (1, 0, 1)],
            "old row kept, new one has waiting"
        );
    }

    fn fetches(dir: &std::path::Path) -> Vec<(String, Option<u16>, Option<i64>)> {
        let conn = Connection::open(dir.join(FILE)).unwrap();
        let mut stmt = conn
            .prepare("SELECT outcome, http_status, retry_after_secs FROM fetches ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn plans(dir: &std::path::Path) -> Vec<(String, Option<String>, Option<String>)> {
        let conn = Connection::open(dir.join(FILE)).unwrap();
        let mut stmt = conn
            .prepare("SELECT account, subscription_type, rate_limit_tier FROM plans ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn plan(sub: &str, tier: Option<&str>) -> Plan {
        Plan {
            subscription_type: Some(sub.into()),
            rate_limit_tier: tier.map(Into::into),
        }
    }

    #[test]
    fn maps_fetch_results_to_outcomes() {
        let of = |e| FetchOutcome::of(&Err(e)).columns();
        let ra = Duration::from_secs(30);
        assert_eq!(FetchOutcome::of(&Ok(Usage::default())).columns().0, "ok");
        assert_eq!(
            of(FetchError::RateLimited(Some(ra))),
            ("rate_limited", Some(429), Some(30))
        );
        assert_eq!(of(FetchError::RateLimited(None)).2, None);
        assert_eq!(
            of(FetchError::Unauthorized),
            ("unauthorized", Some(401), None)
        );
        assert_eq!(of(FetchError::Forbidden), ("unauthorized", Some(403), None));
        assert_eq!(of(FetchError::Http(503)), ("http", Some(503), None));
        assert_eq!(of(FetchError::Network("x".into())).0, "network");
        assert_eq!(of(FetchError::Parse).0, "parse");
    }

    #[test]
    fn records_fetches_and_an_expired_login_once() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::open(Some(dir.path().into()), 90);
        let now = Utc::now();
        h.record_fetch("/a", now, FetchOutcome::Ok);
        h.record_fetch("/a", now, FetchOutcome::Expired);
        h.record_fetch("/a", now, FetchOutcome::Expired);
        h.record_fetch("/b", now, FetchOutcome::Expired);
        h.record_fetch("/a", now, FetchOutcome::Http(500));
        h.record_fetch("/a", now, FetchOutcome::Expired);
        let names: Vec<_> = fetches(dir.path()).into_iter().map(|f| f.0).collect();
        assert_eq!(names, ["ok", "expired", "expired", "http", "expired"]);

        h.set_tracking(false, true);
        h.record_fetch("/a", now, FetchOutcome::Ok);
        assert_eq!(fetches(dir.path()).len(), 5);
    }

    #[test]
    fn records_plan_changes_only_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let h = History::open(Some(dir.path().into()), 90);
        h.record_plan("/a", now, &plan("pro", None));
        h.record_plan("/a", now, &plan("pro", None));
        h.record_plan("/b", now, &plan("pro", None));
        drop(h);

        let h = History::open(Some(dir.path().into()), 90);
        h.record_plan("/a", now, &plan("pro", None));
        h.record_plan("/a", now, &plan("max", Some("default_claude_max_5x")));
        h.record_plan("/a", now, &plan("max", Some("default_claude_max_5x")));
        assert_eq!(
            plans(dir.path()),
            [
                ("/a".into(), Some("pro".into()), None),
                ("/b".into(), Some("pro".into()), None),
                (
                    "/a".into(),
                    Some("max".into()),
                    Some("default_claude_max_5x".into())
                ),
            ]
        );
    }

    #[test]
    fn pruning_keeps_each_accounts_latest_plan() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let old = now - TimeDelta::days(400);
        let h = History::open(Some(dir.path().into()), 0);
        h.record_plan("/a", old, &plan("pro", None));
        h.record_plan("/a", old, &plan("max", None));
        h.record_plan("/b", old, &plan("pro", None));
        h.set_retention(90);
        assert_eq!(
            plans(dir.path()),
            [
                ("/a".into(), Some("max".into()), None),
                ("/b".into(), Some("pro".into()), None),
            ]
        );
    }

    #[test]
    fn records_session_counts_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let h = History::open(Some(dir.path().into()), 90);
        let c = |active, idle| SessionCounts {
            active,
            idle,
            ..SessionCounts::default()
        };
        let now = Utc::now();
        h.record_sessions(now, [("/a", c(0, 0)), ("/b", c(1, 0))]);
        h.record_sessions(now, [("/a", c(0, 0)), ("/b", c(1, 0))]);
        h.record_sessions(now, [("/a", c(1, 1)), ("/b", c(1, 0))]);

        h.set_tracking(true, false);
        h.record_sessions(now, [("/a", c(2, 0))]);
        h.set_tracking(true, true);
        h.record_sessions(now, [("/a", c(1, 1))]);
        h.record_sessions(
            now,
            [(
                "/a",
                SessionCounts {
                    waiting: 1,
                    ..c(1, 1)
                },
            )],
        );

        let conn = Connection::open(dir.path().join(FILE)).unwrap();
        let mut stmt = conn
            .prepare("SELECT account, active, idle, waiting FROM session_counts ORDER BY rowid")
            .unwrap();
        let rows: Vec<(String, u32, u32, u32)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            [
                ("/a".into(), 0, 0, 0),
                ("/b".into(), 1, 0, 0),
                ("/a".into(), 1, 1, 0),
                ("/a".into(), 1, 1, 0),
                ("/a".into(), 1, 1, 1)
            ]
        );
    }

    #[test]
    fn without_a_folder_records_nothing() {
        let h = History::open(None, 90);
        h.record("/a", Utc::now(), &usage(1.0)); // no panic, no file
    }

    #[test]
    fn refuses_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        let h = History::open(Some(dir.path().into()), 90);
        h.record("/a", Utc::now(), &usage(1.0));
        let version: i64 = Connection::open(&path)
            .unwrap()
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA_VERSION + 1, "left as it was");
    }

    #[test]
    fn prunes_every_table_now_and_then() {
        let dir = tempfile::tempdir().unwrap();
        let now = Utc::now();
        let h = History::open(Some(dir.path().into()), 1);
        // Only session data, no usage fetches (e.g. *Track usage* off).
        let busy = SessionCounts {
            active: 1,
            ..SessionCounts::default()
        };
        h.record_sessions(now - TimeDelta::days(5), [("/a", busy)]);
        let count = || -> i64 {
            Connection::open(dir.path().join(FILE))
                .unwrap()
                .query_row("SELECT COUNT(*) FROM session_counts", [], |r| r.get(0))
                .unwrap()
        };
        // Pruned on open a moment ago: not again yet.
        assert_eq!(count(), 1);
        // An hour later the next write prunes it.
        h.record_sessions(
            now + TimeDelta::hours(2),
            [("/a", SessionCounts::default())],
        );
        assert_eq!(count(), 1, "only the new row is left");
    }
}
