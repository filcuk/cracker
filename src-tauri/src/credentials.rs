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
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialsError {
    /// No credentials file: the account is not logged in.
    Missing,
    /// File exists but can't be read or has no usable token.
    Invalid(String),
}

impl fmt::Display for CredentialsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "not logged in"),
            Self::Invalid(why) => write!(f, "unreadable credentials: {why}"),
        }
    }
}

pub fn read(dir: &Path) -> Result<Credentials, CredentialsError> {
    let path = dir.join(CREDENTIALS_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(CredentialsError::Missing);
        }
        Err(e) => return Err(CredentialsError::Invalid(e.kind().to_string())),
    };
    parse(&text)
}

pub fn parse(text: &str) -> Result<Credentials, CredentialsError> {
    let json: Value = serde_json::from_str(text)
        .map_err(|_| CredentialsError::Invalid("not valid JSON".into()))?;
    let oauth = json
        .get("claudeAiOauth")
        .ok_or_else(|| CredentialsError::Invalid("no claudeAiOauth entry".into()))?;
    let access_token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| CredentialsError::Invalid("no access token".into()))?
        .to_owned();
    let expires_at = oauth
        .get("expiresAt")
        .and_then(Value::as_i64)
        .and_then(|ms| Utc.timestamp_millis_opt(ms).single());
    Ok(Credentials {
        access_token,
        expires_at,
    })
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
        assert!(matches!(parse("{}"), Err(CredentialsError::Invalid(_))));
        assert!(matches!(
            parse(r#"{"claudeAiOauth":{"accessToken":""}}"#),
            Err(CredentialsError::Invalid(_))
        ));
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
