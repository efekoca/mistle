//! Pausing a screen: its snow fades out as it falls, then stops, and the screen draws and commits
//! nothing until it resumes where it stopped. Reasons combine; a screen resumes once none is left.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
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
    NSNotification, NSNotificationCenter, NSNotificationName, NSObjectProtocol,
};
use objc2_quartz_core::CADisplayLink;

use crate::render::on_render_thread;
use crate::stats::{COUNTERS, event as log, since_start};
use crate::windows::{self, Rate};

/// Why a screen is paused; several can hold at once.
mod reason {
    pub const STARTING: u8 = 1;
    pub const USER: u8 = 1 << 1;
    pub const FULL_SCREEN: u8 = 1 << 2;
    pub const OVERVIEW: u8 = 1 << 3;
    pub const SYSTEM_SLEEP: u8 = 1 << 4;
    pub const DISPLAY_SLEEP: u8 = 1 << 5;
    pub const SESSION: u8 = 1 << 6;
    /// The user turned snow off on this screen.
    pub const OFF: u8 = 1 << 7;
    /// Reasons under which nothing needs the window list.
    pub const IDLE: u8 = USER | SYSTEM_SLEEP | DISPLAY_SLEEP | SESSION | OFF;
    /// Reasons whose end only the window list shows.
    pub const WATCHED: u8 = STARTING | OVERVIEW;
    /// Reasons under which nobody sees a fade: the snow stops at once.
    pub const AT_ONCE: u8 = SYSTEM_SLEEP | DISPLAY_SLEEP | SESSION;
    pub const NAMES: [&str; 8] = [
        "starting",
        "user",
        "full screen",
        "overview",
        "system sleep",
        "display sleep",
        "session inactive",
        "turned off",
    ];
}
use reason::*;

const FADE: f64 = 0.3;
/// Leaving full screen and closing an overview list transitional windows for a few hundred ms.
const SETTLE: Duration = Duration::from_millis(350);
/// How long after the window-list signals change to keep re-reading occlusion on every poll; the
/// sentinel's occlusion can settle after the full-screen window appears.
const RECHECK: Duration = Duration::from_secs(3);
/// How long the sentinel of a covered screen must stay visible to end a full-screen pause.
const HOLD: Duration = Duration::from_secs(15);

pub(crate) struct Screen {
    /// Names the display across replugging and launches.
    key: String,
    panel: Retained<NSPanel>,
    sentinel: Retained<NSPanel>,
    link: Retained<CADisplayLink>,
    /// The render thread's gate, closed once the overlay has faded out.
    paused: Arc<AtomicBool>,
    /// Whether the screen is paused or fading out to be.
    pausing: Cell<bool>,
    /// Bumped by every fade, so that a superseded fade's end does nothing.
    fade: Cell<u64>,
    reasons: Cell<u8>,
    /// `None` until the first poll.
    signals: Cell<Option<Signals>>,
    /// Since when the sentinel has been visible.
    visible_since: Cell<Option<Instant>>,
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
        link: Retained<CADisplayLink>,
        paused: Arc<AtomicBool>,
    ) -> Self {
        panel.setAlphaValue(0.0);
        panel.orderOut(None);
        link.setPaused(true);
        paused.store(true, Relaxed);
        Self {
            key,
            panel,
            sentinel,
            link,
            paused,
            pausing: Cell::new(true),
            fade: Cell::new(0),
            reasons: Cell::new(STARTING),
            signals: Cell::new(None),
            visible_since: Cell::new(None),
            generation: Cell::new(0),
            paused_at: Cell::new(since_start()),
        }
    }

    /// Fades the overlay out while the snow goes on falling, then stops it; `at_once` stops it
    /// now, even mid-fade.
    fn pause(&self, i: usize, at_once: bool) {
        if !self.pausing.replace(true) {
            self.paused_at.set(since_start());
        } else if !at_once {
            return;
        }
        let token = self.fade.get() + 1;
        self.fade.set(token);
        if at_once {
            self.stop(i);
            return;
        }
        fade(&self.panel, 0.0, move || {
            with(|screens| {
                if let Some(s) = screens.get(i)
                    && s.fade.get() == token
                {
                    s.stop(i);
                }
            })
        });
    }

    /// Closes the render gate: nothing is drawn or committed from now on.
    fn stop(&self, i: usize) {
        if self.paused.swap(true, Relaxed) {
            return;
        }
        let link = self.link.clone();
        on_render_thread(move || link.setPaused(true));
        crate::hit::stopped(&self.key);
        self.panel.orderOut(None);
        // Stopped at once, it must still fade in when it resumes.
        self.panel.setAlphaValue(0.0);
        log(format!(
            "screen {i} stopped · frames {}",
            COUNTERS.frames.load(Relaxed)
        ));
    }

    fn resume(&self, i: usize) {
        if !self.pausing.replace(false) {
            return;
        }
        self.fade.set(self.fade.get() + 1);
        if self.paused.swap(false, Relaxed) {
            self.panel.orderFrontRegardless();
            let link = self.link.clone();
            on_render_thread(move || link.setPaused(false));
        }
        fade(&self.panel, 1.0, || {});
        log(format!(
            "screen {i} resumed after {:.2} s · frames {} · whole run: ticks while paused {}, frames while paused {}",
            since_start() - self.paused_at.get(),
            COUNTERS.frames.load(Relaxed),
            COUNTERS.paused_ticks.load(Relaxed),
            COUNTERS.paused_frames.load(Relaxed)
        ));
    }

    /// Re-derives the reasons that come from the window list and the sentinel of screen `i`.
    fn evaluate(&self, i: usize) -> u8 {
        let visible = self
            .sentinel
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible);
        if !visible {
            self.visible_since.set(None);
        } else if self.visible_since.get().is_none() {
            self.visible_since.set(Some(Instant::now()));
            let when = DispatchTime::try_from(HOLD).expect("short delay");
            let _ = DispatchQueue::main().after(when, move || {
                with(|screens| {
                    if let Some(s) = screens.get(i) {
                        set(screens, i, s.evaluate(i))
                    }
                })
            });
        }
        let Some(signals) = self.signals.get() else {
            return self.reasons.get();
        };
        let mut reasons = self.reasons.get() & !(STARTING | FULL_SCREEN | OVERVIEW);
        if signals.overview {
            reasons |= OVERVIEW;
        }
        let was = self.reasons.get() & FULL_SCREEN != 0;
        let visible_for = self.visible_since.get().map(|t| t.elapsed());
        if full_screen(signals.covered, visible_for, was) {
            reasons |= FULL_SCREEN;
        }
        reasons
    }
}

type Observer = Retained<ProtocolObject<dyn NSObjectProtocol>>;

struct Controller {
    screens: Vec<Screen>,
    /// The screen arrangement `screens` were built for; signals read for another are stale.
    arrangement: u64,
    /// One per screen's sentinel.
    sentinels: Vec<Observer>,
    _observers: Vec<Observer>,
}

thread_local! {
    static CONTROLLER: RefCell<Option<Controller>> = const { RefCell::new(None) };
    /// The pauses that hold for every screen, such as the user's or sleep; kept apart from the
    /// screens so they outlive a moment without any.
    static EVERY: Cell<u8> = const { Cell::new(0) };
    /// Keys of the screens the user turned snow off on.
    static OFF_KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `OFF` if the user turned snow off on the screen with `key`.
fn off(key: &str) -> u8 {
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

fn watch_sentinels(screens: &[Screen]) -> Vec<Observer> {
    let default = NSNotificationCenter::defaultCenter();
    let watch = |(i, screen): (usize, &Screen)| {
        observe(
            &default,
            unsafe { NSWindowDidChangeOcclusionStateNotification },
            Some(&screen.sentinel),
            move || with(|screens| set(screens, i, screens[i].evaluate(i))),
        )
    };
    screens.iter().enumerate().map(watch).collect()
}

/// Takes over the screens' pausing, on the main thread.
/// `by_user` keeps the snow paused from the menu, as it was when the agent last ran; `off` are the
/// keys of the screens the user turned it off on.
pub(crate) fn install(screens: Vec<Screen>, by_user: bool, off: &[String]) {
    OFF_KEYS.with(|k| *k.borrow_mut() = off.to_vec());
    if by_user {
        EVERY.with(|e| e.set(USER));
    }
    let every = EVERY.with(Cell::get);
    for s in &screens {
        s.reasons.set(s.reasons.get() | every | self::off(&s.key));
    }
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let mut observers = vec![observe(
        &workspace,
        unsafe { NSWorkspaceActiveSpaceDidChangeNotification },
        None,
        || {
            windows::poll_now();
            with(|screens| (0..screens.len()).for_each(|i| set(screens, i, screens[i].evaluate(i))))
        },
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
            with(|screens| set_all(screens, reason, on))
        }));
    }
    let controller = Controller {
        sentinels: watch_sentinels(&screens),
        screens,
        arrangement: 0,
        _observers: observers,
    };
    CONTROLLER.with(|c| {
        if c.replace(Some(controller)).is_some() {
            panic!("pause controller installed twice");
        }
    });
}

/// Hands pausing over to `screens`, built for screen arrangement `arrangement`, and takes down the
/// overlays of old screens that were not kept. Pauses that hold for every screen, such as the
/// user's or sleep, carry over; new screens start paused, like at launch, until the first poll for
/// them, and kept ones go on as they were.
pub(crate) fn replace(arrangement: u64, screens: Vec<Slot<Screen>>) {
    let every = EVERY.with(Cell::get);
    let kept = screens
        .iter()
        .filter(|s| matches!(s, Slot::Kept(_)))
        .count();
    log(format!("screens replaced: {}, {kept} kept", screens.len()));
    // Swapped first: closing a panel may post notifications whose observers read the screens.
    let (old, old_sentinels) = CONTROLLER.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut().expect("pause controller installed");
        c.arrangement = arrangement;
        let (screens, old) = Slot::assemble(std::mem::take(&mut c.screens), screens);
        for s in &screens {
            s.reasons.set(s.reasons.get() | every | off(&s.key));
        }
        let sentinels = watch_sentinels(&screens);
        c.screens = screens;
        (old, std::mem::replace(&mut c.sentinels, sentinels))
    });
    let default = NSNotificationCenter::defaultCenter();
    for observer in old_sentinels {
        unsafe { default.removeObserver(observer.as_ref()) };
    }
    for s in old {
        s.paused.store(true, Relaxed);
        s.panel.close();
        s.sentinel.close();
    }
    with(settle);
}

/// The window poller's callback: forwards a poll's signals to the main thread when they changed, or
/// for a while after, when a covering window waits on the sentinel's occlusion.
pub(crate) fn report() -> impl FnMut(u64, Vec<Signals>) + Send {
    let mut last = None;
    let mut changed = Instant::now();
    move |arrangement, signals| {
        let now = Some((arrangement, signals.clone()));
        if last != now {
            last = now;
            changed = Instant::now();
        } else if !(signals.iter().any(|s| s.covered) && changed.elapsed() < RECHECK) {
            return;
        }
        DispatchQueue::main().exec_async(move || {
            CONTROLLER.with(|c| {
                let c = c.borrow();
                let Some(c) = c.as_ref().filter(|c| c.arrangement == arrangement) else {
                    return;
                };
                for (i, s) in signals.into_iter().enumerate().take(c.screens.len()) {
                    c.screens[i].signals.set(Some(s));
                    set(&c.screens, i, c.screens[i].evaluate(i));
                }
            })
        });
    }
}

/// Pauses or resumes every screen for the user.
pub(crate) fn set_by_user(paused: bool) {
    if (EVERY.with(Cell::get) & USER != 0) != paused {
        with(|screens| set_all(screens, USER, paused));
    }
}

/// Turns snow off on the screens with these keys, and on on the rest.
pub(crate) fn set_off(keys: &[String]) {
    OFF_KEYS.with(|k| *k.borrow_mut() = keys.to_vec());
    with(|screens| {
        for (i, s) in screens.iter().enumerate() {
            set(screens, i, s.reasons.get() & !OFF | off(&s.key));
        }
    });
}

fn set_all(screens: &[Screen], reason: u8, on: bool) {
    EVERY.with(|e| {
        e.set(if on {
            e.get() | reason
        } else {
            e.get() & !reason
        })
    });
    for (i, s) in screens.iter().enumerate() {
        let r = s.reasons.get();
        set(screens, i, if on { r | reason } else { r & !reason });
    }
}

fn set(screens: &[Screen], i: usize, reasons: u8) {
    let s = &screens[i];
    if s.reasons.replace(reasons) == reasons {
        return;
    }
    let generation = s.generation.get() + 1;
    s.generation.set(generation);
    // Frames so far: a pause's count must match the next resume's, give or take the frame in flight.
    log(format!(
        "screen {i} reasons: {} · signals {:?} · sentinel visible {} · frames {}",
        describe(reasons),
        s.signals.get(),
        s.sentinel
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible),
        COUNTERS.frames.load(Relaxed)
    ));
    if reasons != 0 {
        s.pause(i, reasons & AT_ONCE != 0);
    } else {
        let when = DispatchTime::try_from(SETTLE).expect("short delay");
        let _ = DispatchQueue::main().after(when, move || {
            with(|screens| {
                // The screens may have been replaced since.
                if let Some(s) = screens.get(i)
                    && s.generation.get() == generation
                    && s.reasons.get() == 0
                {
                    s.resume(i);
                }
            })
        });
    }
    settle(screens);
}

/// Polls and shows the menu's state as the screens' reasons call for.
fn settle(screens: &[Screen]) {
    let reasons = || screens.iter().map(|s| s.reasons.get());
    windows::set_rate(if reasons().all(|r| r & IDLE != 0) {
        Rate::Off
    } else if reasons().all(|r| r != 0 && r & WATCHED == 0) {
        // A full-screen Space ends with a Space change, which polls at once.
        Rate::Slow
    } else {
        Rate::Fast
    });
    crate::control::show_status(state(screens));
}

/// The menu's status line.
fn state(screens: &[Screen]) -> &'static str {
    if screens.iter().any(|s| s.reasons.get() == 0) {
        return "Snowing";
    }
    // Why the screens that are on are paused.
    let r = screens
        .iter()
        .map(|s| s.reasons.get())
        .find(|r| r & OFF == 0)
        .unwrap_or(OFF);
    if r == OFF {
        "Off on every screen"
    } else if r & USER != 0 {
        "Paused"
    } else if r & FULL_SCREEN != 0 {
        "Paused for full screen"
    } else if r & OVERVIEW != 0 {
        "Paused for Mission Control"
    } else if r & STARTING != 0 {
        "Starting"
    } else {
        "Paused"
    }
}

fn describe(reasons: u8) -> String {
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

fn fade(panel: &NSPanel, alpha: f64, done: impl Fn() + 'static) {
    let changes = RcBlock::new(|context: NonNull<NSAnimationContext>| {
        unsafe { context.as_ref() }.setDuration(FADE);
        panel.animator().setAlphaValue(alpha);
    });
    NSAnimationContext::runAnimationGroup_completionHandler(&changes, Some(&RcBlock::new(done)));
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
    fn a_full_screen_pause_outlasts_a_glimpse_of_the_desktop() {
        let s = |t| Some(Duration::from_secs(t));
        assert!(full_screen(true, None, false));
        // A zoomed window covers the screen, and the desktop shows above it.
        assert!(!full_screen(true, s(0), false));
        assert!(full_screen(true, s(9), true));
        assert!(!full_screen(true, Some(HOLD), true));
        assert!(!full_screen(false, None, true));
    }
}
