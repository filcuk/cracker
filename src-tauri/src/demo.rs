//! Demo mode for UI testing and product screenshots: with `CRACKER_DEMO=<file>`
//! the poller shows accounts from a JSON file instead of real ones. No
//! credentials are read, nothing is fetched and the cache isn't touched.
//!
//! Times are minutes relative to when the file is loaded, so the burn trend
//! looks the same on every launch. *Refresh now* reloads the file.
//! See `demo/two-accounts.json` for an example.
//!
//! The charts come from made-up history for the first two accounts
//! ([`history`]), kept in memory.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Local, TimeDelta, TimeZone, Utc};
use rusqlite::{Connection, params};
use serde::Deserialize;

use crate::accounts::Source;
use crate::history::History;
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

/// How one demo account's chart history is made up.
struct Profile {
    /// Chance of working on a weekday, and on a weekend day.
    weekday: f64,
    weekend: f64,
    /// Tokens per 1% of a session, before and after the switch (a new model,
    /// or a limit change on the same one).
    per_percent: (f64, f64),
    /// Main model before and after the switch.
    models: (&'static str, &'static str),
    /// Share of messages on a side model, and which.
    side: (f64, &'static str),
    /// Weekly % per session %.
    week_per_session: f64,
    /// Project folders, the first used most.
    projects: &'static [&'static str],
}

/// For accounts `demo-0` and `demo-1`; further demo accounts have no charts.
const PROFILES: [Profile; 2] = [
    Profile {
        weekday: 0.95,
        weekend: 0.3,
        per_percent: (12_000.0, 20_000.0),
        models: ("claude-opus-5-5", "claude-opus-5-6"),
        side: (0.08, "claude-haiku-5-5"),
        week_per_session: 0.2,
        projects: &[
            "-home-alex-code-widget",
            "-home-alex-code-website",
            "-home-alex-code-api",
            "-home-alex-notes",
        ],
    },
    Profile {
        weekday: 0.6,
        weekend: 0.1,
        per_percent: (15_000.0, 22_500.0),
        models: ("claude-sonnet-5-5", "claude-sonnet-5-5"),
        side: (0.0, ""),
        week_per_session: 0.15,
        projects: &["-home-sam-thesis", "-home-sam-scripts"],
    },
];
/// Days of made-up history (the calendar shows 26 weeks).
const HISTORY_DAYS: i64 = 182;
/// Days since the switch, so the tokens per 1% charts mark a change.
const SWITCH_DAYS_AGO: i64 = 10;
const MIN_MS: i64 = 60_000;
const SESSION_MS: i64 = 5 * 60 * MIN_MS;
const WEEK_MS: i64 = 7 * 24 * 60 * MIN_MS;
const FETCH_MS: i64 = 5 * MIN_MS;

/// Small fixed-seed generator, so the demo charts look the same every launch.
struct Rng(u64);

impl Rng {
    /// Uniform in `[0, 1)`.
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform in `[lo, hi)`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() * (hi - lo) as f64) as i64
    }
}

/// Chart history for demo mode: made-up tokens, usage, week peaks and
/// session counts relative to `now`, in memory (the real history isn't read
/// or written).
pub fn history(now: DateTime<Utc>) -> History {
    let history = History::in_memory();
    history.seed(|c| seed(c, now, &Local));
    history
}

/// One account's running windows while seeding.
#[derive(Default)]
struct Windows {
    session_reset: i64,
    session: f64,
    week_reset: i64,
    week: f64,
    next_fetch: i64,
}

fn seed<Tz: TimeZone>(c: &Connection, now: DateTime<Utc>, tz: &Tz) -> rusqlite::Result<()> {
    let mut rng = Rng(0x5eed_cafe);
    let now_ms = now.timestamp_millis();
    let today = now.with_timezone(tz).date_naive();
    // Weeks reset three days from now, and every 7 days before that.
    let week_anchor = now_ms + 3 * 24 * 60 * MIN_MS;
    let mut message = 0u64;
    let mut token = c.prepare(
        "INSERT INTO tokens (account, message_id, at, project, model, sidechain, input, output,
            thinking, cache_read, cache_write_5m, cache_write_1h, web_search, web_fetch)
         VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7, 0, ?8, ?9, 0, 0, 0)",
    )?;
    let mut usage = c.prepare(
        "INSERT INTO usage (account, fetched_at, session_percent, session_resets_at,
            week_percent, week_resets_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut peak = c.prepare(
        "INSERT INTO window_peaks (account, kind, resets_at, peak_percent, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?3)",
    )?;
    let mut counts = c.prepare(
        "INSERT INTO session_counts (account, at, active, idle, waiting)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (i, p) in PROFILES.iter().enumerate() {
        let account = format!("demo-{i}");
        let mut w = Windows::default();
        for back in (0..HISTORY_DAYS).rev() {
            let day = today - TimeDelta::days(back);
            let weekend = day.weekday().number_from_monday() > 5;
            if rng.next() >= if weekend { p.weekend } else { p.weekday } {
                continue;
            }
            let Some(eight) = day
                .and_hms_opt(8, 0, 0)
                .and_then(|t| tz.from_local_datetime(&t).earliest())
            else {
                continue;
            };
            let start = eight.timestamp_millis() + rng.range(0, 120) * MIN_MS;
            let end = (start + rng.range(5 * 60, 9 * 60) * MIN_MS).min(now_ms);
            if start >= end {
                continue;
            }
            let switched = back < SWITCH_DAYS_AGO;
            let (per_percent, main) = if switched {
                (p.per_percent.1, p.models.1)
            } else {
                (p.per_percent.0, p.models.0)
            };
            // Some days cost more per 1% than others.
            let per_percent = per_percent * (0.85 + 0.3 * rng.next());
            counts.execute(params![account, start, 1, 0, 0])?;
            let mut t = start;
            while t < end {
                if t >= w.session_reset {
                    w.session_reset = t + SESSION_MS;
                    w.session = 0.0;
                }
                let week_reset = week_anchor - (week_anchor - t - 1) / WEEK_MS * WEEK_MS;
                if week_reset != w.week_reset {
                    if w.week_reset != 0 && w.week > 0.0 {
                        peak.execute(params![account, crate::history::WEEK, w.week_reset, w.week])?;
                    }
                    w.week_reset = week_reset;
                    w.week = 0.0;
                }
                if w.session < 100.0 {
                    let model = if rng.next() < p.side.0 {
                        p.side.1
                    } else {
                        main
                    };
                    let project =
                        p.projects[(rng.next().powi(2) * p.projects.len() as f64) as usize];
                    let (input, output, write) = (
                        rng.range(50, 400),
                        rng.range(300, 3_000),
                        rng.range(2_000, 20_000),
                    );
                    message += 1;
                    token.execute(params![
                        account,
                        format!("demo-{message}"),
                        t,
                        project,
                        model,
                        input,
                        output,
                        rng.range(20_000, 120_000),
                        write,
                    ])?;
                    let before = w.session;
                    w.session =
                        (w.session + (input + output + write) as f64 / per_percent).min(100.0);
                    w.week = (w.week + (w.session - before) * p.week_per_session).min(100.0);
                }
                if t >= w.next_fetch {
                    usage.execute(params![
                        account,
                        t,
                        w.session.floor(),
                        w.session_reset,
                        w.week.floor(),
                        w.week_reset
                    ])?;
                    w.next_fetch = t + FETCH_MS;
                }
                t += rng.range(2, 7) * MIN_MS;
                // Now and then a session waits for an answer for a while.
                if rng.next() < 0.04 {
                    counts.execute(params![account, t, 0, 0, 1])?;
                    t += rng.range(10, 60) * MIN_MS;
                    counts.execute(params![account, t, 1, 0, 0])?;
                }
            }
            counts.execute(params![account, end, 0, 1, 0])?;
        }
    }
    Ok(())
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
    fn demo_history_fills_every_chart() {
        let now = DateTime::parse_from_rfc3339("2026-12-17T15:00:00Z")
            .unwrap()
            .to_utc();
        let history = History::in_memory();
        history.seed(|c| seed(c, now, &Utc));
        let accounts = ["demo-0".to_owned(), "demo-1".to_owned()];
        let charts = crate::charts::build(&history, &accounts, now, &Utc);

        assert!(charts.daily.iter().any(|d| d.tokens > 0));
        assert!(charts.calendar.iter().filter(|d| d.tokens > 0).count() > 100);
        assert!(charts.heatmap.iter().flatten().any(|&n| n > 0));
        assert!(charts.activity.iter().any(|d| d.active_secs > 0));
        assert!(charts.activity.iter().any(|d| d.waiting_secs > 0));
        assert!(charts.week_peaks.len() >= 12);
        assert!(!charts.projects.is_empty());
        assert!(charts.models.len() >= 3);
        assert!(charts.daily_accounts.iter().any(|d| d.account == "demo-1"));
        assert!(!charts.per_percent.is_empty());
        assert!(!charts.per_percent_models.is_empty());
        // The switch shows as a change, per account and per model.
        assert!(
            charts
                .changes
                .iter()
                .any(|c| c.key == "demo-0" && c.factor > 1.0)
        );
        assert!(!charts.model_changes.is_empty());
    }

    #[test]
    fn out_of_range_minutes_are_dropped() {
        let now = Utc::now();
        assert_eq!(minutes_from(now, 5), Some(now + TimeDelta::minutes(5)));
        assert_eq!(minutes_from(now, i64::MAX), None);
        assert_eq!(minutes_from(now, i64::MIN.saturating_neg()), None);
    }
}
