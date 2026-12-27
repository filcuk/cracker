//! Widget window state and visibility, shared by the frontend and the tray.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Size};

use crate::settings::{AutoMode, OnTop, SettingsStore};

pub const WINDOW: &str = "main";
pub const ON_TOP_EVENT: &str = "always-on-top-changed";
pub const MINI_EVENT: &str = "mini-mode-changed";
/// Auto-minimise countdown: `{ ms, elapsedMs, paused }` when it starts,
/// pauses or resumes; `null` when it ends.
pub const AUTO_MINI_PENDING_EVENT: &str = "auto-mini-pending";
/// Quiet time after the last move before the position is saved.
/// Saved widget placement (`<app config dir>/widget.json`).
const PLACEMENT_FILE: &str = "widget.json";
/// Longest wait for a resize to land before moving anyway (`fit`).
const RESIZE_WAIT: Duration = Duration::from_millis(250);
/// Pause after a move before showing the widget again (`fit`).
const REPAINT_WAIT: Duration = Duration::from_millis(50);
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
    /// The pointer is over the widget (reported by the frontend); pauses the
    /// auto-minimise countdown.
    hovered: AtomicBool,
    /// The pending auto-minimise, running or paused.
    countdown: Mutex<CountdownSlot>,
    /// Content size (logical px) at the last fit, for keeping the anchor
    /// point in place on the next one.
    content: Mutex<Option<(f64, f64)>>,
    /// Positions this widget asked for (physical px), oldest first; see
    /// [`Trail`].
    trail: Mutex<Trail>,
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

/// The pending auto-minimise and its timer generation, behind one lock so
/// starting, pausing, cancelling and the timer firing can't interleave.
#[derive(Debug, Default)]
struct CountdownSlot {
    /// Bumped whenever the running timer is stopped (cancel, pause, a new
    /// countdown); a timer only acts if its generation is still current.
    generation: u64,
    current: Option<Countdown>,
}

impl CountdownSlot {
    /// Replace any countdown with a new, paused one.
    fn start(&mut self, delay: Duration) -> Option<Pending> {
        self.generation += 1;
        let c = Countdown::new(delay);
        self.current = Some(c);
        c.pending()
    }

    fn cancel(&mut self) {
        self.generation += 1;
        self.current = None;
    }

    /// Run the countdown from `now`: the timer's generation and how long to
    /// wait, and what to show. `None` if there's nothing to run.
    fn resume(&mut self, now: Instant) -> Option<(u64, Duration, Option<Pending>)> {
        let c = self.current.as_mut()?;
        self.generation += 1; // any older timer stops
        c.resume(now);
        Some((self.generation, c.left, c.pending()))
    }

    /// Stop the timer, keeping the time left; what to show.
    fn pause(&mut self, now: Instant) -> Option<Option<Pending>> {
        let c = self.current.as_mut()?;
        self.generation += 1;
        c.pause(now);
        Some(c.pending())
    }

    /// The timer of generation `id` ran out: true (and the countdown is
    /// done) if it's still the current one.
    fn fire(&mut self, id: u64) -> bool {
        if self.generation != id || self.current.is_none() {
            return false;
        }
        self.current = None;
        true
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
            hovered: AtomicBool::new(false),
            countdown: Mutex::new(CountdownSlot::default()),
            content: Mutex::new(None),
            trail: Mutex::new(Trail::default()),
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

/// User choice (widget pin and its menu, tray, settings): persisted via
/// settings, which apply it (`settings::apply_changes`).
pub fn set_keep_on_top(app: &AppHandle, mode: OnTop) {
    crate::settings::update(app, |s| s.keep_on_top = mode);
}

/// Put the window on top or not as `mode` says for the current sessions,
/// and refresh the tray (it shows the mode, which may change without the
/// window's state changing).
pub fn apply_keep_on_top(app: &AppHandle, mode: OnTop) {
    let on = mode.applies(sessions_busy(app));
    if on != app.state::<WidgetState>().always_on_top() {
        apply_always_on_top(app, on);
    } else {
        crate::tray::refresh(app);
    }
}

/// Apply "on top" to the window, remember it and tell all windows.
fn apply_always_on_top(app: &AppHandle, on: bool) {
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

/// How often the widget's real "on top" state is checked (Windows).
#[cfg(windows)]
const ON_TOP_CHECK: Duration = Duration::from_secs(5);

/// Windows sometimes drops the widget's topmost flag on its own (seen after
/// some hours with *Always*; no error, cause unknown). tao only calls
/// `SetWindowPos` when its remembered flag changes, so asking for "on top"
/// again does nothing, and `is_always_on_top` returns that remembered flag.
/// So check the real window style now and then, and re-apply by turning it
/// off and on. Elsewhere this is a no-op.
pub fn start_on_top_watch(app: &AppHandle) {
    #[cfg(windows)]
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(ON_TOP_CHECK).await;
                restore_on_top(&app);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = app;
}

/// Re-apply "on top" if it should be on and Windows has dropped it.
#[cfg(windows)]
fn restore_on_top(app: &AppHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, WS_EX_TOPMOST};

    let state = app.state::<WidgetState>();
    if !state.always_on_top() || !state.visible.load(Ordering::Relaxed) {
        return;
    }
    let Some(win) = app.get_webview_window(WINDOW) else {
        return;
    };
    let Ok(hwnd) = win.hwnd() else {
        return;
    };
    // SAFETY: a valid window handle owned by this process; reading its style has no side effects.
    let style = unsafe { GetWindowLongW(hwnd.0, GWL_EXSTYLE) } as u32;
    if style & WS_EX_TOPMOST != 0 {
        return;
    }
    log::info!("widget lost \"on top\"; applying it again");
    if let Err(e) = win
        .set_always_on_top(false)
        .and_then(|_| win.set_always_on_top(true))
    {
        log::warn!("failed to set always on top: {e}");
    }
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
/// via settings, which apply [`AutoMode::Mini`] right away and cancel any
/// countdown (`settings::update`).
pub fn set_auto_mode(app: &AppHandle, mode: AutoMode) {
    crate::settings::update(app, |s| s.auto_mode = mode);
}

/// Whether any session was working at the last snapshot (`None` before the
/// first one).
pub fn sessions_busy(app: &AppHandle) -> Option<bool> {
    *app.state::<WidgetState>().sessions.lock().unwrap()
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
    let settings = app.state::<SettingsStore>().get();
    if settings.keep_on_top == OnTop::Working {
        apply_keep_on_top(app, settings.keep_on_top);
    }
    cancel_pending(app);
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
    let pending = state.countdown.lock().unwrap().start(delay);
    if state.hovered.load(Ordering::Relaxed) {
        emit_pending(app, pending);
    } else {
        run_countdown(app);
    }
}

/// Start or resume the pending countdown; minimise when it runs out.
fn run_countdown(app: &AppHandle) {
    let state = app.state::<WidgetState>();
    let started = {
        let mut slot = state.countdown.lock().unwrap();
        // Checked under the lock: a hover that arrived meanwhile keeps it paused.
        if state.hovered.load(Ordering::Relaxed) {
            return;
        }
        slot.resume(Instant::now())
    };
    let Some((id, left, pending)) = started else {
        return;
    };
    emit_pending(app, pending);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(left).await;
        let state = app.state::<WidgetState>();
        if !state.countdown.lock().unwrap().fire(id) {
            return;
        }
        emit_pending(&app, None);
        // A session may have started as the timer ran out.
        let idle = *state.sessions.lock().unwrap() == Some(false);
        let settings = app.state::<SettingsStore>().get();
        if idle && settings.auto_mode == AutoMode::Mini && !settings.mini_mode {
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
        // Stops the running timer; `run_countdown` starts a new one.
        let paused = state.countdown.lock().unwrap().pause(Instant::now());
        if let Some(pending) = paused {
            emit_pending(app, pending);
        }
    } else {
        run_countdown(app);
    }
}

/// Cancels a pending auto-minimise (if any).
pub fn cancel_pending(app: &AppHandle) {
    app.state::<WidgetState>()
        .countdown
        .lock()
        .unwrap()
        .cancel();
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

/// Where the widget was: its own top-left (physical px, `inner_position`;
/// see [`fit`] for why not the outer one, which `tauri-plugin-window-state`
/// saved, so the widget crept up 32px per restart on Cinnamon) and its
/// content size (logical px), so the first fit after a launch keeps the anchor.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
struct Placement {
    x: i32,
    y: i32,
    width: f64,
    height: f64,
}

fn placement_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|d| d.join(PLACEMENT_FILE))
}

pub fn save_position(app: &AppHandle) {
    let (Some(win), Some(path)) = (app.get_webview_window(WINDOW), placement_path(app)) else {
        return;
    };
    let result = (|| -> tauri::Result<Placement> {
        let pos = win.inner_position()?;
        let content = *app.state::<WidgetState>().content.lock().unwrap();
        let (width, height) = match content {
            Some(c) => c,
            None => {
                let s = win.inner_size()?.to_logical::<f64>(win.scale_factor()?);
                (s.width, s.height)
            }
        };
        Ok(Placement {
            x: pos.x,
            y: pos.y,
            width,
            height,
        })
    })();
    match result {
        Ok(p) => {
            if let Err(e) = crate::settings::write_json(&path, &p) {
                log::warn!("failed to save widget position: {e}");
            }
        }
        Err(e) => log::warn!("failed to read widget position: {e}"),
    }
}

/// Put the widget where it was saved, if that's still on a monitor (else
/// the platform's placement stands). Call at startup, before the first fit.
pub fn restore_position(app: &AppHandle) {
    let (Some(win), Some(path)) = (app.get_webview_window(WINDOW), placement_path(app)) else {
        return;
    };
    let Some(p) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Placement>(&t).ok())
    else {
        return;
    };
    let monitors: Vec<_> = win
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let (pos, size) = (m.position(), m.size());
            (pos.x, pos.y, size.width, size.height)
        })
        .collect();
    if !on_a_monitor((p.x, p.y), &monitors) {
        return;
    }
    let before = win.inner_position().map(|p| (p.x, p.y));
    if let Err(e) = win.set_position(PhysicalPosition::new(p.x, p.y)) {
        log::warn!("failed to restore widget position: {e}");
        return;
    }
    let state = app.state::<WidgetState>();
    *state.content.lock().unwrap() = Some((p.width, p.height));
    // Until the move is reported, the first fit still reads the old spot.
    let mut trail = state.trail.lock().unwrap();
    if let Ok(before) = before {
        trail.current(before);
    }
    trail.push((p.x, p.y));
}

/// Whether the top-left point is on one of the monitors (x, y, w, h).
fn on_a_monitor(pos: (i32, i32), monitors: &[(i32, i32, u32, u32)]) -> bool {
    monitors.iter().any(|&(x, y, w, h)| {
        (x..x + w as i32).contains(&pos.0) && (y..y + h as i32).contains(&pos.1)
    })
}

/// A fit request from the widget, in logical px: the window size, and the
/// size of the content it shows. The window can be taller than the content
/// (room for the auto-minimise menu); the anchor follows the content, so the
/// menu hangs below it instead of shifting the widget.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    width: f64,
    height: f64,
    content_width: f64,
    content_height: f64,
}

/// Resize the widget to its content and pin it there (min = max, so the user
/// can't resize it; the window stays `resizable`, see DESIGN.md). Then move
/// it so the anchor from Settings stays put. Wayland ignores the move, so
/// there the widget keeps its top-left corner.
///
/// Positions are the window's own (`inner_position`): on Linux the outer one
/// comes from the window manager's frame extents, which on Cinnamon are 32px
/// off from where `set_position` puts a frameless window.
pub async fn fit(app: &AppHandle, fit: Fit) -> tauri::Result<()> {
    let Some(win) = app.get_webview_window(WINDOW) else {
        return Ok(());
    };
    let scale = win.scale_factor()?;
    let state = app.state::<WidgetState>();
    let next = (fit.content_width, fit.content_height);
    // First fit since launch: the window still has the size it was saved with.
    let prev = match state.content.lock().unwrap().replace(next) {
        Some(p) => p,
        None => {
            let s = win.inner_size()?.to_logical::<f64>(scale);
            (s.width, s.height)
        }
    };

    // Where to move, worked out before resizing: the window manager may
    // shift the window while it resizes (to keep it on screen).
    let anchor = app.state::<SettingsStore>().get().widget_anchor;
    let area = win.current_monitor()?.map(|m| {
        let a = m.work_area();
        (a.position.x, a.position.y, a.size.width, a.size.height)
    });
    let reported = win.inner_position()?;
    let target = {
        let mut trail = state.trail.lock().unwrap();
        let pos = trail.current((reported.x, reported.y));
        let scaled = |(w, h): (f64, f64)| (w * scale, h * scale);
        let target = anchored(pos, scaled(prev), scaled(next), anchor.factors(), area);
        if let Some(p) = target {
            trail.push(p);
        }
        target
    };

    // A move shows: the window manager draws the old content at the new size
    // and place until the webview repaints, and the page's fade-out doesn't
    // get painted in time to cover it. Hide the whole window meanwhile.
    if target.is_some() {
        set_opacity(&win, 0.0).await;
    }
    let result = resize_and_move(&win, fit, scale, target).await;
    if target.is_some() {
        // Even after an error: a widget left at opacity 0 would be invisible.
        set_opacity(&win, 1.0).await;
    }
    result
}

/// The resize (and move, to `target`) part of [`fit`].
async fn resize_and_move(
    win: &tauri::WebviewWindow,
    fit: Fit,
    scale: f64,
    target: Option<(i32, i32)>,
) -> tauri::Result<()> {
    let size = LogicalSize::new(fit.width.ceil(), fit.height.ceil());
    win.set_min_size(None::<Size>)?;
    win.set_max_size(None::<Size>)?;
    win.set_size(size)?;
    win.set_min_size(Some(size))?;
    win.set_max_size(Some(size))?;

    if let Some((x, y)) = target {
        // Move once the new size has landed: a move sent first is checked
        // against the old size, and the window manager pulls a shrinking
        // widget back from the screen edge.
        let want = size.to_physical::<u32>(scale);
        let deadline = Instant::now() + RESIZE_WAIT;
        while win.inner_size()? != want && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        win.set_position(PhysicalPosition::new(x, y))?;
        let deadline = Instant::now() + RESIZE_WAIT;
        while win.inner_position()? != PhysicalPosition::new(x, y) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // A few frames for the webview to paint at the new size.
        tokio::time::sleep(REPAINT_WAIT).await;
    }
    Ok(())
}

/// Window opacity, applied by the compositor (X11 `_NET_WM_WINDOW_OPACITY`;
/// no effect without one, or on Wayland). Returns once it's been set.
#[cfg(target_os = "linux")]
async fn set_opacity(win: &tauri::WebviewWindow, value: f64) {
    use gtk::prelude::WidgetExt;
    let (done, applied) = tokio::sync::oneshot::channel();
    let w = win.clone();
    let queued = win.run_on_main_thread(move || {
        if let Ok(g) = w.gtk_window() {
            g.set_opacity(value);
        }
        let _ = done.send(());
    });
    if queued.is_ok() {
        let _ = applied.await;
    }
}

/// Not needed elsewhere yet (see TODO.md).
#[cfg(not(target_os = "linux"))]
async fn set_opacity(_win: &tauri::WebviewWindow, _value: f64) {}

/// Where the widget really is, when the reported position may lag behind.
/// On Linux the position is a cache updated when the window manager confirms
/// a move, so a fit right after another (a mode switch resizes a few times)
/// would read the old one and lose that move: the widget drifted on every
/// switch. Moves are compared with a little slack, since positions are
/// rounded to logical px on the way.
#[derive(Debug, Default)]
struct Trail {
    /// The reported position before the first move, then each requested one.
    points: Vec<(i32, i32)>,
}

impl Trail {
    const SLACK: i32 = 2;
    const MAX: usize = 16;

    /// The position to work from: the last one requested, while `reported`
    /// is one of the trail's (a move not applied yet, or the last one
    /// applied); otherwise the widget was dragged, and `reported` starts over.
    fn current(&mut self, reported: (i32, i32)) -> (i32, i32) {
        let near = |p: &(i32, i32)| {
            (p.0 - reported.0).abs() <= Self::SLACK && (p.1 - reported.1).abs() <= Self::SLACK
        };
        match self.points.last() {
            Some(&last) if self.points.iter().any(near) => last,
            _ => {
                self.points = vec![reported];
                reported
            }
        }
    }

    fn push(&mut self, p: (i32, i32)) {
        if self.points.len() >= Self::MAX {
            self.points.remove(0);
        }
        self.points.push(p);
    }
}

/// New top-left for a window at `pos` whose content goes from `prev` to
/// `next` (physical px), so the point at `factors` (0 to 1 across the
/// content) stays put. Kept inside the monitor's work `area` (x, y, w, h)
/// as far as the content fits. `None` when it doesn't need to move.
fn anchored(
    pos: (i32, i32),
    prev: (f64, f64),
    next: (f64, f64),
    factors: (f64, f64),
    area: Option<(i32, i32, u32, u32)>,
) -> Option<(i32, i32)> {
    let shift = |p: i32, prev: f64, next: f64, f: f64| p + ((prev - next) * f).round() as i32;
    let mut x = shift(pos.0, prev.0, next.0, factors.0);
    let mut y = shift(pos.1, prev.1, next.1, factors.1);
    if (x, y) == pos {
        return None;
    }
    if let Some((ax, ay, aw, ah)) = area {
        // The far edge first, so content larger than the area keeps its
        // top-left corner on screen.
        let clamp = |v: i32, start: i32, len: u32, size: f64| {
            v.min(start + len as i32 - size.ceil() as i32).max(start)
        };
        x = clamp(x, ax, aw, next.0);
        y = clamp(y, ay, ah, next.1);
    }
    Some((x, y))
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
    fn placement_must_be_on_a_monitor() {
        let monitors = [(0, 0, 1920, 1080), (1920, 0, 2560, 1440)];
        assert!(on_a_monitor((100, 100), &monitors));
        assert!(on_a_monitor((3000, 1200), &monitors));
        assert!(!on_a_monitor((100, 1200), &monitors));
        assert!(!on_a_monitor((-5, 10), &monitors));
        assert!(!on_a_monitor((0, 0), &[]));
    }

    #[test]
    fn trail_bridges_a_lagging_position() {
        let mut t = Trail::default();
        assert_eq!(t.current((100, 100)), (100, 100));
        t.push((280, 260));
        // The move isn't reported yet: carry on from where it was sent.
        assert_eq!(t.current((100, 100)), (280, 260));
        t.push((100, 100));
        // A later report of the first move is stale too.
        assert_eq!(t.current((281, 259)), (100, 100));
        // Somewhere else entirely: dragged, start over from there.
        assert_eq!(t.current((500, 40)), (500, 40));
        assert_eq!(t.points, [(500, 40)]);
    }

    #[test]
    fn anchored_keeps_the_anchor_point() {
        let area = Some((0, 0, 1920, 1080));
        // Top-left: never moves.
        assert_eq!(
            anchored((100, 100), (300.0, 200.0), (120.0, 40.0), (0.0, 0.0), area),
            None
        );
        // Bottom-right: shrinking moves right and down by the difference.
        assert_eq!(
            anchored((100, 100), (300.0, 200.0), (120.0, 40.0), (1.0, 1.0), area),
            Some((280, 260))
        );
        // Centre: half the difference; growing moves back.
        assert_eq!(
            anchored((280, 260), (120.0, 40.0), (300.0, 200.0), (0.5, 0.5), area),
            Some((190, 180))
        );
        // Unchanged size: no move.
        assert_eq!(
            anchored((5, 5), (300.0, 200.0), (300.0, 200.0), (1.0, 1.0), area),
            None
        );
    }

    #[test]
    fn anchored_stays_on_screen() {
        let area = Some((0, 0, 1920, 1080));
        // Growing up from the top edge stops at the top.
        assert_eq!(
            anchored((10, 20), (300.0, 40.0), (300.0, 200.0), (0.0, 1.0), area),
            Some((10, 0))
        );
        // Growing left past the left edge stops at the edge.
        assert_eq!(
            anchored((50, 900), (120.0, 40.0), (300.0, 40.0), (1.0, 0.0), area),
            Some((0, 900))
        );
        // Taller than the area: the top stays on screen. Second monitor offset.
        assert_eq!(
            anchored(
                (2000, 100),
                (300.0, 40.0),
                (300.0, 1200.0),
                (0.0, 1.0),
                Some((1920, 0, 1920, 1080))
            ),
            Some((2000, 0))
        );
        // No monitor info: unclamped.
        assert_eq!(
            anchored((10, 20), (300.0, 40.0), (300.0, 200.0), (0.0, 1.0), None),
            Some((10, -140))
        );
    }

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

    #[test]
    fn countdown_slot_stops_stale_timers() {
        let t0 = Instant::now();
        let secs = Duration::from_secs;
        let mut slot = CountdownSlot::default();
        assert!(slot.resume(t0).is_none(), "nothing to run");
        assert!(slot.start(secs(10)).unwrap().paused);
        let (first, left, _) = slot.resume(t0).unwrap();
        assert_eq!(left, secs(10));
        // Hover: the running timer is stale; leaving starts a new one.
        slot.pause(t0 + secs(4)).unwrap();
        let (second, left, _) = slot.resume(t0 + secs(9)).unwrap();
        assert_eq!(left, secs(6));
        assert!(!slot.fire(first));
        assert!(slot.fire(second));
        assert!(!slot.fire(second), "fires once");
        // Cancelled: the timer does nothing.
        slot.start(secs(10));
        let (third, _, _) = slot.resume(t0).unwrap();
        slot.cancel();
        assert!(!slot.fire(third));
        assert!(slot.pause(t0).is_none());
    }
}
