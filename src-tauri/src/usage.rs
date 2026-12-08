//! Client for the (undocumented) Claude OAuth usage endpoint.
//! Parsing is deliberately lenient: see DESIGN.md ("Data source").

use std::fmt;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const BETA_HEADER: &str = "oauth-2025-04-20";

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// 401/403: token rejected; Claude Code needs to refresh it.
    Unauthorized,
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
            Self::RateLimited(_) => write!(f, "rate limited"),
            Self::Http(code) => write!(f, "server error (HTTP {code})"),
            Self::Network(why) => write!(f, "network error: {why}"),
            Self::Parse => write!(f, "unexpected response"),
        }
    }
}

pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("cracker/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(20))
        .build()
        .expect("HTTP client config is static and valid")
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
        401 | 403 => return Err(FetchError::Unauthorized),
        429 => {
            let retry = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            return Err(FetchError::RateLimited(retry));
        }
        _ => return Err(FetchError::Http(status)),
    }

    let json: Value = resp.json().await.map_err(|_| FetchError::Parse)?;
    Ok(parse(&json))
}

/// Extract what we display; anything missing or malformed becomes `None`.
pub fn parse(json: &Value) -> Usage {
    Usage {
        session: window(json.get("five_hour")),
        week: window(json.get("seven_day")),
    }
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
