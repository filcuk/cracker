//! Widget window state and visibility, shared by the frontend and the tray.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

use crate::settings::AutoMode;

pub const WINDOW: &str = "main";
pub const ON_TOP_EVENT: &str = "always-on-top-changed";
pub const MINI_EVENT: &str = "mini-mode-changed";
/// Auto-minimise countdown: `{ ms, elapsedMs, paused }` when it starts,
/// pauses or resumes; `null` when it ends.
pub const AUTO_MINI_PENDING_EVENT: &str = "auto-mini-pending";
/// Quiet time after the last move before the position is saved.
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub struct WidgetState {
    always_on_top: AtomicBool,
    mini_mode: AtomicBool,
    /// Tracked ourselves: the platform reports the old value for a moment
    /// after show/hide, which made the tray label lag behind.
    visible: AtomicBool,
    /// Bumped on every move; a pending save only runs if it's still current.
    moves: AtomicU64,
    /// Whether any Claude Code session was working at the last snapshot
    /// (`None` before the first one), for auto-minimise.
    sessions: Mutex<Option<bool>>,
    /// Bumped on every session change and pause; a delayed minimise only
    /// runs if it's still current.
    auto_mini_gen: AtomicU64,
    /// The pointer is over the widget (reported by the frontend); pauses the
    /// auto-minimise countdown.
    hovered: AtomicBool,
    /// The pending auto-minimise, running or paused.
    countdown: Mutex<Option<Countdown>>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    ms: u64,
    elapsed_ms: u64,
    paused: bool,
}

/// An auto-minimise countdown that can be paused (while hovered) and resumed.
#[derive(Clone, Copy, Debug)]
struct Countdown {
    total: Duration,
    left: Duration,
    /// When it last started running; `None` while paused.
    since: Option<Instant>,
}

impl Countdown {
    /// A new countdown, paused until [`Countdown::resume`].
    fn new(total: Duration) -> Self {
        Self {
            total,
            left: total,
            since: None,
        }
    }

    fn resume(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    fn pause(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.left = self
                .left
                .saturating_sub(now.saturating_duration_since(since));
        }
    }

    /// What the wand's ring shows; nothing for an immediate minimise.
    fn pending(&self) -> Option<Pending> {
        (!self.total.is_zero()).then(|| Pending {
            ms: self.total.as_millis() as u64,
            elapsed_ms: (self.total - self.left).as_millis() as u64,
            paused: self.since.is_none(),
        })
    }
}

impl Default for WidgetState {
    fn default() -> Self {
        Self {
            always_on_top: AtomicBool::new(false),
            mini_mode: AtomicBool::new(false),
            visible: AtomicBool::new(true), // the window starts visible
            moves: AtomicU64::new(0),
            sessions: Mutex::new(None),
            auto_mini_gen: AtomicU64::new(0),
            hovered: AtomicBool::new(false),
            countdown: Mutex::new(None),
        }
    }
}

impl WidgetState {
    pub fn always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::Relaxed)
    }

    pub fn mini_mode(&self) -> bool {
        self.mini_mode.load(Ordering::Relaxed)
    }
}

/// User toggle (widget button, tray, settings): persisted via settings.
pub fn set_always_on_top(app: &AppHandle, on: bool) {
    crate::settings::update(app, |s| s.always_on_top = on);
}

/// Apply "always on top" to the window, remember it and tell all windows.
pub fn apply_always_on_top(app: &AppHandle, on: bool) {
    if let Some(win) = app.get_webview_window(WINDOW)
        && let Err(e) = win.set_always_on_top(on)
    {
        log::warn!("failed to set always on top: {e}");
    }
    app.state::<WidgetState>()
        .always_on_top
        .store(on, Ordering::Relaxed);
    if let Err(e) = app.emit(ON_TOP_EVENT, on) {
        log::warn!("failed to emit {ON_TOP_EVENT}: {e}");
    }
    crate::tray::refresh(app);
}

/// User toggle (widget button, tray, settings): persisted via settings.
pub fn set_mini_mode(app: &AppHandle, on: bool) {
    crate::settings::update(app, |s| s.mini_mode = on);
}

/// Remember mini mode and tell all windows; the widget re-lays itself out.
pub fn apply_mini_mode(app: &AppHandle, on: bool) {
    app.state::<WidgetState>()
        .mini_mode
        .store(on, Ordering::Relaxed);
    if let Err(e) = app.emit(MINI_EVENT, on) {
        log::warn!("failed to emit {MINI_EVENT}: {e}");
    }
    crate::tray::refresh(app);
}

/// User choice of auto-minimise level (widget wand and its menu): persisted
/// via settings. Choosing [`AutoMode::Mini`] applies it right away if
/// sessions have been counted; either way any countdown is cancelled.
pub fn set_auto_mode(app: &AppHandle, mode: AutoMode) {
    cancel_pending(app);
    let busy = *app.state::<WidgetState>().sessions.lock().unwrap();
    crate::settings::update(app, |s| {
        s.auto_mode = mode;
        if mode == AutoMode::Mini
            && let Some(busy) = busy
        {
            s.mini_mode = !busy;
        }
    });
}

/// A new snapshot: with [`AutoMode::Mini`], go mini when no session is working
/// any more (after the configured delay) and back to the full view at once
/// when one starts working.
pub fn on_sessions(app: &AppHandle, busy: bool) {
    let prev = app
        .state::<WidgetState>()
        .sessions
        .lock()
        .unwrap()
        .replace(busy);
    let Some(mini) = auto_mini_target(prev, busy) else {
        return;
    };
    cancel_pending(app);
    let settings = app.state::<crate::settings::SettingsStore>().get();
    if settings.auto_mode != AutoMode::Mini || settings.mini_mode == mini {
        return;
    }
    let state = app.state::<WidgetState>();
    let delay = auto_mini_delay(prev, settings.auto_mini_delay_secs);
    // Going full is always immediate; going mini waits for the delay and,
    // while the pointer is over the widget, for it to leave.
    if !mini || (delay.is_zero() && !state.hovered.load(Ordering::Relaxed)) {
        set_mini_mode(app, mini);
        return;
    }
    let countdown = Countdown::new(delay);
    *state.countdown.lock().unwrap() = Some(countdown);
    if state.hovered.load(Ordering::Relaxed) {
        emit_pending(app, countdown.pending());
    } else {
        run_countdown(app);
    }
}

/// Start or resume the pending countdown; minimise when it runs out.
fn run_countdown(app: &AppHandle) {
    let state = app.state::<WidgetState>();
    let id = state.auto_mini_gen.load(Ordering::Relaxed);
    let (left, pending) = {
        let mut countdown = state.countdown.lock().unwrap();
        let Some(c) = countdown.as_mut() else {
            return;
        };
        c.resume(Instant::now());
        (c.left, c.pending())
    };
    emit_pending(app, pending);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(left).await;
        let state = app.state::<WidgetState>();
        if state.auto_mini_gen.load(Ordering::Relaxed) != id {
            return;
        }
        state.countdown.lock().unwrap().take();
        emit_pending(&app, None);
        let settings = app.state::<crate::settings::SettingsStore>().get();
        if settings.auto_mode == AutoMode::Mini && !settings.mini_mode {
            set_mini_mode(&app, true);
        }
    });
}

/// The pointer entered or left the widget: pause or resume a pending
/// auto-minimise.
pub fn set_hovered(app: &AppHandle, on: bool) {
    let state = app.state::<WidgetState>();
    if state.hovered.swap(on, Ordering::Relaxed) == on {
        return;
    }
    if on {
        let pending = {
            let mut countdown = state.countdown.lock().unwrap();
            let Some(c) = countdown.as_mut() else {
                return;
            };
            // Stops the running timer; `run_countdown` starts a new one.
            state.auto_mini_gen.fetch_add(1, Ordering::Relaxed);
            c.pause(Instant::now());
            c.pending()
        };
        emit_pending(app, pending);
    } else {
        run_countdown(app);
    }
}

/// Cancels a pending auto-minimise (if any).
pub fn cancel_pending(app: &AppHandle) {
    let state = app.state::<WidgetState>();
    state.auto_mini_gen.fetch_add(1, Ordering::Relaxed);
    state.countdown.lock().unwrap().take();
    emit_pending(app, None);
}

fn emit_pending(app: &AppHandle, pending: Option<Pending>) {
    if let Err(e) = app.emit(AUTO_MINI_PENDING_EVENT, pending) {
        log::warn!("failed to emit {AUTO_MINI_PENDING_EVENT}: {e}");
    }
}

/// Wait before auto-minimising: only when a working session just stopped,
/// not on the first count (nothing ended) or when restoring.
fn auto_mini_delay(prev: Option<bool>, delay_secs: u64) -> Duration {
    if prev == Some(true) {
        Duration::from_secs(delay_secs)
    } else {
        Duration::ZERO
    }
}

/// Mini mode to switch to when session presence goes from `prev` to `busy`.
/// Only changes count, so a manual toggle holds until the next one.
fn auto_mini_target(prev: Option<bool>, busy: bool) -> Option<bool> {
    (prev != Some(busy)).then_some(!busy)
}

/// The widget moved: save its position once it has been still for
/// `SAVE_DELAY`, so it survives a kill (dev restarts, logout) as well as a
/// clean exit, without writing the file on every step of a drag.
pub fn on_moved(app: &AppHandle) {
    let id = app
        .state::<WidgetState>()
        .moves
        .fetch_add(1, Ordering::Relaxed)
        + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SAVE_DELAY).await;
        if app.state::<WidgetState>().moves.load(Ordering::Relaxed) == id {
            save_position(&app);
        }
    });
}

fn save_position(app: &AppHandle) {
    if let Err(e) = app.save_window_state(StateFlags::POSITION) {
        log::warn!("failed to save widget position: {e}");
    }
}

pub fn is_visible(app: &AppHandle) -> bool {
    app.state::<WidgetState>().visible.load(Ordering::Relaxed)
}

fn set_visible(app: &AppHandle, visible: bool) {
    app.state::<WidgetState>()
        .visible
        .store(visible, Ordering::Relaxed);
}

pub fn show(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WINDOW) {
        let on_top = app.state::<WidgetState>().always_on_top();
        // Some window managers drop these hints while a window is hidden.
        let result = win
            .show()
            .and_then(|_| win.set_skip_taskbar(true))
            .and_then(|_| win.set_always_on_top(on_top))
            .and_then(|_| win.set_focus());
        if let Err(e) = result {
            log::warn!("failed to show widget: {e}");
        }
    }
    set_visible(app, true);
    crate::tray::refresh(app);
}

pub fn hide(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WINDOW)
        && let Err(e) = win.hide()
    {
        log::warn!("failed to hide widget: {e}");
    }
    set_visible(app, false);
    // A hidden window gets no mouseleave; let a paused countdown run on.
    set_hovered(app, false);
    // Save now too, in case a move save is still pending.
    save_position(app);
    crate::tray::refresh(app);
}

pub fn toggle(app: &AppHandle) {
    if is_visible(app) {
        hide(app)
    } else {
        show(app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_mini_reacts_to_changes_only() {
        // First snapshot sets the mode either way.
        assert_eq!(auto_mini_target(None, false), Some(true));
        assert_eq!(auto_mini_target(None, true), Some(false));
        // Sessions start / last one ends.
        assert_eq!(auto_mini_target(Some(false), true), Some(false));
        assert_eq!(auto_mini_target(Some(true), false), Some(true));
        // No change: leave a manual toggle alone.
        assert_eq!(auto_mini_target(Some(true), true), None);
        assert_eq!(auto_mini_target(Some(false), false), None);
    }

    #[test]
    fn auto_mini_waits_only_after_a_session_stops() {
        assert_eq!(auto_mini_delay(Some(true), 10), Duration::from_secs(10));
        assert_eq!(auto_mini_delay(None, 10), Duration::ZERO);
        assert_eq!(auto_mini_delay(Some(false), 10), Duration::ZERO);
        assert_eq!(auto_mini_delay(Some(true), 0), Duration::ZERO);
    }

    #[test]
    fn countdown_pauses_and_resumes() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut c = Countdown::new(secs(10));
        assert!(c.pending().unwrap().paused, "starts paused");
        c.resume(t0);
        c.pause(t0 + secs(4));
        assert_eq!(c.left, secs(6));
        assert_eq!(
            c.pending(),
            Some(Pending {
                ms: 10_000,
                elapsed_ms: 4_000,
                paused: true
            })
        );
        // Paused time doesn't count; a second resume doesn't restart it.
        c.resume(t0 + secs(20));
        c.resume(t0 + secs(21));
        c.pause(t0 + secs(22));
        assert_eq!(c.left, secs(4));
        // Pausing twice, or past the end, is harmless.
        c.pause(t0 + secs(30));
        c.resume(t0 + secs(30));
        c.pause(t0 + secs(99));
        assert_eq!(c.left, Duration::ZERO);
        assert_eq!(Countdown::new(Duration::ZERO).pending(), None);
    }
}
