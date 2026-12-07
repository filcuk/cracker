//! Account discovery. An account is a Claude config folder: the default `~/.claude`,
//! any `~/.claude-*` folder, `$CLAUDE_CONFIG_DIR`, or a folder the user added.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::credentials::CREDENTIALS_FILE;

const DEFAULT_DIR: &str = ".claude";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    Detected,
    Manual,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Stable id: the folder path as a string.
    pub id: String,
    pub dir: PathBuf,
    pub label: String,
    pub source: Source,
}

/// User choices that shape the account list (persisted by settings).
#[derive(Debug, Clone, Default)]
pub struct AccountOptions {
    pub manual_dirs: Vec<PathBuf>,
    /// Label overrides, keyed by account id.
    pub labels: HashMap<String, String>,
    /// Account ids the user has hidden.
    pub hidden: HashSet<String>,
}

/// Folders that look like Claude config dirs (contain a credentials file).
/// Order: `~/.claude`, `$CLAUDE_CONFIG_DIR`, then `~/.claude-*` alphabetically.
pub fn detect(home: &Path, env_config_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut found = vec![home.join(DEFAULT_DIR)];
    if let Some(env) = env_config_dir {
        found.push(env.to_path_buf());
    }
    let mut extra: Vec<PathBuf> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(".claude-"))
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    extra.sort();
    found.extend(extra);
    found
        .into_iter()
        .filter(|d| d.join(CREDENTIALS_FILE).is_file())
        .collect()
}

/// Final, de-duplicated account list: detected folders, then manual ones, minus hidden.
pub fn resolve(home: &Path, env_config_dir: Option<&Path>, opts: &AccountOptions) -> Vec<Account> {
    let detected = detect(home, env_config_dir)
        .into_iter()
        .map(|d| (d, Source::Detected));
    let manual = opts
        .manual_dirs
        .iter()
        .cloned()
        .map(|d| (d, Source::Manual));

    let mut seen = HashSet::new();
    let mut accounts = Vec::new();
    for (dir, source) in detected.chain(manual) {
        let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !seen.insert(key) {
            continue;
        }
        let id = dir.to_string_lossy().into_owned();
        if opts.hidden.contains(&id) {
            continue;
        }
        let label = opts
            .labels
            .get(&id)
            .filter(|l| !l.trim().is_empty())
            .cloned()
            .or_else(|| email_for(&dir, home))
            .unwrap_or_else(|| fallback_label(&dir));
        accounts.push(Account {
            id,
            dir,
            label,
            source,
        });
    }
    accounts
}

/// The account email Claude Code stores in `.claude.json`.
/// With `CLAUDE_CONFIG_DIR` the file is inside the folder; for the default
/// `~/.claude` it lives next to it, at `~/.claude.json`.
fn email_for(dir: &Path, home: &Path) -> Option<String> {
    let mut candidates = vec![dir.join(".claude.json")];
    if dir == home.join(DEFAULT_DIR) {
        candidates.push(home.join(".claude.json"));
    }
    candidates.iter().find_map(|p| {
        let text = std::fs::read_to_string(p).ok()?;
        let json: Value = serde_json::from_str(&text).ok()?;
        json.pointer("/oauthAccount/emailAddress")?
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}

fn fallback_label(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn make_account(dir: &Path, email: Option<&str>) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(CREDENTIALS_FILE), "{}").unwrap();
        if let Some(e) = email {
            fs::write(
                dir.join(".claude.json"),
                format!(r#"{{"oauthAccount":{{"emailAddress":"{e}"}}}}"#),
            )
            .unwrap();
        }
    }

    #[test]
    fn detects_default_and_dash_dirs_with_credentials() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        make_account(&h.join(".claude"), None);
        make_account(&h.join(".claude-work"), None);
        make_account(&h.join(".claude-alt"), None);
        fs::create_dir_all(h.join(".claude-empty")).unwrap(); // no credentials
        fs::write(h.join(".claude-file"), "").unwrap(); // not a dir

        let found = detect(h, None);
        assert_eq!(
            found,
            vec![
                h.join(".claude"),
                h.join(".claude-alt"),
                h.join(".claude-work")
            ]
        );
    }

    #[test]
    fn labels_default_from_home_json_and_others_from_dir_json() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        make_account(&h.join(".claude"), None);
        fs::write(
            h.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"me@example.com"}}"#,
        )
        .unwrap();
        make_account(&h.join(".claude-work"), Some("work@example.com"));
        make_account(&h.join(".claude-anon"), None);

        let labels: Vec<_> = resolve(h, None, &AccountOptions::default())
            .into_iter()
            .map(|a| a.label)
            .collect();
        assert_eq!(
            labels,
            ["me@example.com", ".claude-anon", "work@example.com"]
        );
    }

    #[test]
    fn applies_manual_dirs_overrides_hidden_and_dedup() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        let other = tempfile::tempdir().unwrap();
        make_account(&h.join(".claude"), None);
        make_account(&h.join(".claude-work"), None);
        make_account(other.path(), Some("x@example.com"));

        let default_id = h.join(".claude").to_string_lossy().into_owned();
        let work_id = h.join(".claude-work").to_string_lossy().into_owned();
        let opts = AccountOptions {
            // the env dir and a manual dir duplicate detected/other entries
            manual_dirs: vec![other.path().to_path_buf(), h.join(".claude-work")],
            labels: HashMap::from([(default_id.clone(), "Personal".into())]),
            hidden: HashSet::from([work_id]),
        };
        let accounts = resolve(h, Some(&h.join(".claude")), &opts);
        let summary: Vec<_> = accounts
            .iter()
            .map(|a| (a.label.as_str(), a.source))
            .collect();
        assert_eq!(
            summary,
            [
                ("Personal", Source::Detected),
                ("x@example.com", Source::Manual)
            ]
        );
    }
}
