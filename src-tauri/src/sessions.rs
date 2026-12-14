//! Live Claude Code sessions for an account, from `<dir>/sessions/<pid>.json`.
//!
//! Claude Code writes one file per running session with its `status`
//! (`busy`, `idle`, or `waiting` while a dialog such as a permission prompt
//! blocks it, with the reason in `waitingFor`). The format is undocumented, so parsing is lenient, and files
//! left behind by crashed sessions are skipped by checking the process is alive.

use std::path::Path;

use serde::{Deserialize, Serialize};

const SESSIONS_DIR: &str = "sessions";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCounts {
    /// Sessions currently working (`busy`).
    pub active: u32,
    /// Sessions blocked on the user (`waiting`: a permission prompt, question
    /// or other dialog).
    pub waiting: u32,
    /// Running sessions at the prompt (any other status).
    pub idle: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SessionFile {
    pid: Option<u32>,
    status: Option<String>,
    /// Process start time as Claude Code recorded it (Linux: `/proc/<pid>/stat` field 22).
    proc_start: Option<String>,
}

/// Counts live sessions in `<dir>/sessions`. A missing folder means none.
pub fn count(dir: &Path) -> SessionCounts {
    count_with(dir, is_alive)
}

fn count_with(dir: &Path, alive: impl Fn(u32, Option<&str>) -> bool) -> SessionCounts {
    let mut counts = SessionCounts::default();
    let Ok(entries) = std::fs::read_dir(dir.join(SESSIONS_DIR)) else {
        return counts;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Some(file) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<SessionFile>(&t).ok())
        else {
            continue;
        };
        let Some(pid) = file.pid else { continue };
        if !alive(pid, file.proc_start.as_deref()) {
            continue;
        }
        match file.status.as_deref() {
            Some("busy") => counts.active += 1,
            Some("waiting") => counts.waiting += 1,
            _ => counts.idle += 1,
        }
    }
    counts
}

/// Linux: the process exists and, if recorded, started when the file says
/// (guards against a reused PID).
#[cfg(target_os = "linux")]
fn is_alive(pid: u32, proc_start: Option<&str>) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    match proc_start {
        Some(expected) => linux_start_time(&stat) == Some(expected),
        None => true,
    }
}

/// Field 22 (`starttime`) of `/proc/<pid>/stat`. The command name (field 2) is
/// in parentheses and may contain spaces, so count from the last `)`.
#[cfg(any(target_os = "linux", test))]
fn linux_start_time(stat: &str) -> Option<&str> {
    let rest = &stat[stat.rfind(')')? + 1..];
    // After `)` come fields 3.., so starttime is the 20th.
    rest.split_whitespace().nth(19)
}

/// Windows: the process can be opened and hasn't exited. The recorded start
/// time isn't checked (its format there is unknown).
#[cfg(windows)]
fn is_alive(pid: u32, _proc_start: Option<&str>) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    // SAFETY: plain Win32 calls; the handle is checked and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE
    }
}

/// Elsewhere: no liveness check; every file counts.
#[cfg(not(any(target_os = "linux", windows)))]
fn is_alive(_pid: u32, _proc_start: Option<&str>) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(dir: &Path, name: &str, body: &str) {
        let sessions = dir.join(SESSIONS_DIR);
        fs::create_dir_all(&sessions).unwrap();
        fs::write(sessions.join(name), body).unwrap();
    }

    #[test]
    fn counts_busy_waiting_and_idle_skipping_dead_and_junk() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        write(d, "1.json", r#"{"pid":1,"status":"busy","extra":true}"#);
        write(d, "2.json", r#"{"pid":2,"status":"idle"}"#);
        write(d, "3.json", r#"{"pid":3}"#); // unknown status counts as idle
        write(d, "4.json", r#"{"pid":4,"status":"busy"}"#); // dead
        write(d, "5.json", r#"{"status":"busy"}"#); // no pid
        write(d, "6.json", "not json");
        write(d, "7.key", r#"{"pid":7,"status":"busy"}"#); // not a session file
        write(
            d,
            "8.json",
            r#"{"pid":8,"status":"waiting","waitingFor":"permission prompt"}"#,
        );

        let counts = count_with(d, |pid, _| pid != 4);
        assert_eq!(
            counts,
            SessionCounts {
                active: 1,
                waiting: 1,
                idle: 2
            }
        );
    }

    #[test]
    fn missing_folder_is_zero() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(count(tmp.path()), SessionCounts::default());
    }

    #[test]
    fn passes_recorded_start_time() {
        let tmp = tempfile::tempdir().unwrap();
        write(tmp.path(), "1.json", r#"{"pid":1,"procStart":"123"}"#);
        let counts = count_with(tmp.path(), |_, start| start == Some("123"));
        assert_eq!(counts.idle, 1);
    }

    #[test]
    fn parses_linux_start_time() {
        let stat = "143048 (my (odd) cmd) S 123547 143048 143048 0 -1 4194304 281 1320 0 0 0 0 2 0 20 0 1 0 7395348 1000";
        assert_eq!(linux_start_time(stat), Some("7395348"));
        assert_eq!(linux_start_time("garbage"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn current_process_is_alive() {
        let pid = std::process::id();
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let start = linux_start_time(&stat).unwrap();
        assert!(is_alive(pid, Some(start)));
        assert!(!is_alive(pid, Some("0")));
        assert!(is_alive(pid, None));
    }
}
