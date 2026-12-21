//! App window frames from the window list, polled off the main thread, and the window-list signals
//! for pausing a screen. While the mouse button is down on a window, only that window is followed,
//! at display rate, since it may be dragged. Needs no permission.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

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
    CGWindowListCreate, CGWindowListCreateDescriptionFromArray, CGWindowListOption,
    kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};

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
    fn record(&mut self, poll: Polling, at: Instant, windows: Option<Vec<Window>>) {
        self.failed = windows.is_none();
        if let Some(windows) = windows {
            self.snapshot.windows = windows;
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

struct Listed {
    window: Window,
    layer: i64,
    pid: i32,
}

impl Listed {
    fn app_window(&self) -> bool {
        self.layer == 0 && self.pid != std::process::id() as i32
    }

    fn overview_window(&self) -> bool {
        matches!(self.layer, 18 | 19) && self.pid != std::process::id() as i32
    }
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

/// What to poll while the left button is held on an app window, and just after.
#[derive(Default)]
struct Press {
    /// Where the button went down, while it is down.
    at: Option<(f64, f64)>,
    /// The front app window there.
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

/// One screen's signals from a poll, plus the departing window's offset for diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScreenSignals {
    pub signals: Signals,
    pub leaving_offset: Option<f64>,
}

/// Until when to poll at `RETURN_INTERVAL` while a full-screen Space may be sliding off.
static RETURN_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// Poll interval during a possible return from a full-screen Space.
const RETURN_INTERVAL: Duration = Duration::from_millis(40);
/// Tolerance for matching a full-screen window's size and vertical alignment to a screen.
const SCREEN_SIZE_TOL: f64 = 4.0;
/// A departing full-screen window must be at least `width - LEAVE_MARGIN` pt off the screen.
const LEAVE_MARGIN: f64 = 30.0;
/// Maximum off-screen distance beyond the screen width for a departing Space (~64 pt gap).
const LEAVE_GAP_MAX: f64 = 200.0;
/// Maximum offset change and speed between consecutive fast polls for the slide to count as
/// settling (150 pt/s stays well below `STICK = 250 pt/s` in the snow follower).
const LEAVE_STEP: f64 = 6.0;
const LEAVE_MAX_SPEED: f64 = 150.0;
const LEAVE_MIN_DT: Duration = Duration::from_millis(20);
const LEAVE_MAX_DT: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
struct Departing {
    id: u32,
    dx: f64,
    at: Instant,
}

#[derive(Default)]
struct LeaveTracker {
    arrangement: u64,
    prev: Vec<Option<Departing>>,
}

impl LeaveTracker {
    fn clear(&mut self) {
        self.prev.clear();
    }

    fn signals(
        &mut self,
        arrangement: u64,
        areas: &[Area],
        list: &[Listed],
        now: Instant,
    ) -> Vec<ScreenSignals> {
        if self.arrangement != arrangement || self.prev.len() != areas.len() {
            self.arrangement = arrangement;
            self.prev = vec![None; areas.len()];
        }
        areas
            .iter()
            .enumerate()
            .map(|(i, area)| {
                let mut base = signals(area, list);
                let offset = leaving_offset(areas, i, list, base.overview, &mut self.prev[i], now);
                base.leaving = offset.is_some();
                ScreenSignals {
                    signals: base,
                    leaving_offset: offset,
                }
            })
            .collect()
    }
}

pub(crate) fn set_return_watch(until: Option<Instant>) {
    let wake = {
        let mut slot = RETURN_UNTIL.lock().unwrap();
        let old = *slot;
        *slot = until;
        until.is_some() && until != old
    };
    if wake && polling().rate != Rate::Off {
        poll_now();
    }
}

fn return_watching(now: Instant) -> bool {
    let mut slot = RETURN_UNTIL.lock().unwrap();
    if slot.is_some_and(|until| now < until) {
        true
    } else {
        *slot = None;
        false
    }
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
    mut report: impl FnMut(u64, Polling, Instant, Vec<ScreenSignals>) + Send + 'static,
) {
    let thread = std::thread::spawn(move || {
        crate::stats::name_thread(c"windows");
        let mut presence = Presence::default();
        let mut list = Vec::new();
        let mut press = Press::default();
        let mut exact = crate::dock::Exact::default();
        let mut dock = crate::dock::Watch::default();
        let mut departures = Departures::default();
        let mut minimised: Vec<(u32, Instant)> = Vec::new();
        let mut last_ids: Vec<(u32, i32, Rect)> = Vec::new();
        let mut still: Vec<(u32, Rect)> = Vec::new();
        let mut cadence = Cadence::default();
        let mut leaving = LeaveTracker::default();
        let mut next_visit_check = Instant::now();
        let mut idle = crate::render::hesper::Idle::default();
        loop {
            let poll = polling();
            if poll.rate == Rate::Off {
                leaving.clear();
                std::thread::park();
                continue;
            }
            let fast = poll.rate == Rate::Fast;
            let returning = return_watching(Instant::now());
            let (fresh, urgent) = cadence.begin(poll, URGENT.swap(false, Relaxed));
            if fresh {
                press = Press::default();
                exact.stop();
                leaving.clear();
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
            let read = list_windows(shown());
            let current = || poll == polling();
            if !current() {
                continue;
            }
            let Some(read) = read else {
                poll.publish(&POLLING, &shared, |state| state.record(poll, read_at, None));
                crate::render::check_visit_path();
                cadence.saw(true);
                std::thread::park_timeout(if return_watching(Instant::now()) {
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
            let followed = list
                .iter()
                .find(|w| Some(w.window.id) == press.target)
                .map(|w| w.window);
            if let Some(w) = followed {
                press.saw(w.frame);
            }
            let signals = leaving.signals(number, &areas, &list, read_at);
            let overview = signals.iter().any(|s| s.signals.overview);
            // Pausing needs only the list, not the potentially slow AX replies.
            report(number, poll, read_at, signals);
            // Overviews list windows at thumbnail and off-screen positions: keep the real ones.
            if overview {
                poll.publish(&POLLING, &shared, |state| state.record(poll, read_at, None));
                crate::render::check_visit_path();
            } else if !fast && returning {
                // Keep snapshot windows fresh for an early resume without paying for presence
                // queries or Accessibility IPC during the 40 ms swipe burst.
                let windows: Vec<Window> = list
                    .iter()
                    .filter(|w| w.app_window())
                    .map(|w| w.window)
                    .collect();
                poll.publish(&POLLING, &shared, |state| {
                    state.record(poll, read_at, Some(windows));
                });
            } else {
                let windows: Vec<Window> = list
                    .iter()
                    .filter(|w| w.app_window())
                    .map(|w| w.window)
                    .collect();
                // Only windows that can own a pile are worth holding.
                let catching: Vec<(u32, i32, Rect)> = list
                    .iter()
                    .filter(|w| w.app_window() && effects_render::catches_snow(&w.window.frame))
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
                        if exact.follow(&areas, pointer(), changed) {
                            cadence.saw(true);
                        }
                    }
                } else {
                    departures.0.clear();
                    exact.stop();
                    if fast {
                        let changed =
                            fresh || !ids.iter().copied().eq(last_ids.iter().map(|w| w.0));
                        dock.refresh_bottom(changed);
                    }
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
            } else if return_watching(Instant::now()) {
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

fn spans(area: &Area, r: Rect, top: f64) -> bool {
    let s = area.frame;
    r.x <= s.x
        && r.x + r.width >= s.x + s.width
        && r.y <= s.y + top
        && r.y + r.height >= s.y + s.height
}

fn screen_sized(area: &Area, r: Rect) -> bool {
    let s = area.frame;
    if (r.width - s.width).abs() > SCREEN_SIZE_TOL {
        return false;
    }
    let full =
        (r.y - s.y).abs() <= SCREEN_SIZE_TOL && (r.height - s.height).abs() <= SCREEN_SIZE_TOL;
    let below_bar = (r.y - (s.y + area.menu_bar)).abs() <= SCREEN_SIZE_TOL
        && (r.height - (s.height - area.menu_bar)).abs() <= SCREEN_SIZE_TOL;
    full || below_bar
}

/// The single screen-sized app window departing `areas[index]` (ignoring windows that span
/// another display), if it is at least `width - LEAVE_MARGIN` pt off the screen horizontally and
/// no other screen-sized app window overlaps or sits in this screen's Space-slide range.
fn departing_window(areas: &[Area], index: usize, list: &[Listed]) -> Option<(u32, f64)> {
    let area = &areas[index];
    let s = area.frame;
    let mut found = None;
    for w in list {
        if !w.app_window() {
            continue;
        }
        let r = w.window.frame;
        if !screen_sized(area, r)
            || areas
                .iter()
                .enumerate()
                .any(|(j, other)| j != index && spans(other, r, other.menu_bar))
        {
            continue;
        }
        let dx = r.x - s.x;
        if dx.abs() > s.width + LEAVE_GAP_MAX {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some((w.window.id, dx));
    }
    let (id, dx) = found?;
    (dx.abs() >= s.width - LEAVE_MARGIN).then_some((id, dx))
}

/// Updates `prev` for one poll at `now` and returns the departing window's offset once two
/// consecutive fast polls show it settling off-screen.
fn leaving_offset(
    areas: &[Area],
    index: usize,
    list: &[Listed],
    overview: bool,
    prev: &mut Option<Departing>,
    now: Instant,
) -> Option<f64> {
    if overview {
        *prev = None;
        return None;
    }
    let Some((id, dx)) = departing_window(areas, index, list) else {
        *prev = None;
        return None;
    };
    let Some(last) = *prev else {
        *prev = Some(Departing { id, dx, at: now });
        return None;
    };
    if last.id != id {
        *prev = Some(Departing { id, dx, at: now });
        return None;
    }
    let dt = now.saturating_duration_since(last.at);
    if dt < LEAVE_MIN_DT {
        return None;
    }
    *prev = Some(Departing { id, dx, at: now });
    if dt > LEAVE_MAX_DT {
        return None;
    }
    let step = (dx - last.dx).abs();
    let speed = step / dt.as_secs_f64();
    let moving_away = dx.signum() == last.dx.signum() && dx.abs() + 1.0 >= last.dx.abs();
    (moving_away && step <= LEAVE_STEP && speed <= LEAVE_MAX_SPEED).then_some(dx)
}

fn signals(area: &Area, list: &[Listed]) -> Signals {
    let covered = list
        .iter()
        .any(|w| w.app_window() && spans(area, w.window.frame, area.menu_bar));
    // Mission Control is a WindowManager window at layer 19 over the screen, Show Desktop one at 18.
    // Before WindowManager drew them (macOS 14), both were the Dock's, at layer 18.
    let overview = list.iter().any(|w| {
        w.overview_window()
            && spans(area, w.window.frame, 0.0)
            && matches!(
                process_name(w.pid).as_deref(),
                Some("WindowManager" | "Dock")
            )
    });
    Signals {
        covered,
        overview,
        leaving: false,
    }
}

/// The front app window at `at`.
fn under(at: (f64, f64), list: &[Listed]) -> Option<u32> {
    let (x, y) = at;
    list.iter()
        .filter(|w| w.app_window())
        .find(|w| {
            let f = w.window.frame;
            x >= f.x && x < f.x + f.width && y >= f.y && y < f.y + f.height
        })
        .map(|w| w.window.id)
}

/// Updates one window's frame in the snapshot with a query for it alone.
fn follow(id: u32, poll: Polling, shared: &Windows) -> Option<Rect> {
    let read = describe(&[id])?.first().filter(|w| w.app_window())?.window;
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

fn shown() -> CGWindowListOption {
    CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements
}

#[cfg(test)]
fn on_screen() -> Vec<Listed> {
    list_windows(shown()).expect("on-screen windows")
}

/// Whether the windows on screen are still those of `list`, in its order.
fn same_order(list: &[Listed]) -> bool {
    CGWindowListCreate(shown(), 0).is_some_and(|ids| {
        (0..ids.count())
            .map(|i| unsafe { ids.value_at_index(i) } as usize as u32)
            .eq(list.iter().map(|w| w.window.id))
    })
}

/// Whether two lists agree on the windows the poller uses: app windows and overviews. Other
/// layers, such as menu bar items that change width, would keep a still list from calming.
fn same_list(a: &[Listed], b: &[Listed]) -> bool {
    let used = |w: &&Listed| w.app_window() || w.overview_window();
    let key = |w: &Listed| (w.window.id, w.layer, w.window.frame);
    a.iter()
        .filter(used)
        .map(key)
        .eq(b.iter().filter(used).map(key))
}

fn list_windows(option: CGWindowListOption) -> Option<Vec<Listed>> {
    CGWindowListCopyWindowInfo(option, 0).map(|list| parse_all(&list))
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
    let number = |key: &CFString| dict.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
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
    fn only_app_windows_and_overviews_count_as_a_change() {
        let frame = Rect::new(0.0, 0.0, 400.0, 300.0);
        let moved = Rect { x: 10.0, ..frame };
        let both = |layer| (vec![listed(layer, frame)], vec![listed(layer, moved)]);
        for (layer, counts) in [(0, true), (19, true), (24, false), (25, false)] {
            let (a, b) = both(layer);
            assert_eq!(!same_list(&a, &b), counts, "layer {layer}");
        }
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

    fn listed(layer: i64, frame: Rect) -> Listed {
        Listed {
            window: Window {
                id: 1,
                frame,
                seen: 0.0,
            },
            layer,
            pid: 1,
        }
    }

    #[test]
    fn our_control_panel_never_owns_a_pile_or_covers_the_desktop() {
        for layer in [crate::menu::panel_level() as i64, 0, 18, 19] {
            let panel = Listed {
                pid: std::process::id() as i32,
                ..listed(layer, AREA.frame)
            };
            let list = [panel];
            assert!(!list[0].app_window());
            assert!(same_list(&list, &[]));
            assert_eq!(under((100., 150.), &list), None);
            assert_eq!(signals(&AREA, &list), Signals::default());
        }
        assert!(signals(&AREA, &[listed(0, AREA.frame)]).covered);
    }

    #[test]
    fn a_press_finds_the_front_app_window() {
        let window = |id, layer, x| Listed {
            window: Window {
                id,
                frame: Rect::new(x, 100.0, 400.0, 300.0),
                seen: 0.0,
            },
            layer,
            pid: 1,
        };
        // Front to back: a palette over two overlapping app windows.
        let list = [window(1, 3, 0.0), window(2, 0, 100.0), window(3, 0, 0.0)];
        assert_eq!(under((150.0, 200.0), &list), Some(2));
        assert_eq!(under((50.0, 200.0), &list), Some(3));
        assert_eq!(under((50.0, 50.0), &list), None);
    }

    fn app_window(id: u32, x: f64) -> Listed {
        Listed {
            window: Window {
                id,
                frame: Rect::new(x, 100.0, 400.0, 300.0),
                seen: 0.0,
            },
            layer: 0,
            pid: 1,
        }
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
        state.record(poll, now, Some(Vec::new()));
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
        state.record(poll, now, Some(vec![w]));
        assert!(state.fresh(poll, now));
        assert!(!state.fresh(poll, now + MAX_AGE + INTERVAL));
        state.record(poll, now + INTERVAL, None);
        assert_eq!(state.snapshot.windows, [w]);
        assert_eq!(state.last_success.unwrap().1, now);
        assert!(!state.fresh(poll, now + INTERVAL));
        state.record(poll, now + INTERVAL, Some(Vec::new()));
        assert!(state.snapshot.windows.is_empty());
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
        let mut off: Vec<u32> = list_windows(CGWindowListOption::OptionAll)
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
    }

    fn full_screen_window(id: u32, x: f64) -> Listed {
        Listed {
            window: Window {
                id,
                frame: Rect::new(x, 33.0, 1512.0, 949.0),
                seen: 0.0,
            },
            layer: 0,
            pid: 1,
        }
    }

    fn title_strip(id: u32, x: f64) -> Listed {
        Listed {
            window: Window {
                id,
                frame: Rect::new(x, 0.0, 1512.0, 32.0),
                seen: 0.0,
            },
            layer: 0,
            pid: 1,
        }
    }

    #[test]
    fn leaving_signal_matches_measured_fullscreen_return_frames() {
        let t0 = Instant::now();
        let t1 = t0 + RETURN_INTERVAL;
        let areas = [AREA];

        // Departing full-screen window at x=1560 (with its 1512x32 title strip) -> true.
        let mut tracker = LeaveTracker::default();
        let poll0 = [full_screen_window(10, 1556.0), title_strip(11, 1556.0)];
        let poll1 = [full_screen_window(10, 1560.0), title_strip(11, 1560.0)];
        assert!(!tracker.signals(0, &areas, &poll0, t0)[0].signals.leaving);
        let r = tracker.signals(0, &areas, &poll1, t1)[0];
        assert!(r.signals.leaving);
        assert!(!r.signals.covered && !r.signals.overview);
        assert_eq!(r.leaving_offset, Some(1560.0));

        // Sliding desktop Chrome window (1512x882 at y=34, x=-13) does not block leaving.
        let chrome = |x| Listed {
            window: Window {
                id: 20,
                frame: Rect::new(x, 34.0, 1512.0, 882.0),
                seen: 0.0,
            },
            layer: 0,
            pid: 2,
        };
        let mut prev = None;
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, 1558.0), chrome(-13.0)],
                false,
                &mut prev,
                t0
            ),
            None
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[
                    full_screen_window(10, 1560.0),
                    title_strip(11, 1560.0),
                    chrome(-11.0),
                ],
                false,
                &mut prev,
                t1
            ),
            Some(1560.0)
        );

        // Sliding off to the left (-1560) also counts as leaving.
        let mut prev = None;
        let _ = leaving_offset(
            &areas,
            0,
            &[full_screen_window(10, -1556.0)],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, -1560.0)],
                false,
                &mut prev,
                t1
            ),
            Some(-1560.0)
        );

        // Mid-slide at x=900 -> false (even if stationary).
        let mut prev = None;
        let mid = [full_screen_window(10, 900.0), title_strip(11, 900.0)];
        assert_eq!(leaving_offset(&areas, 0, &mid, false, &mut prev, t0), None);
        assert_eq!(leaving_offset(&areas, 0, &mid, false, &mut prev, t1), None);

        // Departing window at x=1560 plus arriving screen-sized window at x=-60 -> false.
        let mut prev = None;
        let fs_to_fs = [
            full_screen_window(10, 1560.0),
            full_screen_window(12, -60.0),
        ];
        assert_eq!(
            leaving_offset(&areas, 0, &fs_to_fs, false, &mut prev, t0),
            None
        );
        assert_eq!(
            leaving_offset(&areas, 0, &fs_to_fs, false, &mut prev, t1),
            None
        );

        // Overview (Mission Control / Show Desktop) -> false.
        let mut prev = None;
        let _ = leaving_offset(&areas, 0, &poll0, false, &mut prev, t0);
        assert_eq!(leaving_offset(&areas, 0, &poll1, true, &mut prev, t1), None);

        // Normal desktop with no screen-sized window -> false.
        let mut prev = None;
        let desktop = [chrome(0.0)];
        assert_eq!(
            leaving_offset(&areas, 0, &desktop, false, &mut prev, t0),
            None
        );
        assert_eq!(
            leaving_offset(&areas, 0, &desktop, false, &mut prev, t1),
            None
        );
        assert_eq!(leaving_offset(&areas, 0, &[], false, &mut prev, t1), None);

        // Twin adjacent display's own full-screen window neither falsifies nor blocks leaving.
        let twin = [
            AREA,
            Area {
                frame: Rect::new(1512.0, 0.0, 1512.0, 982.0),
                menu_bar: 33.0,
            },
        ];
        let twin_fs = || full_screen_window(30, 1512.0);
        let mut prev = None;
        assert_eq!(
            leaving_offset(&twin, 0, &[twin_fs()], false, &mut prev, t0),
            None
        );
        assert_eq!(
            leaving_offset(&twin, 0, &[twin_fs()], false, &mut prev, t1),
            None
        );
        let _ = leaving_offset(
            &twin,
            0,
            &[full_screen_window(10, 1556.0), twin_fs()],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &twin,
                0,
                &[full_screen_window(10, 1560.0), twin_fs()],
                false,
                &mut prev,
                t1
            ),
            Some(1560.0)
        );
    }

    #[test]
    fn leaving_stability_rejects_fast_motion_pullback_and_out_of_band_polls() {
        let t0 = Instant::now();
        let areas = [AREA];

        // Ease-out trajectory modeled on the real 40 ms probe logs: stays false while moving
        // fast past width-30 and flips true once the step drops to <= LEAVE_STEP.
        let mut prev = None;
        let trajectory = [
            (0, 1450.0, false),
            (40, 1507.0, false),
            (80, 1535.0, false),
            (120, 1552.0, false),
            (160, 1560.0, false),
            (200, 1565.0, true),
            (240, 1569.0, true),
            (280, 1572.0, true),
        ];
        for (ms, x, expected) in trajectory {
            let t = t0 + Duration::from_millis(ms);
            let got = leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, x), title_strip(11, x)],
                false,
                &mut prev,
                t,
            );
            assert_eq!(got.is_some(), expected, "at +{ms} ms, x={x}");
        }

        // Pulling the window back toward the screen (cancelled swipe) is rejected.
        let mut prev = None;
        let _ = leaving_offset(
            &areas,
            0,
            &[full_screen_window(10, 1565.0)],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, 1560.0)],
                false,
                &mut prev,
                t0 + RETURN_INTERVAL
            ),
            None
        );

        // An immediate wakeup (< LEAVE_MIN_DT) cannot fake stability on a fast swipe and keeps
        // the earlier baseline for the next full interval.
        let mut prev = None;
        let _ = leaving_offset(
            &areas,
            0,
            &[full_screen_window(10, 1490.0)],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, 1493.0)],
                false,
                &mut prev,
                t0 + Duration::from_millis(5)
            ),
            None
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, 1520.0)],
                false,
                &mut prev,
                t0 + RETURN_INTERVAL
            ),
            None
        );

        // A slow poll gap (> LEAVE_MAX_DT) resets the baseline instead of reporting leaving.
        let mut prev = None;
        let _ = leaving_offset(
            &areas,
            0,
            &[full_screen_window(10, 1560.0)],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(10, 1562.0)],
                false,
                &mut prev,
                t0 + Duration::from_millis(500)
            ),
            None
        );

        // A different window ID at the same offset resets the baseline.
        let mut prev = None;
        let _ = leaving_offset(
            &areas,
            0,
            &[full_screen_window(10, 1560.0)],
            false,
            &mut prev,
            t0,
        );
        assert_eq!(
            leaving_offset(
                &areas,
                0,
                &[full_screen_window(99, 1560.0)],
                false,
                &mut prev,
                t0 + RETURN_INTERVAL
            ),
            None
        );
    }
}
