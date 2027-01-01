//! Data for the widget's charts panel, read from the usage history
//! (`history.sqlite3`). Summed over the shown accounts (per account where the
//! figure is a percentage); days and hours are local time. Only aggregates
//! leave Rust. See DESIGN.md ("Charts").

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone, Timelike, Utc};
use rusqlite::{Connection, params_from_iter, types::Value};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::history::{self, History};
use crate::poller::Poller;

/// Days in the token bar chart and tokens per 1%.
const DAILY_DAYS: i64 = 30;
/// Weeks in the calendar grid (Monday to Sunday, the current one last); the
/// widget shows as many of the latest as fit.
const CALENDAR_WEEKS: i64 = 26;
/// Days in the weekday × hour heatmap.
const HEATMAP_DAYS: i64 = 60;
const ACTIVITY_DAYS: i64 = 14;
const TOP_PROJECTS: usize = 6;
/// Closed weekly windows kept per account (plus the open one).
const WEEK_PEAKS: usize = 12;
/// Longest stretch one session-count row is taken to last: counts are only
/// written on change, so a computer asleep (or a crash) would otherwise
/// stretch the last state over the gap.
const SEGMENT_CAP_MS: i64 = 2 * 60 * 60 * 1000;
/// A day's tokens per 1% needs at least this much session % growth;
/// below it one rounding step skews the figure.
const MIN_DAY_PERCENT: f64 = 3.0;
/// A stretch between fetches counts towards a model's tokens per 1% when
/// that model used at least this share of its tokens; mixed ones are skipped.
const DOMINANT_SHARE: f64 = 0.8;
/// A day's tokens per 1% this many times the recent median (or its
/// inverse), confirmed by the next day, marks a change.
const CHANGE_FACTOR: f64 = 1.5;
/// Values a series needs before the change being looked for.
const CHANGE_MIN_DAYS: usize = 3;
/// Recent values the change baseline takes the median of.
const CHANGE_BASELINE_DAYS: usize = 7;

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Charts {
    pub tracking: Tracking,
    /// Last `DAILY_DAYS` days, oldest first, zero-filled.
    pub daily: Vec<DayTokens>,
    /// `CALENDAR_WEEKS` weeks from a Monday, to today.
    pub calendar: Vec<DayTokens>,
    /// Tokens by local weekday (0 = Monday) and hour, last `HEATMAP_DAYS` days.
    pub heatmap: Vec<[i64; 24]>,
    pub week_peaks: Vec<WeekPeak>,
    /// Last `ACTIVITY_DAYS` days, oldest first.
    pub activity: Vec<DayActivity>,
    /// Top projects of the last `DAILY_DAYS` days, most tokens first.
    pub projects: Vec<ProjectTokens>,
    /// Tokens per 1% per account (`key`: account id), all models together.
    pub per_percent: Vec<DayPerPercent>,
    /// Tokens per 1% per model (`key`: model id), accounts summed.
    pub per_percent_models: Vec<DayPerPercent>,
    /// Last `DAILY_DAYS` days, per account; days without tokens left out.
    pub daily_accounts: Vec<DayAccountTokens>,
    /// Tokens per model and account over the last `DAILY_DAYS` days, the
    /// biggest models first.
    pub models: Vec<ModelTokens>,
    /// Steps in `per_percent`, oldest first.
    pub changes: Vec<PerPercentChange>,
    /// Steps in `per_percent_models`, oldest first.
    pub model_changes: Vec<PerPercentChange>,
}

/// Which history toggles are on (Settings: *Track usage*, *Track sessions*).
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Tracking {
    pub usage: bool,
    pub sessions: bool,
}

/// `tokens`: input + output + cache writes (cache reads are left out).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayTokens {
    /// Local date, `YYYY-MM-DD`.
    pub day: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekPeak {
    pub account: String,
    pub resets_at: DateTime<Utc>,
    pub peak: f64,
    /// The current window (peak so far).
    pub open: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayActivity {
    pub day: String,
    /// Time any shown account had a session working.
    pub active_secs: i64,
    /// Time any shown account had a session waiting for the user.
    pub waiting_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProjectTokens {
    /// Short name: the folder without the prefix all projects share.
    pub name: String,
    /// Claude Code's project folder name (the working directory, dashed).
    pub folder: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayPerPercent {
    pub day: String,
    /// The series: an account id or a model id.
    pub key: String,
    /// Estimated tokens per 1% of the session limit.
    pub tokens: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayAccountTokens {
    pub day: String,
    pub account: String,
    pub tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelTokens {
    /// As in the transcripts, e.g. `claude-opus-5-6`.
    pub model: String,
    pub account: String,
    pub tokens: i64,
}

/// From `day` on, the series `key`'s tokens per 1% moved by `factor`
/// (new ÷ old median) and stayed there for at least the next day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PerPercentChange {
    pub day: String,
    pub key: String,
    pub factor: f64,
}

#[tauri::command]
pub async fn get_charts(app: AppHandle) -> Charts {
    let accounts: Vec<String> = app
        .state::<Arc<Poller>>()
        .snapshot()
        .accounts
        .into_iter()
        .map(|a| a.id)
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        let now = Utc::now();
        if crate::demo::path_from_env().is_some() {
            // Made up once per run; the real history isn't read.
            static DEMO: OnceLock<History> = OnceLock::new();
            let history = DEMO.get_or_init(|| crate::demo::history(now));
            return build(history, &accounts, now, &Local);
        }
        build(&app.state::<History>(), &accounts, now, &Local)
    })
    .await
    .unwrap_or_default()
}

/// One API message's tokens.
#[derive(Debug, Clone, Default)]
struct Tok {
    account: String,
    at: i64,
    project: Option<String>,
    /// `None` for Claude Code's `<synthetic>` messages or older rows.
    model: Option<String>,
    input: i64,
    output: i64,
    write: i64,
}

impl Tok {
    fn tokens(&self) -> i64 {
        self.input + self.output + self.write
    }
}

/// One `session_counts` row.
#[derive(Debug, Clone, Copy)]
struct Counts {
    at: i64,
    active: bool,
    waiting: bool,
}

/// One `usage` row's session figure.
#[derive(Debug, Clone, Copy)]
struct SessionPoint {
    at: i64,
    percent: f64,
    resets_at: i64,
    /// Weekly % used outside Claude Code, when the response had it.
    elsewhere: Option<f64>,
}

pub fn build<Tz: TimeZone>(
    history: &History,
    accounts: &[String],
    now: DateTime<Utc>,
    tz: &Tz,
) -> Charts {
    let tracking = Tracking {
        usage: history.tracks_usage(),
        sessions: history.tracks_sessions(),
    };
    let today = now.with_timezone(tz).date_naive();
    let days =
        |n: i64| -> Vec<NaiveDate> { (0..n).rev().map(|i| today - TimeDelta::days(i)).collect() };
    let calendar_from = monday_on_or_before(today) - TimeDelta::weeks(CALENDAR_WEEKS - 1);
    let heatmap_from = today - TimeDelta::days(HEATMAP_DAYS - 1);
    let daily_from = today - TimeDelta::days(DAILY_DAYS - 1);
    let activity_from = today - TimeDelta::days(ACTIVITY_DAYS - 1);
    let calendar_days: Vec<NaiveDate> = calendar_from
        .iter_days()
        .take_while(|d| *d <= today)
        .collect();

    let loaded = history.read("read chart data", |c| {
        let tokens = load_tokens(c, accounts, day_start(tz, calendar_from))?;
        let counts = load_counts(c, accounts, day_start(tz, activity_from) - SEGMENT_CAP_MS)?;
        let usage = load_session_points(c, accounts, day_start(tz, daily_from))?;
        let peaks = load_week_peaks(c, accounts)?;
        Ok((tokens, counts, usage, peaks))
    });
    let Some((tokens, counts, usage, week_peaks)) = loaded else {
        return Charts {
            tracking,
            ..Charts::default()
        };
    };

    let day_of = |ms: i64| local(tz, ms).date_naive();
    let mut per_day: HashMap<NaiveDate, i64> = HashMap::new();
    let mut heatmap = vec![[0i64; 24]; 7];
    let mut projects: HashMap<&str, i64> = HashMap::new();
    let mut per_account: HashMap<(NaiveDate, &str), i64> = HashMap::new();
    let mut models: HashMap<(&str, &str), i64> = HashMap::new();
    for t in &tokens {
        let at = local(tz, t.at);
        let day = at.date_naive();
        *per_day.entry(day).or_default() += t.tokens();
        if day >= heatmap_from {
            heatmap[at.weekday().num_days_from_monday() as usize][at.hour() as usize] += t.tokens();
        }
        if day >= daily_from {
            *per_account.entry((day, t.account.as_str())).or_default() += t.tokens();
            if let Some(p) = &t.project {
                *projects.entry(p.as_str()).or_default() += t.tokens();
            }
            if let Some(m) = &t.model {
                *models.entry((m.as_str(), t.account.as_str())).or_default() += t.tokens();
            }
        }
    }
    let mut daily_accounts: Vec<DayAccountTokens> = per_account
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|((day, account), tokens)| DayAccountTokens {
            day: day.to_string(),
            account: account.to_owned(),
            tokens,
        })
        .collect();
    daily_accounts.sort_by(|a, b| (&a.day, &a.account).cmp(&(&b.day, &b.account)));
    let mut model_totals: HashMap<&str, i64> = HashMap::new();
    for ((m, _), n) in &models {
        *model_totals.entry(m).or_default() += n;
    }
    let mut models: Vec<ModelTokens> = models
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|((model, account), tokens)| ModelTokens {
            model: model.to_owned(),
            account: account.to_owned(),
            tokens,
        })
        .collect();
    // Biggest model first, then its accounts by name.
    models.sort_by(|a, b| {
        model_totals[b.model.as_str()]
            .cmp(&model_totals[a.model.as_str()])
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.account.cmp(&b.account))
    });
    let (per_percent, per_percent_models) = per_percent(&usage, &tokens, &day_of);
    let model_changes = changes(&per_percent_models);
    let changes = changes(&per_percent);
    let day_tokens = |d: &NaiveDate| DayTokens {
        day: d.to_string(),
        tokens: per_day.get(d).copied().unwrap_or(0),
    };

    Charts {
        tracking,
        daily: days(DAILY_DAYS).iter().map(day_tokens).collect(),
        calendar: calendar_days.iter().map(day_tokens).collect(),
        heatmap,
        week_peaks,
        activity: activity(&counts, &days(ACTIVITY_DAYS), now.timestamp_millis(), tz),
        projects: top_projects(projects),
        per_percent,
        per_percent_models,
        daily_accounts,
        models,
        changes,
        model_changes,
    }
}

fn local<Tz: TimeZone>(tz: &Tz, ms: i64) -> DateTime<Tz> {
    DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(tz)
}

/// Unix ms of local midnight starting `day` (the first one, or an
/// approximation if it falls in a DST gap).
fn day_start<Tz: TimeZone>(tz: &Tz, day: NaiveDate) -> i64 {
    let midnight = day.and_time(NaiveTime::MIN);
    tz.from_local_datetime(&midnight).earliest().map_or_else(
        || midnight.and_utc().timestamp_millis(),
        |t| t.timestamp_millis(),
    )
}

fn monday_on_or_before(day: NaiveDate) -> NaiveDate {
    day - TimeDelta::days(i64::from(day.weekday().num_days_from_monday()))
}

/// `account IN (?1, ?2, …)` and its values, numbered from `first`.
fn accounts_in(accounts: &[String], first: usize) -> (String, Vec<Value>) {
    let marks: Vec<String> = (first..first + accounts.len())
        .map(|i| format!("?{i}"))
        .collect();
    let values = accounts.iter().map(|a| Value::Text(a.clone())).collect();
    (format!("account IN ({})", marks.join(", ")), values)
}

fn load_tokens(c: &Connection, accounts: &[String], since: i64) -> rusqlite::Result<Vec<Tok>> {
    let (filter, mut args) = accounts_in(accounts, 2);
    args.insert(0, Value::Integer(since));
    let mut stmt = c.prepare(&format!(
        "SELECT account, at, project, model, input, output, cache_write_5m + cache_write_1h
         FROM tokens WHERE at >= ?1 AND {filter} ORDER BY at"
    ))?;
    let rows = stmt.query_map(params_from_iter(&args), |r| {
        Ok(Tok {
            account: r.get(0)?,
            at: r.get(1)?,
            project: r.get(2)?,
            model: r
                .get::<_, Option<String>>(3)?
                .filter(|m| !m.is_empty() && !m.starts_with('<')),
            input: r.get(4)?,
            output: r.get(5)?,
            write: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// Session-count rows per account, oldest first.
fn load_counts(
    c: &Connection,
    accounts: &[String],
    since: i64,
) -> rusqlite::Result<HashMap<String, Vec<Counts>>> {
    let (filter, mut args) = accounts_in(accounts, 2);
    args.insert(0, Value::Integer(since));
    let mut stmt = c.prepare(&format!(
        "SELECT account, at, active, waiting FROM session_counts
         WHERE at >= ?1 AND {filter} ORDER BY at, rowid"
    ))?;
    let rows = stmt.query_map(params_from_iter(&args), |r| {
        Ok((
            r.get::<_, String>(0)?,
            Counts {
                at: r.get(1)?,
                active: r.get::<_, i64>(2)? > 0,
                waiting: r.get::<_, i64>(3)? > 0,
            },
        ))
    })?;
    let mut out: HashMap<String, Vec<Counts>> = HashMap::new();
    for row in rows {
        let (account, counts) = row?;
        out.entry(account).or_default().push(counts);
    }
    Ok(out)
}

/// Session figures per account, oldest first.
fn load_session_points(
    c: &Connection,
    accounts: &[String],
    since: i64,
) -> rusqlite::Result<HashMap<String, Vec<SessionPoint>>> {
    let (filter, mut args) = accounts_in(accounts, 2);
    args.insert(0, Value::Integer(since));
    let mut stmt = c.prepare(&format!(
        "SELECT account, fetched_at, session_percent, session_resets_at, week_elsewhere FROM usage
         WHERE fetched_at >= ?1 AND {filter}
           AND session_percent IS NOT NULL AND session_resets_at IS NOT NULL
         ORDER BY fetched_at"
    ))?;
    let rows = stmt.query_map(params_from_iter(&args), |r| {
        Ok((
            r.get::<_, String>(0)?,
            SessionPoint {
                at: r.get(1)?,
                percent: r.get(2)?,
                resets_at: r.get(3)?,
                elsewhere: r.get(4)?,
            },
        ))
    })?;
    let mut out: HashMap<String, Vec<SessionPoint>> = HashMap::new();
    for row in rows {
        let (account, point) = row?;
        out.entry(account).or_default().push(point);
    }
    Ok(out)
}

/// The last `WEEK_PEAKS` closed weekly windows of each account and its open
/// one, oldest first.
fn load_week_peaks(c: &Connection, accounts: &[String]) -> rusqlite::Result<Vec<WeekPeak>> {
    let mut out = Vec::new();
    let mut stmt = c.prepare(
        "SELECT resets_at, peak_percent FROM window_peaks
         WHERE account = ?1 AND kind = ?2 ORDER BY resets_at DESC LIMIT ?3",
    )?;
    for account in accounts {
        let closed = stmt.query_map(
            rusqlite::params![account, history::WEEK, WEEK_PEAKS as i64],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)),
        )?;
        let mut rows = closed.collect::<rusqlite::Result<Vec<_>>>()?;
        rows.reverse();
        let open = history::last_window(c, account, history::WEEK)?;
        let peak = |resets_at: i64, peak: f64, open: bool| WeekPeak {
            account: account.clone(),
            resets_at: DateTime::from_timestamp_millis(resets_at).unwrap_or_default(),
            peak,
            open,
        };
        out.extend(rows.into_iter().map(|(r, p)| peak(r, p, false)));
        if let Some(w) = open {
            out.push(peak(w.resets_at, w.peak, true));
        }
    }
    Ok(out)
}

/// Time any account had a session working, and waiting, per local day.
fn activity<Tz: TimeZone>(
    counts: &HashMap<String, Vec<Counts>>,
    days: &[NaiveDate],
    now: i64,
    tz: &Tz,
) -> Vec<DayActivity> {
    let (mut active, mut waiting) = (Vec::new(), Vec::new());
    for rows in counts.values() {
        for (i, row) in rows.iter().enumerate() {
            let next = rows.get(i + 1).map_or(now, |n| n.at);
            let end = next.min(row.at + SEGMENT_CAP_MS).min(now);
            if end <= row.at {
                continue;
            }
            if row.active {
                active.push((row.at, end));
            }
            if row.waiting {
                waiting.push((row.at, end));
            }
        }
    }
    let active = per_day(&union(active), tz);
    let waiting = per_day(&union(waiting), tz);
    days.iter()
        .map(|d| DayActivity {
            day: d.to_string(),
            active_secs: active.get(d).copied().unwrap_or(0) / 1000,
            waiting_secs: waiting.get(d).copied().unwrap_or(0) / 1000,
        })
        .collect()
}

/// Merges overlapping `(start, end)` intervals.
fn union(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (start, end) in spans {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

/// Milliseconds of the spans in each local day (split at midnight).
fn per_day<Tz: TimeZone>(spans: &[(i64, i64)], tz: &Tz) -> HashMap<NaiveDate, i64> {
    let mut out = HashMap::new();
    for &(mut start, end) in spans {
        while start < end {
            let day = local(tz, start).date_naive();
            let next = day
                .succ_opt()
                .map_or(end, |d| day_start(tz, d))
                .clamp(start + 1, end);
            *out.entry(day).or_default() += next - start;
            start = next;
        }
    }
    out
}

/// Tokens per 1% of the session limit per day, by account and by model:
/// tokens used while the session % rose, over how far it rose. Within one
/// 5-hour window, tokens since the last rise count towards the next one; a
/// new window starts over. By account, every stretch counts. By model, a
/// stretch counts for the model with at least `DOMINANT_SHARE` of its tokens
/// (mixed stretches are skipped), summed over the accounts. Days with less
/// than `MIN_DAY_PERCENT` of growth, or no tokens on this computer, are left
/// out.
fn per_percent(
    usage: &HashMap<String, Vec<SessionPoint>>,
    tokens: &[Tok],
    day_of: &impl Fn(i64) -> NaiveDate,
) -> (Vec<DayPerPercent>, Vec<DayPerPercent>) {
    // Running token totals per (account, model), and per account under the
    // model "", to sum any span quickly.
    /// Message times and the running sum up to each.
    type Running = (Vec<i64>, Vec<i64>);
    let mut totals: HashMap<(&str, &str), Running> = HashMap::new();
    let mut models: HashMap<&str, Vec<&str>> = HashMap::new();
    for t in tokens {
        let account = t.account.as_str();
        let mut keys = vec![(account, "")];
        if let Some(m) = t.model.as_deref() {
            keys.push((account, m));
            let known = models.entry(account).or_default();
            if !known.contains(&m) {
                known.push(m);
            }
        }
        for key in keys {
            let (ats, sums) = totals.entry(key).or_default();
            ats.push(t.at);
            sums.push(sums.last().copied().unwrap_or(0) + t.tokens());
        }
    }
    let upto = |key: (&str, &str), at: i64| -> i64 {
        totals.get(&key).map_or(0, |(ats, sums)| {
            let n = ats.partition_point(|&t| t <= at);
            if n == 0 { 0 } else { sums[n - 1] }
        })
    };
    let used = |key: (&str, &str), from: i64, to: i64| upto(key, to) - upto(key, from);

    // (day, account or model) → (tokens, % rise).
    let mut by_account: HashMap<(NaiveDate, &str), (i64, f64)> = HashMap::new();
    let mut by_model: HashMap<(NaiveDate, &str), (i64, f64)> = HashMap::new();
    for (account, points) in usage {
        let account = account.as_str();
        let mut anchor: Option<SessionPoint> = None;
        for &p in points {
            match anchor {
                Some(a) if (p.resets_at - a.resets_at).abs() <= history::SAME_WINDOW_MS => {
                    // Weekly use outside Claude Code grew meanwhile (claude.ai,
                    // Cowork…): part of the rise isn't from these tokens.
                    let used_elsewhere =
                        matches!((a.elsewhere, p.elsewhere), (Some(x), Some(y)) if y > x);
                    if p.percent > a.percent && used_elsewhere {
                        anchor = Some(p);
                    } else if p.percent > a.percent {
                        let all = used((account, ""), a.at, p.at);
                        let dominant = models.get(account).and_then(|ms| {
                            ms.iter().copied().find(|&m| {
                                used((account, m), a.at, p.at) as f64 >= DOMINANT_SHARE * all as f64
                            })
                        });
                        if all > 0 {
                            let (day, rise) = (day_of(p.at), p.percent - a.percent);
                            let e = by_account.entry((day, account)).or_default();
                            e.0 += all;
                            e.1 += rise;
                            if let Some(model) = dominant {
                                let e = by_model.entry((day, model)).or_default();
                                e.0 += all;
                                e.1 += rise;
                            }
                        }
                        anchor = Some(p);
                    } else if p.percent < a.percent {
                        anchor = Some(p);
                    }
                }
                _ => anchor = Some(p),
            }
        }
    }
    (per_day_values(by_account), per_day_values(by_model))
}

fn per_day_values(days: HashMap<(NaiveDate, &str), (i64, f64)>) -> Vec<DayPerPercent> {
    let mut out: Vec<DayPerPercent> = days
        .into_iter()
        // No tokens here while the % rose: used from elsewhere (another
        // computer, claude.ai), so there's nothing to estimate from.
        .filter(|(_, (used, percent))| *percent >= MIN_DAY_PERCENT && *used > 0)
        .map(|((day, key), (used, percent))| DayPerPercent {
            day: day.to_string(),
            key: key.to_owned(),
            tokens: used as f64 / percent,
        })
        .collect();
    out.sort_by(|a, b| (&a.day, &a.key).cmp(&(&b.day, &b.key)));
    out
}

/// Steps in each series (`key`) of tokens per 1%: a day at least
/// `CHANGE_FACTOR` times (or at most its inverse) the median of the last
/// `CHANGE_BASELINE_DAYS` values, with the next value past it the same way,
/// after at least `CHANGE_MIN_DAYS` values. The baseline then starts over,
/// so a lasting step shows once and a one-day spike not at all.
fn changes(points: &[DayPerPercent]) -> Vec<PerPercentChange> {
    // Key → its days, in first-seen order.
    let mut series: Vec<(&str, Vec<&DayPerPercent>)> = Vec::new();
    for p in points {
        let key = p.key.as_str();
        match series.iter_mut().find(|(k, _)| *k == key) {
            Some((_, s)) => s.push(p),
            None => series.push((key, vec![p])),
        }
    }
    let median = |xs: &[f64]| {
        let mut v = xs.to_vec();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        }
    };
    let side = |f: f64| {
        if f >= CHANGE_FACTOR {
            1
        } else if f <= 1.0 / CHANGE_FACTOR {
            -1
        } else {
            0
        }
    };
    let mut out = Vec::new();
    for (_, s) in series {
        let mut base: Vec<f64> = Vec::new();
        let mut i = 0;
        while i < s.len() {
            if base.len() >= CHANGE_MIN_DAYS && i + 1 < s.len() {
                let from = base.len().saturating_sub(CHANGE_BASELINE_DAYS);
                let m = median(&base[from..]);
                let (f, g) = (s[i].tokens / m, s[i + 1].tokens / m);
                if side(f) != 0 && side(f) == side(g) {
                    out.push(PerPercentChange {
                        day: s[i].day.clone(),
                        key: s[i].key.clone(),
                        factor: (f + g) / 2.0,
                    });
                    base = vec![s[i].tokens, s[i + 1].tokens];
                    i += 2;
                    continue;
                }
            }
            base.push(s[i].tokens);
            i += 1;
        }
    }
    out.sort_by(|a, b| a.day.cmp(&b.day));
    out
}

fn top_projects(projects: HashMap<&str, i64>) -> Vec<ProjectTokens> {
    let folders: Vec<&str> = projects.keys().copied().collect();
    let names = short_names(&folders);
    let mut out: Vec<ProjectTokens> = folders
        .iter()
        .zip(names)
        .map(|(folder, name)| ProjectTokens {
            name,
            folder: (*folder).to_owned(),
            tokens: projects[folder],
        })
        .collect();
    out.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.name.cmp(&b.name)));
    out.truncate(TOP_PROJECTS);
    out
}

/// Short project names: each folder without the longest dashed prefix it
/// shares with another project folder, cut at a `-`
/// (`C--Users-me-GitHub-app` → `app` when `C--Users-me-GitHub-web` is there
/// too), and without leading or trailing dashes. A folder that shares
/// nothing (or would be left empty) keeps its whole name.
fn short_names(folders: &[&str]) -> Vec<String> {
    folders
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let shared = folders
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, g)| f.bytes().zip(g.bytes()).take_while(|(a, b)| a == b).count())
                .max()
                .unwrap_or(0);
            // Back to just after the last `-` in the shared part (ASCII, so a
            // char boundary).
            let cut = f.as_bytes()[..shared]
                .iter()
                .rposition(|&b| b == b'-')
                .map_or(0, |i| i + 1);
            match f[cut..].trim_matches('-') {
                "" => f.trim_matches('-'),
                rest => rest,
            }
            .to_owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    const H: i64 = 60 * 60 * 1000;

    fn ms(s: &str) -> i64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn short_names_drop_the_shared_prefix() {
        let names = short_names(&[
            "C--Users-me-GitHub-orbit",
            "C--Users-me-GitHub-terrarium-climate-control",
            "C--Users-me-GitHub-cracker",
        ]);
        assert_eq!(names, ["orbit", "terrarium-climate-control", "cracker"]);
        // Sharing nothing with the rest: whole, without edge dashes.
        let names = short_names(&[
            "C--Users-me-GitHub-orbit",
            "C--Users-me-GitHub-app",
            "--nas1-docker-",
        ]);
        assert_eq!(names, ["orbit", "app", "nas1-docker"]);
        assert_eq!(short_names(&["C--Users-me-app"]), ["C--Users-me-app"]);
        // Shared prefix that isn't cut at a dash.
        assert_eq!(short_names(&["a-app", "a-apple"]), ["app", "apple"]);
        assert!(short_names(&[]).is_empty());
    }

    #[test]
    fn spans_merge_and_split_at_local_midnight() {
        let tz = FixedOffset::east_opt(2 * 3600).unwrap();
        // 21:00–23:00 UTC is 23:00–01:00 local: one hour each side.
        let spans = union(vec![
            (ms("2026-12-01T21:00:00Z"), ms("2026-12-01T22:00:00Z")),
            (ms("2026-12-01T21:30:00Z"), ms("2026-12-01T23:00:00Z")),
        ]);
        assert_eq!(spans.len(), 1);
        let days = per_day(&spans, &tz);
        assert_eq!(days[&date("2026-12-01")], H);
        assert_eq!(days[&date("2026-12-02")], H);
    }

    #[test]
    fn activity_caps_segments_and_unions_accounts() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let at = |s: &str, active: bool, waiting: bool| Counts {
            at: ms(s),
            active,
            waiting,
        };
        let counts = HashMap::from([
            (
                "a".to_owned(),
                vec![
                    // Working 1h, then waiting 30 min, then idle.
                    at("2026-12-01T10:00:00Z", true, false),
                    at("2026-12-01T11:00:00Z", false, true),
                    at("2026-12-01T11:30:00Z", false, false),
                    // Working with no later row (asleep): capped at 2h.
                    at("2026-12-01T18:00:00Z", true, false),
                ],
            ),
            (
                "b".to_owned(),
                // Overlaps a's first hour by 30 min.
                vec![
                    at("2026-12-01T10:30:00Z", true, false),
                    at("2026-12-01T11:30:00Z", false, false),
                ],
            ),
        ]);
        let now = ms("2026-12-02T12:00:00Z");
        let out = activity(&counts, &[date("2026-12-01"), date("2026-12-02")], now, &tz);
        // 10:00–11:30 (union) + 18:00–20:00 (cap) = 3.5h working.
        assert_eq!(out[0].active_secs, 3 * 3600 + 1800);
        assert_eq!(out[0].waiting_secs, 1800);
        assert_eq!((out[1].active_secs, out[1].waiting_secs), (0, 0));
        // A zero row written at exit ends the stretch.
        let mut counts = counts;
        counts
            .get_mut("a")
            .unwrap()
            .push(at("2026-12-01T18:30:00Z", false, false));
        let out = activity(&counts, &[date("2026-12-01")], now, &tz);
        assert_eq!(out[0].active_secs, 2 * 3600);
    }

    #[test]
    fn per_percent_follows_each_window() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let reset1 = ms("2026-12-01T15:00:00Z");
        let reset2 = ms("2026-12-01T20:00:00Z");
        let p = |s: &str, percent: f64, resets_at: i64| SessionPoint {
            at: ms(s),
            percent,
            resets_at,
            elsewhere: None,
        };
        let usage = HashMap::from([(
            "a".to_owned(),
            vec![
                p("2026-12-01T10:00:00Z", 0.0, reset1),
                // Flat: its tokens count towards the next rise.
                p("2026-12-01T10:10:00Z", 0.0, reset1 + 500),
                p("2026-12-01T10:20:00Z", 2.0, reset1),
                // New window: starts over (the rise across the reset is ignored).
                p("2026-12-01T15:10:00Z", 1.0, reset2),
                p("2026-12-01T15:20:00Z", 3.0, reset2),
            ],
        )]);
        let tok = |s: &str, n: i64| Tok {
            account: "a".into(),
            at: ms(s),
            model: Some("m".into()),
            input: n,
            ..Tok::default()
        };
        let tokens = [
            tok("2026-12-01T10:05:00Z", 1000),
            tok("2026-12-01T10:15:00Z", 3000),
            tok("2026-12-01T12:00:00Z", 99_999), // between windows: ignored
            tok("2026-12-01T15:15:00Z", 2000),
        ];
        let day_of = |ms: i64| local(&tz, ms).date_naive();
        let (accounts, models) = per_percent(&usage, &tokens, &day_of);
        // (4000 + 2000) tokens over (2 + 2)%.
        let value = |key: &str| DayPerPercent {
            day: "2026-12-01".into(),
            key: key.into(),
            tokens: 1500.0,
        };
        assert_eq!(accounts, [value("a")]);
        assert_eq!(models, [value("m")]);
        // Under MIN_DAY_PERCENT of growth: left out.
        let usage = HashMap::from([("a".to_owned(), usage["a"][..3].to_vec())]);
        let (accounts, models) = per_percent(&usage, &tokens, &day_of);
        assert!(accounts.is_empty() && models.is_empty());
    }

    #[test]
    fn per_percent_credits_the_dominant_model() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let reset = ms("2026-12-01T15:00:00Z");
        let p = |s: &str, percent: f64| SessionPoint {
            at: ms(s),
            percent,
            resets_at: reset,
            elsewhere: None,
        };
        let usage = HashMap::from([(
            "a".to_owned(),
            vec![
                p("2026-12-01T10:00:00Z", 0.0),
                p("2026-12-01T10:10:00Z", 4.0),
                p("2026-12-01T10:20:00Z", 8.0),
            ],
        )]);
        let tok = |s: &str, model: Option<&str>, n: i64| Tok {
            account: "a".into(),
            at: ms(s),
            model: model.map(Into::into),
            input: n,
            ..Tok::default()
        };
        let tokens = [
            // First stretch: 90% "big" → counts for it.
            tok("2026-12-01T10:05:00Z", Some("big"), 3600),
            tok("2026-12-01T10:06:00Z", None, 400),
            // Second stretch: half and half → skipped.
            tok("2026-12-01T10:15:00Z", Some("big"), 2000),
            tok("2026-12-01T10:16:00Z", Some("small"), 2000),
        ];
        let day_of = |ms: i64| local(&tz, ms).date_naive();
        let (accounts, models) = per_percent(&usage, &tokens, &day_of);
        // By account: both stretches, 8000 tokens over 8%.
        assert_eq!(accounts.len(), 1);
        assert_eq!(
            (accounts[0].key.as_str(), accounts[0].tokens),
            ("a", 1000.0)
        );
        // By model: only the first, 4000 tokens over 4%.
        assert_eq!(models.len(), 1);
        assert_eq!((models[0].key.as_str(), models[0].tokens), ("big", 1000.0));
    }

    #[test]
    fn per_percent_skips_rises_with_use_elsewhere() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let reset = ms("2026-12-01T15:00:00Z");
        let p = |s: &str, percent: f64, elsewhere: Option<f64>| SessionPoint {
            at: ms(s),
            percent,
            resets_at: reset,
            elsewhere,
        };
        let usage = HashMap::from([(
            "a".to_owned(),
            vec![
                p("2026-12-01T10:00:00Z", 0.0, Some(1.0)),
                // claude.ai use meanwhile: skipped.
                p("2026-12-01T10:10:00Z", 10.0, Some(2.0)),
                p("2026-12-01T10:20:00Z", 14.0, Some(2.0)),
                // Unknown on one side: counted as before.
                p("2026-12-01T10:30:00Z", 18.0, None),
            ],
        )]);
        let tok = |s: &str, n: i64| Tok {
            account: "a".into(),
            at: ms(s),
            model: Some("m".into()),
            input: n,
            ..Tok::default()
        };
        let tokens = [
            tok("2026-12-01T10:05:00Z", 99_000),
            tok("2026-12-01T10:15:00Z", 4000),
            tok("2026-12-01T10:25:00Z", 4000),
        ];
        let day_of = |ms: i64| local(&tz, ms).date_naive();
        let (accounts, models) = per_percent(&usage, &tokens, &day_of);
        // (4000 + 4000) tokens over (4 + 4)%, without the first stretch.
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].tokens, 1000.0);
        assert_eq!(models[0].tokens, 1000.0);
    }

    fn day_values(values: &[f64]) -> Vec<DayPerPercent> {
        values
            .iter()
            .enumerate()
            .map(|(i, &tokens)| DayPerPercent {
                day: format!("2026-12-{:02}", i + 1),
                key: "a".into(),
                tokens,
            })
            .collect()
    }

    #[test]
    fn changes_flag_a_lasting_step_once() {
        let out = changes(&day_values(&[
            100.0, 110.0, 90.0, 100.0, 200.0, 190.0, 210.0, 200.0,
        ]));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].day, "2026-12-05");
        assert!((out[0].factor - 1.95).abs() < 1e-9);
        // Down steps too.
        let out = changes(&day_values(&[100.0, 100.0, 100.0, 50.0, 40.0]));
        assert_eq!(out.len(), 1);
        assert!(out[0].factor < 1.0);
    }

    #[test]
    fn changes_ignore_noise_and_spikes() {
        // Within the factor.
        assert!(changes(&day_values(&[100.0, 130.0, 80.0, 120.0, 140.0, 90.0])).is_empty());
        // One-day spike, then back.
        assert!(changes(&day_values(&[100.0, 100.0, 100.0, 300.0, 100.0, 100.0])).is_empty());
        // A step on the latest day isn't confirmed yet.
        assert!(changes(&day_values(&[100.0, 100.0, 100.0, 300.0])).is_empty());
        // Too few values before it.
        assert!(changes(&day_values(&[100.0, 300.0, 300.0])).is_empty());
    }

    #[test]
    fn builds_from_the_database_in_local_days() {
        let dir = tempfile::tempdir().unwrap();
        let history = History::open(Some(dir.path().to_path_buf()), 0);
        let conn = Connection::open(dir.path().join(history::FILE)).unwrap();
        // Message 1 is from an older row without a model.
        let model = |id: &str| (id != "1").then(|| format!("claude-{id}"));
        let insert = |account: &str, id: &str, at: &str, project: &str, input: i64, read: i64| {
            conn.execute(
                "INSERT INTO tokens (account, message_id, at, project, model, sidechain, input,
                    output, thinking, cache_read, cache_write_5m, cache_write_1h, web_search,
                    web_fetch)
                 VALUES (?1, ?2, ?3, ?4, ?7, 0, ?5, 10, 0, ?6, 5, 0, 0, 0)",
                rusqlite::params![account, id, ms(at), project, input, read, model(id)],
            )
            .unwrap();
        };
        // 23:30 UTC on the 13th is 01:30 on the 14th at UTC+2 (a Monday).
        insert("a", "1", "2026-12-13T23:30:00Z", "x-one", 100, 1000);
        insert("a", "2", "2026-12-14T08:00:00Z", "x-two", 200, 0);
        insert("hidden", "3", "2026-12-14T08:00:00Z", "x-two", 5000, 0);
        conn.execute(
            "INSERT INTO window_peaks (account, kind, resets_at, peak_percent, recorded_at)
             VALUES ('a', 'week', ?1, 80.0, ?1)",
            [ms("2026-12-10T00:00:00Z")],
        )
        .unwrap();

        let tz = FixedOffset::east_opt(2 * 3600).unwrap();
        let now = ms("2026-12-14T12:00:00Z");
        let now = DateTime::from_timestamp_millis(now).unwrap();
        let charts = build(&history, &["a".into()], now, &tz);

        assert_eq!(charts.daily.len(), 30);
        let today = charts.daily.last().unwrap();
        assert_eq!(today.day, "2026-12-14");
        // input + output + cache write, both messages, hidden account left out.
        assert_eq!(today.tokens, 100 + 15 + 200 + 15);
        // 26 weeks, Mondays first, the current week last.
        assert_eq!(charts.calendar.first().unwrap().day, "2026-06-22");
        assert_eq!(charts.calendar.last().unwrap().day, "2026-12-14");
        assert_eq!(charts.heatmap[0][1], 115);
        assert_eq!(charts.heatmap[0][10], 215);
        let names: Vec<&str> = charts.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["two", "one"]);
        assert_eq!(charts.week_peaks.len(), 1);
        assert!(!charts.week_peaks[0].open);
        assert_eq!(charts.activity.len(), 14);
        // Per account per day (local), hidden account left out.
        let days: Vec<(&str, i64)> = charts
            .daily_accounts
            .iter()
            .map(|d| (d.day.as_str(), d.tokens))
            .collect();
        assert_eq!(days, [("2026-12-14", 115 + 215)]);
        assert_eq!(
            charts.models,
            [ModelTokens {
                model: "claude-2".into(),
                account: "a".into(),
                tokens: 215,
            }]
        );
    }
}
