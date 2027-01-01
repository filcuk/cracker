//! Account discovery. An account is a Claude config folder: the default `~/.claude`,
//! any `~/.claude-*` folder, `$CLAUDE_CONFIG_DIR`, or a folder the user added.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::credentials::CREDENTIALS_FILE;

pub const DEFAULT_DIR: &str = ".claude";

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
    /// Override if set, otherwise `auto_label`.
    pub label: String,
    /// Email from `.claude.json`, or the folder name.
    pub auto_label: String,
    pub source: Source,
    pub hidden: bool,
}

/// User choices that shape the account list (persisted by settings).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountOptions {
    pub manual_dirs: Vec<PathBuf>,
    /// Label overrides, keyed by account id.
    pub labels: HashMap<String, String>,
    /// Account ids the user has hidden.
    pub hidden: HashSet<String>,
    /// Detected folders seen logged in before; still listed (as logged out)
    /// while they exist without credentials.
    pub seen_detected: Vec<PathBuf>,
}

/// Folders that look like Claude config dirs (contain a credentials file),
/// plus folders in `seen` that still exist (logged out since).
/// Order: `~/.claude`, `$CLAUDE_CONFIG_DIR`, then `~/.claude-*` alphabetically.
pub fn detect(home: &Path, env_config_dir: Option<&Path>, seen: &[PathBuf]) -> Vec<PathBuf> {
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
        .filter(|d| d.join(CREDENTIALS_FILE).is_file() || (seen.contains(d) && d.is_dir()))
        .collect()
}

/// Final, de-duplicated account list: detected folders, then manual ones.
/// Hidden accounts are included (flagged) so settings can list them.
pub fn resolve(home: &Path, env_config_dir: Option<&Path>, opts: &AccountOptions) -> Vec<Account> {
    let detected = detect(home, env_config_dir, &opts.seen_detected)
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
        let auto_label = email_for(&dir, home).unwrap_or_else(|| fallback_label(&dir));
        let label = opts
            .labels
            .get(&id)
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .map_or_else(|| auto_label.clone(), str::to_owned);
        accounts.push(Account {
            hidden: opts.hidden.contains(&id),
            id,
            dir,
            label,
            auto_label,
            source,
        });
    }
    accounts
}

/// The account email Claude Code stores in `.claude.json`
/// (see [`crate::claude_cache::claude_json_paths`]).
fn email_for(dir: &Path, home: &Path) -> Option<String> {
    crate::claude_cache::claude_json_paths(dir, home)
        .iter()
        .find_map(|p| {
            crate::claude_cache::load(p)?
                .pointer("/oauthAccount/emailAddress")?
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

        let found = detect(h, None, &[]);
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
    fn keeps_seen_folders_that_logged_out() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        make_account(&h.join(".claude-work"), None);
        fs::create_dir_all(h.join(".claude-old")).unwrap(); // logged out
        fs::create_dir_all(h.join(".claude-never")).unwrap(); // never logged in
        let seen = [h.join(".claude-old"), h.join(".claude-gone")];

        let found = detect(h, None, &seen);
        assert_eq!(found, vec![h.join(".claude-old"), h.join(".claude-work")]);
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
            ..AccountOptions::default()
        };
        let accounts = resolve(h, Some(&h.join(".claude")), &opts);
        let summary: Vec<_> = accounts
            .iter()
            .map(|a| (a.label.as_str(), a.source, a.hidden))
            .collect();
        assert_eq!(
            summary,
            [
                ("Personal", Source::Detected, false),
                (".claude-work", Source::Detected, true),
                ("x@example.com", Source::Manual, false),
            ]
        );
        assert_eq!(accounts[0].auto_label, ".claude");
    }
}
