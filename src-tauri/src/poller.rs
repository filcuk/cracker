//! Background polling: resolves accounts, reads credentials, fetches usage,
//! keeps the latest snapshot and emits `usage-updated` to all windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Notify;

use crate::accounts::{self, Account, AccountOptions, Source};
use crate::cache::{self, Cache, CachedAccount};
use crate::claude_cache::{self, Reading};
use crate::credentials::{self, CredentialsError, capitalize};
use crate::history::{FetchOutcome, History, Plan};
use crate::sessions::{self, SessionCounts};
use crate::usage::{self, FetchError, Usage};

pub const EVENT: &str = "usage-updated";
const DEFAULT_INTERVAL: Duration = Duration::from_secs(180);
/// Background tick: session counts are local files, so they refresh much
/// faster than usage; the same tick catches polls that came due during sleep.
const TICK: Duration = Duration::from_secs(5);
/// Shortest wait between poll passes, so a due time in the past can't spin.
const MIN_WAIT: Duration = Duration::from_secs(1);
/// Network errors (e.g. just after waking from sleep, before the network is
/// back) retry this soon, `QUICK_RETRIES` times, before the normal backoff.
const QUICK_RETRY: Duration = Duration::from_secs(15);
const QUICK_RETRIES: u32 = 2;
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// After a rate limit, successful fetches stay spaced out: the next ones
/// wait 4×, 2×, then 1× the interval, so one success doesn't
/// bring back the pace that got the account rate limited.
const COOLDOWN_STEPS: u32 = 3;
const RETRY_SLACK: TimeDelta = TimeDelta::seconds(2);
/// Longest wait honoured, from `Retry-After` or saved times (a clock that
/// was ahead, then corrected, can leave times far in the future).
const MAX_WAIT: TimeDelta = TimeDelta::hours(24);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not fetched yet.
    Loading,
    /// Figures saved by a previous run whose next fetch was due (or whose
    /// last fetch failed) at start; not fetched yet in this one.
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
    /// Plan from the credentials file, e.g. "Pro" (read every pass).
    pub plan: Option<String>,
    /// The last fetch was rate limited (429); `status` is then `Error`.
    pub rate_limited: bool,
    /// Running Claude Code sessions on this machine (read locally every poll).
    pub sessions: SessionCounts,
    /// Weekly % one session % costs, from the usage history (`estimate.rs`);
    /// `None` without enough history or with *Track usage* off.
    pub week_per_session: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub accounts: Vec<AccountUsage>,
    pub polled_at: Option<DateTime<Utc>>,
    /// Each account's next automatic fetch, soonest first, for the widget's
    /// countdown ring. Empty: nothing scheduled (none fetched yet, or
    /// auto-refresh off).
    pub next_fetches: Vec<FetchWindow>,
}

/// From the last fetch of the account that's due next to when it's due.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchWindow {
    pub from: DateTime<Utc>,
    pub at: DateTime<Utc>,
    /// The wait started from a Claude Code reading rather than a fetch.
    pub from_claude: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PollConfig {
    pub interval: Duration,
    /// Fetch automatically; off: only when forced or never fetched.
    pub auto: bool,
    pub accounts: AccountOptions,
}

impl Default for PollConfig {
    fn default() -> Self {
        Self {
            interval: DEFAULT_INTERVAL,
            auto: true,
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
    /// Wall-clock time of the next scheduled poll pass (`None` while one
    /// runs). The tick checks it because timers pause while the computer is
    /// suspended (Linux), so a poll due during sleep would otherwise wait out
    /// the rest of its timer after resume.
    next_due: Mutex<Option<DateTime<Utc>>>,
    /// Where last figures and backoff are saved (`None`: not saved).
    cache_dir: Option<PathBuf>,
    /// Held from updating the snapshot until it's published, by the poll
    /// loop and the tick alike, so snapshots go out in the order they were
    /// made (an older one published last showed stale session counts and
    /// repeated "Claude finished" alerts).
    publishing: Mutex<()>,
}

impl Poller {
    pub fn new(config: PollConfig, cache_dir: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Mutex::default(),
            config: Mutex::new(config),
            wake: Notify::new(),
            manual: AtomicBool::new(false),
            next_due: Mutex::new(None),
            cache_dir,
            publishing: Mutex::new(()),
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
    /// Last time the account was due but no request was made (logged out,
    /// login expired, unreadable credentials); checked again an interval
    /// later. Not saved.
    checked_at: Option<DateTime<Utc>>,
    failures: u32,
    /// Don't poll before this (after errors or a rate limit).
    retry_at: Option<DateTime<Utc>>,
    rate_limited: bool,
    /// Rate-limit cooldown: set to `COOLDOWN_STEPS` by a 429, lowered by one
    /// per success; the interval is doubled this many times (see `interval`).
    penalty: u32,
    /// Latest Claude Code reading adopted (see `claude_cache`); counts like
    /// a fetch of ours for when the next one is due. Not saved: the file is
    /// read again after a restart.
    read_at: Option<DateTime<Utc>>,
}

impl Backoff {
    /// The interval after a successful fetch, stretched by the rate-limit
    /// cooldown (never past `MAX_BACKOFF`, unless the interval itself is).
    fn interval(&self, interval: Duration) -> Duration {
        if self.penalty == 0 {
            return interval;
        }
        interval
            .saturating_mul(1u32 << self.penalty.min(10))
            .min(MAX_BACKOFF.max(interval))
    }

    /// When the next automatic fetch may happen; `None`: now. After a failed
    /// fetch the backoff decides (it can be shorter than the interval, see
    /// [`retry_delay`]); otherwise one interval after the last fetch.
    fn due(&self, interval: Duration) -> Option<DateTime<Utc>> {
        if self.failures > 0
            && let Some(at) = self.retry_at
        {
            return Some(at);
        }
        let interval = TimeDelta::from_std(self.interval(interval)).unwrap_or_default();
        self.fetched_at
            .max(self.checked_at)
            .max(self.read_at)
            .map(|t| t + interval)
            .max(self.retry_at)
    }

    /// The figures last shown came from Claude Code, not a fetch of ours.
    fn claude_reading_newer(&self) -> bool {
        self.read_at.is_some() && self.read_at > self.fetched_at
    }

    /// A newer Claude Code reading is shown: the next fetch waits an interval
    /// from it. A pending Retry-After still holds, and the cooldown isn't
    /// stepped down (only a success of ours does that).
    fn adopt(&mut self, at: DateTime<Utc>) {
        self.read_at = self.read_at.max(Some(at));
        self.failures = 0;
        self.rate_limited = false;
    }

    /// Pull times from the future back to `now` (or `MAX_WAIT` ahead for
    /// `retry_at`), so a clock that was ahead can't hold fetches back.
    fn clamp_to(&mut self, now: DateTime<Utc>) {
        self.fetched_at = self.fetched_at.map(|t| t.min(now));
        self.checked_at = self.checked_at.map(|t| t.min(now));
        self.read_at = self.read_at.map(|t| t.min(now));
        self.retry_at = self.retry_at.map(|t| t.min(now + MAX_WAIT));
    }

    /// Record a request and its outcome; returns the retry delay after a
    /// failure that backs off.
    fn record(
        &mut self,
        at: DateTime<Utc>,
        result: &Result<Usage, FetchError>,
        interval: Duration,
    ) -> Option<Duration> {
        match result {
            // A rejected login isn't retried sooner than usual: Claude Code
            // has to refresh it, which the next interval's read will see.
            // Only a success steps the rate-limit cooldown down.
            Ok(_) | Err(FetchError::Unauthorized | FetchError::Forbidden) => {
                let penalty = match result {
                    Ok(_) => self.penalty.saturating_sub(1),
                    Err(_) => self.penalty,
                };
                *self = Backoff {
                    fetched_at: Some(at),
                    penalty,
                    read_at: self.read_at,
                    ..Backoff::default()
                };
                None
            }
            Err(e) => {
                self.fetched_at = Some(at);
                self.failures += 1;
                let delay = retry_delay(e, interval, self.failures);
                self.retry_at = Some(later(at, delay));
                self.rate_limited = matches!(e, FetchError::RateLimited(_));
                if self.rate_limited {
                    self.penalty = COOLDOWN_STEPS;
                }
                Some(delay)
            }
        }
    }

    /// Due, but nothing was requested (see `checked_at`).
    fn skipped(&mut self, at: DateTime<Utc>) {
        self.checked_at = Some(at);
        self.rate_limited = false;
    }
}

/// `at + delay`, saturating instead of overflowing.
fn later(at: DateTime<Utc>, delay: Duration) -> DateTime<Utc> {
    TimeDelta::from_std(delay)
        .ok()
        .and_then(|d| at.checked_add_signed(d))
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

/// When the next poll pass should run: when the first account is due, at
/// most one interval away (accounts never fetched don't bring it closer).
fn next_due<'a>(
    backoffs: impl IntoIterator<Item = &'a Backoff>,
    interval: Duration,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    let latest = now + TimeDelta::from_std(interval).unwrap_or_default();
    backoffs
        .into_iter()
        .filter_map(|b| b.due(interval))
        .min()
        .map_or(latest, |at| at.min(latest))
}

/// Each account's next fetch with when its wait started, soonest first.
fn next_fetches<'a>(
    backoffs: impl IntoIterator<Item = &'a Backoff>,
    interval: Duration,
) -> Vec<FetchWindow> {
    let interval_delta = TimeDelta::from_std(interval).unwrap_or_default();
    let mut windows = backoffs
        .into_iter()
        .filter_map(|b| {
            let at = b.due(interval)?;
            let from = b.fetched_at.max(b.read_at).unwrap_or(at - interval_delta);
            Some(FetchWindow {
                from,
                at,
                from_claude: b.claude_reading_newer(),
            })
        })
        .collect::<Vec<_>>();
    windows.sort_by_key(|w| w.at);
    windows
}

/// Whether an account is due for an automatic fetch. With auto-refresh off,
/// only one never fetched or checked is (so it shows something at all).
fn fetch_due(backoff: &Backoff, config: &PollConfig, now: DateTime<Utc>) -> bool {
    if !config.auto {
        return backoff.fetched_at.is_none() && backoff.checked_at.is_none();
    }
    // Slack: the poll timer can fire a moment before the due time.
    backoff
        .due(config.interval)
        .is_none_or(|at| at <= now + RETRY_SLACK)
}

/// Timer length until `due` (at least `MIN_WAIT`, so an overdue time can't spin).
fn wait_until(due: DateTime<Utc>, now: DateTime<Utc>) -> Duration {
    (due - now).to_std().unwrap_or_default().max(MIN_WAIT)
}

/// Wait after the `failures`-th failed fetch in a row. Network errors first
/// retry quickly (the network may just not be back after a resume); other
/// errors, and network errors after that, back off from the interval. A rate
/// limit starts one step further (2× the interval): retrying after one
/// interval mostly got another 429.
fn retry_delay(error: &FetchError, interval: Duration, failures: u32) -> Duration {
    match error {
        FetchError::RateLimited(retry_after) => {
            backoff_delay(interval, failures.saturating_add(1), *retry_after)
        }
        FetchError::Network(_) if failures <= QUICK_RETRIES => QUICK_RETRY.min(interval),
        FetchError::Network(_) => backoff_delay(interval, failures - QUICK_RETRIES, None),
        _ => backoff_delay(interval, failures, None),
    }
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
    tauri::async_runtime::spawn(tick(poller.clone(), app.clone()));
    let client = usage::client();
    let cache_path = poller.cache_dir.as_ref().map(|d| d.join(cache::FILE));
    let mut saved = cache_path.as_deref().map(cache::load).unwrap_or_default();
    let interval = poller.config.lock().unwrap().interval;
    let (seed, mut backoffs) = restore(&saved, interval, Utc::now());
    poller.snapshot.lock().unwrap().accounts = seed;
    // Not forced: accounts restored as fresh or rate limited wait their turn.
    let mut forced = false;
    loop {
        *poller.next_due.lock().unwrap() = None;
        let config = poller.config.lock().unwrap().clone();
        let started = Utc::now();
        let (accounts, passes) = poll_once(&poller, &client, &config, &mut backoffs, forced).await;
        let snapshot = {
            let _publishing = poller.publishing.lock().unwrap();
            let snapshot = {
                let mut shared = poller.snapshot.lock().unwrap();
                *shared = Snapshot {
                    accounts,
                    polled_at: Some(Utc::now()),
                    next_fetches: if config.auto {
                        next_fetches(backoffs.values(), config.interval)
                    } else {
                        Vec::new()
                    },
                };
                // Counted now, not before the fetches: the tick may have
                // published newer counts meanwhile.
                count_sessions(&mut shared);
                shared.clone()
            };
            publish(&app, &snapshot);
            snapshot
        };
        remember_detected(&app, &snapshot, &config.accounts.seen_detected);
        // SQLite writes off the async runtime (the transcript scan may hold
        // the connection for a while).
        let (recorded, at) = (snapshot.clone(), Utc::now());
        let (handle, shared) = (app.clone(), poller.clone());
        tauri::async_runtime::spawn_blocking(move || {
            let history = handle.state::<History>();
            record_history(&history, &recorded, started, &passes);
            record_sessions(&history, &recorded, at);
            update_estimates(&shared, &handle, &history, at);
        });
        scan_transcripts(&app, &snapshot);
        if let Some(path) = &cache_path {
            let cache = to_cache(&snapshot, &backoffs);
            if cache != saved {
                cache::save(path, &cache);
                saved = cache;
            }
        }
        crate::tray::refresh(&app);
        let now = Utc::now();
        // Auto-refresh off: wait for *Refresh now* or a settings change.
        let due = config
            .auto
            .then(|| next_due(backoffs.values(), config.interval, now));
        *poller.next_due.lock().unwrap() = due;
        match due {
            Some(due) => tokio::select! {
                _ = tokio::time::sleep(wait_until(due, now)) => {}
                _ = poller.wake.notified() => {}
            },
            None => poller.wake.notified().await,
        }
        // Either way: a refresh asked for as the timer fired still counts.
        forced = poller.manual.swap(false, Ordering::Relaxed);
    }
}

/// What one poll pass learned about an account, for the history.
#[derive(Debug, Default)]
struct AccountPass {
    id: String,
    /// Outcome of the request made (or skipped as expired) in this pass.
    fetch: Option<(DateTime<Utc>, FetchOutcome)>,
    /// Plan from the credentials, read every pass.
    plan: Option<Plan>,
    /// A newer Claude Code reading shown in this pass.
    reading: Option<(DateTime<Utc>, Usage)>,
}

/// Appends the figures fetched in this pass (since `started`), the outcome
/// of each request and any plan change to the history.
fn record_history(
    history: &History,
    snapshot: &Snapshot,
    started: DateTime<Utc>,
    passes: &[AccountPass],
) {
    for p in passes {
        // A Claude Code reading predates `started`, so the loop below skips it.
        if let Some((at, usage)) = &p.reading {
            history.record_fetch(&p.id, *at, FetchOutcome::ClaudeCode);
            history.record(&p.id, *at, usage);
        }
        if let Some((at, outcome)) = p.fetch {
            history.record_fetch(&p.id, at, outcome);
        }
        if let Some(plan) = &p.plan {
            history.record_plan(&p.id, started, plan);
        }
    }
    let from_claude = |id: &str, at| {
        passes
            .iter()
            .any(|p| p.id == id && p.reading.as_ref().is_some_and(|(t, _)| *t == at))
    };
    for a in &snapshot.accounts {
        if a.status == Status::Ok
            && let (Some(at), Some(usage)) = (a.updated_at, &a.usage)
            && at >= started
            && !from_claude(&a.id, at)
        {
            history.record(&a.id, at, usage);
        }
    }
}

/// Re-reads each account's weekly % per session % from the history (just
/// written) and publishes the snapshot again if any changed.
fn update_estimates(poller: &Poller, app: &AppHandle, history: &History, at: DateTime<Utc>) {
    let ids: Vec<String> = poller
        .snapshot()
        .accounts
        .into_iter()
        .map(|a| a.id)
        .collect();
    let estimates: HashMap<String, Option<f64>> = ids
        .into_iter()
        .map(|id| {
            let r = if history.tracks_usage() {
                history
                    .read("estimate weekly use per session", |c| {
                        crate::estimate::week_per_session(c, &id, at.timestamp_millis())
                    })
                    .flatten()
            } else {
                None
            };
            (id, r)
        })
        .collect();
    let _publishing = poller.publishing.lock().unwrap();
    let updated = {
        let mut snapshot = poller.snapshot.lock().unwrap();
        let mut changed = false;
        for a in &mut snapshot.accounts {
            if let Some(&r) = estimates.get(&a.id)
                && a.week_per_session != r
            {
                a.week_per_session = r;
                changed = true;
            }
        }
        changed.then(|| snapshot.clone())
    };
    if let Some(snapshot) = &updated {
        publish(app, snapshot);
    }
}

/// Appends changed session counts (as of `at`) to the history. Not called
/// in demo mode.
fn record_sessions(history: &History, snapshot: &Snapshot, at: DateTime<Utc>) {
    history.record_sessions(
        at,
        snapshot
            .accounts
            .iter()
            .map(|a| (a.id.as_str(), a.sessions)),
    );
}

/// At quit: closes the accounts' session stretches in the history (zero
/// counts), so charts don't count time after the app stopped watching.
pub fn record_exit(app: &AppHandle) {
    if crate::demo::path_from_env().is_some() {
        return;
    }
    let snapshot = app.state::<Arc<Poller>>().snapshot();
    app.state::<History>().record_sessions(
        Utc::now(),
        snapshot
            .accounts
            .iter()
            .map(|a| (a.id.as_str(), SessionCounts::default())),
    );
}

/// Reads new token usage from the shown accounts' transcripts in the
/// background (session tracking only). Not called in demo mode.
fn scan_transcripts(app: &AppHandle, snapshot: &Snapshot) {
    if !app.state::<History>().tracks_sessions() {
        return;
    }
    let accounts: Vec<(String, PathBuf)> = snapshot
        .accounts
        .iter()
        .map(|a| (a.id.clone(), PathBuf::from(&a.dir)))
        .collect();
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::transcripts::scan_all(&app.state::<History>(), &accounts);
    });
}

/// Sends a new snapshot to all windows and lets auto-minimise and
/// notifications react to it.
fn publish(app: &AppHandle, snapshot: &Snapshot) {
    if let Err(e) = app.emit(EVENT, snapshot) {
        log::warn!("failed to emit {EVENT}: {e}");
    }
    crate::widget::on_sessions(app, has_sessions(snapshot));
    crate::notify::on_snapshot(app, snapshot);
}

/// Whether any shown account has a Claude Code session working or waiting
/// for the user right now (idle sessions at the prompt don't count).
fn has_sessions(snapshot: &Snapshot) -> bool {
    snapshot
        .accounts
        .iter()
        .any(|a| a.sessions.active + a.sessions.waiting > 0)
}

/// Every `TICK`: wakes the poll loop if its next pass is due by the wall
/// clock (see `Poller::next_due`) or Claude Code saved a new reading (also
/// with auto-refresh off), re-counts each account's live sessions and
/// emits an update only when a count changed.
async fn tick(poller: Arc<Poller>, app: AppHandle) {
    let mut watch = claude_cache::Watch::default();
    let home = dirs::home_dir();
    loop {
        tokio::time::sleep(TICK).await;
        // A new Claude Code reading: a pass shows it (no request is made
        // unless one is due anyway).
        let dirs: Vec<PathBuf> = poller
            .snapshot()
            .accounts
            .iter()
            .map(|a| PathBuf::from(&a.dir))
            .collect();
        let reading = home
            .as_deref()
            .is_some_and(|h| watch.changed(dirs.iter().map(PathBuf::as_path), h));
        let due = {
            let mut next = poller.next_due.lock().unwrap();
            let due = next.is_some_and(|t| t <= Utc::now());
            if due {
                *next = None; // wake once; the pass sets the next time
            }
            due
        };
        if due || reading {
            poller.wake.notify_one();
        }
        let updated = {
            let _publishing = poller.publishing.lock().unwrap();
            let updated = {
                let mut snapshot = poller.snapshot.lock().unwrap();
                count_sessions(&mut snapshot).then(|| snapshot.clone())
            };
            if let Some(snapshot) = &updated {
                publish(&app, snapshot);
            }
            updated
        };
        if let Some(snapshot) = updated {
            let (app, at) = (app.clone(), Utc::now());
            tauri::async_runtime::spawn_blocking(move || {
                record_sessions(&app.state::<History>(), &snapshot, at);
            });
        }
    }
}

/// Re-counts each account's sessions (a few small local files; done under
/// the snapshot lock so counts never go backwards); true if any changed.
fn count_sessions(snapshot: &mut Snapshot) -> bool {
    let mut changed = false;
    for a in &mut snapshot.accounts {
        let c = sessions::count(Path::new(&a.dir));
        if a.sessions != c {
            a.sessions = c;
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
/// doesn't fetch an account again before it's due. An account whose last
/// fetch succeeded and whose next one isn't due yet is restored as `Ok`: its
/// figures are as current as if the app had kept running.
fn restore(
    cache: &Cache,
    interval: Duration,
    now: DateTime<Utc>,
) -> (Vec<AccountUsage>, HashMap<String, Backoff>) {
    let mut entries = Vec::new();
    let mut backoffs = HashMap::new();
    for (id, c) in &cache.accounts {
        let rate_limited = c.rate_limited && c.retry_at.is_some_and(|t| t > now);
        let mut backoff = Backoff {
            fetched_at: c.fetched_at.or(c.updated_at),
            checked_at: None,
            failures: c.failures,
            retry_at: c.retry_at,
            rate_limited,
            penalty: c.penalty.min(COOLDOWN_STEPS),
            read_at: None,
        };
        backoff.clamp_to(now);
        // `updated_at` is set just after `fetched_at` on a successful fetch.
        let last_ok = c.failures == 0 && c.updated_at.is_some() && c.updated_at >= c.fetched_at;
        let live = last_ok && backoff.due(interval).is_some_and(|t| t > now);
        backoffs.insert(id.clone(), backoff);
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
            } else if live && c.usage.is_some() {
                Status::Ok
            } else {
                Status::Cached
            },
            message: rate_limited.then(|| "Rate limited".into()),
            usage: c.usage.clone(),
            updated_at: c.updated_at,
            plan: None,
            rate_limited,
            sessions: SessionCounts::default(),
            week_per_session: None,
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
                penalty: b.map_or(0, |b| b.penalty),
            };
            (a.id.clone(), entry)
        })
        .collect();
    Cache { accounts }
}

/// Adds detected folders that are logged in to `seen_detected` and drops
/// ones that no longer exist, so a folder that logs out stays listed as
/// *Not logged in* (`accounts::detect`). Saves only when the list changes.
fn remember_detected(app: &AppHandle, snapshot: &Snapshot, seen: &[PathBuf]) {
    let fresh: Vec<PathBuf> = snapshot
        .accounts
        .iter()
        .filter(|a| a.source == Source::Detected && a.status != Status::LoggedOut)
        .map(|a| PathBuf::from(&a.dir))
        .filter(|d| !seen.contains(d))
        .collect();
    if fresh.is_empty() && seen.iter().all(|d| d.is_dir()) {
        return;
    }
    crate::settings::update(app, |s| {
        s.seen_detected.retain(|d| d.is_dir());
        for d in fresh {
            if !s.seen_detected.contains(&d) {
                s.seen_detected.push(d);
            }
        }
    });
}

async fn poll_once(
    poller: &Poller,
    client: &reqwest::Client,
    config: &PollConfig,
    backoffs: &mut HashMap<String, Backoff>,
    forced: bool,
) -> (Vec<AccountUsage>, Vec<AccountPass>) {
    let Some(home) = dirs::home_dir() else {
        log::error!("no home directory; can't find Claude config folders");
        return (Vec::new(), Vec::new());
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

    // All accounts at once, so N accounts offline take one timeout, not N.
    let tasks: Vec<_> = accounts
        .iter()
        .map(|account| {
            let account = account.clone();
            let prev = previous.remove(&account.id);
            let mut backoff = backoffs.remove(&account.id).unwrap_or_default();
            let reading = claude_cache::read(&account.dir, &home, Utc::now());
            let (client, config) = (client.clone(), config.clone());
            tauri::async_runtime::spawn(async move {
                let mut pass = AccountPass {
                    id: account.id.clone(),
                    ..AccountPass::default()
                };
                let usage = poll_account(
                    &account,
                    prev,
                    &mut backoff,
                    reading,
                    &client,
                    &config,
                    forced,
                    &mut pass,
                )
                .await;
                (usage, backoff, pass)
            })
        })
        .collect();
    let mut out = Vec::with_capacity(accounts.len());
    let mut passes = Vec::with_capacity(accounts.len());
    // Awaited in account order, so the widget's order is unchanged.
    for (account, task) in accounts.iter().zip(tasks) {
        match task.await {
            Ok((usage, backoff, pass)) => {
                backoffs.insert(account.id.clone(), backoff);
                out.push(usage);
                passes.push(pass);
            }
            Err(e) => log::error!("{}: poll task failed: {e}", log_name(account)),
        }
    }
    backoffs.retain(|id, _| accounts.iter().any(|a| &a.id == id));
    (out, passes)
}

#[allow(clippy::too_many_arguments)]
async fn poll_account(
    account: &Account,
    prev: Option<AccountUsage>,
    backoff: &mut Backoff,
    reading: Option<Reading>,
    client: &reqwest::Client,
    config: &PollConfig,
    forced: bool,
    pass: &mut AccountPass,
) -> AccountUsage {
    let interval = config.interval;
    let mut entry = prev.unwrap_or_else(|| AccountUsage {
        id: account.id.clone(),
        label: String::new(),
        dir: account.dir.to_string_lossy().into_owned(),
        source: account.source,
        status: Status::Loading,
        message: None,
        usage: None,
        updated_at: None,
        plan: None,
        rate_limited: false,
        week_per_session: None,
        sessions: SessionCounts::default(),
    });
    entry.label = account.label.clone();
    entry.source = account.source;
    // Read every pass (a cheap local file), so the plan shows even when the
    // account isn't due for a fetch. The token is only used if it is.
    // Blocking: on Windows a read can wait briefly for Claude Code to finish
    // writing the file (`credentials::read`).
    let dir = account.dir.clone();
    let creds = tauri::async_runtime::spawn_blocking(move || credentials::read(&dir))
        .await
        .unwrap_or_else(|e| Err(CredentialsError::Invalid(e.to_string())));
    entry.plan = creds.as_ref().ok().and_then(|c| c.plan.clone());
    pass.plan = creds.as_ref().ok().map(|c| Plan {
        subscription_type: c.subscription_type.clone(),
        rate_limit_tier: c.rate_limit_tier.clone(),
    });

    let now = Utc::now();
    backoff.clamp_to(now);
    // Claude Code fetched since we did: show its figures, and wait an
    // interval from them before asking the endpoint ourselves.
    if let Some(r) = reading
        && entry.updated_at.is_none_or(|t| r.fetched_at > t)
    {
        log::info!(
            "{}: from Claude Code: session {} · week {}",
            log_name(account),
            fmt_pct(r.usage.session.as_ref().map(|w| w.percent)),
            fmt_pct(r.usage.week.as_ref().map(|w| w.percent)),
        );
        backoff.adopt(r.fetched_at);
        entry.status = Status::Ok;
        entry.message = None;
        entry.rate_limited = false;
        entry.usage = Some(r.usage.clone());
        entry.updated_at = Some(r.fetched_at);
        pass.reading = Some((r.fetched_at, r.usage));
    }
    if !forced && !fetch_due(backoff, config, now) {
        return entry;
    }

    // No request on these paths: check again an interval later, and they
    // aren't rate limits.
    let creds = match creds {
        Ok(c) => c,
        Err(e) => {
            backoff.skipped(now);
            entry.rate_limited = false;
            match e {
                CredentialsError::Missing => {
                    entry.status = Status::LoggedOut;
                    entry.message = Some("Not logged in".into());
                    entry.usage = None;
                }
                CredentialsError::NoToken => {
                    entry.status = Status::Stale;
                    entry.message = Some("Not authenticated".into());
                }
                CredentialsError::Invalid(_) => {
                    log::warn!("{}: {e}", log_name(account));
                    entry.status = Status::Error;
                    entry.message = Some("Can't read login".into());
                }
            }
            return entry;
        }
    };
    if creds.is_expired(now) {
        backoff.skipped(now);
        pass.fetch = Some((now, FetchOutcome::Expired));
        entry.rate_limited = false;
        entry.status = Status::Stale;
        entry.message = Some("Not authenticated".into());
        return entry;
    }

    let result = usage::fetch(client, &creds.access_token).await;
    let at = Utc::now();
    pass.fetch = Some((at, FetchOutcome::of(&result)));
    let retry = backoff.record(at, &result, interval);
    entry.rate_limited = backoff.rate_limited;
    let name = log_name(account);
    match result {
        Ok(u) => {
            log::info!(
                "{name}: session {} · week {}",
                fmt_pct(u.session.as_ref().map(|w| w.percent)),
                fmt_pct(u.week.as_ref().map(|w| w.percent)),
            );
            entry.status = Status::Ok;
            entry.message = None;
            entry.usage = Some(u);
            entry.updated_at = Some(Utc::now());
        }
        Err(FetchError::Unauthorized) => {
            log::warn!("{name}: login rejected");
            entry.status = Status::Stale;
            entry.message = Some("Not authenticated".into());
        }
        Err(FetchError::Forbidden) => {
            log::warn!("{name}: login has no access to usage (403)");
            entry.status = Status::Stale;
            entry.message = Some("No access to usage".into());
        }
        Err(e) => {
            let delay = retry.unwrap_or_default();
            log::warn!("{name}: {e}; retrying in {}s", delay.as_secs());
            entry.status = Status::Error;
            // Short enough for one line on the card; the log has the reason.
            entry.message = Some(match e {
                FetchError::Network(_) => "Network error".into(),
                e => capitalize(&e.to_string()),
            });
        }
    }
    entry
}

/// The account as named in the log: its folder name, not the label (which
/// defaults to the account's email address).
fn log_name(account: &Account) -> String {
    account.dir.file_name().map_or_else(
        || "account".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn fmt_pct(p: Option<f64>) -> String {
    p.map_or_else(|| "n/a".into(), |p| format!("{p:.0}%"))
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
            penalty: if rate_limited { COOLDOWN_STEPS } else { 0 },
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
        let (entries, backoffs) = restore(&cache, MIN, now);

        let due = |id: &str| backoffs[id].due(MIN).is_some_and(|t| t > now);
        assert!(due("fresh") && !backoffs["fresh"].rate_limited);
        assert!(!due("old"));
        assert!(due("limited") && backoffs["limited"].rate_limited);
        assert!(!due("expired-limit") && !backoffs["expired-limit"].rate_limited);

        let status = |id: &str| entries.iter().find(|e| e.id == id).unwrap().status;
        assert_eq!(status("fresh"), Status::Ok);
        assert_eq!(status("old"), Status::Cached);
        assert_eq!(status("limited"), Status::Error);
        assert_eq!(status("expired-limit"), Status::Cached);
    }

    #[test]
    fn restore_keeps_cached_after_a_failed_fetch() {
        let now = Utc::now();
        // Last fetch 10s ago was rejected (no failure count): older figures.
        let rejected = CachedAccount {
            fetched_at: Some(now - TimeDelta::seconds(10)),
            ..cached(Some(600), None, false)
        };
        // Network error 10s ago, retry not due yet.
        let failed = CachedAccount {
            fetched_at: Some(now - TimeDelta::seconds(10)),
            failures: 1,
            ..cached(Some(600), Some(5), false)
        };
        let cache = Cache {
            accounts: HashMap::from([("rejected".into(), rejected), ("failed".into(), failed)]),
        };
        let (entries, _) = restore(&cache, MIN, now);
        assert!(entries.iter().all(|e| e.status == Status::Cached));
    }

    #[test]
    fn cache_round_trips_through_snapshot() {
        let now = Utc::now();
        let cache = Cache {
            accounts: HashMap::from([("a".into(), cached(Some(600), Some(300), true))]),
        };
        let (accounts, backoffs) = restore(&cache, MIN, now);
        let snapshot = Snapshot {
            accounts,
            polled_at: None,
            next_fetches: Vec::new(),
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
        let (_, backoffs) = restore(&cache, MIN, Utc::now());
        assert_eq!(backoffs["a"].fetched_at, c.updated_at);
    }

    #[test]
    fn network_errors_retry_quickly_then_back_off() {
        let net = FetchError::Network("offline".into());
        assert_eq!(retry_delay(&net, MIN, 1), QUICK_RETRY);
        assert_eq!(retry_delay(&net, MIN, 2), QUICK_RETRY);
        assert_eq!(retry_delay(&net, MIN, 3), MIN);
        assert_eq!(retry_delay(&net, MIN, 4), 2 * MIN);
        // Never later than a normal poll would be.
        let short = Duration::from_secs(10);
        assert_eq!(retry_delay(&net, short, 1), short);
        // Other errors back off from the interval straight away.
        assert_eq!(retry_delay(&FetchError::Http(500), MIN, 1), MIN);
        let ra = Duration::from_secs(600);
        assert_eq!(retry_delay(&FetchError::RateLimited(Some(ra)), MIN, 1), ra);
        // Rate limits start at twice the interval.
        assert_eq!(retry_delay(&FetchError::RateLimited(None), MIN, 1), 2 * MIN);
        assert_eq!(retry_delay(&FetchError::RateLimited(None), MIN, 2), 4 * MIN);
    }

    #[test]
    fn rate_limit_cooldown_steps_down_per_success() {
        let now = Utc::now();
        let mut b = Backoff::default();
        b.record(now, &Err(FetchError::RateLimited(None)), MIN);
        assert_eq!(b.due(MIN), Some(now + TimeDelta::minutes(2)));
        // Successes: 4×, 2×, then back to 1× the interval.
        for mins in [4, 2, 1, 1] {
            b.record(now, &Ok(Usage::default()), MIN);
            assert_eq!(b.due(MIN), Some(now + TimeDelta::minutes(mins)));
        }
        // Network errors and rejected logins leave the cooldown alone.
        b.record(now, &Err(FetchError::RateLimited(None)), MIN);
        b.record(now, &Err(FetchError::Network("x".into())), MIN);
        b.record(now, &Err(FetchError::Unauthorized), MIN);
        assert_eq!(b.penalty, COOLDOWN_STEPS);
        // Capped at MAX_BACKOFF, unless the interval is longer.
        assert_eq!(b.interval(Duration::from_secs(300)), MAX_BACKOFF);
        let long = Duration::from_secs(30 * 60);
        assert_eq!(b.interval(long), long);
    }

    #[test]
    fn quick_retry_is_due_before_the_interval() {
        let now = Utc::now();
        let b = Backoff {
            fetched_at: Some(now),
            checked_at: None,
            failures: 1,
            retry_at: Some(now + TimeDelta::seconds(15)),
            rate_limited: false,
            penalty: 0,
            read_at: None,
        };
        assert_eq!(b.due(MIN), Some(now + TimeDelta::seconds(15)));
    }

    #[test]
    fn claude_code_reading_counts_like_a_fetch() {
        let now = Utc::now();
        let secs = TimeDelta::seconds;
        let mut b = Backoff::default();
        b.record(now, &Ok(Usage::default()), MIN);
        b.adopt(now + secs(30));
        assert_eq!(b.due(MIN), Some(now + secs(90)));
        assert!(b.claude_reading_newer());
        let w = next_fetches([&b], MIN)[0].clone();
        assert_eq!(
            (w.from, w.at, w.from_claude),
            (now + secs(30), now + secs(90), true)
        );
        // An older reading doesn't move it back.
        b.adopt(now);
        assert_eq!(b.due(MIN), Some(now + secs(90)));
        // Our own fetch after it: no longer from Claude Code.
        b.record(now + secs(100), &Ok(Usage::default()), MIN);
        assert!(!b.claude_reading_newer());
        assert!(!next_fetches([&b], MIN)[0].from_claude);

        // Rate limited: the reading clears the error but Retry-After holds,
        // and the cooldown isn't stepped down.
        let mut b = Backoff::default();
        let ra = Duration::from_secs(600);
        b.record(now, &Err(FetchError::RateLimited(Some(ra))), MIN);
        b.adopt(now + secs(10));
        assert!(!b.rate_limited && b.failures == 0);
        assert_eq!(b.penalty, COOLDOWN_STEPS);
        assert_eq!(b.due(MIN), Some(now + secs(600)));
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
    fn next_due_is_first_account_due() {
        let now = Utc::now();
        let secs = TimeDelta::seconds;
        let at = |s: i64| Backoff {
            fetched_at: Some(now - secs(60) + secs(s)),
            ..Backoff::default()
        };
        // Due in 10s and 40s: the first.
        assert_eq!(next_due(&[at(40), at(10)], MIN, now), now + secs(10));
        // Nothing fetched yet, or backoff beyond an interval: one interval.
        assert_eq!(next_due(&[Backoff::default()], MIN, now), now + secs(60));
        let limited = Backoff {
            retry_at: Some(now + secs(600)),
            ..Backoff::default()
        };
        assert_eq!(next_due(&[limited], MIN, now), now + secs(60));
    }

    #[test]
    fn fetch_due_follows_auto_refresh() {
        let now = Utc::now();
        let secs = TimeDelta::seconds;
        let auto = PollConfig {
            interval: MIN,
            ..PollConfig::default()
        };
        let manual = PollConfig {
            auto: false,
            ..auto.clone()
        };
        let fetched = |ago: i64| Backoff {
            fetched_at: Some(now - secs(ago)),
            ..Backoff::default()
        };
        // Auto: due an interval after the last fetch (with slack), or never fetched.
        assert!(fetch_due(&fetched(60), &auto, now));
        assert!(!fetch_due(&fetched(10), &auto, now));
        assert!(fetch_due(&Backoff::default(), &auto, now));
        // Manual: only never fetched or checked, however long ago the last fetch.
        assert!(!fetch_due(&fetched(3600), &manual, now));
        assert!(fetch_due(&Backoff::default(), &manual, now));
        let checked = Backoff {
            checked_at: Some(now - secs(3600)),
            ..Backoff::default()
        };
        assert!(!fetch_due(&checked, &manual, now));
        let failed = Backoff {
            failures: 1,
            retry_at: Some(now - secs(1)),
            ..fetched(30)
        };
        assert!(fetch_due(&failed, &auto, now));
        assert!(!fetch_due(&failed, &manual, now), "no retries when manual");
    }

    #[test]
    fn next_fetches_are_soonest_first_with_their_start() {
        let now = Utc::now();
        let secs = TimeDelta::seconds;
        let fetched = |ago: i64| Backoff {
            fetched_at: Some(now - secs(ago)),
            ..Backoff::default()
        };
        let w = next_fetches(&[fetched(10), fetched(50), Backoff::default()], MIN);
        assert_eq!(w.len(), 2, "never fetched: no window");
        assert_eq!((w[0].from, w[0].at), (now - secs(50), now + secs(10)));
        assert_eq!((w[1].from, w[1].at), (now - secs(10), now + secs(50)));
        assert!(next_fetches(&[Backoff::default()], MIN).is_empty());
    }

    #[test]
    fn wait_until_never_spins() {
        let now = Utc::now();
        assert_eq!(
            wait_until(now + TimeDelta::seconds(10), now),
            Duration::from_secs(10)
        );
        assert_eq!(wait_until(now - TimeDelta::seconds(30), now), MIN_WAIT);
    }

    #[test]
    fn session_counts_update_only_on_change() {
        let tmp = tempfile::tempdir().unwrap();
        let busy_dir = tmp.path().join("a");
        let sessions = busy_dir.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        // This test process stands in for a running Claude Code session.
        let pid = std::process::id();
        std::fs::write(
            sessions.join(format!("{pid}.json")),
            format!(r#"{{"pid":{pid},"status":"busy"}}"#),
        )
        .unwrap();
        let entry = |id: &str| AccountUsage {
            id: id.into(),
            label: String::new(),
            dir: tmp.path().join(id).to_string_lossy().into_owned(),
            source: Source::Detected,
            status: Status::Ok,
            message: None,
            usage: None,
            updated_at: None,
            plan: None,
            rate_limited: false,
            week_per_session: None,
            sessions: SessionCounts::default(),
        };
        let mut snapshot = Snapshot {
            accounts: vec![entry("a"), entry("b")],
            polled_at: None,
            next_fetches: Vec::new(),
        };
        assert!(count_sessions(&mut snapshot));
        assert_eq!(
            snapshot.accounts[0].sessions,
            SessionCounts {
                active: 1,
                ..SessionCounts::default()
            }
        );
        assert_eq!(snapshot.accounts[1].sessions, SessionCounts::default());
        assert!(!count_sessions(&mut snapshot));
    }

    #[test]
    fn capitalize_first_letter() {
        assert_eq!(capitalize("login expired"), "Login expired");
        assert_eq!(capitalize(""), "");
    }

    #[test]
    fn skipped_accounts_wait_an_interval() {
        let now = Utc::now();
        // Fetched long ago, then the login expired: due, but not every pass.
        let mut b = Backoff {
            fetched_at: Some(now - TimeDelta::hours(3)),
            ..Backoff::default()
        };
        assert!(b.due(MIN).unwrap() < now);
        b.skipped(now);
        assert_eq!(b.due(MIN), Some(now + TimeDelta::minutes(1)));
        assert!(!b.rate_limited);
    }

    #[test]
    fn rejected_login_resets_the_backoff() {
        let now = Utc::now();
        // An earlier network error left a retry time that's now past.
        let mut b = Backoff {
            fetched_at: Some(now - TimeDelta::minutes(5)),
            failures: 1,
            retry_at: Some(now - TimeDelta::minutes(4)),
            ..Backoff::default()
        };
        assert_eq!(b.record(now, &Err(FetchError::Unauthorized), MIN), None);
        assert_eq!((b.failures, b.retry_at), (0, None));
        assert_eq!(b.due(MIN), Some(now + TimeDelta::minutes(1)));
    }

    #[test]
    fn record_outcomes() {
        let now = Utc::now();
        let mut b = Backoff::default();
        let limited = Err(FetchError::RateLimited(Some(Duration::from_secs(600))));
        assert_eq!(b.record(now, &limited, MIN), Some(Duration::from_secs(600)));
        assert!(b.rate_limited && b.failures == 1 && b.penalty == COOLDOWN_STEPS);
        // A different error clears the rate limit flag.
        let delay = b.record(now, &Err(FetchError::Network("x".into())), MIN);
        assert_eq!(delay, Some(QUICK_RETRY));
        assert!(!b.rate_limited && b.failures == 2);
        assert_eq!(b.due(MIN), Some(now + TimeDelta::seconds(15)));
        // Success resets everything but the fetch time, and steps the
        // rate-limit cooldown down.
        assert_eq!(b.record(now, &Ok(Usage::default()), MIN), None);
        assert_eq!((b.failures, b.retry_at, b.rate_limited), (0, None, false));
        assert_eq!(b.fetched_at, Some(now));
        assert_eq!(b.penalty, COOLDOWN_STEPS - 1);
    }

    #[test]
    fn future_times_are_clamped() {
        let now = Utc::now();
        let mut b = Backoff {
            fetched_at: Some(now + TimeDelta::days(2)),
            failures: 1,
            retry_at: Some(now + TimeDelta::days(30)),
            ..Backoff::default()
        };
        b.clamp_to(now);
        assert_eq!(b.fetched_at, Some(now));
        assert_eq!(b.retry_at, Some(now + MAX_WAIT));
        assert_eq!(later(now, Duration::MAX), DateTime::<Utc>::MAX_UTC);
    }
}
