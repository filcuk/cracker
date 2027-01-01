//! Token usage from Claude Code's local transcripts
//! (`<dir>/projects/<project>/**/*.jsonl`, one JSON object per line).
//!
//! Undocumented, so parsed leniently. Read only, and only numbers plus a few
//! labels (model, project folder name, session id) are kept, never message
//! content. Files are read incrementally from a byte offset stored in the
//! history. See DESIGN.md ("Usage history").

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::DateTime;
use serde_json::Value;

use crate::history::{History, ReadTo};

const PROJECTS_DIR: &str = "projects";
const EXTENSION: &str = "jsonl";
/// Folder levels below `projects/` to look in (`<project>/<session>/subagents/`).
const MAX_DEPTH: usize = 4;

/// Token counts of one API message.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TokenRow {
    pub message_id: String,
    /// Unix ms (UTC).
    pub at: i64,
    pub session_id: Option<String>,
    /// Project folder name under `projects/` (the working directory, dashed).
    pub project: Option<String>,
    pub model: Option<String>,
    /// Subagent (sidechain) message.
    pub sidechain: bool,
    pub input: i64,
    pub output: i64,
    pub thinking: i64,
    pub cache_read: i64,
    pub cache_write_5m: i64,
    pub cache_write_1h: i64,
    pub web_search: i64,
    pub web_fetch: i64,
    pub service_tier: Option<String>,
    pub speed: Option<String>,
}

/// Scans the transcripts of each `(account id, config folder)` and records new
/// token rows. Runs at most once at a time (a first scan of a long history
/// can take a while); a call while one runs does nothing.
pub fn scan_all(history: &History, accounts: &[(String, PathBuf)]) {
    static SCANNING: AtomicBool = AtomicBool::new(false);
    if SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    // Cleared on drop, so a panic can't leave scanning off for good.
    struct Scanning;
    impl Drop for Scanning {
        fn drop(&mut self) {
            SCANNING.store(false, Ordering::Release);
        }
    }
    let _scanning = Scanning;
    scan(history, accounts);
}

/// One scan of each account, without the overlap guard.
fn scan(history: &History, accounts: &[(String, PathBuf)]) {
    for (id, dir) in accounts {
        if !history.tracks_sessions() {
            break;
        }
        scan_account(history, id, dir);
    }
}

fn scan_account(history: &History, account: &str, dir: &Path) {
    let root = dir.join(PROJECTS_DIR);
    let mut offsets = history.transcript_offsets(account);
    let cutoff = history.cutoff_ms();
    for path in files(&root) {
        let key = path.to_string_lossy().into_owned();
        let stored = offsets.remove(&key).unwrap_or_default();
        let Ok(len) = std::fs::metadata(&path).map(|m| m.len()) else {
            continue;
        };
        if len == stored.offset {
            continue;
        }
        let head = head(&path);
        // Smaller than what we've read, or starting differently: the file was
        // replaced; start over (rows are deduped by message id, so re-reading
        // is harmless).
        let replaced =
            len < stored.offset || (stored.head.is_some() && head.is_some() && stored.head != head);
        let offset = if replaced { 0 } else { stored.offset };
        let project = project_of(&root, &path);
        match read_from(&path, offset, project.as_deref(), cutoff) {
            // Also rewritten when only the head was missing before.
            Ok((rows, end)) if end != offset || stored.head != head => {
                history.record_transcript(account, &key, ReadTo { offset: end, head }, &rows);
            }
            Ok(_) => {}
            Err(e) => log::warn!("can't read transcript {}: {e}", path.display()),
        }
    }
    // Offsets left over belong to files that are gone.
    let gone: Vec<String> = offsets.into_keys().collect();
    history.forget_transcripts(&gone);
}

/// `*.jsonl` files under `root`, up to `MAX_DEPTH` folders deep.
fn files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < MAX_DEPTH {
                stack.push((path, depth + 1));
            } else if kind.is_file() && path.extension().is_some_and(|e| e == EXTENSION) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// The first folder below `root` (`projects/<project>/…`).
fn project_of(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let mut parts = rel.components();
    let first = parts.next()?;
    // A file directly in `projects/` has no project folder.
    parts.next()?;
    Some(first.as_os_str().to_string_lossy().into_owned())
}

/// Longest start of a file hashed by [`head`].
const HEAD_BYTES: usize = 1024;

/// FNV-1a hash of the file's first complete line (at most `HEAD_BYTES`),
/// which a growing transcript never changes; `None` until it has one.
fn head(path: &Path) -> Option<i64> {
    let mut start = Vec::with_capacity(HEAD_BYTES);
    File::open(path)
        .ok()?
        .take(HEAD_BYTES as u64)
        .read_to_end(&mut start)
        .ok()?;
    let line = match start.iter().position(|&b| b == b'\n') {
        Some(end) => &start[..end],
        None if start.len() == HEAD_BYTES => &start[..],
        None => return None,
    };
    let hash = line.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    Some(hash as i64)
}

/// Reads complete lines from `offset`; returns their token rows and the
/// offset after the last complete line (a line still being written is left
/// for the next scan). Rows older than `cutoff` (Unix ms) are skipped.
fn read_from(
    path: &Path,
    offset: u64,
    project: Option<&str>,
    cutoff: Option<i64>,
) -> std::io::Result<(Vec<TokenRow>, u64)> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::new(file);
    let mut rows: HashMap<String, TokenRow> = HashMap::new();
    let mut order = Vec::new();
    let mut end = offset;
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 || line.last() != Some(&b'\n') {
            break;
        }
        end += n as u64;
        let Some(row) = std::str::from_utf8(&line)
            .ok()
            .and_then(|l| parse_line(l, project))
        else {
            continue;
        };
        if cutoff.is_some_and(|c| row.at < c) {
            continue;
        }
        // One message spans several lines; keep the largest counts.
        match rows.get_mut(&row.message_id) {
            Some(existing) => existing.merge(&row),
            None => {
                order.push(row.message_id.clone());
                rows.insert(row.message_id.clone(), row);
            }
        }
    }
    let rows = order
        .into_iter()
        .filter_map(|id| rows.remove(&id))
        .collect();
    Ok((rows, end))
}

/// Token row from one transcript line: an `assistant` entry with a message
/// id, a timestamp and a `usage` object. Anything else gives `None`.
fn parse_line(line: &str, project: Option<&str>) -> Option<TokenRow> {
    // Cheap filter before parsing: most lines are user/tool entries.
    if !line.contains("\"usage\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    let message = v.get("message")?;
    let usage = message.get("usage")?.as_object()?;
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::to_owned);
    let count = |v: Option<&Value>| v.and_then(Value::as_i64).unwrap_or(0).max(0);
    let get = |key: &str| usage.get(key);
    let cache_creation = get("cache_creation");
    let split = |key| cache_creation.and_then(|c| c.get(key));
    // Without the 5m/1h split, all cache writes count as 5m (the default TTL).
    let (cache_write_5m, cache_write_1h) = if split("ephemeral_5m_input_tokens").is_some()
        || split("ephemeral_1h_input_tokens").is_some()
    {
        (
            count(split("ephemeral_5m_input_tokens")),
            count(split("ephemeral_1h_input_tokens")),
        )
    } else {
        (count(get("cache_creation_input_tokens")), 0)
    };
    let tools = get("server_tool_use");
    Some(TokenRow {
        message_id: text(message.get("id")).filter(|id| !id.is_empty())?,
        at: v
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())?
            .timestamp_millis(),
        session_id: text(v.get("sessionId")),
        project: project.map(str::to_owned),
        model: text(message.get("model")),
        sidechain: v
            .get("isSidechain")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        input: count(get("input_tokens")),
        output: count(get("output_tokens")),
        thinking: count(get("output_tokens_details").and_then(|d| d.get("thinking_tokens"))),
        cache_read: count(get("cache_read_input_tokens")),
        cache_write_5m,
        cache_write_1h,
        web_search: count(tools.and_then(|t| t.get("web_search_requests"))),
        web_fetch: count(tools.and_then(|t| t.get("web_fetch_requests"))),
        service_tier: text(get("service_tier")),
        speed: text(get("speed")),
    })
}

impl TokenRow {
    /// Keeps the larger of each count (later lines of a message can carry
    /// final counts) and fills missing labels.
    pub fn merge(&mut self, other: &Self) {
        for (a, b) in [
            (&mut self.input, other.input),
            (&mut self.output, other.output),
            (&mut self.thinking, other.thinking),
            (&mut self.cache_read, other.cache_read),
            (&mut self.cache_write_5m, other.cache_write_5m),
            (&mut self.cache_write_1h, other.cache_write_1h),
            (&mut self.web_search, other.web_search),
            (&mut self.web_fetch, other.web_fetch),
        ] {
            *a = (*a).max(b);
        }
        for (a, b) in [
            (&mut self.model, &other.model),
            (&mut self.session_id, &other.session_id),
            (&mut self.service_tier, &other.service_tier),
            (&mut self.speed, &other.speed),
        ] {
            if a.is_none() {
                a.clone_from(b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    use chrono::{TimeDelta, Utc};
    use rusqlite::Connection;

    const PROJECT: &str = "-home-me-code";

    /// An assistant line for message `id` with `output` tokens at `at`.
    fn line(id: &str, output: i64, at: &str) -> String {
        format!(
            r#"{{"type":"assistant","sessionId":"s1","isSidechain":false,"timestamp":"{at}","message":{{"id":"{id}","model":"claude-opus-5-5","content":[{{"type":"text","text":"secret"}}],"usage":{{"input_tokens":2,"output_tokens":{output},"output_tokens_details":{{"thinking_tokens":5}},"cache_read_input_tokens":100,"cache_creation_input_tokens":40,"cache_creation":{{"ephemeral_5m_input_tokens":10,"ephemeral_1h_input_tokens":30}},"server_tool_use":{{"web_search_requests":1,"web_fetch_requests":0}},"service_tier":"standard","speed":"standard"}}}}}}"#
        ) + "\n"
    }

    fn now_str() -> String {
        Utc::now().to_rfc3339()
    }

    fn append(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    /// `(message_id, output)` rows of the tokens table.
    fn tokens(data: &Path) -> Vec<(String, i64)> {
        let conn = Connection::open(data.join(crate::history::FILE)).unwrap();
        let mut stmt = conn
            .prepare("SELECT message_id, output FROM tokens ORDER BY at, message_id")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    struct Fixture {
        _tmp: tempfile::TempDir,
        claude: PathBuf,
        data: PathBuf,
        history: History,
    }

    impl Fixture {
        fn new(retention_days: u32) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let claude = tmp.path().join("claude");
            let data = tmp.path().join("data");
            let history = History::open(Some(data.clone()), retention_days);
            Self {
                _tmp: tmp,
                claude,
                data,
                history,
            }
        }

        fn transcript(&self) -> PathBuf {
            self.claude
                .join(PROJECTS_DIR)
                .join(PROJECT)
                .join("s1.jsonl")
        }

        fn scan(&self) {
            scan(&self.history, &[("/a".into(), self.claude.clone())]);
        }
    }

    #[test]
    fn parses_counts_and_labels_without_content() {
        let at = "2026-12-09T09:52:06.544Z";
        let row = parse_line(&line("msg_1", 7, at), Some(PROJECT)).unwrap();
        assert_eq!(
            row,
            TokenRow {
                message_id: "msg_1".into(),
                at: DateTime::parse_from_rfc3339(at).unwrap().timestamp_millis(),
                session_id: Some("s1".into()),
                project: Some(PROJECT.into()),
                model: Some("claude-opus-5-5".into()),
                sidechain: false,
                input: 2,
                output: 7,
                thinking: 5,
                cache_read: 100,
                cache_write_5m: 10,
                cache_write_1h: 30,
                web_search: 1,
                web_fetch: 0,
                service_tier: Some("standard".into()),
                speed: Some("standard".into()),
            }
        );
    }

    #[test]
    fn falls_back_to_total_cache_writes_and_skips_other_lines() {
        let l = r#"{"type":"assistant","timestamp":"2026-12-09T09:52:06Z","message":{"id":"m","usage":{"cache_creation_input_tokens":40,"output_tokens":-3}}}"#;
        let row = parse_line(l, None).unwrap();
        assert_eq!((row.cache_write_5m, row.cache_write_1h), (40, 0));
        assert_eq!(row.output, 0, "negative counts clamp to 0");

        for junk in [
            "not json \"usage\"",
            r#"{"type":"user","timestamp":"2026-12-09T09:52:06Z","message":{"id":"m","usage":{}}}"#,
            r#"{"type":"assistant","message":{"id":"m","usage":{}}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-09T09:52:06Z","message":{"usage":{}}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-09T09:52:06Z","message":{"id":"m","usage":null}}"#,
            r#"{"type":"assistant","timestamp":"2026-12-09T09:52:06Z","message":{"id":"m"}}"#,
        ] {
            assert_eq!(parse_line(junk, None), None, "{junk}");
        }
    }

    #[test]
    fn finds_nested_files_and_their_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join(PROJECTS_DIR);
        let sub = root
            .join(PROJECT)
            .join("s1")
            .join("subagents")
            .join("a.jsonl");
        append(&root.join(PROJECT).join("s1.jsonl"), "");
        append(&sub, "");
        append(&root.join("loose.jsonl"), "");
        append(&root.join(PROJECT).join("notes.txt"), "");

        let found = files(&root);
        assert_eq!(found.len(), 3);
        assert_eq!(project_of(&root, &sub).as_deref(), Some(PROJECT));
        assert_eq!(project_of(&root, &root.join("loose.jsonl")), None);
        assert!(files(&tmp.path().join("missing")).is_empty());
    }

    #[test]
    fn dedupes_messages_and_resumes_after_a_partial_line() {
        let f = Fixture::new(90);
        let path = f.transcript();
        let now = now_str();
        // One message over three lines (one per content block), plus a user line.
        append(&path, &line("m1", 3, &now));
        append(
            &path,
            "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n",
        );
        append(&path, &line("m1", 3, &now));
        append(&path, &line("m1", 9, &now));
        let partial = line("m2", 4, &now);
        let (head, tail) = partial.split_at(20);
        append(&path, head);
        f.scan();
        assert_eq!(tokens(&f.data), [("m1".into(), 9)]);

        append(&path, tail);
        f.scan();
        f.scan();
        assert_eq!(tokens(&f.data), [("m1".into(), 9), ("m2".into(), 4)]);
        let offsets = f.history.transcript_offsets("/a");
        let len = std::fs::metadata(&path).unwrap().len();
        assert_eq!(offsets[&path.to_string_lossy().into_owned()].offset, len);
    }

    #[test]
    fn offsets_survive_reopen_and_a_replaced_file_is_read_again() {
        let f = Fixture::new(90);
        let path = f.transcript();
        let now = now_str();
        append(&path, &line("m1", 3, &now));
        append(&path, &line("m2", 3, &now));
        f.scan();

        // A new History over the same file carries on from the stored offset.
        let reopened = History::open(Some(f.data.clone()), 90);
        append(&path, &line("m3", 1, &now));
        scan(&reopened, &[("/a".into(), f.claude.clone())]);
        assert_eq!(tokens(&f.data).len(), 3);

        // Replaced by a shorter file: read from the start; known ids stay single.
        std::fs::write(&path, line("m1", 5, &now)).unwrap();
        scan(&reopened, &[("/a".into(), f.claude.clone())]);
        let t = tokens(&f.data);
        assert_eq!(t.len(), 3);
        assert!(t.contains(&("m1".into(), 5)));
    }

    #[test]
    fn a_rewritten_file_that_grew_is_read_again() {
        let f = Fixture::new(90);
        let path = f.transcript();
        let now = now_str();
        append(&path, &line("m1", 3, &now));
        f.scan();

        // Rewritten with other messages, now longer than the stored offset.
        std::fs::write(&path, line("m2", 4, &now) + &line("m3", 5, &now)).unwrap();
        f.scan();
        let t = tokens(&f.data);
        assert_eq!(t.len(), 3, "{t:?}");
        assert!(t.contains(&("m2".into(), 4)));

        // Plain growth carries on from the offset.
        append(&path, &line("m4", 1, &now));
        f.scan();
        assert_eq!(tokens(&f.data).len(), 4);
    }

    #[test]
    fn honours_retention_and_the_tracking_toggle() {
        let f = Fixture::new(30);
        let path = f.transcript();
        let old = (Utc::now() - TimeDelta::days(60)).to_rfc3339();
        append(&path, &line("old", 1, &old));
        append(&path, &line("new", 1, &now_str()));
        f.scan();
        assert_eq!(tokens(&f.data), [("new".into(), 1)]);

        f.history.set_tracking(true, false);
        append(&path, &line("off", 1, &now_str()));
        f.scan();
        assert_eq!(tokens(&f.data).len(), 1);

        // Turned back on: lines written meanwhile are still read.
        f.history.set_tracking(true, true);
        f.scan();
        assert_eq!(tokens(&f.data).len(), 2);
    }
}
