//! Background polling: resolves accounts, reads credentials, fetches usage,
//! keeps the latest snapshot and emits `usage-updated` to all windows.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

use crate::accounts::{self, Account, AccountOptions, Source};
use crate::credentials::{self, CredentialsError};
use crate::sessions::{self, SessionCounts};
use crate::usage::{self, FetchError, Usage};

pub const EVENT: &str = "usage-updated";
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);
const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    /// Not fetched yet.
    Loading,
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
}

impl Poller {
    pub fn new(config: PollConfig) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Mutex::default(),
            config: Mutex::new(config),
            wake: Notify::new(),
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    /// Poll now instead of waiting for the timer (rate-limit backoff still applies).
    pub fn refresh(&self) {
        self.wake.notify_one();
    }

    /// Replace the config and poll right away.
    pub fn set_config(&self, config: PollConfig) {
        *self.config.lock().unwrap() = config;
        self.refresh();
    }
}

#[derive(Debug, Default)]
struct Backoff {
    failures: u32,
    retry_at: Option<Instant>,
    rate_limited: bool,
}

/// Exponential backoff from the poll interval, capped, never below Retry-After.
fn backoff_delay(interval: Duration, failures: u32, retry_after: Option<Duration>) -> Duration {
    let exp = interval.saturating_mul(1u32 << failures.saturating_sub(1).min(10));
    exp.min(MAX_BACKOFF).max(retry_after.unwrap_or_default())
}

pub async fn run(poller: Arc<Poller>, app: AppHandle) {
    let client = usage::client();
    let mut backoffs: HashMap<String, Backoff> = HashMap::new();
    let mut forced = true;
    loop {
        let config = poller.config.lock().unwrap().clone();
        let snapshot = poll_once(&poller, &client, &config, &mut backoffs, forced).await;
        if let Err(e) = app.emit(EVENT, &snapshot) {
            log::warn!("failed to emit {EVENT}: {e}");
        }
        crate::tray::refresh(&app);
        forced = tokio::select! {
            _ = tokio::time::sleep(config.interval) => false,
            _ = poller.wake.notified() => true,
        };
    }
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

    if let Some(at) = backoff.retry_at {
        let waiting = Instant::now() < at;
        if waiting && (!forced || backoff.rate_limited) {
            return entry;
        }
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

    match usage::fetch(client, &creds.access_token).await {
        Ok(u) => {
            log::info!(
                "{}: session {} · week {}",
                account.label,
                fmt_pct(u.session.as_ref().map(|w| w.percent)),
                fmt_pct(u.week.as_ref().map(|w| w.percent)),
            );
            *backoff = Backoff::default();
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
            backoff.retry_at = Some(Instant::now() + delay);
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

    #[test]
    fn capitalize_first_letter() {
        assert_eq!(capitalize("login expired"), "Login expired");
        assert_eq!(capitalize(""), "");
    }
}
