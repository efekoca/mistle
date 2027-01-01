//! Frames of the app windows and the panels floating over them, from the window list, polled off the
//! main thread, and the window-list signals for pausing a screen. While the mouse button is down on
//! a window, only that window is followed, at display rate, since it may be dragged. Needs no
//! permission.

use std::ffi::c_void;
use std::ops::RangeInclusive;
use std::ptr::NonNull;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use crate::dock::Pace;
use crate::stats::COUNTERS;
use block2::RcBlock;
use effects_core::screens::{Area, Signals, Snapshot};
use effects_core::{Rect, Window};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSScreen};
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CFType, CGRect};
use objc2_core_graphics::{
    CGEvent, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo,
    CGWindowListCreate, CGWindowListCreateDescriptionFromArray, CGWindowListOption, kCGWindowAlpha,
    kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};

mod slide;
use slide::Slides;

pub(crate) type Windows = Arc<Mutex<WindowList>>;

#[derive(Default)]
pub(crate) struct WindowList {
    pub snapshot: Snapshot,
    last_success: Option<(Polling, Instant)>,
    idle: Option<Duration>,
    failed: bool,
}

// Quiet desktops get a full poll every 200 ms. Allow one missed interval.
pub(crate) const MAX_AGE: Duration = Duration::from_millis(500);

impl WindowList {
    /// `windows` are front to back, with the ids of the panels among them.
    fn record(&mut self, poll: Polling, at: Instant, windows: Option<(Vec<Window>, Vec<u32>)>) {
        self.failed = windows.is_none();
        if let Some((windows, panels)) = windows {
            self.snapshot.windows = windows;
            self.snapshot.panels = panels;
            self.last_success = Some((poll, at));
        }
    }

    pub(crate) fn cat_idle(
        &self,
        poll: Polling,
        now: Instant,
    ) -> Option<effects_core::cat::IdleSample> {
        Some(effects_core::cat::IdleSample {
            idle_ms: self.idle?.as_millis() as u64,
            stale: !self.fresh(poll, now),
        })
    }

    pub(crate) fn fresh(&self, current: Polling, now: Instant) -> bool {
        !self.failed
            && self.last_success.is_some_and(|(poll, at)| {
                poll == current && poll.rate == Rate::Fast && now.duration_since(at) <= MAX_AGE
            })
    }
}

/// Polls between rechecks that held windows still exist.
const RECHECK_POLLS: u32 = 20;
/// Windows held at most, newest kept; there are only 15 pile slots per screen.
const MAX_HELD: usize = 32;

/// Tracks which app windows that left the screen still exist. Asks the window server only when a
/// window leaves, and every `RECHECK_POLLS` polls for those it holds. Apps that hide windows
/// instead of closing them keep those held until the cap pushes them out.
#[derive(Default)]
struct Presence {
    seen: Vec<u32>,
    held: Vec<u32>,
    polls: u32,
}

impl Presence {
    fn update(&mut self, on_screen: &[u32], existing: impl Fn(&[u32]) -> Vec<u32>) -> &[u32] {
        let left: Vec<u32> = self
            .seen
            .iter()
            .copied()
            .filter(|id| !on_screen.contains(id))
            .collect();
        if !left.is_empty() {
            self.held.extend(existing(&left));
        }
        self.held.retain(|id| !on_screen.contains(id));
        let over = self.held.len().saturating_sub(MAX_HELD);
        self.held.drain(..over);
        self.polls += 1;
        if self.polls % RECHECK_POLLS == 0 && !self.held.is_empty() {
            self.held = existing(&self.held);
        }
        self.seen = on_screen.to_vec();
        &self.held
    }

    fn release(&mut self, id: u32) {
        self.held.retain(|&h| h != id);
    }
}

/// Windows that just left the screen while still open, asked about through Accessibility for a
/// while: a minimised window may say so only after it has gone.
#[derive(Default)]
struct Departures(Vec<Departed>);

struct Departed {
    id: u32,
    pid: i32,
    /// Where it was last seen, and last stood still: a minimising window leaves mid-animation.
    frames: [Rect; 2],
    left: Instant,
    /// The minimised frames in the app's last answer and its window count, for the log.
    answer: (Vec<Rect>, usize),
}

/// How long a departed window is asked about: longer than the minimise animation.
const ASK_FOR: Duration = Duration::from_secs(2);

impl Departures {
    fn add(&mut self, gone: impl Iterator<Item = (u32, i32, [Rect; 2])>, now: Instant) {
        self.0.extend(gone.map(|(id, pid, frames)| Departed {
            id,
            pid,
            frames,
            left: now,
            answer: (Vec::new(), 0),
        }));
    }

    /// Asks each app once about its departed windows still `held`; returns those found minimised.
    /// An app that does not answer is not asked again: a hung app costs one timeout, and its
    /// windows stay held.
    fn settle(
        &mut self,
        held: &[u32],
        now: Instant,
        current: impl Fn() -> bool,
        mut ask: impl FnMut(i32) -> Option<Vec<(bool, Rect)>>,
    ) -> Vec<u32> {
        self.0.retain(|d| {
            let asking = now.duration_since(d.left) < ASK_FOR;
            if !asking && held.contains(&d.id) {
                let (frames, count) = &d.answer;
                crate::stats::event(format!(
                    "window {} at {:?} not found minimised; its app's {count} windows, minimised at {frames:?}",
                    d.id, d.frames
                ));
            }
            asking && held.contains(&d.id)
        });
        let mut pids: Vec<i32> = self.0.iter().map(|d| d.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let mut found = Vec::new();
        for pid in pids {
            if !current() {
                break;
            }
            let Some(answer) = ask(pid) else {
                crate::stats::event(format!("app {pid} did not answer; its windows stay held"));
                self.0.retain(|d| d.pid != pid);
                continue;
            };
            // Leave pending departures for the new Space to check against its own list.
            if !current() {
                break;
            }
            let frames: Vec<Rect> = answer.iter().filter(|a| a.0).map(|a| a.1).collect();
            self.0.retain_mut(|d| {
                if d.pid != pid {
                    return true;
                }
                let near = |a: f64, b: f64| (a - b).abs() <= 2.0;
                let same = |f: &Rect, was: &Rect| {
                    near(f.x, was.x)
                        && near(f.y, was.y)
                        && near(f.width, was.width)
                        && near(f.height, was.height)
                };
                if frames
                    .iter()
                    .any(|f| d.frames.iter().any(|was| same(f, was)))
                {
                    crate::stats::event(format!(
                        "window {} minimised, found {} ms after it left the list",
                        d.id,
                        now.duration_since(d.left).as_millis()
                    ));
                    found.push(d.id);
                    return false;
                }
                d.answer = (frames.clone(), answer.len());
                true
            });
        }
        found
    }
}
/// How long a minimised window stays in the snapshot for each screen to spill its pile.
const MINIMISED_FOR: Duration = Duration::from_secs(2);

/// A screen from its frame and visible frame in AppKit's coordinates, which grow upward from
/// the bottom of the main screen, `main_height` tall.
pub(crate) fn area(frame: CGRect, visible: CGRect, main_height: f64) -> Area {
    let top = frame.origin.y + frame.size.height;
    Area {
        frame: Rect::new(
            frame.origin.x,
            main_height - top,
            frame.size.width,
            frame.size.height,
        ),
        menu_bar: top - (visible.origin.y + visible.size.height),
    }
}

/// Screen-local work area in top-left point coordinates for window perches.
/// Reserves the menu bar / camera housing at the top and any side Dock, while
/// keeping the bottom edge open so windows beside a centred bottom Dock still work.
pub(crate) fn perch_area(frame: CGRect, visible: CGRect, safe_top: f64) -> Rect {
    let width = frame.size.width.max(0.0);
    let height = frame.size.height.max(0.0);
    let left = (visible.origin.x - frame.origin.x).clamp(0.0, width);
    let right = (visible.origin.x + visible.size.width - frame.origin.x).clamp(left, width);
    let menu_bar = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
    let top = menu_bar.max(safe_top).clamp(0.0, height);
    Rect::new(left, top, right - left, height - top)
}

/// The menu bar's layer. A screenshot leaves a clear window there for a while, as big as the screen.
const MENU_BAR: i64 = 24;
/// Taller than any menu bar, in points.
const TALL: f64 = 100.0;
/// Layers above the app windows and below the overlay, which lies just above the Dock's, at 20.
const FLOATING: RangeInclusive<i64> = 1..=19;
/// The smallest panel worth hiding snow behind, in points.
const PANEL: (f64, f64) = (24.0, 16.0);
/// The share of a screen's width and height that only a see-through helper is expected to cover:
/// some leave out the menu bar and the Dock.
const HELPER: (f64, f64) = (0.9, 0.8);

struct Listed {
    window: Window,
    layer: i64,
    pid: i32,
    /// Its alpha is above zero.
    visible: bool,
    /// Whether it `floats` over the app windows, as seen when the whole list was read.
    panel: bool,
    /// Whether Stage Manager has set it aside.
    aside: bool,
}

impl Listed {
    fn app_window(&self) -> bool {
        self.layer == 0 && self.pid != std::process::id() as i32
    }

    fn overview_window(&self) -> bool {
        matches!(self.layer, 18 | 19) && self.pid != std::process::id() as i32
    }

    fn menu_bar(&self) -> bool {
        self.layer == MENU_BAR && self.window.frame.height < TALL
    }

    fn floating_layer(&self) -> bool {
        FLOATING.contains(&self.layer) && self.pid != std::process::id() as i32
    }

    /// A panel: it hides the snow behind it. The list doesn't say which windows are see-through.
    fn floats(&self, areas: &[Area]) -> bool {
        let f = self.window.frame;
        self.floating_layer()
            && self.visible
            && f.width >= PANEL.0
            && f.height >= PANEL.1
            && !areas.iter().any(|a| covers_most(a.frame, f))
            && !draws_overviews(self.pid)
    }

    /// Whether the snow has to know it. An invisible app window hides nothing, but one that is
    /// fading keeps its pile.
    fn matters(&self) -> bool {
        self.panel
            || self.app_window()
                && (self.visible || effects_render::catches_snow(&self.window.frame))
    }

    /// Whether it can own a pile.
    fn catches(&self) -> bool {
        self.app_window()
            && !self.panel
            && !self.aside
            && effects_render::catches_snow(&self.window.frame)
    }
}

fn covers_most(screen: Rect, r: Rect) -> bool {
    let width = (r.x + r.width).min(screen.x + screen.width) - r.x.max(screen.x);
    let height = (r.y + r.height).min(screen.y + screen.height) - r.y.max(screen.y);
    width >= HELPER.0 * screen.width && height >= HELPER.1 * screen.height
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rate {
    Off,
    /// While every screen waits on a signal that also comes as a notification.
    Slow,
    Fast,
}

/// Capture both fields before reading windows. A poll can outlive a whole pause while waiting on AX.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Polling {
    rate: Rate,
    epoch: u64,
}

impl Polling {
    /// Whether the new rate calls for waking the poller immediately.
    pub(crate) fn change(&mut self, rate: Rate) -> bool {
        let old = std::mem::replace(&mut self.rate, rate);
        if old == rate {
            return false;
        }
        self.epoch += 1;
        old == Rate::Off || rate == Rate::Fast
    }

    fn space_changed(&mut self) -> bool {
        self.epoch += 1;
        self.rate != Rate::Off
    }

    fn publish(self, current: &Mutex<Self>, shared: &Windows, write: impl FnOnce(&mut WindowList)) {
        // Never hold the main thread's polling lock while waiting for the renderer.
        let mut snapshot = shared.lock().unwrap();
        let current = current.lock().unwrap();
        if self == *current {
            write(&mut snapshot);
        }
    }
}

static POLLING: Mutex<Polling> = Mutex::new(Polling {
    rate: Rate::Fast,
    epoch: 0,
});

pub(crate) fn polling() -> Polling {
    *POLLING.lock().unwrap()
}

static THREAD: OnceLock<Thread> = OnceLock::new();
/// Set by `poll_now`: the next poll reads the full list.
static URGENT: AtomicBool = AtomicBool::new(false);
/// The screens, numbered by arrangement: signals carry the number of the arrangement they were
/// read for.
static AREAS: Mutex<(u64, Vec<Area>)> = Mutex::new((0, Vec::new()));
/// Where the left mouse button went down, in window list coordinates, while it is held.
static PRESSED: Mutex<Option<(f64, f64)>> = Mutex::new(None);
/// How often the window under a press is queried, and every how many of those the whole list is,
/// for the order a click changes.
const PRESS_INTERVAL: Duration = Duration::from_millis(16);
/// The poll interval otherwise, while some screen is running.
const INTERVAL: Duration = Duration::from_millis(100);
const FULL_EVERY: u32 = 6;
/// Unchanged frames after which a held press, such as a text selection, falls back to normal polls.
const SETTLED: u32 = 30;

/// Unchanged frames a released window is still followed for, so the poll sees where a throw stops;
/// and the most polls that takes, should the window keep changing.
const TAIL: u32 = 6;
const TAIL_MAX: u32 = 30;

/// Full reads of an unchanged list after which it is read in full only every other poll: the polls
/// between ask for the window numbers alone, at a fraction of the cost, and a change there reads the
/// full list at once. A window moved without a change of order is then seen up to 200 ms late.
const QUIET: u32 = 10;

/// Polling restarts and when a calm list may be checked by window number alone.
#[derive(Default)]
struct Cadence {
    previous: Option<Polling>,
    /// Full reads in a row that found the list unchanged.
    quiet: u32,
    /// The last poll asked for the numbers alone.
    checked: bool,
}

impl Cadence {
    /// A new epoch forces a full read even if the previous poll consumed the wakeup.
    fn begin(&mut self, poll: Polling, requested: bool) -> (bool, bool) {
        let fresh = self.previous.replace(poll) != Some(poll);
        (fresh, fresh || requested)
    }

    /// Whether this poll may ask for the window numbers alone; `busy` when something may be moving.
    fn numbers_only(&mut self, busy: bool) -> bool {
        self.checked = !busy && !self.checked && self.quiet >= QUIET;
        self.checked
    }

    /// Notes a full read, or something moving.
    fn saw(&mut self, changed: bool) {
        self.quiet = if changed { 0 } else { self.quiet + 1 };
    }
}

/// What to poll while the left button is held on a window, and just after.
#[derive(Default)]
struct Press {
    /// Where the button went down, while it is down.
    at: Option<(f64, f64)>,
    /// The front window there.
    target: Option<u32>,
    follows: u32,
    /// Polls since the window's frame last changed.
    still: u32,
    last: Option<Rect>,
}

impl Press {
    /// Even an urgent full poll must track the press for the following frame.
    fn target_for_poll(
        &mut self,
        at: Option<(f64, f64)>,
        list: &[Listed],
        urgent: bool,
    ) -> Option<u32> {
        self.next(at, list).filter(|_| !urgent)
    }

    /// The window to query alone this time; `None` means a full poll. `at` is the press, if any.
    fn next(&mut self, at: Option<(f64, f64)>, list: &[Listed]) -> Option<u32> {
        match at {
            Some(point) if self.at != at => {
                *self = Self {
                    at,
                    target: under(point, list),
                    ..Self::default()
                };
            }
            // Released: a full poll picks up the new order at once.
            None if self.at.take().is_some() => {
                self.follows = 0;
                return None;
            }
            _ => {}
        }
        let id = self.target.filter(|_| self.fast())?;
        self.follows += 1;
        (self.follows % FULL_EVERY != 0).then_some(id)
    }

    /// A later move must not restart a drag whose release has already settled.
    fn followed(&self) -> Option<u32> {
        self.target.filter(|_| self.at.is_some() || self.fast())
    }

    /// The window closed; the rest of the press polls normally.
    fn lost(&mut self) {
        self.target = None;
    }

    /// Notes the pressed window's frame from the latest poll.
    fn saw(&mut self, frame: Rect) {
        self.still = if self.last == Some(frame) {
            self.still + 1
        } else {
            0
        };
        self.last = Some(frame);
    }

    /// Faster than the normal rate while the window may be moving.
    fn fast(&self) -> bool {
        let moving = match self.at {
            Some(_) => self.still < SETTLED,
            None => self.still < TAIL && self.follows < TAIL_MAX,
        };
        self.target.is_some() && moving
    }
}

/// Watches the left mouse button over other apps' windows; mouse monitors need no permission. Keep
/// the monitor alive.
pub(crate) fn follow_presses(mtm: MainThreadMarker) -> Option<Retained<AnyObject>> {
    let block = RcBlock::new(move |event: NonNull<NSEvent>| {
        let down = unsafe { event.as_ref() }.r#type() == NSEventType::LeftMouseDown;
        let at = NSEvent::mouseLocation();
        // The main screen's height flips AppKit's coordinates to the window list's.
        let main_height = NSScreen::screens(mtm)
            .firstObject()
            .map_or(0.0, |s| s.frame().size.height);
        *PRESSED.lock().unwrap() = down.then_some((at.x, main_height - at.y));
        // A paused screen does not follow windows.
        if polling().rate == Rate::Fast {
            poll_now();
        }
    });
    NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
        NSEventMask::LeftMouseDown | NSEventMask::LeftMouseUp,
        &block,
    )
}

pub(crate) fn pressed() -> bool {
    PRESSED.lock().unwrap().is_some()
}

pub(crate) fn set_rate(rate: Rate) {
    if POLLING.lock().unwrap().change(rate) {
        poll_now();
    }
}

/// Identical signals on a different Space must pass the report filter again.
pub(crate) fn poll_space() -> Polling {
    let (wake, poll) = {
        let mut polling = POLLING.lock().unwrap();
        (polling.space_changed(), *polling)
    };
    if wake {
        poll_now();
    }
    poll
}

/// Until when a full-screen app may be sliding off a screen, polled every `RETURN_INTERVAL` as is a
/// Dock on the move.
static RETURN_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
const RETURN_INTERVAL: Duration = Duration::from_millis(40);

pub(crate) fn set_return_watch(until: Option<Instant>) {
    let old = std::mem::replace(&mut *RETURN_UNTIL.lock().unwrap(), until);
    if until.is_some() && until != old && polling().rate != Rate::Off {
        poll_now();
    }
}

fn return_watching() -> bool {
    let until = *RETURN_UNTIL.lock().unwrap();
    until.is_some_and(|until| Instant::now() < until)
}

/// Reads the full list without waiting out the interval.
pub(crate) fn poll_now() {
    URGENT.store(true, Relaxed);
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

/// Where the pointer is, in window list coordinates.
fn pointer() -> Option<(f64, f64)> {
    CGEvent::new(None).map(|event| {
        let at = CGEvent::location(Some(&event));
        (at.x, at.y)
    })
}

/// Makes `areas` the screens to poll for, as arrangement `number`.
pub(crate) fn set_areas(number: u64, areas: Vec<Area>) {
    *AREAS.lock().unwrap() = (number, areas);
    poll_space();
}

/// Polls the window list into `shared`, passing each poll's signals per screen to `report`, with
/// the number of the arrangement they were read for.
pub(crate) fn poll(
    shared: Windows,
    mut report: impl FnMut(u64, Polling, Vec<Signals>) + Send + 'static,
) {
    let thread = std::thread::spawn(move || {
        crate::stats::name_thread(c"windows");
        let mut presence = Presence::default();
        let mut list = Vec::new();
        let mut press = Press::default();
        let mut exact = crate::dock::Exact::default();
        let mut dock = crate::dock::Watch::default();
        let mut slides = Slides::default();
        let mut minimised: Vec<(u32, Instant)> = Vec::new();
        let mut last_ids: Vec<(u32, i32, Rect)> = Vec::new();
        let mut still: Vec<(u32, Rect)> = Vec::new();
        let mut cadence = Cadence::default();
        let mut departures = Departures::default();
        let mut next_visit_check = Instant::now();
        let mut idle = crate::render::hesper::Idle::default();
        loop {
            let mut pace = Pace::Rest;
            let poll = polling();
            if poll.rate == Rate::Off {
                slides.clear();
                std::thread::park();
                continue;
            }
            let fast = poll.rate == Rate::Fast;
            let returning = return_watching();
            let (fresh, urgent) = cadence.begin(poll, URGENT.swap(false, Relaxed));
            if fresh {
                press = Press::default();
                exact.stop();
                slides.clear();
            }
            let at = PRESSED.lock().unwrap().filter(|_| fast);
            // After a release, this full poll picks up the new order at once.
            if let Some(id) = press.target_for_poll(at, &list, urgent) {
                match follow(id, poll, &shared) {
                    Some(frame) => press.saw(frame),
                    None => press.lost(),
                }
                std::thread::park_timeout(PRESS_INTERVAL);
                continue;
            }
            if fast || !returning {
                dock.check();
            }
            let busy = !fast || returning || urgent || at.is_some() || press.fast();
            if cadence.numbers_only(busy) && same_order(&list) {
                COUNTERS.number_polls.fetch_add(1, Relaxed);
                std::thread::park_timeout(INTERVAL);
                continue;
            }
            COUNTERS.full_polls.fetch_add(1, Relaxed);
            let (number, areas) = AREAS.lock().unwrap().clone();
            let read_at = Instant::now();
            let read = list_windows(shown(), &areas);
            let current = || poll == polling();
            if !current() {
                continue;
            }
            let Some(read) = read else {
                poll.publish(&POLLING, &shared, |state| state.record(poll, read_at, None));
                crate::render::check_visit_path();
                cadence.saw(true);
                std::thread::park_timeout(if return_watching() {
                    RETURN_INTERVAL
                } else if fast {
                    INTERVAL
                } else {
                    Duration::from_millis(500)
                });
                continue;
            };
            let changed = !same_list(&list, &read);
            cadence.saw(changed);
            list = read;
            let followed = press
                .followed()
                .and_then(|id| list.iter().find(|w| w.window.id == id))
                .map(|w| w.window);
            if let Some(w) = followed {
                press.saw(w.frame);
            }
            let signals: Vec<Signals> = areas
                .iter()
                .enumerate()
                .map(|(i, area)| Signals {
                    leaving: slides.leaving(&areas, i, &list, read_at),
                    ..signals(area, &list)
                })
                .collect();
            let overview = signals.iter().any(|s| s.overview);
            // Pausing needs only the list, not the potentially slow AX replies.
            report(number, poll, signals);
            // Overviews list windows at thumbnail and off-screen positions: keep the real ones.
            if overview {
                poll.publish(&POLLING, &shared, |state| state.record(poll, read_at, None));
                crate::render::check_visit_path();
            } else if !fast && returning {
                // An early resume needs fresh windows, but presence and Accessibility queries
                // would hold up the polls watching for it.
                let windows = snow_windows(&list);
                poll.publish(&POLLING, &shared, |state| {
                    state.record(poll, read_at, Some(windows));
                });
            } else {
                let windows = snow_windows(&list);
                // Only windows that can own a pile are worth holding.
                let catching: Vec<(u32, i32, Rect)> = list
                    .iter()
                    .filter(|w| w.catches())
                    .map(|w| (w.window.id, w.pid, w.window.frame))
                    .collect();
                let ids: Vec<u32> = catching.iter().map(|w| w.0).collect();
                presence.update(&ids, existing);
                let ax = crate::ax::on();
                if ax {
                    let now = Instant::now();
                    let gone = last_ids.iter().filter(|w| !ids.contains(&w.0));
                    departures.add(
                        gone.map(|&(id, pid, frame)| {
                            let at = still.iter().find(|s| s.0 == id).map_or(frame, |s| s.1);
                            (id, pid, [frame, at])
                        }),
                        now,
                    );
                    for id in departures.settle(&presence.held, now, current, crate::ax::windows) {
                        presence.release(id);
                        minimised.push((id, now));
                    }
                    if fast && current() {
                        let changed = !ids.iter().copied().eq(last_ids.iter().map(|w| w.0));
                        pace = exact.follow(&areas, pointer(), changed, current);
                    }
                } else {
                    departures.0.clear();
                    exact.stop();
                    if fast {
                        let changed =
                            fresh || !ids.iter().copied().eq(last_ids.iter().map(|w| w.0));
                        pace = dock.refresh_bottom(changed);
                    }
                }
                if pace != Pace::Rest {
                    cadence.saw(true);
                }
                minimised.retain(|(_, t)| t.elapsed() < MINIMISED_FOR);
                still = catching
                    .iter()
                    .map(|&(id, _, frame)| {
                        let kept = last_ids.iter().any(|w| w.0 == id && w.2 == frame);
                        let was = still.iter().find(|s| s.0 == id).map(|s| s.1);
                        (id, if kept { frame } else { was.unwrap_or(frame) })
                    })
                    .collect();
                last_ids = catching;
                let held = presence.held.clone();
                let minimised = minimised.iter().map(|m| m.0).collect();
                let cat_idle = if fast && crate::control::cat_settings().0 {
                    idle.read(Instant::now())
                } else {
                    None
                };
                poll.publish(&POLLING, &shared, |state| {
                    state.record(poll, read_at, Some(windows));
                    state.idle = cat_idle;
                    let snapshot = &mut state.snapshot;
                    snapshot.held = held;
                    snapshot.minimised = minimised;
                    if let Some(w) = followed {
                        snapshot.note(w);
                    }
                });
                if changed || fresh {
                    crate::render::check_visit_path();
                }
                if fast && crate::render::covered_visit() {
                    crate::render::hesper::watch_return(idle.fresh(Instant::now()));
                }
                if fast && read_at >= next_visit_check && current() {
                    next_visit_check = read_at + Duration::from_secs(5);
                    if read_at.elapsed() <= MAX_AGE && !press.fast() && at.is_none() {
                        crate::render::hesper::poll(read_at, || idle.fresh(Instant::now()));
                    }
                }
            }
            std::thread::park_timeout(if press.fast() {
                PRESS_INTERVAL
            } else if return_watching() || pace == Pace::Moving {
                RETURN_INTERVAL
            } else if polling().rate == Rate::Slow {
                Duration::from_millis(500)
            } else {
                INTERVAL
            });
        }
    });
    THREAD.set(thread.thread().clone()).expect("one poller");
}

/// The windows the snow has to know, front to back, and the ids of the panels among them. A window
/// set aside is left out, like one on another Space, so its pile waits for it.
fn snow_windows(list: &[Listed]) -> (Vec<Window>, Vec<u32>) {
    let windows = list.iter().filter(|w| w.matters() && !w.aside);
    let windows = windows.map(|w| w.window);
    let panels = list.iter().filter(|w| w.panel).map(|w| w.window.id);
    (windows.collect(), panels.collect())
}

fn spans(area: &Area, r: Rect, top: f64) -> bool {
    let s = area.frame;
    r.x <= s.x
        && r.x + r.width >= s.x + s.width
        && r.y <= s.y + top
        && r.y + r.height >= s.y + s.height
}

fn signals(area: &Area, list: &[Listed]) -> Signals {
    let covered = list
        .iter()
        .any(|w| w.app_window() && spans(area, w.window.frame, area.menu_bar));
    let overview = list
        .iter()
        .any(|w| w.overview_window() && spans(area, w.window.frame, 0.0) && draws_overviews(w.pid));
    Signals {
        covered,
        overview,
        leaving: false,
    }
}

/// Mission Control is a WindowManager window at layer 19 over the screen, with its row of desktops at
/// 14 and 15, and Show Desktop one at 18. Before WindowManager drew them (macOS 14), both were the
/// Dock's, at layer 18.
fn draws_overviews(pid: i32) -> bool {
    matches!(process_name(pid).as_deref(), Some("WindowManager" | "Dock"))
}

/// The front app window or panel at `at`.
fn under(at: (f64, f64), list: &[Listed]) -> Option<u32> {
    let (x, y) = at;
    list.iter()
        .filter(|w| w.matters())
        .find(|w| {
            let f = w.window.frame;
            x >= f.x && x < f.x + f.width && y >= f.y && y < f.y + f.height
        })
        .map(|w| w.window.id)
}

/// Updates one window's frame in the snapshot with a query for it alone.
fn follow(id: u32, poll: Polling, shared: &Windows) -> Option<Rect> {
    let read = describe(&[id])?;
    let read = read
        .first()
        .filter(|w| w.app_window() || w.floating_layer())?
        .window;
    poll.publish(&POLLING, shared, |state| {
        let snapshot = &mut state.snapshot;
        if let Some(w) = snapshot.windows.iter_mut().find(|w| w.id == id) {
            *w = read;
        }
        snapshot.note(read);
    });
    crate::render::check_visit_path();
    Some(read.frame)
}

/// Seconds on the clock window readings are stamped with.
fn now() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

/// Those of `ids` that are still windows, on screen or not.
fn existing(ids: &[u32]) -> Vec<u32> {
    describe(ids).map_or_else(
        || ids.to_vec(),
        |list| list.iter().map(|w| w.window.id).collect(),
    )
}

/// The given windows, on screen or not; closed ones are left out.
fn describe(ids: &[u32]) -> Option<Vec<Listed>> {
    let mut values: Vec<*const c_void> =
        ids.iter().map(|&id| id as usize as *const c_void).collect();
    // The array holds raw CGWindowIDs, so it must not retain its values.
    let array = unsafe {
        CFArray::new(
            None,
            values.as_mut_ptr(),
            values.len() as isize,
            std::ptr::null(),
        )
    }?;
    let list = unsafe { CGWindowListCreateDescriptionFromArray(Some(&array)) }?;
    Some(parse_all(&list))
}

pub(crate) fn process_name(pid: i32) -> Option<String> {
    let mut name = [0u8; 64];
    let len = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    (len > 0).then(|| String::from_utf8_lossy(&name[..len as usize]).into_owned())
}

/// The other apps on the screen, front to back: those with windows there, then those with only
/// panels.
pub(crate) fn owners() -> [Vec<i32>; 2] {
    let areas = AREAS.lock().unwrap().1.clone();
    let mut owners = owners_in(&list_windows(shown(), &areas).unwrap_or_default());
    // Stage Manager's pictures of the windows it sets aside.
    owners[0].retain(|&pid| !draws_overviews(pid));
    owners
}

/// Whether a menu bar is on the screen.
pub(crate) fn menu_bar() -> bool {
    list_windows(shown(), &[]).is_none_or(|list| list.iter().any(Listed::menu_bar))
}

fn owners_in(list: &[Listed]) -> [Vec<i32>; 2] {
    let mut owners = [Vec::new(), Vec::new()];
    for (i, panels) in [false, true].into_iter().enumerate() {
        for w in list.iter().filter(|w| w.matters() && w.panel == panels) {
            if !owners.iter().flatten().any(|&pid| pid == w.pid) {
                owners[i].push(w.pid);
            }
        }
    }
    owners
}

fn shown() -> CGWindowListOption {
    CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements
}

#[cfg(test)]
fn on_screen() -> Vec<Listed> {
    list_windows(shown(), &[]).expect("on-screen windows")
}

/// Whether the windows on screen are still those of `list`, in its order.
fn same_order(list: &[Listed]) -> bool {
    CGWindowListCreate(shown(), 0).is_some_and(|ids| {
        (0..ids.count())
            .map(|i| unsafe { ids.value_at_index(i) } as usize as u32)
            .eq(list.iter().map(|w| w.window.id))
    })
}

/// Whether two lists agree on the windows the poller uses: app windows, panels and overviews. Other
/// layers, such as menu bar items that change width, would keep a still list from calming.
fn same_list(a: &[Listed], b: &[Listed]) -> bool {
    let used = |w: &&Listed| w.app_window() || w.panel || w.overview_window();
    let key = |w: &Listed| (w.window.id, w.layer, w.window.frame);
    a.iter()
        .filter(used)
        .map(key)
        .eq(b.iter().filter(used).map(key))
}

fn list_windows(option: CGWindowListOption, areas: &[Area]) -> Option<Vec<Listed>> {
    let mut list = parse_all(&*CGWindowListCopyWindowInfo(option, 0)?);
    for w in &mut list {
        w.panel = w.floats(areas);
    }
    set_aside(&mut list, |pid| {
        process_name(pid).as_deref() == Some("WindowManager")
    });
    Some(list)
}

/// Stage Manager shows a window it sets aside as a small tilted picture, WindowManager's, right in
/// front of the window and with the same frame. Snow would lie level in the air above it.
fn set_aside(list: &mut [Listed], draws_pictures: impl Fn(i32) -> bool) {
    for back in 1..list.len() {
        let [picture, window] = [&list[back - 1], &list[back]];
        if picture.app_window()
            && window.app_window()
            && picture.window.frame == window.window.frame
            && draws_pictures(picture.pid)
        {
            list[back - 1].panel = true;
            list[back].aside = true;
        }
    }
}

fn parse_all(list: &CFArray) -> Vec<Listed> {
    (0..list.count())
        .filter_map(|i| {
            let dict = unsafe { list.value_at_index(i) }.cast::<CFDictionary<CFString, CFType>>();
            parse(unsafe { &*dict })
        })
        .collect()
}

fn parse(dict: &CFDictionary<CFString, CFType>) -> Option<Listed> {
    let value = |key: &CFString| dict.get(key)?.downcast::<CFNumber>().ok();
    let number = |key: &CFString| value(key)?.as_i64();
    let bounds = dict
        .get(unsafe { kCGWindowBounds })?
        .downcast::<CFDictionary>()
        .ok()?;
    let mut r = CGRect::default();
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut r) }.then_some(())?;
    Some(Listed {
        window: Window {
            id: number(unsafe { kCGWindowNumber })? as u32,
            frame: Rect::new(r.origin.x, r.origin.y, r.size.width, r.size.height),
            seen: now(),
        },
        layer: number(unsafe { kCGWindowLayer })?,
        pid: number(unsafe { kCGWindowOwnerPID })? as i32,
        visible: value(unsafe { kCGWindowAlpha }).and_then(|a| a.as_f64()) != Some(0.0),
        panel: false,
        aside: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::screens::TRAIL;
    use objc2_core_foundation::{CGPoint, CGSize};

    #[test]
    fn a_calm_list_is_read_in_full_every_other_poll() {
        fn polls(cadence: &mut Cadence, n: usize, busy: bool) -> Vec<bool> {
            (0..n)
                .map(|_| {
                    let numbers = cadence.numbers_only(busy);
                    if !numbers {
                        cadence.saw(false);
                    }
                    numbers
                })
                .collect()
        }
        let quiet = QUIET as usize;
        let calm = |n| [vec![false; quiet], [true, false].repeat(n)].concat();
        let mut cadence = Cadence::default();
        assert_eq!(polls(&mut cadence, quiet + 4, false), calm(2));
        // A press, a trigger or a moving Dock: every poll reads in full, without starting over.
        assert_eq!(polls(&mut cadence, 3, true), [false; 3]);
        assert_eq!(polls(&mut cadence, 2, false), [true, false]);
        cadence.saw(true);
        assert_eq!(polls(&mut cadence, quiet + 2, false), calm(1));
    }

    #[test]
    fn only_app_windows_panels_and_overviews_count_as_a_change() {
        let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
        let moved = Rect { x: 10.0, ..frame };
        for (layer, counts) in [
            (0, true),
            (3, true),
            (19, true),
            (20, false),
            (24, false),
            (25, false),
        ] {
            let list = [listed(layer, frame)];
            assert!(same_list(&list, &[listed(layer, frame)]));
            assert_eq!(!same_list(&list, &[listed(layer, moved)]), counts);
            assert_eq!(!same_list(&list, &[]), counts, "layer {layer}");
        }
        // Too small to matter, such as a badge that keeps moving.
        let badge = |x| [listed(3, Rect::new(x, 0.0, 20.0, 20.0))];
        assert!(same_list(&badge(0.0), &badge(5.0)));
    }

    #[test]
    fn apps_with_windows_come_before_those_with_only_panels() {
        let at = |pid, panel| Listed {
            pid,
            panel,
            ..listed(if panel { 3 } else { 0 }, Rect::new(0.0, 0.0, 400.0, 300.0))
        };
        let list = [
            at(4, true),
            at(7, false),
            at(5, true),
            at(7, false),
            at(5, false),
            at(std::process::id() as i32, false),
        ];
        assert_eq!(owners_in(&list), [vec![7, 5], vec![4]]);
    }

    #[test]
    fn panels_float_between_the_app_windows_and_the_overlay() {
        let bar = Rect::new(300.0, 90.0, 320.0, 60.0);
        for (layers, float) in [
            (&[-1, 0][..], false),
            (&[1, 3, 8, 18, 19], true),
            (&[20, 21, 24, 25, 101], false),
        ] {
            for &layer in layers {
                assert_eq!(listed(layer, bar).panel, float, "layer {layer}");
            }
        }
        let panel = |change: fn(&mut Listed)| {
            let mut w = listed(3, bar);
            change(&mut w);
            w.floats(&[AREA])
        };
        assert!(panel(|_| ()));
        assert!(!panel(|w| w.visible = false));
        assert!(!panel(|w| w.pid = std::process::id() as i32));
        assert!(!panel(|w| w.window.frame.width = 23.0));
        assert!(!panel(|w| w.window.frame.height = 15.0));
    }

    #[test]
    fn a_floating_window_over_a_whole_screen_is_a_see_through_helper() {
        let [main, right, _] = three_screens();
        let floats = |x, y, width, height| {
            Listed {
                panel: false,
                ..listed(3, Rect::new(x, y, width, height))
            }
            .floats(&[main, right])
        };
        assert!(!floats(0.0, 0.0, 1512.0, 982.0));
        assert!(!floats(0.0, 0.0, 3432.0, 1080.0), "over both screens");
        // Between the menu bar and the Dock, below or beside.
        assert!(!floats(1512.0, 25.0, 1920.0, 955.0));
        assert!(!floats(80.0, 33.0, 1432.0, 949.0));
        // A drop-down terminal, a sidebar and a large picture in picture are not.
        assert!(floats(0.0, 33.0, 1512.0, 500.0));
        assert!(floats(0.0, 33.0, 400.0, 949.0));
        assert!(floats(1600.0, 100.0, 1280.0, 720.0));
    }

    #[test]
    fn the_snow_gets_the_app_windows_and_panels_in_the_lists_order() {
        let bar = Rect::new(300.0, 90.0, 320.0, 60.0);
        let window = Rect::new(200.0, 120.0, 600.0, 400.0);
        let list: Vec<Listed> = [
            (24, true, Rect::new(0.0, 0.0, 1512.0, 33.0)),
            (3, true, bar),
            (3, false, bar),
            (0, true, Rect::new(400.0, 200.0, 90.0, 24.0)),
            // An invisible strip, and a window that is fading in or out.
            (0, false, Rect::new(200.0, 120.0, 600.0, 32.0)),
            (0, false, window),
            (0, true, window),
        ]
        .into_iter()
        .zip(1..)
        .map(|((layer, visible, frame), id)| {
            let mut w = listed(layer, frame);
            (w.window.id, w.visible) = (id, visible);
            w.panel = w.floats(&[AREA]);
            w
        })
        .collect();
        let (windows, panels) = snow_windows(&list);
        let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
        assert_eq!((ids, panels), (vec![2, 4, 6, 7], vec![2]));
    }

    #[test]
    fn a_window_set_aside_waits_like_one_on_another_space_behind_its_picture() {
        const STAGE: i32 = 9;
        let full = Rect::new(220.0, 100.0, 900.0, 600.0);
        let small = Rect::new(16.0, 369.0, 146.0, 121.0);
        let icon = Rect::new(-6.0, 441.0, 64.0, 64.0);
        // The window in use, an icon with a picture and its window, and two windows of one size.
        let mut list: Vec<Listed> = [
            (2, full),
            (STAGE, icon),
            (STAGE, small),
            (5, small),
            (6, full),
            (7, full),
        ]
        .into_iter()
        .zip(1..)
        .map(|((pid, frame), id)| {
            let mut w = listed(0, frame);
            (w.window.id, w.pid) = (id, pid);
            w
        })
        .collect();
        set_aside(&mut list, |pid| pid == STAGE);
        let (windows, panels) = snow_windows(&list);
        let ids: Vec<u32> = windows.iter().map(|w| w.id).collect();
        assert_eq!((ids, panels), (vec![1, 2, 3, 5, 6], vec![3]));
        let catching = list.iter().filter(|w| w.catches());
        let catching: Vec<u32> = catching.map(|w| w.window.id).collect();
        assert_eq!(catching, [1, 5, 6]);
        // Its app is still on the screen.
        assert!(owners_in(&list)[0].contains(&5));
    }

    #[test]
    fn window_numbers_come_in_the_order_of_the_full_list() {
        // A window may open or move between the two queries: one agreeing try is enough.
        assert!((0..3).any(|_| same_order(&on_screen())));
        let mut reversed = on_screen();
        reversed.reverse();
        assert!(reversed.len() < 2 || !same_order(&reversed));
        assert!(on_screen().is_empty() || !same_order(&[]));
    }

    #[test]
    fn departed_windows_are_asked_about_once_per_app_until_found_minimised_or_given_up() {
        let t = Instant::now();
        let at = |x| Rect::new(x, 100.0, 400.0, 300.0);
        let mut departures = Departures::default();
        // 1 left mid-animation, away from where it stood.
        let gone = [
            (1, 10, [Rect::new(300.0, 400.0, 420.0, 200.0), at(0.0)]),
            (2, 10, [at(500.0); 2]),
            (3, 20, [at(0.0); 2]),
            (4, 30, [at(0.0); 2]),
            (5, 40, [at(0.0); 2]),
        ];
        departures.add(gone.into_iter(), t);
        let mut asked = Vec::new();
        let mut settle = |held: &[u32], after: f64, minimised: bool| {
            asked.clear();
            let now = t + Duration::from_secs_f64(after);
            let found = departures.settle(
                held,
                now,
                || true,
                |pid| {
                    asked.push(pid);
                    match pid {
                        10 => Some(vec![(minimised, at(0.0)), (false, at(500.0))]),
                        20 => Some(vec![(true, Rect { x: 1.5, ..at(0.0) })]),
                        _ => None,
                    }
                },
            );
            (found, asked.clone())
        };
        // 5 closed; 3 minimised already; 30 hung; 1 not minimised yet.
        assert_eq!(
            settle(&[1, 2, 3, 4], 0.0, false),
            (vec![3], vec![10, 20, 30])
        );
        // The flag comes up after the window left; the hung app is not asked again.
        assert_eq!(settle(&[1, 2, 4], 0.5, true), (vec![1], vec![10]));
        assert_eq!(settle(&[2, 4], 1.5, true), (vec![], vec![10]));
        // Hidden rather than minimised: given up after a while.
        assert_eq!(settle(&[2, 4], 2.5, true), (vec![], vec![]));
        assert!(departures.0.is_empty());
    }

    #[test]
    fn a_late_ax_reply_leaves_minimisation_for_the_next_poll() {
        let now = Instant::now();
        let mut departures = Departures::default();
        departures.add((1..=2).map(|id| (id, id as i32, [AREA.frame; 2])), now);
        let current = std::cell::Cell::new(true);
        let late = |pid| {
            assert_eq!(pid, 1);
            current.set(false);
            Some(vec![(true, AREA.frame)])
        };
        let found = departures.settle(&[1, 2], now, || current.get(), late);
        assert!(found.is_empty());
        let fresh = |_| Some(vec![(true, AREA.frame)]);
        assert_eq!(departures.settle(&[1], now, || true, fresh), [1]);
    }

    const AREA: Area = Area {
        frame: Rect::new(0.0, 0.0, 1512.0, 982.0),
        menu_bar: 33.0,
    };

    /// As the poller lists it with `AREA` as the only screen.
    fn listed(layer: i64, frame: Rect) -> Listed {
        let mut w = Listed {
            window: Window {
                id: 1,
                frame,
                seen: 0.0,
            },
            layer,
            pid: 1,
            visible: true,
            panel: false,
            aside: false,
        };
        w.panel = w.floats(&[AREA]);
        w
    }

    #[test]
    fn our_control_panel_never_owns_a_pile_or_covers_the_desktop() {
        for layer in [crate::menu::panel_level() as i64, 0, 3, 18, 19] {
            let panel = Listed {
                pid: std::process::id() as i32,
                ..listed(layer, AREA.frame)
            };
            let list = [panel];
            assert!(!list[0].app_window() && !list[0].floating_layer());
            assert!(same_list(&list, &[]));
            assert_eq!(under((100., 150.), &list), None);
            assert_eq!(signals(&AREA, &list), Signals::default());
        }
        assert!(signals(&AREA, &[listed(0, AREA.frame)]).covered);
    }

    #[test]
    fn a_screenshots_window_is_not_taken_for_the_menu_bar() {
        let bar = Rect::new(0.0, 0.0, AREA.frame.width, AREA.menu_bar);
        assert!(listed(MENU_BAR, bar).menu_bar());
        assert!(!listed(MENU_BAR, AREA.frame).menu_bar());
        assert!(!listed(0, bar).menu_bar());
    }

    #[test]
    fn a_press_finds_the_front_app_window_or_panel() {
        let window = |id, layer, x| {
            let mut w = listed(layer, Rect::new(x, 100.0, 400.0, 300.0));
            w.window.id = id;
            w
        };
        // Front to back: a menu and a palette over two overlapping app windows.
        let list = [
            window(4, 101, 0.0),
            window(1, 3, 200.0),
            window(2, 0, 100.0),
            window(3, 0, 0.0),
        ];
        assert_eq!(under((250.0, 200.0), &list), Some(1));
        assert_eq!(under((150.0, 200.0), &list), Some(2));
        assert_eq!(under((50.0, 200.0), &list), Some(3));
        assert_eq!(under((50.0, 50.0), &list), None);
    }

    fn app_window(id: u32, x: f64) -> Listed {
        let mut w = listed(0, Rect::new(x, 100.0, 400.0, 300.0));
        w.window.id = id;
        w
    }

    #[test]
    fn a_restart_during_a_drag_forces_a_full_poll_then_keeps_following() {
        let list = [app_window(2, 0.0)];
        let mut press = Press::default();
        let at = Some((50.0, 200.0));
        assert_eq!(press.target_for_poll(at, &list, true), None);
        assert!(press.fast());
        assert_eq!(press.target_for_poll(at, &list, false), Some(2));
        assert_eq!(press.target_for_poll(at, &list, true), None);
    }

    fn poll_at(rate: Rate) -> Polling {
        Polling { rate, epoch: 0 }
    }

    #[test]
    fn returning_to_fast_wakes_the_poller_even_if_it_missed_slow() {
        let mut poll = poll_at(Rate::Fast);
        let old = poll;
        assert!(!poll.change(Rate::Slow));
        assert!(poll.change(Rate::Fast));
        assert!(poll != old);
        let current = poll;
        assert!(!poll.change(Rate::Fast));
        assert!(poll == current);
    }

    #[test]
    fn a_space_change_forces_a_full_poll_at_the_same_rate() {
        for rate in [Rate::Fast, Rate::Slow] {
            let mut poll = poll_at(rate);
            let mut cadence = Cadence {
                previous: Some(poll),
                quiet: QUIET,
                ..Cadence::default()
            };
            assert!(poll.space_changed());
            assert!(poll.rate == rate);
            assert_eq!(poll.epoch, 1);
            let (fresh, urgent) = cadence.begin(poll, false);
            assert!(fresh && urgent);
            assert!(!cadence.numbers_only(urgent));
            assert_eq!(cadence.begin(poll, false), (false, false));
            assert!(cadence.numbers_only(false));
        }
    }

    #[test]
    fn a_space_change_during_a_press_reads_all_windows_then_resumes_tracking() {
        let mut poll = poll_at(Rate::Fast);
        let mut cadence = Cadence::default();
        cadence.begin(poll, false);
        let list = [app_window(2, 0.0)];
        let mut press = Press::default();
        let at = Some((50.0, 200.0));
        assert_eq!(press.target_for_poll(at, &list, false), Some(2));
        assert!(poll.space_changed());
        let (_, urgent) = cadence.begin(poll, false);
        assert_eq!(press.target_for_poll(at, &list, urgent), None);
        let (_, urgent) = cadence.begin(poll, false);
        assert_eq!(press.target_for_poll(at, &list, urgent), Some(2));
    }

    #[test]
    fn a_space_change_does_not_wake_an_idle_poller() {
        let mut poll = poll_at(Rate::Off);
        assert!(!poll.space_changed());
        assert!(poll.rate == Rate::Off);
        assert_eq!(poll.epoch, 1);
        assert!(poll.change(Rate::Fast));
    }

    #[test]
    fn a_read_that_outlives_its_space_cannot_overwrite_the_snapshot() {
        let old = poll_at(Rate::Fast);
        let current = Mutex::new(old);
        let shared = Windows::default();
        current.lock().unwrap().space_changed();
        let new = *current.lock().unwrap();
        let window = app_window(2, 50.0).window;
        new.publish(&current, &shared, |s| s.snapshot.windows.push(window));
        old.publish(&current, &shared, |s| {
            s.snapshot.windows.clear();
            s.snapshot.note(app_window(2, 0.0).window);
        });
        let snapshot = &shared.lock().unwrap().snapshot;
        assert_eq!(snapshot.windows, [window]);
        assert!(snapshot.trail.is_empty());
    }

    #[test]
    fn cat_idle_expires_with_the_poll_and_does_not_cross_spaces() {
        let now = Instant::now();
        let mut poll = poll_at(Rate::Fast);
        let mut state = WindowList::default();
        state.record(poll, now, Some(Default::default()));
        assert!(state.cat_idle(poll, now).is_none());
        state.idle = Some(Duration::from_secs(25));
        let sample = state.cat_idle(poll, now).unwrap();
        assert_eq!(sample.idle_ms, 25000);
        assert!(!sample.stale);
        assert!(
            state
                .cat_idle(poll, now + MAX_AGE + INTERVAL)
                .unwrap()
                .stale
        );
        poll.space_changed();
        assert!(state.cat_idle(poll, now).unwrap().stale);
    }

    #[test]
    fn failure_keeps_the_last_piles_but_only_a_recent_success_can_admit_a_visit() {
        let now = Instant::now();
        let mut poll = poll_at(Rate::Fast);
        let mut state = WindowList::default();
        assert!(!state.fresh(poll, now));
        let w = app_window(2, 50.).window;
        state.record(poll, now, Some((vec![w], vec![2])));
        assert!(state.fresh(poll, now));
        assert!(!state.fresh(poll, now + MAX_AGE + INTERVAL));
        state.record(poll, now + INTERVAL, None);
        assert_eq!(
            (&state.snapshot.windows[..], &state.snapshot.panels[..]),
            (&[w][..], &[2][..])
        );
        assert_eq!(state.last_success.unwrap().1, now);
        assert!(!state.fresh(poll, now + INTERVAL));
        state.record(poll, now + INTERVAL, Some(Default::default()));
        assert!(state.snapshot.windows.is_empty() && state.snapshot.panels.is_empty());
        assert!(state.fresh(poll, now + INTERVAL));
        poll.space_changed();
        assert!(!state.fresh(poll, now + INTERVAL));
    }

    #[test]
    fn a_press_follows_its_window_with_full_polls_between() {
        let list = [app_window(2, 0.0)];
        let mut press = Press::default();
        let polls: Vec<_> = (0..FULL_EVERY)
            .map(|_| press.next(Some((50.0, 200.0)), &list))
            .collect();
        assert_eq!(polls[..5], [Some(2); 5]);
        assert_eq!(polls[5], None);
        assert!(press.fast());
        press.lost();
        assert!(!press.fast());
        // Released, or pressed outside app windows: full polls at the normal rate.
        assert_eq!(press.next(None, &list), None);
        assert_eq!(press.next(Some((900.0, 200.0)), &list), None);
        assert!(!press.fast());
    }

    #[test]
    fn a_released_window_is_followed_until_it_stops() {
        let list = [app_window(2, 0.0)];
        let moved = Rect::new(10.0, 100.0, 400.0, 300.0);
        let mut press = Press::default();
        press.next(Some((50.0, 200.0)), &list);
        press.saw(list[0].window.frame);
        press.saw(moved);
        // Released while moving: a full poll, then the window alone until it has been still a while.
        assert_eq!(press.next(None, &list), None);
        assert_eq!(press.next(None, &list), Some(2));
        for _ in 0..TAIL {
            assert!(press.fast());
            press.saw(moved);
        }
        assert!(!press.fast());
        assert_eq!(press.followed(), None);
        assert_eq!(press.next(None, &list), None);
        // Nor does a window that keeps changing after the release keep the fast rate.
        press.next(Some((50.0, 200.0)), &list);
        press.next(None, &list);
        let polls = (0..100)
            .take_while(|&x| {
                press.saw(Rect::new(x as f64, 100.0, 400.0, 300.0));
                press.next(None, &list);
                press.fast()
            })
            .count();
        assert!(polls < TAIL_MAX as usize, "{polls}");
        // A click that moved nothing has no tail.
        press.next(Some((60.0, 200.0)), &list);
        for _ in 0..=TAIL {
            press.saw(moved);
        }
        press.next(None, &list);
        assert!(!press.fast());
    }

    #[test]
    fn a_new_press_looks_up_its_window_again() {
        let list = [app_window(2, 0.0), app_window(3, 500.0)];
        let mut press = Press::default();
        press.next(Some((50.0, 200.0)), &list);
        // The release went unseen.
        assert_eq!(press.next(Some((550.0, 200.0)), &list), Some(3));
    }

    #[test]
    fn a_still_pressed_window_falls_back_to_normal_polls_until_it_moves() {
        let list = [app_window(2, 0.0)];
        let mut press = Press::default();
        let at = Some((50.0, 200.0));
        for _ in 0..=SETTLED {
            press.next(at, &list);
            press.saw(list[0].window.frame);
        }
        assert_eq!(press.next(at, &list), None);
        assert!(!press.fast());
        assert_eq!(press.followed(), Some(2));
        press.saw(Rect::new(10.0, 100.0, 400.0, 300.0));
        assert!(press.fast());
        assert_eq!(press.next(at, &list), Some(2));
    }

    #[test]
    fn one_window_can_be_queried_alone() {
        let list = on_screen();
        let Some(w) = list.iter().find(|w| w.app_window()) else {
            return;
        };
        let alone = describe(&[w.window.id]).expect("description");
        assert_eq!(alone.len(), 1);
        assert_eq!(
            (alone[0].window.id, alone[0].window.frame),
            (w.window.id, w.window.frame)
        );
        assert!(alone[0].window.seen >= w.window.seen);
    }

    /// Read-only: queries a real window twice.
    #[test]
    fn followed_readings_are_kept_newest_last_up_to_a_limit() {
        let list = on_screen();
        let Some(w) = list.iter().find(|w| w.app_window()) else {
            return;
        };
        let shared = Windows::default();
        follow(w.window.id, polling(), &shared);
        follow(w.window.id, polling(), &shared);
        let seen: Vec<f64> = shared
            .lock()
            .unwrap()
            .snapshot
            .trail
            .iter()
            .map(|r| r.seen)
            .collect();
        assert!(seen.len() == 2 && seen[0] < seen[1], "{seen:?}");
        let mut snapshot = Snapshot::default();
        for _ in 0..TRAIL + 4 {
            snapshot.note(w.window);
        }
        assert_eq!(snapshot.trail.len(), TRAIL);
    }

    /// The main screen, one to its right that is taller, and one above it.
    fn three_screens() -> [Area; 3] {
        let rect = |x, y, w, h| CGRect::new(CGPoint::new(x, y), CGSize::new(w, h));
        let main = rect(0.0, 0.0, 1512.0, 982.0);
        [
            area(main, rect(0.0, 0.0, 1512.0, 949.0), 982.0),
            area(
                rect(1512.0, -98.0, 1920.0, 1080.0),
                rect(1512.0, -98.0, 1920.0, 1055.0),
                982.0,
            ),
            area(
                rect(0.0, 982.0, 1920.0, 1080.0),
                rect(0.0, 982.0, 1920.0, 1080.0),
                982.0,
            ),
        ]
    }

    #[test]
    fn screens_are_placed_in_window_list_coordinates() {
        let areas = three_screens();
        assert_eq!(areas[0], AREA);
        assert_eq!(
            (areas[1].frame, areas[1].menu_bar),
            (Rect::new(1512.0, 0.0, 1920.0, 1080.0), 25.0)
        );
        assert_eq!(
            (areas[2].frame, areas[2].menu_bar),
            (Rect::new(0.0, -1080.0, 1920.0, 1080.0), 0.0),
            "above the main screen, without a menu bar"
        );
    }

    #[test]
    fn each_screen_gets_the_windows_on_it_and_holds_the_rest() {
        let [main, right, above] = three_screens();
        let at = |id, x, y| Window {
            id,
            frame: Rect::new(x, y, 400.0, 300.0),
            seen: 0.0,
        };
        let snapshot = Snapshot {
            // On the main screen, across into the right one, flush with the right one's left
            // edge, and on the screen above.
            windows: vec![
                at(1, 100.0, 100.0),
                at(2, 1300.0, 100.0),
                at(3, 1512.0, 500.0),
                at(4, 200.0, -600.0),
            ],
            held: vec![9],
            ..Snapshot::default()
        };
        let on = |area: Area| {
            let (windows, held) = snapshot.on(&area.frame);
            let here: Vec<_> = windows
                .iter()
                .map(|w| (w.id, w.frame.x, w.frame.y))
                .collect();
            (here, held)
        };
        assert_eq!(
            on(main),
            (vec![(1, 100.0, 100.0), (2, 1300.0, 100.0)], vec![9, 3, 4])
        );
        assert_eq!(
            on(right),
            (vec![(2, -212.0, 100.0), (3, 0.0, 500.0)], vec![9, 1, 4])
        );
        assert_eq!(on(above), (vec![(4, 200.0, 480.0)], vec![9, 1, 2, 3]));
    }

    #[test]
    fn a_full_screen_window_covers_only_its_screen() {
        let [main, right, _] = three_screens();
        let full = [listed(0, Rect::new(1512.0, 25.0, 1920.0, 1055.0))];
        assert!(signals(&right, &full).covered);
        assert!(!signals(&main, &full).covered);
    }

    #[test]
    fn full_screen_covers_but_maximised_does_not() {
        let full = listed(0, Rect::new(0.0, 33.0, 1512.0, 949.0));
        let maximised = listed(0, Rect::new(0.0, 33.0, 1512.0, 867.0));
        assert!(signals(&AREA, &[full]).covered);
        assert!(!signals(&AREA, &[maximised]).covered);
    }

    #[test]
    fn windows_that_leave_are_held_until_they_close() {
        let mut presence = Presence::default();
        let alive = |ids: &[u32]| ids.iter().copied().filter(|&id| id != 3).collect();
        presence.update(&[1, 2, 3], alive);
        // 2 was minimised and 3 closed.
        assert_eq!(presence.update(&[1], alive), [2]);
        assert_eq!(presence.update(&[1, 2], alive), [] as [u32; 0]);
        presence.update(&[1], alive);
        // Closed while held: dropped at the next recheck.
        let gone = |ids: &[u32]| ids.iter().copied().filter(|&id| id != 2).collect();
        for _ in 0..RECHECK_POLLS {
            presence.update(&[1], gone);
        }
        assert_eq!(presence.held, [] as [u32; 0]);
    }

    #[test]
    fn held_windows_are_capped_newest_first() {
        let mut presence = Presence::default();
        let alive = |ids: &[u32]| ids.to_vec();
        let all: Vec<u32> = (0..MAX_HELD as u32 + 5).collect();
        presence.update(&all, alive);
        let held = presence.update(&[], alive).to_vec();
        assert_eq!(held.len(), MAX_HELD);
        assert_eq!(held[0], 5);
    }

    #[test]
    fn closed_windows_do_not_exist() {
        let list = on_screen();
        let real: Vec<u32> = list.iter().map(|w| w.window.id).take(3).collect();
        assert_eq!(existing(&real), real, "on-screen windows exist");
        assert!(existing(&[u32::MAX - 7]).is_empty());
    }

    /// Read-only: asks about the app windows the window server knows but does not show, such as
    /// those on other Spaces or minimised.
    #[test]
    fn off_screen_windows_exist() {
        let shown: Vec<u32> = on_screen().iter().map(|w| w.window.id).collect();
        let mut off: Vec<u32> = list_windows(CGWindowListOption::OptionAll, &[])
            .expect("all windows")
            .iter()
            .filter(|w| w.app_window() && !shown.contains(&w.window.id))
            .map(|w| w.window.id)
            .collect();
        let mut found = existing(&off);
        off.sort();
        found.sort();
        println!(
            "{} off-screen app windows, {} found",
            off.len(),
            found.len()
        );
        assert_eq!(found, off);
    }

    #[test]
    fn overview_is_only_window_managers_or_the_docks() {
        assert!(process_name(std::process::id() as i32).is_some());
        assert!(!signals(&AREA, &[listed(19, AREA.frame)]).overview);
        // The Dock runs in every login session.
        let Some(dock) = std::process::Command::new("pgrep")
            .args(["-x", "Dock"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok()?.trim().parse().ok())
        else {
            return;
        };
        let overview = Listed {
            pid: dock,
            ..listed(18, AREA.frame)
        };
        assert!(signals(&AREA, &[overview]).overview);
        // Nor are the smaller windows it is made of panels.
        for layer in [14, 15, 18, 19] {
            let other = listed(layer, Rect::new(100.0, 100.0, 300.0, 200.0));
            assert!(other.panel);
            assert!(!Listed { pid: dock, ..other }.floats(&[AREA]), "{layer}");
        }
    }

    #[test]
    fn perch_area_converts_top_and_side_insets_without_clipping_bottom_dock() {
        use objc2_core_foundation::{CGPoint, CGSize};
        let rect = |x, y, w, h| CGRect::new(CGPoint::new(x, y), CGSize::new(w, h));

        // Primary notched display with visible menu bar (38 pt) and bottom Dock (85 pt):
        // bottom stays at full screen height so windows beside the centred Dock stay perchable.
        let primary = rect(0.0, 0.0, 1512.0, 982.0);
        let with_bottom_dock = rect(0.0, 85.0, 1512.0, 859.0);
        assert_eq!(
            perch_area(primary, with_bottom_dock, 38.0),
            Rect::new(0.0, 38.0, 1512.0, 944.0)
        );

        // Hidden menu bar on a notched display still reserves the camera housing inset.
        assert_eq!(
            perch_area(primary, primary, 32.0),
            Rect::new(0.0, 32.0, 1512.0, 950.0)
        );

        // Left Dock (76 pt) on a primary display reserves left width and menu bar.
        let with_left_dock = rect(76.0, 0.0, 1436.0, 957.0);
        assert_eq!(
            perch_area(primary, with_left_dock, 0.0),
            Rect::new(76.0, 25.0, 1436.0, 957.0)
        );

        // Right Dock (80 pt) on an offset secondary display converts to screen-local coords.
        let secondary = rect(-1920.0, -1080.0, 1920.0, 1080.0);
        let with_right_dock = rect(-1920.0, -1080.0, 1840.0, 1055.0);
        assert_eq!(
            perch_area(secondary, with_right_dock, 0.0),
            Rect::new(0.0, 25.0, 1840.0, 1055.0)
        );

        // Auto-hidden side Dock restores the full width.
        let hidden_side = rect(-1920.0, -1080.0, 1920.0, 1055.0);
        assert_eq!(
            perch_area(secondary, hidden_side, 0.0),
            Rect::new(0.0, 25.0, 1920.0, 1055.0)
        );
    }
}
