//! A screen stops immediately or after fading out. It draws and commits nothing until all
//! reasons have cleared and it resumes where it stopped.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, DispatchTime};
use effects_core::Settings;
use effects_core::panel::State;
use effects_core::screens::{Signals, Slot};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSPanel,
    NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
    NSWorkspaceSessionDidBecomeActiveNotification, NSWorkspaceSessionDidResignActiveNotification,
    NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSNotificationName,
    NSObjectProtocol, ns_string,
};
use objc2_quartz_core::CADisplayLink;

use crate::render::on_render_thread;
use crate::stats::{COUNTERS, event as log, since_start};
use crate::windows::{self, Polling, Rate, ScreenSignals};

/// Why a screen is paused; several can hold at once.
mod reason {
    pub const STARTING: u16 = 1;
    pub const USER: u16 = 1 << 1;
    pub const FULL_SCREEN: u16 = 1 << 2;
    pub const OVERVIEW: u16 = 1 << 3;
    pub const SYSTEM_SLEEP: u16 = 1 << 4;
    pub const DISPLAY_SLEEP: u16 = 1 << 5;
    pub const SESSION: u16 = 1 << 6;
    /// The user turned snow off on this screen.
    pub const OFF: u16 = 1 << 7;
    pub const GAME: u16 = 1 << 8;
    pub const THERMAL: u16 = 1 << 9;
    /// The compositor covered the foreground panel before the destination Space was known.
    pub const OCCLUDED: u16 = 1 << 10;
    pub const LOCKED: u16 = 1 << 11;
    pub const BREAK: u16 = 1 << 12;
    /// Reasons under which nothing needs the window list.
    pub const IDLE: u16 =
        USER | BREAK | SYSTEM_SLEEP | DISPLAY_SLEEP | SESSION | OFF | GAME | THERMAL | LOCKED;
    /// Reasons whose end only the window list shows.
    pub const WATCHED: u16 = STARTING | OVERVIEW;
    /// Snow must not follow a Space transition into a full-screen app.
    pub const AT_ONCE: u16 = FULL_SCREEN
        | SYSTEM_SLEEP
        | DISPLAY_SLEEP
        | SESSION
        | GAME
        | THERMAL
        | OCCLUDED
        | LOCKED
        | BREAK;
    pub const NAMES: [&str; 13] = [
        "starting",
        "user",
        "full screen",
        "overview",
        "system sleep",
        "display sleep",
        "session inactive",
        "turned off",
        "game",
        "thermal limit",
        "overlay occluded",
        "screen locked",
        "break",
    ];
}
use reason::*;

const FADE: f64 = 0.3;
const FAST_FADE: f64 = 0.15;
/// Leaving full screen and closing an overview list transitional windows for a few hundred ms.
const SETTLE: Duration = Duration::from_millis(350);
/// How long after the window-list signals change to keep re-reading occlusion on every poll; the
/// sentinel's occlusion can settle after the full-screen window appears.
const RECHECK: Duration = Duration::from_secs(3);
/// How long the sentinel of a covered screen must stay visible to end a full-screen pause.
const HOLD: Duration = Duration::from_secs(15);
/// How long to poll fast after a full-screen sentinel becomes visible, hoping for a return.
const RETURN_POLL: Duration = Duration::from_millis(1500);
/// How long a provisional early resume may run before Space-change confirmation arrives.
const PROVISIONAL_TIMEOUT: Duration = Duration::from_millis(1500);

/// Render-thread gates shared between `pause::Screen` and `render::ScreenRender`.
pub(crate) struct Gates {
    pub paused: Arc<AtomicBool>,
    pub pausing: Arc<AtomicBool>,
    pub enabled: Arc<AtomicBool>,
}

pub(crate) struct Screen {
    /// Names the display across replugging and launches.
    key: String,
    panel: Retained<NSPanel>,
    sentinel: Retained<NSPanel>,
    motion: crate::ambient::Motion,
    link: Retained<CADisplayLink>,
    /// The render thread's gate, closed when the overlay stops.
    paused: Arc<AtomicBool>,
    /// Whether the screen is paused or fading out to be.
    pausing: Arc<AtomicBool>,
    /// False only when the user turned snow off on this display.
    enabled: Arc<AtomicBool>,
    /// Keep the panel ordered during a swipe so a cancelled gesture can reveal it again.
    concealed: Cell<bool>,
    /// Bumped by every fade, so that a superseded fade's end does nothing.
    fade: Cell<u64>,
    reasons: Cell<u16>,
    /// `None` until the first poll after launch, a polling stop or a Space transition.
    signals: Cell<Option<Signals>>,
    /// Horizontal offset (pt) of the departing full-screen window from the latest poll, for logs.
    leaving_offset: Cell<Option<f64>>,
    /// When the latest `signals` were read from the window server.
    signals_read_at: Cell<Option<Instant>>,
    /// Poll queued by the latest Space change, until it delivers signals.
    space_poll: Cell<Option<Polling>>,
    /// True only while evaluating signals from `space_poll`.
    signals_after_space_change: Cell<bool>,
    /// Since when the sentinel has been visible.
    visible_since: Cell<Option<Instant>>,
    /// Deadline of the 40 ms poll burst started when a full-screen sentinel became visible.
    return_until: Cell<Option<Instant>>,
    /// Deadline of a provisional early resume awaiting Space-change confirmation.
    provisional: Cell<Option<Instant>>,
    /// Bumped on every change of reasons, so a resume scheduled before it is dropped.
    generation: Cell<u64>,
    paused_at: Cell<f64>,
}

impl Screen {
    /// Starts paused with the overlay hidden; the first poll decides whether to resume.
    pub fn new(
        key: String,
        panel: Retained<NSPanel>,
        sentinel: Retained<NSPanel>,
        motion: crate::ambient::Motion,
        link: Retained<CADisplayLink>,
        gates: Gates,
    ) -> Self {
        panel.setAlphaValue(0.0);
        panel.orderOut(None);
        link.setPaused(true);
        gates.paused.store(true, Relaxed);
        Self {
            key,
            panel,
            sentinel,
            motion,
            link,
            paused: gates.paused,
            pausing: gates.pausing,
            enabled: gates.enabled,
            concealed: Cell::new(false),
            fade: Cell::new(0),
            reasons: Cell::new(STARTING),
            signals: Cell::new(None),
            leaving_offset: Cell::new(None),
            signals_read_at: Cell::new(None),
            space_poll: Cell::new(None),
            signals_after_space_change: Cell::new(false),
            visible_since: Cell::new(None),
            return_until: Cell::new(None),
            provisional: Cell::new(None),
            generation: Cell::new(0),
            paused_at: Cell::new(since_start()),
        }
    }

    /// A kept screen can move to another slot. Its render gate, unlike its key, is unique.
    fn callback(
        &self,
        f: impl Fn(&[Screen], usize) + Send + 'static,
    ) -> impl Fn() + Send + 'static {
        let gate = self.paused.clone();
        move || {
            with(|screens| {
                if let Some(i) = screen_index(&gate, screens.iter().map(|s| &s.paused)) {
                    f(screens, i);
                }
            })
        }
    }

    /// Fades the overlay out while the snow goes on falling, then stops it; `at_once` stops it
    /// now, even mid-fade.
    fn pause(&self, i: usize, at_once: bool) {
        let at_once = at_once || self.concealed.get();
        if !self.pausing.swap(true, Relaxed) {
            self.paused_at.set(since_start());
            crate::hit::cancel_cat(Some(&self.key));
        } else if !at_once {
            return;
        }
        let token = self.fade.get() + 1;
        self.fade.set(token);
        if at_once {
            self.stop(i);
        } else {
            let done = self.callback(move |screens, i| {
                if screens[i].fade.get() == token {
                    screens[i].stop(i);
                }
            });
            set_alpha(&self.panel, 0.0, FADE, Some(&RcBlock::new(done)));
        }
        self.motion.hide();
    }

    /// Closes the render gate: nothing is drawn or committed from now on.
    fn stop(&self, i: usize) {
        let conceal = self.reasons.get() == OCCLUDED
            || (self.concealed.get() && self.reasons.get() == STARTING);
        let was_concealed = self.concealed.replace(conceal);
        if self.paused.swap(true, Relaxed) && (!was_concealed || conceal) {
            return;
        }
        let link = self.link.clone();
        let gate = self.paused.clone();
        on_render_thread(move || {
            link.setPaused(true);
            crate::render::stop_events(&gate, conceal);
        });
        if conceal {
            self.panel
                .contentView()
                .expect("overlay view")
                .setHidden(true);
        } else {
            // Interrupt a fade-in before ordering out so it cannot restore alpha.
            set_alpha(&self.panel, 0.0, 0.0, None);
            self.panel.orderOut(None);
            if was_concealed {
                self.panel
                    .contentView()
                    .expect("overlay view")
                    .setHidden(false);
            }
        }
        crate::hit::stopped(&self.key);
        log(format!(
            "screen {i} stopped · frames {}",
            COUNTERS.frames.load(Relaxed)
        ));
    }

    fn resume(&self, i: usize, fade: f64) {
        if !self.pausing.swap(false, Relaxed) {
            return;
        }
        self.fade.set(self.fade.get() + 1);
        if self.paused.swap(false, Relaxed) {
            if self.concealed.replace(false) {
                self.panel
                    .contentView()
                    .expect("overlay view")
                    .setHidden(false);
            } else {
                self.panel.orderFrontRegardless();
            }
            // Ordering the panel can synchronously deliver another occlusion change.
            if self.pausing.load(Relaxed) {
                return;
            }
            let link = self.link.clone();
            on_render_thread(move || link.setPaused(false));
        }
        set_alpha(&self.panel, 1.0, fade, None);
        crate::render::hesper::active(true);
        crate::control::event_changed();
        refresh_motion();
        log(format!(
            "screen {i} resumed after {:.2} s · frames {} · whole run: ticks while paused {}, frames while paused {}",
            since_start() - self.paused_at.get(),
            COUNTERS.frames.load(Relaxed),
            COUNTERS.paused_ticks.load(Relaxed),
            COUNTERS.paused_frames.load(Relaxed)
        ));
    }

    fn update_visibility(&self) {
        let visible = self
            .sentinel
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible);
        if !visible {
            self.visible_since.set(None);
            self.return_until.set(None);
        } else if self.visible_since.get().is_none() {
            let now = Instant::now();
            self.visible_since.set(Some(now));
            if self.reasons.get() == FULL_SCREEN {
                self.return_until.set(Some(now + RETURN_POLL));
            }
            let when = DispatchTime::try_from(HOLD).expect("short delay");
            let _ = DispatchQueue::main().after(when, self.callback(evaluate));
        }
    }

    fn active_return_until(&self, now: Instant) -> Option<Instant> {
        if self.reasons.get() != FULL_SCREEN || self.visible_since.get().is_none() {
            self.return_until.set(None);
            return None;
        }
        let until = self.return_until.get()?;
        if now < until {
            Some(until)
        } else {
            self.return_until.set(None);
            None
        }
    }
}

fn screen_index<'a>(
    gate: &Arc<AtomicBool>,
    mut gates: impl Iterator<Item = &'a Arc<AtomicBool>>,
) -> Option<usize> {
    gates.position(|g| Arc::ptr_eq(g, gate))
}

fn sync_return_watch(screens: &[Screen]) {
    let now = Instant::now();
    let until = screens
        .iter()
        .filter_map(|s| s.active_return_until(now))
        .max();
    windows::set_return_watch(until);
}

fn evaluate(screens: &[Screen], i: usize) {
    evaluate_inner(screens, i, false);
}

fn evaluate_inner(screens: &[Screen], i: usize, from_space_change: bool) {
    let visible = screens[i].visible_since.get().is_some();
    let before_return = screens[i].return_until.get();
    screens[i].update_visibility();
    set_inner(screens, i, screens[i].reasons.get(), from_space_change);
    if screens[i].return_until.get() != before_return {
        sync_return_watch(screens);
    }
    if visible != screens[i].visible_since.get().is_some() {
        refresh_motion();
    }
}

/// A maximised window can hide the wallpaper while foreground snow is still running.
pub(crate) fn refresh_motion() {
    let scene = crate::control::animated_wallpaper()
        .filter(|_| !crate::render::REDUCE_MOTION.load(Relaxed));
    let mut watching = false;
    with(|screens| {
        for s in screens {
            if let Some((library, settings)) = &scene
                && !s.pausing.load(Relaxed)
                && s.visible_since.get().is_some()
                && s.signals.get().is_some_and(|signals| !signals.covered)
                && settings.wallpaper_before.get(&s.key).is_some()
                && let Some(screen) = s.sentinel.screen()
                && crate::screen_key(&screen) == s.key
            {
                watching = true;
                s.motion
                    .update(&s.paused, &screen, library, settings.scene());
            } else {
                s.motion.hide();
            }
        }
    });
    // Manual wallpaper changes and HEIC time transitions have no public notification.
    thread_local! { static SCHEDULED: Cell<bool> = const { Cell::new(false) }; }
    if watching && !SCHEDULED.replace(true) {
        let when = DispatchTime::try_from(Duration::from_secs(3)).expect("short delay");
        let _ = DispatchQueue::main().after(when, || {
            SCHEDULED.set(false);
            refresh_motion();
        });
    }
}

fn overlay_reasons(reasons: u16, paused: bool, concealed: bool, visible: bool) -> u16 {
    if reasons & !OCCLUDED != 0 || (paused && !concealed) {
        return reasons;
    }
    if visible { 0 } else { OCCLUDED }
}

fn sentinel_changed(screens: &[Screen], i: usize) {
    let visible = screens[i]
        .sentinel
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    log(format!(
        "screen {i} sentinel occlusion · visible {visible} · desktop {}",
        screens[i].sentinel.isOnActiveSpace()
    ));
    evaluate(screens, i);
}

fn panel_changed(screens: &[Screen], i: usize) {
    let visible = screens[i]
        .panel
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    log(format!("screen {i} overlay occlusion · visible {visible}"));
    overlay_changed(screens, i);
}

fn overlay_changed(screens: &[Screen], i: usize) {
    let s = &screens[i];
    let visible = s
        .panel
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    let old = s.reasons.get();
    let next = overlay_reasons(old, s.paused.load(Relaxed), s.concealed.get(), visible);
    if next != old {
        // A cancelled swipe may never send an active-Space notification. Wait for
        // a new list before uncovering the view, even if the old list was clear.
        if visible {
            s.signals.set(None);
            s.signals_read_at.set(None);
            s.space_poll.set(None);
        }
        set(screens, i, next);
        windows::poll_space();
    }
}

fn space_changed() {
    with(|screens| {
        let mut invalidated = Vec::new();
        for (i, s) in screens.iter().enumerate() {
            s.space_poll.set(None);
            let was_provisional = s.provisional.get().is_some();
            let confirming = was_provisional && s.sentinel.isOnActiveSpace();
            // A workspace notification has no display ID. Invalidate a pending
            // return, but leave a running desktop on another display alone.
            if !confirming && s.pausing.load(Relaxed) && s.reasons.get() & (IDLE | OCCLUDED) == 0 {
                s.signals.set(None);
                s.signals_read_at.set(None);
                invalidated.push(i);
            }
            evaluate_inner(screens, i, true);
            if was_provisional
                && !confirming
                && s.reasons.get() & (IDLE | OCCLUDED) == 0
                && !invalidated.contains(&i)
            {
                s.signals.set(None);
                s.signals_read_at.set(None);
                invalidated.push(i);
            }
            overlay_changed(screens, i);
            log(format!(
                "screen {i} Space changed · desktop {} · reasons {} · frames {}",
                s.sentinel.isOnActiveSpace(),
                describe(s.reasons.get()),
                COUNTERS.frames.load(Relaxed)
            ));
        }
        let poll = windows::poll_space();
        for i in invalidated {
            screens[i].space_poll.set(Some(poll));
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provisional {
    Keep,
    Confirm,
    Rollback(&'static str),
}

/// Whether a screen paused solely for `FULL_SCREEN` can provisionally resume as the departing
/// full-screen Space settles off-screen.
fn can_early_resume(
    was: u16,
    signals: Option<Signals>,
    on_desktop: bool,
    sentinel_visible: bool,
    fresh_poll: bool,
) -> bool {
    was == FULL_SCREEN
        && !on_desktop
        && sentinel_visible
        && fresh_poll
        && signals.is_some_and(|s| s.leaving && !s.covered && !s.overview)
}

/// Whether a provisionally resumed screen stays running, confirms on desktop, or pauses at once.
fn provisional_decision(
    reasons: u16,
    signals: Option<Signals>,
    on_desktop: bool,
    sentinel_visible: bool,
    space_changed: bool,
    timed_out: bool,
) -> Provisional {
    if on_desktop {
        return Provisional::Confirm;
    }
    if reasons & OCCLUDED != 0 {
        return Provisional::Rollback("overlay occluded");
    }
    if reasons & !FULL_SCREEN != 0 {
        return Provisional::Rollback("another pause reason");
    }
    if space_changed {
        return Provisional::Rollback("Space change not on desktop");
    }
    if !sentinel_visible {
        return Provisional::Rollback("sentinel occluded");
    }
    if signals.is_some_and(|s| s.covered) {
        return Provisional::Rollback("screen covered again");
    }
    if signals.is_some_and(|s| s.overview) {
        return Provisional::Rollback("overview active");
    }
    if timed_out {
        return Provisional::Rollback("confirmation timed out");
    }
    Provisional::Keep
}

/// Fast-resumes when returning from a full-screen Space to an uncovered desktop confirmed by a
/// fresh post-Space-change poll; every other resume waits `SETTLE`.
fn resume_delay(
    was: u16,
    signals: Option<Signals>,
    now_on_desktop: bool,
    sentinel_visible: bool,
    signals_fresh_after_space_change: bool,
) -> Option<Duration> {
    let from_full_screen = was & FULL_SCREEN != 0 && was & !(FULL_SCREEN | STARTING) == 0;
    let clear = signals.is_some_and(|s| !s.covered && !s.overview);
    if from_full_screen
        && clear
        && now_on_desktop
        && sentinel_visible
        && signals_fresh_after_space_change
    {
        None
    } else {
        Some(SETTLE)
    }
}

/// Clearing the last idle reason cannot resume a screen until its first fresh poll.
fn window_reasons(
    was: u16,
    signals: Option<Signals>,
    visible_for: Option<Duration>,
    on_desktop: bool,
) -> u16 {
    // The window server can list neither app for over a second during a
    // full-screen to full-screen swipe. That is not a return to the desktop.
    if !on_desktop {
        return (was & !(STARTING | OCCLUDED | OVERVIEW)) | FULL_SCREEN;
    }
    let Some(signals) = signals else {
        return (was & !OCCLUDED) | STARTING;
    };
    let mut reasons = was & !(STARTING | FULL_SCREEN | OVERVIEW);
    if signals.overview {
        reasons |= OVERVIEW;
    }
    if full_screen(signals.covered, visible_for, was & FULL_SCREEN != 0) {
        reasons |= FULL_SCREEN;
    }
    // A confirmed pause takes the panel out of the window list, so its visibility
    // notification must no longer be required to resume.
    if reasons & !OCCLUDED != 0 {
        reasons &= !OCCLUDED;
    }
    reasons
}

type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

struct Controller {
    screens: Vec<Screen>,
    /// The screen arrangement `screens` were built for; signals read for another are stale.
    arrangement: u64,
    panels: Vec<Observer>,
    _observers: Vec<Observer>,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Controller>> = const { RefCell::new(None) };
    /// The pauses that hold for every screen, such as the user's or sleep; kept apart from the
    /// screens so they outlive a moment without any.
    static EVERY: Cell<u16> = const { Cell::new(0) };
    static POWER_SAVING: Cell<bool> = const { Cell::new(false) };
    /// Keys of the screens the user turned snow off on.
    static OFF_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Last per-screen pause reasons reported to `control`, so a single-screen change publishes
    /// even when another display keeps the global status on "Snowing".
    static LAST_REASONS: RefCell<Vec<(String, Option<&'static str>)>> = const { RefCell::new(Vec::new()) };
}

/// `OFF` if the user turned snow off on the screen with `key`.
fn off(key: &str) -> u16 {
    OFF_KEYS.with(|k| {
        if k.borrow().iter().any(|k| k == key) {
            OFF
        } else {
            0
        }
    })
}

/// A covered screen whose sentinel shows is not full screen: a zoomed window covers it. But once
/// paused for full screen it stays paused until the sentinel has shown for `HOLD`: while the user
/// worked in a full-screen app it showed for 3 to 9 s at a time, cause unknown.
fn full_screen(covered: bool, visible_for: Option<Duration>, was: bool) -> bool {
    covered && visible_for.is_none_or(|t| was && t < HOLD)
}

fn with(f: impl FnOnce(&[Screen])) {
    CONTROLLER.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            f(&c.screens)
        }
    })
}

/// A display can still be rendering during a fade, but accepting a new
/// event then would discard it as soon as the fade completes.
pub(crate) fn can_start_event(paused: &AtomicBool, pausing: &AtomicBool) -> bool {
    !pausing.load(Relaxed) && !paused.load(Relaxed)
}

/// The status may already say Snowing during the settling delay. Only offer a one-shot
/// action when a display can actually present it.
pub(crate) fn event_available() -> bool {
    event_available_on(None)
}

pub(crate) fn event_available_on(key: Option<&str>) -> bool {
    let mut available = false;
    with(|screens| {
        available = screens
            .iter()
            .any(|s| key.is_none_or(|key| key == s.key) && can_start_event(&s.paused, &s.pausing));
    });
    available
}

fn watch_panels(screens: &[Screen]) -> Vec<Observer> {
    let default = NSNotificationCenter::defaultCenter();
    let name = unsafe { NSWindowDidChangeOcclusionStateNotification };
    screens
        .iter()
        .flat_map(|s| {
            [
                observe(
                    &default,
                    name,
                    Some(&s.sentinel),
                    s.callback(sentinel_changed),
                ),
                observe(&default, name, Some(&s.panel), s.callback(panel_changed)),
            ]
        })
        .collect()
}

fn user_reasons(settings: &Settings) -> u16 {
    let mut reasons = if settings.paused { USER } else { 0 };
    if settings.effects_break.is_some() {
        reasons |= BREAK;
    }
    reasons
}

/// Takes over the screens' pausing, on the main thread.
pub(crate) fn install(screens: Vec<Screen>, settings: &Settings) {
    OFF_KEYS.with(|k| k.borrow_mut().clone_from(&settings.screens_off));
    let every = user_reasons(settings);
    EVERY.set(every);
    for s in &screens {
        let reasons = s.reasons.get() | every | self::off(&s.key);
        s.reasons.set(reasons);
        s.enabled.store(reasons & OFF == 0, Relaxed);
    }
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let mut observers = vec![observe(
        &workspace,
        unsafe { NSWorkspaceActiveSpaceDidChangeNotification },
        None,
        space_changed,
    )];
    let toggles = [
        (
            unsafe { NSWorkspaceWillSleepNotification },
            SYSTEM_SLEEP,
            true,
        ),
        (
            unsafe { NSWorkspaceDidWakeNotification },
            SYSTEM_SLEEP,
            false,
        ),
        (
            unsafe { NSWorkspaceScreensDidSleepNotification },
            DISPLAY_SLEEP,
            true,
        ),
        (
            unsafe { NSWorkspaceScreensDidWakeNotification },
            DISPLAY_SLEEP,
            false,
        ),
        (
            unsafe { NSWorkspaceSessionDidResignActiveNotification },
            SESSION,
            true,
        ),
        (
            unsafe { NSWorkspaceSessionDidBecomeActiveNotification },
            SESSION,
            false,
        ),
    ];
    for (name, reason, on) in toggles {
        observers.push(observe(&workspace, name, None, move || {
            if reason == SYSTEM_SLEEP && !on {
                crate::control::check_break();
            }
            with(|screens| set_all(screens, reason, on))
        }));
    }
    // Locking without sleeping or switching users need not deactivate the session.
    let distributed = NSDistributedNotificationCenter::defaultCenter();
    for (name, locked) in [
        (ns_string!("com.apple.screenIsLocked"), true),
        (ns_string!("com.apple.screenIsUnlocked"), false),
    ] {
        observers.push(observe(&distributed, name, None, move || {
            with(|screens| set_all(screens, LOCKED, locked))
        }));
    }
    let controller = Controller {
        panels: watch_panels(&screens),
        screens,
        arrangement: 0,
        _observers: observers,
    };
    CONTROLLER.with(|c| {
        if c.replace(Some(controller)).is_some() {
            panic!("pause controller installed twice");
        }
    });
    with(settle);
}

/// Hands pausing over to `screens`, built for screen arrangement `arrangement`, and takes down the
/// overlays of old screens that were not kept. Pauses that hold for every screen, such as the
/// user's or sleep, carry over; new screens start paused, like at launch, until the first poll for
/// them, and kept ones go on as they were.
pub(crate) fn replace(arrangement: u64, screens: Vec<Slot<Screen>>) {
    let every = EVERY.get();
    let kept = screens
        .iter()
        .filter(|s| matches!(s, Slot::Kept(_)))
        .count();
    log(format!("screens replaced: {}, {kept} kept", screens.len()));
    // Swapped first: closing a panel may post notifications whose observers read the screens.
    let (old, old_panels) = CONTROLLER.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut().expect("pause controller installed");
        c.arrangement = arrangement;
        let (screens, old) = Slot::assemble(std::mem::take(&mut c.screens), screens);
        for s in &screens {
            let reasons = s.reasons.get() | every | off(&s.key);
            s.reasons.set(reasons);
            s.enabled.store(reasons & OFF == 0, Relaxed);
        }
        let panels = watch_panels(&screens);
        c.screens = screens;
        (old, std::mem::replace(&mut c.panels, panels))
    });
    let default = NSNotificationCenter::defaultCenter();
    for observer in old_panels {
        unsafe { default.removeObserver(observer.as_ref()) };
    }
    for s in old {
        s.paused.store(true, Relaxed);
        s.motion.hide();
        crate::hit::stopped(&s.key);
        s.panel.close();
        s.sentinel.close();
    }
    with(settle);
}

/// Recheck sentinel occlusion for a while after a change. A restart counts even if the
/// signals stayed the same.
fn should_report() -> impl FnMut(u64, Polling, &[Signals]) -> bool {
    let mut last = None;
    let mut changed = Instant::now();
    move |arrangement, poll, signals| {
        if let Some((number, previous, ref old)) = last
            && number == arrangement
            && previous == poll
            && old == signals
        {
            return signals.iter().any(|s| s.covered || s.leaving) && changed.elapsed() < RECHECK;
        }
        last = Some((arrangement, poll, signals.to_vec()));
        changed = Instant::now();
        true
    }
}

pub(crate) fn report() -> impl FnMut(u64, Polling, Instant, Vec<ScreenSignals>) + Send {
    let mut forward = should_report();
    move |arrangement, poll, read_at, reports| {
        let signals: Vec<Signals> = reports.iter().map(|r| r.signals).collect();
        if !forward(arrangement, poll, &signals) {
            return;
        }
        DispatchQueue::main().exec_async(move || {
            CONTROLLER.with(|c| {
                let c = c.borrow();
                let Some(c) = c
                    .as_ref()
                    .filter(|c| c.arrangement == arrangement && poll == windows::polling())
                else {
                    return;
                };
                for (i, r) in reports.into_iter().enumerate().take(c.screens.len()) {
                    let screen = &c.screens[i];
                    let old = screen.signals.replace(Some(r.signals));
                    screen.leaving_offset.set(r.leaving_offset);
                    screen.signals_read_at.set(Some(read_at));
                    let fresh = screen.space_poll.take() == Some(poll);
                    screen.signals_after_space_change.set(fresh);
                    evaluate(&c.screens, i);
                    screen.signals_after_space_change.set(false);
                    if old.is_some_and(|old| old.covered != r.signals.covered) {
                        refresh_motion();
                    }
                }
            })
        });
    }
}

/// Pauses or resumes every screen for the user.
pub(crate) fn set_by_user(settings: &Settings) {
    with(|screens| replace_reasons(screens, USER | BREAK, user_reasons(settings)));
}

pub(crate) fn set_game(paused: bool) {
    with(|screens| set_all(screens, GAME, paused));
}

pub(crate) fn set_thermal(paused: bool) {
    with(|screens| set_all(screens, THERMAL, paused));
}

pub(crate) fn set_power_saving(saving: bool) {
    POWER_SAVING.set(saving);
    with(settle);
}

/// Turns snow off on the screens with these keys, and on on the rest.
pub(crate) fn set_off(keys: &[String]) {
    OFF_KEYS.with(|k| *k.borrow_mut() = keys.to_vec());
    with(|screens| {
        let mut turned_off = false;
        for (i, s) in screens.iter().enumerate() {
            let reason = off(&s.key);
            turned_off |= reason != 0 && s.reasons.get() & OFF == 0;
            set(screens, i, s.reasons.get() & !OFF | reason);
        }
        if turned_off {
            crate::render::prune_cat();
        }
    });
}

fn set_all(screens: &[Screen], reason: u16, on: bool) {
    replace_reasons(screens, reason, if on { reason } else { 0 });
}

fn replace_reasons(screens: &[Screen], mask: u16, reasons: u16) {
    let every = EVERY.get();
    if every & mask == reasons {
        return;
    }
    let update = |r: u16| r & !mask | reasons;
    EVERY.set(update(every));
    for (i, s) in screens.iter().enumerate() {
        set(screens, i, update(s.reasons.get()));
    }
}

fn set(screens: &[Screen], i: usize, reasons: u16) {
    set_inner(screens, i, reasons, false);
}

fn set_inner(screens: &[Screen], i: usize, reasons: u16, from_space_change: bool) {
    let s = &screens[i];
    let now = Instant::now();
    let visible_for = s
        .visible_since
        .get()
        .map(|t| now.saturating_duration_since(t));
    let on_desktop = s.sentinel.isOnActiveSpace();
    let sentinel_visible = s
        .sentinel
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    let signals = s.signals.get();

    let mut provisional_keep = false;
    if let Some(deadline) = s.provisional.get() {
        match provisional_decision(
            reasons,
            signals,
            on_desktop,
            sentinel_visible,
            from_space_change,
            now >= deadline,
        ) {
            Provisional::Confirm => s.provisional.set(None),
            Provisional::Keep => provisional_keep = true,
            Provisional::Rollback(why) => {
                s.provisional.set(None);
                log(format!(
                    "screen {i} provisional resume rolled back · {why} · signals {signals:?} · desktop {on_desktop} · sentinel visible {sentinel_visible}"
                ));
            }
        }
    }

    let fresh_return_poll = s
        .visible_since
        .get()
        .zip(s.signals_read_at.get())
        .is_some_and(|(vis, read)| read >= vis)
        && s.return_until.get().is_some_and(|until| now < until);
    let early = !provisional_keep
        && can_early_resume(
            reasons,
            signals,
            on_desktop,
            sentinel_visible,
            fresh_return_poll,
        );

    let reasons = if provisional_keep || early {
        0
    } else {
        window_reasons(reasons, signals, visible_for, on_desktop)
    };

    if early {
        s.provisional.set(Some(now + PROVISIONAL_TIMEOUT));
        s.return_until.set(None);
        let when = DispatchTime::try_from(PROVISIONAL_TIMEOUT).expect("short delay");
        let _ = DispatchQueue::main().after(when, s.callback(evaluate));
        let offset = s.leaving_offset.get().unwrap_or(0.0);
        let since_visible_ms = visible_for.map_or(0, |d| d.as_millis());
        log(format!(
            "screen {i} early resume · offset {offset:.0} pt · {since_visible_ms} ms since sentinel visible"
        ));
    }

    let was = s.reasons.replace(reasons);
    if was == reasons {
        return;
    }
    s.enabled.store(reasons & OFF == 0, Relaxed);
    let generation = s.generation.get() + 1;
    s.generation.set(generation);
    // Frames so far: a pause's count must match the next resume's, give or take the frame in flight.
    log(format!(
        "screen {i} reasons: {} · signals {signals:?} · desktop {on_desktop} · sentinel visible {sentinel_visible} · frames {}",
        describe(reasons),
        COUNTERS.frames.load(Relaxed)
    ));
    if reasons != 0 {
        s.pause(i, reasons & AT_ONCE != 0);
    } else {
        let delay = if early {
            None
        } else {
            resume_delay(
                was,
                signals,
                on_desktop,
                sentinel_visible,
                s.signals_after_space_change.get(),
            )
        };
        let fade = if delay.is_none() { FAST_FADE } else { FADE };
        let resume = s.callback(move |screens, i| {
            let s = &screens[i];
            if s.generation.get() != generation {
                return;
            }
            // AppKit can update Space membership after ordering the marker or
            // after a visibility notification. Check again before exposing any pixels.
            evaluate(screens, i);
            if s.concealed.get() {
                overlay_changed(screens, i);
            }
            if s.generation.get() == generation && s.reasons.get() == 0 {
                s.resume(i, fade);
            }
        });
        match delay {
            Some(delay) => {
                let when = DispatchTime::try_from(delay).expect("short delay");
                let _ = DispatchQueue::main().after(when, resume);
            }
            None => DispatchQueue::main().exec_async(resume),
        }
    }
    settle(screens);
}

/// Polls and shows the panel's state as the screens' reasons call for.
fn settle(screens: &[Screen]) {
    crate::render::hesper::active(
        screens
            .iter()
            .any(|s| can_start_event(&s.paused, &s.pausing)),
    );
    let reasons = || screens.iter().map(|s| s.reasons.get());
    windows::set_rate(if reasons().all(|r| r & IDLE != 0) {
        // Each screen must wait for a new list, including those enabled later in the same turn.
        for s in screens {
            s.signals.set(None);
            s.signals_read_at.set(None);
            s.space_poll.set(None);
            s.return_until.set(None);
        }
        Rate::Off
    } else if reasons().all(|r| r != 0 && r & WATCHED == 0) {
        // A full-screen Space ends with a Space change, which polls at once.
        Rate::Slow
    } else {
        Rate::Fast
    });
    sync_return_watch(screens);
    let per_screen: Vec<(String, Option<&'static str>)> = screens
        .iter()
        .map(|s| (s.key.clone(), screen_reason(s.reasons.get())))
        .collect();
    let reasons_changed = LAST_REASONS.with(|last| {
        let mut last = last.borrow_mut();
        if *last != per_screen {
            *last = per_screen;
            true
        } else {
            false
        }
    });
    crate::control::show_status(state(reasons()), reasons_changed);
}

/// Why one enabled screen shows no effects right now, reusing Home's reason strings.
fn screen_reason(reasons: u16) -> Option<&'static str> {
    if reasons == 0 || reasons & OFF != 0 {
        return None;
    }
    if reasons & USER != 0 {
        Some("Effects are paused on every display.")
    } else if reasons & BREAK != 0 {
        Some("Paused for a break.")
    } else if reasons & GAME != 0 {
        Some("Paused while a game is active.")
    } else if reasons & THERMAL != 0 {
        Some("Paused while this Mac cools down.")
    } else if reasons & FULL_SCREEN != 0 {
        Some("Paused while an app is in full screen.")
    } else if reasons & OVERVIEW != 0 {
        Some("Paused during Mission Control.")
    } else if reasons & (SYSTEM_SLEEP | DISPLAY_SLEEP | SESSION | LOCKED) != 0 {
        Some("Paused.")
    } else {
        None
    }
}

pub(crate) fn paused_reason(key: &str) -> Option<&'static str> {
    CONTROLLER.with(|c| {
        let c = c.borrow();
        let reasons = match c.as_ref() {
            Some(c) => c
                .screens
                .iter()
                .find(|s| s.key == key)
                .map_or(EVERY.get() | off(key), |s| s.reasons.get()),
            None => EVERY.get() | off(key),
        };
        screen_reason(reasons)
    })
}

/// The panel's status line.
fn state(screens: impl IntoIterator<Item = u16>) -> State {
    let mut r = 0;
    for reasons in screens {
        if reasons == 0 {
            return if POWER_SAVING.get() {
                State::PowerSaver
            } else {
                State::Snowing
            };
        }
        if reasons & OFF == 0 {
            r |= reasons;
        }
    }
    if r == 0 {
        State::Off
    } else if r & USER != 0 {
        State::Paused
    } else if r & BREAK != 0 {
        State::Break
    } else if r & GAME != 0 {
        State::Game
    } else if r & THERMAL != 0 {
        State::Thermal
    } else if r & FULL_SCREEN != 0 {
        State::FullScreen
    } else if r & OVERVIEW != 0 {
        State::Overview
    } else if r & STARTING != 0 {
        State::Starting
    } else {
        State::Paused
    }
}

fn describe(reasons: u16) -> String {
    let names: Vec<&str> = (0..NAMES.len())
        .filter(|b| reasons & (1 << b) != 0)
        .map(|b| NAMES[b])
        .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(" + ")
    }
}

fn set_alpha(panel: &NSPanel, alpha: f64, duration: f64, done: Option<&DynBlock<dyn Fn()>>) {
    let changes = RcBlock::new(|context: NonNull<NSAnimationContext>| {
        unsafe { context.as_ref() }.setDuration(duration);
        panel.animator().setAlphaValue(alpha);
    });
    NSAnimationContext::runAnimationGroup_completionHandler(&changes, done);
}

fn observe(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    object: Option<&AnyObject>,
    f: impl Fn() + 'static,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| f());
    unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), object, None, &block) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_break_stops_all_displays_and_its_end_preserves_other_reasons() {
        use effects_core::ipc::Command;

        let mut settings = Settings::default();
        settings
            .apply(&Command::StartBreak { minutes: 10 })
            .unwrap();
        assert_eq!(user_reasons(&settings), BREAK);
        assert_eq!(BREAK & IDLE, BREAK);
        assert_eq!(BREAK & AT_ONCE, BREAK);
        assert_eq!(state([BREAK, BREAK | OFF]).title(), "Paused for a break");
        assert_eq!(screen_reason(BREAK), Some("Paused for a break."));
        assert_eq!(screen_reason(BREAK | OFF), None);
        settings
            .apply(&Command::SetPaused { paused: true })
            .unwrap();
        assert_eq!(user_reasons(&settings), USER | BREAK);
        let system = GAME | LOCKED | THERMAL | SYSTEM_SLEEP;
        let before = EVERY.replace(system | user_reasons(&settings));
        settings.apply(&Command::EndBreak).unwrap();
        replace_reasons(&[], USER | BREAK, user_reasons(&settings));
        assert_eq!(EVERY.get(), system | USER);
        settings
            .apply(&Command::SetPaused { paused: false })
            .unwrap();
        replace_reasons(&[], USER | BREAK, user_reasons(&settings));
        assert_eq!(EVERY.replace(before), system);
        assert_eq!(
            window_reasons(FULL_SCREEN, None, None, true),
            FULL_SCREEN | STARTING
        );
    }

    #[test]
    fn delayed_callbacks_follow_kept_screens_and_ignore_replacements() {
        let gates: Vec<_> = (0..3).map(|_| Arc::new(AtomicBool::new(true))).collect();
        let kept = gates[0].clone();
        let removed = gates[1].clone();
        let slots = vec![
            Slot::Kept(2),
            Slot::New(Arc::new(AtomicBool::new(true))),
            Slot::Kept(0),
        ];
        let (current, _) = Slot::assemble(gates, slots);
        assert_eq!(screen_index(&kept, current.iter()), Some(2));
        assert_eq!(screen_index(&removed, current.iter()), None);
    }

    #[test]
    fn all_screens_wait_for_a_fresh_poll_before_resuming() {
        let waiting = [GAME, GAME | FULL_SCREEN, GAME | OFF]
            .map(|r| window_reasons(r & !GAME, None, None, true));
        assert_eq!(waiting, [STARTING, STARTING | FULL_SCREEN, STARTING | OFF]);
        let clear = Signals::default();
        let covered = Signals {
            covered: true,
            ..clear
        };
        assert_eq!(
            window_reasons(waiting[0], Some(covered), None, true),
            FULL_SCREEN
        );
        assert_eq!(window_reasons(waiting[1], Some(clear), None, true), 0);
        assert_eq!(window_reasons(waiting[2], Some(clear), None, true), OFF);
    }

    #[test]
    fn every_restart_reports_unchanged_signals_for_all_screens() {
        let mut forward = should_report();
        let mut poll = windows::polling();
        let signals = [Signals::default(); 2];
        assert!(forward(0, poll, &signals));
        assert!(!forward(0, poll, &signals));
        let delayed = poll;
        for _ in 0..2 {
            poll.change(Rate::Off);
            assert!(poll.change(Rate::Fast));
        }
        assert!(delayed != poll);
        assert!(forward(0, poll, &signals));
        assert!(!forward(0, poll, &signals));
        assert!(forward(1, poll, &signals));
    }

    #[test]
    fn games_and_thermal_limits_stop_polling_and_take_priority_over_full_screen() {
        assert_eq!(IDLE & (GAME | THERMAL), GAME | THERMAL);
        assert_eq!(describe(GAME | THERMAL), "game + thermal limit");
        assert_eq!(state([GAME | FULL_SCREEN]).title(), "Paused for game");
        assert_eq!(
            state([THERMAL | FULL_SCREEN]).title(),
            "Paused for thermal limit"
        );
        assert_eq!(state([GAME | THERMAL]).title(), "Paused for game");
        assert_eq!(state([USER | GAME]).title(), "Paused");
        assert_eq!(state([OFF | THERMAL]).title(), "Off on every screen");
        assert_eq!(
            state([OVERVIEW, FULL_SCREEN]).title(),
            "Paused for full screen"
        );
    }

    #[test]
    fn power_saving_is_shown_only_while_snowing() {
        assert_eq!(state([OFF, 0]).title(), "Snowing");
        set_power_saving(true);
        assert_eq!(state([FULL_SCREEN, 0]).title(), "Snowing (power saver)");
        assert_eq!(state([OFF, GAME]).title(), "Paused for game");
        set_power_saving(false);
        assert_eq!(state([0]).title(), "Snowing");
    }

    #[test]
    fn switching_between_two_full_screen_apps_never_reveals_snow() {
        let clear = Signals::default();
        let app = Signals {
            covered: true,
            ..clear
        };
        let mut reasons = FULL_SCREEN;
        // Two measured gaps in coverage lasted 720 ms and 1060 ms. Both
        // outlast SETTLE, so even one zero here would re-open the render gate.
        for (ms, signal) in [
            (0, clear),
            (370, clear),
            (720, app),
            (830, clear),
            (1200, clear),
            (1890, app),
        ] {
            reasons = window_reasons(reasons, Some(signal), None, false);
            assert_eq!(reasons, FULL_SCREEN, "at {ms} ms");
        }
        // Arrival on an actual desktop can still resume under a maximised window.
        assert_eq!(window_reasons(reasons, Some(clear), None, true), 0);
    }

    #[test]
    fn a_desktop_probe_beats_a_late_or_missing_overlay_notification() {
        for old in [0, OCCLUDED, STARTING, FULL_SCREEN] {
            let reason = window_reasons(old, Some(Signals::default()), Some(HOLD), false);
            assert_eq!(reason, FULL_SCREEN);
            assert_ne!(reason & AT_ONCE, 0);
        }
        assert_eq!(
            window_reasons(USER, Some(Signals::default()), None, false),
            USER | FULL_SCREEN
        );
        assert_eq!(window_reasons(0, Some(Signals::default()), None, true), 0);
    }

    #[test]
    fn a_space_swipe_hides_the_overlay_before_the_window_list_changes() {
        let desktop = Some(Signals::default());
        let hidden = overlay_reasons(0, false, false, false);
        assert_ne!(hidden & AT_ONCE, 0);
        assert_eq!(window_reasons(hidden, desktop, None, true), hidden);
        let covered = Some(Signals {
            covered: true,
            ..Signals::default()
        });
        assert_eq!(window_reasons(hidden, covered, None, true), FULL_SCREEN);
        assert_eq!(window_reasons(hidden | USER, desktop, None, true), USER);
        assert_eq!(overlay_reasons(FULL_SCREEN, true, false, true), FULL_SCREEN);
    }

    #[test]
    fn a_cancelled_swipe_can_resume_without_a_space_change() {
        let hidden = overlay_reasons(0, false, false, false);
        assert_ne!(hidden, 0);
        let settling = overlay_reasons(hidden, true, true, true);
        assert_eq!(settling, 0);
        // A second swipe during the settling delay must invalidate the queued return.
        assert_eq!(overlay_reasons(settling, true, true, false), hidden);
        // Our own orderOut must not create a new pause that waits for orderFront.
        assert_eq!(overlay_reasons(0, true, false, false), 0);
    }

    #[test]
    fn full_screen_stops_immediately_even_during_another_pause() {
        for reason in [0, USER, OFF, OVERVIEW] {
            let signals = Signals {
                covered: true,
                overview: reason == OVERVIEW,
                leaving: false,
            };
            let visible = window_reasons(reason, Some(signals), Some(Duration::ZERO), true);
            assert_eq!(visible, reason);
            assert_eq!(visible & AT_ONCE, 0);
            let hidden = window_reasons(visible, Some(signals), None, true);
            assert_eq!(hidden, reason | FULL_SCREEN);
            assert_eq!(hidden & AT_ONCE, FULL_SCREEN);
        }
    }

    #[test]
    fn a_full_screen_pause_outlasts_a_glimpse_of_the_desktop() {
        let s = |t| Some(Duration::from_secs(t));
        assert!(full_screen(true, None, false));
        // A zoomed window covers the screen, and the desktop shows above it.
        assert!(!full_screen(true, s(0), false));
        assert!(full_screen(true, s(9), true));
        assert!(!full_screen(true, Some(HOLD), true));
        assert!(!full_screen(false, None, true));
    }

    #[test]
    fn per_screen_paused_reason_matches_home_copy_and_excludes_off_screens() {
        assert_eq!(screen_reason(0), None);
        assert_eq!(screen_reason(STARTING), None);
        assert_eq!(screen_reason(OCCLUDED), None);
        for off_state in [
            OFF,
            OFF | USER,
            OFF | GAME,
            OFF | FULL_SCREEN,
            OFF | THERMAL,
        ] {
            assert_eq!(screen_reason(off_state), None);
        }
        assert_eq!(
            screen_reason(FULL_SCREEN),
            Some("Paused while an app is in full screen.")
        );
        assert_eq!(screen_reason(GAME), Some("Paused while a game is active."));
        assert_eq!(
            screen_reason(OVERVIEW),
            Some("Paused during Mission Control.")
        );
        assert_eq!(
            screen_reason(THERMAL),
            Some("Paused while this Mac cools down.")
        );
        assert_eq!(
            screen_reason(USER),
            Some("Effects are paused on every display.")
        );
        assert_eq!(
            screen_reason(USER | FULL_SCREEN),
            Some("Effects are paused on every display.")
        );
        assert_eq!(
            screen_reason(GAME | THERMAL | FULL_SCREEN),
            Some("Paused while a game is active.")
        );
        assert_eq!(
            screen_reason(THERMAL | FULL_SCREEN),
            Some("Paused while this Mac cools down.")
        );
        assert_eq!(
            screen_reason(FULL_SCREEN | OVERVIEW),
            Some("Paused while an app is in full screen.")
        );
        for idle in [SYSTEM_SLEEP, DISPLAY_SLEEP, SESSION, LOCKED] {
            assert_eq!(screen_reason(idle), Some("Paused."));
        }
    }

    #[test]
    fn returning_from_full_screen_to_a_confirmed_desktop_resumes_without_settling() {
        let clear = Some(Signals::default());
        for was in [FULL_SCREEN, FULL_SCREEN | STARTING] {
            assert_eq!(resume_delay(was, clear, true, true, true), None);
        }
        // Every individual safety guard must hold.
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, clear, false, true, true),
            Some(SETTLE)
        );
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, clear, true, false, true),
            Some(SETTLE)
        );
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, clear, true, true, false),
            Some(SETTLE)
        );
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, None, true, true, true),
            Some(SETTLE)
        );
        let covered = Some(Signals {
            covered: true,
            ..Signals::default()
        });
        let overview = Some(Signals {
            overview: true,
            ..Signals::default()
        });
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, covered, true, true, true),
            Some(SETTLE)
        );
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, overview, true, true, true),
            Some(SETTLE)
        );
    }

    #[test]
    fn non_full_screen_and_idle_returns_keep_the_settle_delay() {
        let clear = Some(Signals::default());
        // Start-up, Mission Control / Show Desktop, cancelled swipes, and already-clear states.
        for was in [
            0,
            STARTING,
            OVERVIEW,
            OVERVIEW | STARTING,
            FULL_SCREEN | OVERVIEW,
            OCCLUDED,
            OCCLUDED | STARTING,
            OCCLUDED | FULL_SCREEN,
        ] {
            assert_eq!(resume_delay(was, clear, true, true, true), Some(SETTLE));
        }
        // Cancelled swipe transitions OCCLUDED -> STARTING -> 0, so it always waits SETTLE.
        let hidden = overlay_reasons(0, false, false, false);
        let visible = overlay_reasons(hidden, true, true, true);
        let waiting = window_reasons(visible, None, Some(Duration::ZERO), true);
        assert_eq!(waiting, STARTING);
        assert_eq!(
            window_reasons(waiting, clear, Some(Duration::ZERO), true),
            0
        );
        assert_eq!(resume_delay(waiting, clear, true, true, true), Some(SETTLE));

        // Any IDLE reason prevents both clearing to 0 and taking the fast path.
        for idle in [
            USER,
            BREAK,
            SYSTEM_SLEEP,
            DISPLAY_SLEEP,
            SESSION,
            OFF,
            GAME,
            THERMAL,
            LOCKED,
        ] {
            assert_eq!(
                window_reasons(idle | FULL_SCREEN | STARTING, clear, Some(HOLD), true),
                idle
            );
            for was in [idle, idle | FULL_SCREEN, idle | FULL_SCREEN | STARTING] {
                assert_eq!(resume_delay(was, clear, true, true, true), Some(SETTLE));
            }
        }
    }

    #[test]
    fn zoomed_window_and_full_screen_to_full_screen_swipes_stay_guarded() {
        let clear = Some(Signals::default());
        let covered = Some(Signals {
            covered: true,
            ..Signals::default()
        });
        // Swiping between two full-screen apps never leaves FULL_SCREEN.
        assert_eq!(
            window_reasons(FULL_SCREEN | STARTING, clear, Some(HOLD), false),
            FULL_SCREEN
        );
        assert_eq!(
            resume_delay(FULL_SCREEN | STARTING, clear, false, true, true),
            Some(SETTLE)
        );
        // A zoomed window covering the desktop after HOLD clears reasons to 0, but still waits SETTLE.
        assert_eq!(
            window_reasons(FULL_SCREEN, covered, Some(Duration::from_secs(9)), true),
            FULL_SCREEN
        );
        assert_eq!(window_reasons(FULL_SCREEN, covered, Some(HOLD), true), 0);
        assert_eq!(
            resume_delay(FULL_SCREEN, covered, true, true, true),
            Some(SETTLE)
        );
    }

    #[test]
    fn early_resume_requires_full_screen_only_fresh_poll_visible_sentinel_and_leaving() {
        let leaving = Some(Signals {
            leaving: true,
            ..Signals::default()
        });
        assert!(can_early_resume(FULL_SCREEN, leaving, false, true, true));

        // Every individual guard must hold.
        assert!(!can_early_resume(FULL_SCREEN, leaving, true, true, true));
        assert!(!can_early_resume(FULL_SCREEN, leaving, false, false, true));
        assert!(!can_early_resume(FULL_SCREEN, leaving, false, true, false));
        assert!(!can_early_resume(FULL_SCREEN, None, false, true, true));
        assert!(!can_early_resume(
            FULL_SCREEN,
            Some(Signals::default()),
            false,
            true,
            true
        ));
        assert!(!can_early_resume(
            FULL_SCREEN,
            Some(Signals {
                covered: true,
                leaving: true,
                overview: false,
            }),
            false,
            true,
            true
        ));
        assert!(!can_early_resume(
            FULL_SCREEN,
            Some(Signals {
                covered: false,
                overview: true,
                leaving: true,
            }),
            false,
            true,
            true
        ));

        // Non-full-screen and IDLE combinations never resume early.
        for was in [
            0,
            STARTING,
            FULL_SCREEN | STARTING,
            OVERVIEW,
            FULL_SCREEN | OVERVIEW,
            OCCLUDED,
            OCCLUDED | FULL_SCREEN,
            USER | FULL_SCREEN,
            BREAK | FULL_SCREEN,
            SYSTEM_SLEEP | FULL_SCREEN,
            DISPLAY_SLEEP | FULL_SCREEN,
            SESSION | FULL_SCREEN,
            OFF | FULL_SCREEN,
            GAME | FULL_SCREEN,
            THERMAL | FULL_SCREEN,
            LOCKED | FULL_SCREEN,
        ] {
            assert!(
                !can_early_resume(was, leaving, false, true, true),
                "was = {was:#x}"
            );
        }
    }

    #[test]
    fn provisional_resume_confirms_on_desktop_and_rolls_back_on_cancel_or_wrong_space() {
        let leaving = Some(Signals {
            leaving: true,
            ..Signals::default()
        });
        let clear = Some(Signals::default());
        let covered = Some(Signals {
            covered: true,
            ..Signals::default()
        });
        let overview = Some(Signals {
            overview: true,
            ..Signals::default()
        });

        // Stays provisional while waiting for the Space-change notification, even if the
        // departing window drops from the list just before the notification arrives.
        assert_eq!(
            provisional_decision(0, leaving, false, true, false, false),
            Provisional::Keep
        );
        assert_eq!(
            provisional_decision(0, clear, false, true, false, false),
            Provisional::Keep
        );

        // Space change confirms desktop (or on_desktop flips early).
        assert_eq!(
            provisional_decision(0, clear, true, true, true, false),
            Provisional::Confirm
        );
        assert_eq!(
            provisional_decision(0, leaving, true, true, false, false),
            Provisional::Confirm
        );

        // Full-screen to full-screen Space change: rolls back at once.
        assert!(matches!(
            provisional_decision(0, clear, false, true, true, false),
            Provisional::Rollback(_)
        ));
        // Cancelled swipe: sentinel occluded or screen covered again.
        assert!(matches!(
            provisional_decision(0, leaving, false, false, false, false),
            Provisional::Rollback(_)
        ));
        assert!(matches!(
            provisional_decision(0, covered, false, true, false, false),
            Provisional::Rollback(_)
        ));
        // Overview, timeout, overlay occlusion, or any other pause reason.
        assert!(matches!(
            provisional_decision(0, overview, false, true, false, false),
            Provisional::Rollback(_)
        ));
        assert!(matches!(
            provisional_decision(0, leaving, false, true, false, true),
            Provisional::Rollback(_)
        ));
        assert!(matches!(
            provisional_decision(OCCLUDED, leaving, false, true, false, false),
            Provisional::Rollback(_)
        ));
        assert!(matches!(
            provisional_decision(USER, leaving, false, true, false, false),
            Provisional::Rollback(_)
        ));
    }

    #[test]
    fn repeated_leaving_polls_keep_forwarding_within_recheck_window() {
        let mut forward = should_report();
        let poll = windows::polling();
        let leaving = [Signals {
            leaving: true,
            ..Signals::default()
        }];
        assert!(forward(0, poll, &leaving));
        assert!(forward(0, poll, &leaving));
        let clear = [Signals::default()];
        assert!(forward(0, poll, &clear));
        assert!(!forward(0, poll, &clear));
    }
}
