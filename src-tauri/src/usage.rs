//! Client for the (undocumented) Claude OAuth usage endpoint.
//! Parsing is deliberately lenient: see DESIGN.md ("Data source").

use std::collections::HashSet;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";
/// Top-level keys shown in the widget; any other key holding a window is an
/// extra limit (e.g. a per-model weekly one), kept for the history only.
const SESSION_KEY: &str = "five_hour";
const WEEK_KEY: &str = "seven_day";
/// The weekly limit split by where it was used (`rows`: `key`,
/// `percent_of_limit`), e.g. Claude Code, chats, Cowork.
const BREAKDOWN_KEY: &str = "seven_day_breakdown";
/// The breakdown row for Claude Code (any computer).
const CLAUDE_CODE_ROW: &str = "claude_code";

/// One limit window (session or week).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// 0–100.
    pub percent: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Usage {
    /// Current 5-hour period.
    pub session: Option<Window>,
    /// 7-day limit.
    pub week: Option<Window>,
    /// Other limit windows in the response, keyed by their field name (e.g.
    /// `seven_day_opus`). Only recorded in the history, so not serialised
    /// (not sent to the frontend or cached).
    #[serde(skip)]
    pub extra: Vec<(String, Window)>,
    /// Weekly limit % used outside Claude Code (chats, Cowork, other), from
    /// `seven_day_breakdown`; `None` without one. History only, like `extra`.
    #[serde(skip)]
    pub week_elsewhere: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// 401: token expired or rejected; Claude Code needs to refresh it.
    Unauthorized,
    /// 403: the token is valid but can't read usage (e.g. lacks the scope).
    Forbidden,
    /// 429, with the server's Retry-After if given.
    RateLimited(Option<Duration>),
    Http(u16),
    Network(String),
    Parse,
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => write!(f, "login expired"),
            Self::Forbidden => write!(f, "login has no access to usage"),
            Self::RateLimited(_) => write!(f, "rate limited"),
            Self::Http(code) => write!(f, "server error (HTTP {code})"),
            Self::Network(why) => write!(f, "network error: {why}"),
            Self::Parse => write!(f, "unexpected response"),
        }
    }
}

/// Longest `Retry-After` honoured (a day); larger values are capped.
const MAX_RETRY_AFTER_SECS: u64 = 24 * 60 * 60;

pub fn client() -> reqwest::Client {
    crate::http_client(Duration::from_secs(20))
}

pub async fn fetch(client: &reqwest::Client, token: &str) -> Result<Usage, FetchError> {
    let resp = client
        .get(USAGE_URL)
        .bearer_auth(token)
        .header("anthropic-beta", BETA_HEADER)
        .send()
        .await
        .map_err(|e| FetchError::Network(short_reason(&e)))?;

    let status = resp.status().as_u16();
    match status {
        200..=299 => {}
        401 => return Err(FetchError::Unauthorized),
        403 => return Err(FetchError::Forbidden),
        429 => {
            let retry = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| retry_after(s, Utc::now()));
            return Err(FetchError::RateLimited(retry));
        }
        _ => return Err(FetchError::Http(status)),
    }

    let json: Value = resp.json().await.map_err(|_| FetchError::Parse)?;
    Ok(parse(&json))
}

/// A `Retry-After` value, in seconds or as an HTTP date, capped at a day.
/// `None` for 0 (common, and says nothing: the backoff decides), a date
/// already past, or anything unreadable.
fn retry_after(value: &str, now: DateTime<Utc>) -> Option<Duration> {
    let value = value.trim();
    let secs = match value.parse::<u64>() {
        Ok(secs) => secs,
        // IMF-fixdate (`Sun, 06 Nov 1994 08:49:37 GMT`) is RFC 2822 shaped.
        Err(_) => {
            let at = DateTime::parse_from_rfc2822(value).ok()?;
            u64::try_from((at.to_utc() - now).num_seconds()).ok()?
        }
    };
    (secs > 0).then(|| Duration::from_secs(secs.min(MAX_RETRY_AFTER_SECS)))
}

/// Extract what we display; anything missing or malformed becomes `None`.
/// Other top-level fields shaped like a window go into `extra`.
pub fn parse(json: &Value) -> Usage {
    let mut extra = Vec::new();
    if let Some(obj) = json.as_object() {
        for (key, value) in obj {
            if key == SESSION_KEY || key == WEEK_KEY || key == BREAKDOWN_KEY {
                continue;
            }
            let w = window(Some(value));
            note_unknown_key(key, w.is_some());
            if let Some(w) = w {
                extra.push((key.clone(), w));
            }
        }
    }
    Usage {
        session: window(json.get(SESSION_KEY)),
        week: window(json.get(WEEK_KEY)),
        extra,
        week_elsewhere: elsewhere(json.get(BREAKDOWN_KEY)),
    }
}

/// Logs each top-level field we don't show, once per run (name only): at
/// info level when it holds a limit window (new limits get noticed), else
/// at debug (most are `null` feature flags or billing details).
fn note_unknown_key(key: &str, is_window: bool) {
    static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap();
    if seen.get_or_insert_default().insert(key.to_owned()) {
        if is_window {
            log::info!("usage response has an extra limit window `{key}`");
        } else {
            log::debug!("usage response has field `{key}`");
        }
    }
}

/// Weekly % used outside Claude Code: the sum of the other breakdown rows'
/// `percent_of_limit`. `None` unless there's a `rows` list with a Claude
/// Code row and readable numbers.
fn elsewhere(v: Option<&Value>) -> Option<f64> {
    let rows = v?.get("rows")?.as_array()?;
    let mut has_claude_code = false;
    let mut sum = 0.0;
    for row in rows {
        let key = row.get("key").and_then(Value::as_str)?;
        let percent = row.get("percent_of_limit").and_then(Value::as_f64)?;
        if key == CLAUDE_CODE_ROW {
            has_claude_code = true;
        } else {
            sum += percent;
        }
    }
    has_claude_code.then_some(sum.clamp(0.0, 100.0))
}

fn window(v: Option<&Value>) -> Option<Window> {
    let v = v?;
    let percent = v
        .get("utilization")
        .and_then(Value::as_f64)
        .or_else(|| v.get("utilization_precise").and_then(Value::as_f64))?;
    let resets_at = v
        .get("resets_at")
        .and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    Some(Window {
        percent: percent.clamp(0.0, 100.0),
        resets_at,
    })
}

fn short_reason(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "can't connect".into()
    } else {
        "request failed".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_retry_after_in_seconds_or_as_a_date() {
        let now = DateTime::parse_from_rfc3339("2026-12-17T15:00:00Z")
            .unwrap()
            .to_utc();
        assert_eq!(retry_after(" 120 ", now), Some(Duration::from_secs(120)));
        assert_eq!(retry_after("0", now), None);
        assert_eq!(
            retry_after("999999999", now),
            Some(Duration::from_secs(MAX_RETRY_AFTER_SECS))
        );
        assert_eq!(
            retry_after("Thu, 17 Dec 2026 15:05:00 GMT", now),
            Some(Duration::from_secs(300))
        );
        assert_eq!(retry_after("Thu, 17 Dec 2026 14:00:00 GMT", now), None);
        assert_eq!(retry_after("soon", now), None);
    }

    #[test]
    fn parses_known_shape_and_ignores_extras() {
        let v = json!({
            "five_hour": {"utilization": 14.0, "utilization_precise": 13.2,
                          "resets_at": "2026-12-07T15:39:59.992424+00:00", "locked_reason": null},
            "seven_day": {"utilization": 75.0, "resets_at": "2026-12-08T23:59:59.99245+00:00"},
            "seven_day_opus": null,
            "limits": [{"kind": "session"}],
            "something_new": {"a": 1}
        });
        let u = parse(&v);
        let s = u.session.unwrap();
        assert_eq!(s.percent, 14.0);
        assert_eq!(
            s.resets_at.unwrap().to_rfc3339(),
            "2026-12-07T15:39:59.992424+00:00"
        );
        assert_eq!(u.week.unwrap().percent, 75.0);
        assert!(u.extra.is_empty(), "null and non-window fields are skipped");
        assert_eq!(u.week_elsewhere, None);
    }

    #[test]
    fn reads_the_weekly_breakdown() {
        let v = json!({
            "seven_day_breakdown": {"as_of": "2026-12-31T20:42:03+00:00", "rows": [
                {"key": "claude_code", "display_name": "Claude Code", "percent": 80, "percent_of_limit": 24},
                {"key": "chat", "percent": 15, "percent_of_limit": 4.5},
                {"key": "cowork", "percent": 5, "percent_of_limit": 1.5},
                {"key": "other", "percent": 0, "percent_of_limit": 0}
            ]}
        });
        let u = parse(&v);
        assert_eq!(u.week_elsewhere, Some(6.0));
        assert!(u.extra.is_empty(), "not an extra window");
        // No Claude Code row, or a malformed one: unknown.
        let v = json!({"seven_day_breakdown": {"rows": [{"key": "chat", "percent_of_limit": 1}]}});
        assert_eq!(parse(&v).week_elsewhere, None);
        let v = json!({"seven_day_breakdown": {"rows": [
            {"key": "claude_code", "percent_of_limit": 1}, {"key": "chat", "percent_of_limit": "x"}
        ]}});
        assert_eq!(parse(&v).week_elsewhere, None);
    }

    #[test]
    fn collects_extra_windows() {
        let v = json!({
            "five_hour": {"utilization": 1.0},
            "seven_day_opus": {"utilization": 30.0, "resets_at": "2026-12-08T23:59:59+00:00"},
            "seven_day_sonnet": {"utilization_precise": 5.5},
            "extra_usage": {"is_enabled": false}
        });
        let u = parse(&v);
        let kinds: Vec<_> = u
            .extra
            .iter()
            .map(|(k, w)| (k.as_str(), w.percent))
            .collect();
        assert_eq!(kinds, [("seven_day_opus", 30.0), ("seven_day_sonnet", 5.5)]);
        assert!(u.extra[0].1.resets_at.is_some());
    }

    #[test]
    fn tolerates_missing_and_malformed_fields() {
        let v = json!({
            "five_hour": {"utilization": "high", "resets_at": 5},
            "seven_day": {"utilization_precise": 120.5, "resets_at": "not a date"}
        });
        let u = parse(&v);
        assert!(u.session.is_none());
        let w = u.week.unwrap();
        assert_eq!(w.percent, 100.0);
        assert!(w.resets_at.is_none());

        assert_eq!(parse(&json!({})), Usage::default());
        assert_eq!(parse(&json!({"five_hour": null})), Usage::default());
        assert_eq!(parse(&json!([1, 2])), Usage::default());
    }
}
