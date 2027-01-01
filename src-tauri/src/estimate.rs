//! How much weekly % one session % costs, learned from the usage history
//! (`history.sqlite3`), so the widget can estimate how much of the week can't
//! be used before it resets. See DESIGN.md ("Unreachable weekly usage").

use rusqlite::Connection;

use crate::history;

/// Fetches looked at: the last two weeks.
const LOOKBACK_MS: i64 = 14 * 24 * 60 * 60 * 1000;
/// Session % growth needed before the ratio is trusted: one full session.
/// Less than that and the weekly % (whole numbers) is too coarse.
const MIN_SESSION_PERCENT: f64 = 100.0;

/// One fetch: both windows' % and reset times (Unix ms).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Point {
    session: f64,
    session_resets_at: i64,
    week: f64,
    week_resets_at: i64,
}

/// Weekly % per session % for `account`, from fetches since `now_ms` minus
/// two weeks; `None` with too little data.
pub fn week_per_session(
    c: &Connection,
    account: &str,
    now_ms: i64,
) -> rusqlite::Result<Option<f64>> {
    let mut stmt = c.prepare(
        "SELECT session_percent, session_resets_at, week_percent, week_resets_at FROM usage
         WHERE account = ?1 AND fetched_at >= ?2
           AND session_percent IS NOT NULL AND session_resets_at IS NOT NULL
           AND week_percent IS NOT NULL AND week_resets_at IS NOT NULL
         ORDER BY fetched_at",
    )?;
    let points = stmt
        .query_map(rusqlite::params![account, now_ms - LOOKBACK_MS], |r| {
            Ok(Point {
                session: r.get(0)?,
                session_resets_at: r.get(1)?,
                week: r.get(2)?,
                week_resets_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ratio(&points))
}

/// Σ weekly growth / Σ session growth over consecutive fetches in the same
/// session and week windows where the session % rose (a ratio of sums, so
/// the weekly % rounding evens out).
fn ratio(points: &[Point]) -> Option<f64> {
    let same = |a: i64, b: i64| (a - b).abs() <= history::SAME_WINDOW_MS;
    let (mut ds, mut dw) = (0.0, 0.0);
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if !same(a.session_resets_at, b.session_resets_at)
            || !same(a.week_resets_at, b.week_resets_at)
        {
            continue;
        }
        let (s, w) = (b.session - a.session, b.week - a.week);
        if s > 0.0 && w >= 0.0 {
            ds += s;
            dw += w;
        }
    }
    (ds >= MIN_SESSION_PERCENT).then(|| dw / ds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::usage::{Usage, Window};
    use chrono::{DateTime, TimeDelta, Utc};

    const H: i64 = 60 * 60 * 1000;
    const WEEK_END: i64 = 1_000 * H;

    fn p(session: f64, session_resets_at: i64, week: f64) -> Point {
        Point {
            session,
            session_resets_at,
            week,
            week_resets_at: WEEK_END,
        }
    }

    #[test]
    fn steady_ratio_across_sessions() {
        // Two sessions of 0 → 60%, each adding 6% to the week.
        let points = [
            p(0.0, 5 * H, 10.0),
            p(30.0, 5 * H, 13.0),
            p(60.0, 5 * H, 16.0),
            p(0.0, 10 * H, 16.0),
            p(30.0, 10 * H, 19.0),
            p(60.0, 10 * H, 22.0),
        ];
        assert_eq!(ratio(&points), Some(0.1));
    }

    #[test]
    fn skips_resets_and_drops() {
        let mut points = vec![
            // Two fetches in one session: counted.
            p(0.0, 5 * H, 10.0),
            p(50.0, 5 * H, 15.0),
            // New session window: the jump from 50% isn't counted.
            p(90.0, 10 * H, 18.0),
            p(100.0, 10 * H, 19.0),
            // Usage dropped (a correction): ignored.
            p(95.0, 10 * H, 19.0),
            p(135.0, 10 * H, 23.0),
        ];
        // A new week in between: ignored too.
        points.push(Point {
            week_resets_at: WEEK_END + 168 * H,
            ..p(175.0, 10 * H, 0.0)
        });
        // 50 + 10 + 40 session % → 5 + 1 + 4 weekly %.
        assert_eq!(ratio(&points), Some(0.1));
    }

    #[test]
    fn too_little_data() {
        let points = [p(0.0, 5 * H, 10.0), p(99.0, 5 * H, 20.0)];
        assert_eq!(ratio(&points), None);
        assert_eq!(ratio(&[]), None);
    }

    #[test]
    fn reads_the_account_from_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let history = History::open(Some(dir.path().to_path_buf()), 0);
        let start = DateTime::parse_from_rfc3339("2026-12-14T08:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let window = |percent, resets_at| {
            Some(Window {
                percent,
                resets_at: Some(resets_at),
            })
        };
        let record = |account: &str, mins: i64, session: f64, week: f64| {
            let usage = Usage {
                session: window(session, start + TimeDelta::hours(5)),
                week: window(week, start + TimeDelta::days(3)),
                extra: Vec::new(),
                week_elsewhere: None,
            };
            history.record(account, start + TimeDelta::minutes(mins), &usage);
        };
        record("a", 0, 0.0, 10.0);
        record("a", 60, 50.0, 20.0);
        record("a", 120, 100.0, 30.0);
        record("b", 0, 0.0, 0.0);
        record("b", 60, 100.0, 50.0);

        let now = (start + TimeDelta::hours(3)).timestamp_millis();
        let r = |account| {
            history
                .read("test", |c| week_per_session(c, account, now))
                .flatten()
        };
        assert_eq!(r("a"), Some(0.2));
        assert_eq!(r("b"), Some(0.5));
        assert_eq!(r("none"), None);
        // Older than the lookback: not counted.
        let later = now + LOOKBACK_MS;
        let r = history
            .read("test", |c| week_per_session(c, "a", later))
            .flatten();
        assert_eq!(r, None);
    }
}
