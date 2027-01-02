//! Read-only access to Claude Code's OAuth credentials (`<dir>/.credentials.json`).
//!
//! We never refresh or write tokens; see DESIGN.md ("Never refresh tokens").

use std::fmt;
use std::path::Path;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

pub const CREDENTIALS_FILE: &str = ".credentials.json";

pub struct Credentials {
    pub access_token: String,
    pub expires_at: Option<DateTime<Utc>>,
    /// Display name of the plan, e.g. "Pro" or "Max 5x" (see [`plan_label`]).
    pub plan: Option<String>,
    /// Raw `subscriptionType` and `rateLimitTier` (blank = `None`), for the history.
    pub subscription_type: Option<String>,
    pub rate_limit_tier: Option<String>,
}

impl Credentials {
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|exp| exp <= now)
    }
}

// Never print the token, even in debug output.
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("access_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("plan", &self.plan)
            .field("subscription_type", &self.subscription_type)
            .field("rate_limit_tier", &self.rate_limit_tier)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialsError {
    /// No credentials file: the account is not logged in.
    Missing,
    /// File is readable but holds no login (e.g. Claude Code logged out).
    NoToken,
    /// File exists but can't be read or isn't JSON.
    Invalid(String),
}

impl fmt::Display for CredentialsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "not logged in"),
            Self::NoToken => write!(f, "no access token"),
            Self::Invalid(why) => write!(f, "unreadable credentials: {why}"),
        }
    }
}

/// Reads and parses `<dir>/.credentials.json`. Blocking: on Windows, if
/// Claude Code has the file open for writing, it's retried once shortly after.
pub fn read(dir: &Path) -> Result<Credentials, CredentialsError> {
    let path = dir.join(CREDENTIALS_FILE);
    let text = match read_text(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CredentialsError::Missing);
        }
        Err(e) => return Err(CredentialsError::Invalid(e.kind().to_string())),
    };
    parse(&text)
}

/// Wait before retrying a read the file's writer blocked.
const BUSY_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

fn read_text(path: &Path) -> std::io::Result<String> {
    match std::fs::read_to_string(path) {
        Err(e) if is_busy(&e) => {
            std::thread::sleep(BUSY_RETRY);
            std::fs::read_to_string(path)
        }
        result => result,
    }
}

/// Windows `ERROR_SHARING_VIOLATION` or `ERROR_LOCK_VIOLATION`: another
/// process (Claude Code rewriting the file) has it open.
fn is_busy(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

pub fn parse(text: &str) -> Result<Credentials, CredentialsError> {
    let json: Value = serde_json::from_str(text)
        .map_err(|_| CredentialsError::Invalid("not valid JSON".into()))?;
    let oauth = json.get("claudeAiOauth").ok_or(CredentialsError::NoToken)?;
    let access_token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or(CredentialsError::NoToken)?
        .to_owned();
    let expires_at = oauth
        .get("expiresAt")
        .and_then(Value::as_i64)
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single());
    let str_field = |key| oauth.get(key).and_then(Value::as_str);
    let subscription_type = str_field("subscriptionType");
    let rate_limit_tier = str_field("rateLimitTier");
    let plan = plan_label(subscription_type, rate_limit_tier);
    let raw = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    Ok(Credentials {
        access_token,
        expires_at,
        plan,
        subscription_type: raw(subscription_type),
        rate_limit_tier: raw(rate_limit_tier),
    })
}

/// First letter in upper case, for showing messages and unknown names.
pub(crate) fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// Plan name from `subscriptionType` (`pro`, `max`, `team`, …), with the Max
/// tier from `rateLimitTier` (e.g. `default_claude_max_20x`). Both fields are
/// undocumented, so unknown values are shown capitalised rather than dropped.
fn plan_label(subscription: Option<&str>, tier: Option<&str>) -> Option<String> {
    let sub = subscription?.trim();
    if sub.is_empty() {
        return None;
    }
    let mut label = match sub.to_ascii_lowercase().as_str() {
        "pro" => "Pro".to_owned(),
        "max" => "Max".to_owned(),
        "team" => "Team".to_owned(),
        "enterprise" => "Enterprise".to_owned(),
        "free" => "Free".to_owned(),
        _ => capitalize(sub),
    };
    if label == "Max"
        && let Some(x) = tier.and_then(|t| ["20x", "5x"].into_iter().find(|x| t.contains(x)))
    {
        label = format!("Max {x}");
    }
    Some(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_token_and_expiry() {
        let c =
            parse(r#"{"claudeAiOauth":{"accessToken":"tok","expiresAt":1700000000000,"extra":1}}"#)
                .unwrap();
        assert_eq!(c.access_token, "tok");
        assert_eq!(c.expires_at.unwrap().timestamp(), 1_700_000_000);
    }

    #[test]
    fn plan_from_subscription_and_tier() {
        let plan = |s: &str| parse(s).unwrap().plan;
        assert_eq!(
            plan(
                r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"pro","rateLimitTier":"default_claude_ai"}}"#
            ),
            Some("Pro".into())
        );
        assert_eq!(
            plan(
                r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"max","rateLimitTier":"default_claude_max_20x"}}"#
            ),
            Some("Max 20x".into())
        );
        assert_eq!(
            plan(
                r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"max","rateLimitTier":"default_claude_max_5x"}}"#
            ),
            Some("Max 5x".into())
        );
        assert_eq!(
            plan(r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"max"}}"#),
            Some("Max".into())
        );
        assert_eq!(
            plan(r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"ultra"}}"#),
            Some("Ultra".into())
        );
        assert_eq!(plan(r#"{"claudeAiOauth":{"accessToken":"t"}}"#), None);

        let c = parse(
            r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":"max","rateLimitTier":" "}}"#,
        )
        .unwrap();
        assert_eq!(c.subscription_type.as_deref(), Some("max"));
        assert_eq!(c.rate_limit_tier, None);
        assert_eq!(
            plan(r#"{"claudeAiOauth":{"accessToken":"t","subscriptionType":" "}}"#),
            None
        );
    }

    #[test]
    fn missing_expiry_is_not_expired() {
        let c = parse(r#"{"claudeAiOauth":{"accessToken":"tok"}}"#).unwrap();
        assert!(c.expires_at.is_none());
        assert!(!c.is_expired(Utc::now()));
    }

    #[test]
    fn expiry_check() {
        let c = parse(r#"{"claudeAiOauth":{"accessToken":"tok","expiresAt":1000}}"#).unwrap();
        assert!(c.is_expired(Utc::now()));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(parse("nope"), Err(CredentialsError::Invalid(_))));
        for no_token in [
            "{}",
            r#"{"claudeAiOauth":{}}"#,
            r#"{"claudeAiOauth":{"accessToken":""}}"#,
        ] {
            assert_eq!(parse(no_token).unwrap_err(), CredentialsError::NoToken);
        }
    }

    #[test]
    fn missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).unwrap_err(), CredentialsError::Missing);
    }

    #[test]
    fn debug_redacts_token() {
        let c = parse(r#"{"claudeAiOauth":{"accessToken":"secret-token"}}"#).unwrap();
        assert!(!format!("{c:?}").contains("secret-token"));
    }
}
