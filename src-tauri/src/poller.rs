//! Background polling: resolves accounts, reads credentials, fetches usage,
//! keeps the latest snapshot and emits `usage-updated` to all windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

use crate::accounts::{self, Account, AccountOptions, Source};
use crate::cache::{self, Cache, CachedAccount};
use crate::credentials::{self, CredentialsError};
use crate::sessions::{self, SessionCounts};
use crate::usage::{self, FetchError, Usage};

pub const EVENT: &str = "usage-updated";
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);
/// Session counts are local files, so they refresh much faster than usage.
const SESSIONS_INTERVAL: Duration = Duration::from_secs(5);
/// Shortest wait between poll passes, so a due time in the past can't spin.
const MIN_WAIT: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
const RETRY_SLACK: TimeDelta = TimeDelta::seconds(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not fetched yet.
    Loading,
    /// Figures saved by a previous run; not fetched yet in this one.
    Cached,
    Ok,
    /// Token expired or rejected; Claude Code must refresh it.
    Stale,
    /// No credentials file in the folder.
    LoggedOut,
    /// Network/server/rate-limit problem; last good figures are kept.
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountUsage {
    pub id: String,
    pub label: String,
    pub dir: String,
    pub source: Source,
    pub status: Status,
    /// Human-readable detail for non-OK states.
    pub message: Option<String>,
    /// Last successfully fetched figures (kept across errors).
    pub usage: Option<Usage>,
    pub updated_at: Option<DateTime<Utc>>,
    /// Running Claude Code sessions on this machine (read locally every poll).
    pub sessions: SessionCounts,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub accounts: Vec<AccountUsage>,
    pub polled_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PollConfig {
    pub interval: Duration,
    pub accounts: AccountOptions,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            accounts: AccountOptions::default(),
        }
    }
}

/// Shared handle, managed as Tauri state.
pub struct Poller {
    snapshot: Mutex<Snapshot>,
    config: Mutex<PollConfig>,
    wake: Notify,
    /// The pending wake-up is a manual refresh (fetch even if not due).
    manual: AtomicBool,
    /// Where last figures and backoff are saved (`None`: not saved).
    cache_dir: Option<PathBuf>,
}

impl Poller {
    pub fn new(config: PollConfig, cache_dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Mutex::default(),
            config: Mutex::new(config),
            wake: Notify::new(),
            manual: AtomicBool::new(false),
            cache_dir,
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    /// Manual refresh: fetch every account now, even if not due or rate limited.
    pub fn refresh(&self) {
        self.manual.store(true, Ordering::Relaxed);
        self.wake.notify_one();
    }

    /// Replace the config and poll right away. Only accounts that are due
    /// (or new) are fetched.
    pub fn set_config(&self, config: PollConfig) {
        *self.config.lock().unwrap() = config;
        self.wake.notify_one();
    }
}

/// Per-account fetch timing. Wall-clock times so they survive restarts.
#[derive(Debug, Default)]
struct Backoff {
    /// Last request to the usage endpoint, successful or not.
    fetched_at: Option<DateTime<Utc>>,
    failures: u32,
    /// Don't poll before this (after errors or a rate limit).
    retry_at: Option<DateTime<Utc>>,
    rate_limited: bool,
}

impl Backoff {
    /// When the next automatic fetch may happen; `None`: now.
    fn due(&self, interval: Duration) -> Option<DateTime<Utc>> {
        let interval = TimeDelta::from_std(interval).unwrap_or_default();
        self.fetched_at.map(|t| t + interval).max(self.retry_at)
    }
}

/// How long to sleep until the next account is due (between `MIN_WAIT` and
/// `interval`; accounts never fetched don't shorten it).
fn next_wait<'a>(
    backoffs: impl IntoIterator<Item = &'a Backoff>,
    interval: Duration,
    now: DateTime<Utc>,
) -> Duration {
    backoffs
        .into_iter()
        .filter_map(|b| b.due(interval))
        .min()
        .map_or(interval, |at| {
            (at - now)
                .to_std()
                .unwrap_or_default()
                .clamp(MIN_WAIT, interval)
        })
}

/// Exponential backoff from the poll interval, capped, never below Retry-After.
fn backoff_delay(interval: Duration, failures: u32, retry_after: Option<Duration>) -> Duration {
    let exp = interval.saturating_mul(1u32 << failures.saturating_sub(1).min(10));
    exp.min(MAX_BACKOFF).max(retry_after.unwrap_or_default())
}

pub async fn run(poller: Arc<Poller>, app: AppHandle) {
    if let Some(path) = crate::demo::path_from_env() {
        return run_demo(poller, app, path).await;
    }
    tauri::async_runtime::spawn(watch_sessions(poller.clone(), app.clone()));
    let client = usage::client();
    let cache_path = poller.cache_dir.as_ref().map(|d| d.join(cache::FILE));
    let mut saved = cache_path.as_deref().map(cache::load).unwrap_or_default();
    let (seed, mut backoffs) = restore(&saved, Utc::now());
    poller.snapshot.lock().unwrap().accounts = seed;
    // Not forced: accounts restored as fresh or rate limited wait their turn.
    let mut forced = false;
    loop {
        let config = poller.config.lock().unwrap().clone();
        let snapshot = poll_once(&poller, &client, &config, &mut backoffs, forced).await;
        publish(&app, &snapshot);
        if let Some(path) = &cache_path {
            let cache = to_cache(&snapshot, &backoffs);
            if cache != saved {
                cache::save(path, &cache);
                saved = cache;
            }
        }
        crate::tray::refresh(&app);
        let wait = next_wait(backoffs.values(), config.interval, Utc::now());
        forced = tokio::select! {
            _ = tokio::time::sleep(wait) => false,
            _ = poller.wake.notified() => poller.manual.swap(false, Ordering::Relaxed),
        };
    }
}

/// Sends a new snapshot to all windows and lets auto-minimise react to it.
fn publish(app: &AppHandle, snapshot: &Snapshot) {
    if let Err(e) = app.emit(EVENT, snapshot) {
        log::warn!("failed to emit {EVENT}: {e}");
    }
    crate::widget::on_sessions(app, has_sessions(snapshot));
}

/// Whether any shown account has a Claude Code session working right now
/// (idle sessions waiting for input don't count).
fn has_sessions(snapshot: &Snapshot) -> bool {
    snapshot.accounts.iter().any(|a| a.sessions.active > 0)
}

/// Re-counts each account's live sessions every few seconds between polls
/// and emits an update only when a count changed.
async fn watch_sessions(poller: Arc<Poller>, app: AppHandle) {
    loop {
        tokio::time::sleep(SESSIONS_INTERVAL).await;
        // Read the files outside the lock.
        let counts: HashMap<String, SessionCounts> = poller
            .snapshot()
            .accounts
            .iter()
            .map(|a| (a.id.clone(), sessions::count(Path::new(&a.dir))))
            .collect();
        let updated = {
            let mut snapshot = poller.snapshot.lock().unwrap();
            apply_session_counts(&mut snapshot, &counts).then(|| snapshot.clone())
        };
        if let Some(snapshot) = updated {
            publish(&app, &snapshot);
        }
    }
}

/// Updates counts in place; true if any changed.
fn apply_session_counts(snapshot: &mut Snapshot, counts: &HashMap<String, SessionCounts>) -> bool {
    let mut changed = false;
    for a in &mut snapshot.accounts {
        if let Some(c) = counts.get(&a.id)
            && a.sessions != *c
        {
            a.sessions = *c;
            changed = true;
        }
    }
    changed
}

/// Demo mode: show the demo file instead of real accounts. It's loaded at
/// start and on *Refresh now*; between those the countdowns run normally.
async fn run_demo(poller: Arc<Poller>, app: AppHandle, path: PathBuf) {
    log::warn!(
        "demo mode: showing {} instead of real accounts",
        path.display()
    );
    loop {
        let snapshot = crate::demo::snapshot(&path, Utc::now());
        *poller.snapshot.lock().unwrap() = snapshot.clone();
        publish(&app, &snapshot);
        crate::tray::refresh(&app);
        poller.wake.notified().await;
    }
}

/// Snapshot entries and fetch timing from the saved cache, so a restart
/// doesn't fetch an account again before it's due.
fn restore(cache: &Cache, now: DateTime<Utc>) -> (Vec<AccountUsage>, HashMap<String, Backoff>) {
    let mut entries = Vec::new();
    let mut backoffs = HashMap::new();
    for (id, c) in &cache.accounts {
        let rate_limited = c.rate_limited && c.retry_at.is_some_and(|t| t > now);
        backoffs.insert(
            id.clone(),
            Backoff {
                fetched_at: c.fetched_at.or(c.updated_at),
                failures: c.failures,
                retry_at: c.retry_at,
                rate_limited,
            },
        );
        if c.usage.is_none() && !rate_limited {
            continue;
        }
        entries.push(AccountUsage {
            id: id.clone(),
            label: String::new(),
            dir: id.clone(),
            source: Source::Detected,
            status: if rate_limited {
                Status::Error
            } else {
                Status::Cached
            },
            message: rate_limited.then(|| "Rate limited".into()),
            usage: c.usage.clone(),
            updated_at: c.updated_at,
            sessions: SessionCounts::default(),
        });
    }
    (entries, backoffs)
}

fn to_cache(snapshot: &Snapshot, backoffs: &HashMap<String, Backoff>) -> Cache {
    let accounts = snapshot
        .accounts
        .iter()
        .map(|a| {
            let b = backoffs.get(&a.id);
            let entry = CachedAccount {
                usage: a.usage.clone(),
                updated_at: a.updated_at,
                fetched_at: b.and_then(|b| b.fetched_at),
                retry_at: b.and_then(|b| b.retry_at),
                failures: b.map_or(0, |b| b.failures),
                rate_limited: b.is_some_and(|b| b.rate_limited),
            };
            (a.id.clone(), entry)
        })
        .collect();
    Cache { accounts }
}

async fn poll_once(
    poller: &Poller,
    client: &reqwest::Client,
    config: &PollConfig,
    backoffs: &mut HashMap<String, Backoff>,
    forced: bool,
) -> Snapshot {
    let Some(home) = dirs::home_dir() else {
        log::error!("no home directory; can't find Claude config folders");
        return Snapshot::default();
    };
    let env_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let accounts: Vec<Account> = accounts::resolve(&home, env_dir.as_deref(), &config.accounts)
        .into_iter()
        .filter(|a| !a.hidden)
        .collect();

    let mut previous: HashMap<String, AccountUsage> = poller
        .snapshot()
        .accounts
        .into_iter()
        .map(|a| (a.id.clone(), a))
        .collect();

    let mut out = Vec::with_capacity(accounts.len());
    for account in &accounts {
        let prev = previous.remove(&account.id);
        let backoff = backoffs.entry(account.id.clone()).or_default();
        out.push(poll_account(account, prev, backoff, client, config.interval, forced).await);
    }
    backoffs.retain(|id, _| accounts.iter().any(|a| &a.id == id));

    let snapshot = Snapshot {
        accounts: out,
        polled_at: Some(Utc::now()),
    };
    *poller.snapshot.lock().unwrap() = snapshot.clone();
    snapshot
}

async fn poll_account(
    account: &Account,
    prev: Option<AccountUsage>,
    backoff: &mut Backoff,
    client: &reqwest::Client,
    interval: Duration,
    forced: bool,
) -> AccountUsage {
    let mut entry = prev.unwrap_or_else(|| AccountUsage {
        id: account.id.clone(),
        label: String::new(),
        dir: account.dir.to_string_lossy().into_owned(),
        source: account.source,
        status: Status::Loading,
        message: None,
        usage: None,
        updated_at: None,
        sessions: SessionCounts::default(),
    });
    entry.label = account.label.clone();
    entry.source = account.source;
    entry.sessions = sessions::count(&account.dir);

    // Slack: the poll timer can fire a moment before the due time.
    if !forced
        && backoff
            .due(interval)
            .is_some_and(|at| Utc::now() + RETRY_SLACK < at)
    {
        return entry;
    }

    let creds = match credentials::read(&account.dir) {
        Ok(c) => c,
        Err(CredentialsError::Missing) => {
            entry.status = Status::LoggedOut;
            entry.message = Some("Not logged in".into());
            entry.usage = None;
            return entry;
        }
        Err(e) => {
            entry.status = Status::Error;
            entry.message = Some(capitalize(&e.to_string()));
            return entry;
        }
    };
    if creds.is_expired(Utc::now()) {
        entry.status = Status::Stale;
        entry.message = Some("Login expired; open Claude Code to refresh".into());
        return entry;
    }

    let result = usage::fetch(client, &creds.access_token).await;
    backoff.fetched_at = Some(Utc::now());
    match result {
        Ok(u) => {
            log::info!(
                "{}: session {} · week {}",
                account.label,
                fmt_pct(u.session.as_ref().map(|w| w.percent)),
                fmt_pct(u.week.as_ref().map(|w| w.percent)),
            );
            *backoff = Backoff {
                fetched_at: backoff.fetched_at,
                ..Backoff::default()
            };
            entry.status = Status::Ok;
            entry.message = None;
            entry.usage = Some(u);
            entry.updated_at = Some(Utc::now());
        }
        Err(FetchError::Unauthorized) => {
            entry.status = Status::Stale;
            entry.message = Some("Login rejected; open Claude Code to refresh".into());
        }
        Err(e) => {
            backoff.failures += 1;
            let retry_after = match e {
                FetchError::RateLimited(ra) => ra,
                _ => None,
            };
            let delay = backoff_delay(interval, backoff.failures, retry_after);
            backoff.retry_at = Some(Utc::now() + TimeDelta::from_std(delay).unwrap_or_default());
            backoff.rate_limited = matches!(e, FetchError::RateLimited(_));
            log::warn!("{}: {e}; retrying in {}s", account.label, delay.as_secs());
            entry.status = Status::Error;
            entry.message = Some(capitalize(&e.to_string()));
        }
    }
    entry
}

fn fmt_pct(p: Option<f64>) -> String {
    p.map_or_else(|| "n/a".into(), |p| format!("{p:.0}%"))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff_delay(MIN, 1, None), MIN);
        assert_eq!(backoff_delay(MIN, 2, None), 2 * MIN);
        assert_eq!(backoff_delay(MIN, 3, None), 4 * MIN);
        assert_eq!(backoff_delay(MIN, 10, None), MAX_BACKOFF);
        assert_eq!(backoff_delay(MIN, 100, None), MAX_BACKOFF);
    }

    #[test]
    fn backoff_respects_retry_after() {
        let ra = Duration::from_secs(30 * 60);
        assert_eq!(backoff_delay(MIN, 1, Some(ra)), ra);
    }

    fn cached(
        updated_ago: Option<i64>,
        retry_in: Option<i64>,
        rate_limited: bool,
    ) -> CachedAccount {
        let now = Utc::now();
        CachedAccount {
            usage: Some(Usage::default()),
            updated_at: updated_ago.map(|s| now - TimeDelta::seconds(s)),
            fetched_at: updated_ago.map(|s| now - TimeDelta::seconds(s)),
            retry_at: retry_in.map(|s| now + TimeDelta::seconds(s)),
            failures: u32::from(rate_limited),
            rate_limited,
        }
    }

    #[test]
    fn restore_waits_for_fresh_and_rate_limited_accounts() {
        let now = Utc::now();
        let cache = Cache {
            accounts: HashMap::from([
                ("fresh".into(), cached(Some(10), None, false)),
                ("old".into(), cached(Some(600), None, false)),
                ("limited".into(), cached(Some(600), Some(300), true)),
                ("expired-limit".into(), cached(Some(600), Some(-5), true)),
            ]),
        };
        let (entries, backoffs) = restore(&cache, now);

        let due = |id: &str| backoffs[id].due(MIN).is_some_and(|t| t > now);
        assert!(due("fresh") && !backoffs["fresh"].rate_limited);
        assert!(!due("old"));
        assert!(due("limited") && backoffs["limited"].rate_limited);
        assert!(!due("expired-limit") && !backoffs["expired-limit"].rate_limited);

        let status = |id: &str| entries.iter().find(|e| e.id == id).unwrap().status;
        assert_eq!(status("fresh"), Status::Cached);
        assert_eq!(status("limited"), Status::Error);
        assert_eq!(status("expired-limit"), Status::Cached);
    }

    #[test]
    fn cache_round_trips_through_snapshot() {
        let now = Utc::now();
        let cache = Cache {
            accounts: HashMap::from([("a".into(), cached(Some(600), Some(300), true))]),
        };
        let (accounts, backoffs) = restore(&cache, now);
        let snapshot = Snapshot {
            accounts,
            polled_at: None,
        };
        assert_eq!(to_cache(&snapshot, &backoffs), cache);
    }

    #[test]
    fn restore_falls_back_to_updated_at() {
        let mut c = cached(Some(10), None, false);
        c.fetched_at = None;
        let cache = Cache {
            accounts: HashMap::from([("a".into(), c.clone())]),
        };
        let (_, backoffs) = restore(&cache, Utc::now());
        assert_eq!(backoffs["a"].fetched_at, c.updated_at);
    }

    #[test]
    fn due_is_later_of_interval_and_retry() {
        let now = Utc::now();
        let b = Backoff {
            fetched_at: Some(now),
            ..Backoff::default()
        };
        assert_eq!(b.due(MIN), Some(now + TimeDelta::seconds(60)));
        let b = Backoff {
            retry_at: Some(now + TimeDelta::seconds(300)),
            ..b
        };
        assert_eq!(b.due(MIN), Some(now + TimeDelta::seconds(300)));
        assert_eq!(Backoff::default().due(MIN), None);
    }

    #[test]
    fn next_wait_sleeps_until_first_due() {
        let now = Utc::now();
        let at = |secs: i64| Backoff {
            fetched_at: Some(now - MIN_DELTA + TimeDelta::seconds(secs)),
            ..Backoff::default()
        };
        const MIN_DELTA: TimeDelta = TimeDelta::seconds(60);
        // Due in 10s and 40s: wake at the first.
        let wait = next_wait(&[at(40), at(10)], MIN, now);
        assert_eq!(wait, Duration::from_secs(10));
        // Overdue: short wait, not a spin.
        assert_eq!(next_wait(&[at(-30)], MIN, now), MIN_WAIT);
        // Nothing fetched yet: the normal interval.
        assert_eq!(next_wait(&[Backoff::default()], MIN, now), MIN);
    }

    #[test]
    fn session_counts_update_only_on_change() {
        let entry = |id: &str| AccountUsage {
            id: id.into(),
            label: String::new(),
            dir: String::new(),
            source: Source::Detected,
            status: Status::Ok,
            message: None,
            usage: None,
            updated_at: None,
            sessions: SessionCounts::default(),
        };
        let mut snapshot = Snapshot {
            accounts: vec![entry("a"), entry("b")],
            polled_at: None,
        };
        let busy = SessionCounts { active: 1, idle: 2 };
        let counts = HashMap::from([("a".into(), busy), ("gone".into(), busy)]);
        assert!(apply_session_counts(&mut snapshot, &counts));
        assert_eq!(snapshot.accounts[0].sessions, busy);
        assert_eq!(snapshot.accounts[1].sessions, SessionCounts::default());
        assert!(!apply_session_counts(&mut snapshot, &counts));
    }

    #[test]
    fn capitalize_first_letter() {
        assert_eq!(capitalize("login expired"), "Login expired");
        assert_eq!(capitalize(""), "");
    }
}
