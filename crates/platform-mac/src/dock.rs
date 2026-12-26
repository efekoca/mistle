//! Without Accessibility, the visible frame gives the bottom Dock's thickness. Window hit tests
//! give its horizontal extent, including minimised windows. Counting tiles is the fallback.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use effects_core::Rect;
use effects_core::screens::{Area, Slot};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSApplicationDidChangeScreenParametersNotification,
    NSRunningApplication, NSScreen, NSWindow, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification, NSWorkspaceDidLaunchApplicationNotification,
    NSWorkspaceDidTerminateApplicationNotification, NSWorkspaceWillLaunchApplicationNotification,
};
use objc2_core_foundation::{CFDictionary, CFNumber, CFString, CFType, CGPoint, CGRect};
use objc2_core_graphics::{
    CGWindowLevelForKey, CGWindowLevelKey, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGWindowLayer, kCGWindowOwnerPID,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSDistributedNotificationCenter, NSNotification, NSNotificationCenter,
    NSObjectProtocol, NSString, NSUserDefaults, ns_string,
};

/// The screen edge the Dock stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Edge {
    Bottom,
    Left,
    Right,
}

/// The Dock's settings and the tiles on it that can be counted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tiles {
    pub edge: Edge,
    pub autohide: bool,
    pub size: f64,
    pub count: usize,
    pub separators: usize,
}

/// The Dock and the gap under it on a screen `width` by `height` whose visible frame stops `inset`
/// above the bottom, in the screen's coordinates.
fn strip(
    width: f64,
    height: f64,
    inset: f64,
    tiles: Tiles,
    measure: impl FnOnce() -> Option<(f64, f64)>,
) -> Option<Rect> {
    if tiles.edge != Edge::Bottom || tiles.autohide || inset <= 0.0 {
        return None;
    }
    let (x, length) = measure().or_else(|| estimate(width, tiles))?;
    // The Dock's list starts 4 pt above the visible frame.
    let top = height - inset - 4.0 + GLASS;
    Some(Rect::new(x, top, length, height - top))
}

fn estimate(width: f64, tiles: Tiles) -> Option<(f64, f64)> {
    // Measured at tile size 56 on macOS 27: tiles 4 pt apart, 27 pt separators, 8 pt at each
    // end. Spacing scales down only, so that other sizes err short.
    let k = (tiles.size / 56.0).min(1.0);
    let length =
        16.0 * k + tiles.count as f64 * (tiles.size + 4.0 * k) + tiles.separators as f64 * 27.0 * k;
    // A crowded Dock shrinks its tiles below the configured size.
    (length <= width).then_some(((width - length) / 2.0, length))
}

/// Whether a Dock that doesn't hide is off every screen, as on a full-screen Space. It is still on
/// the desktop with all that lies on it, and must be there when the desktop slides back in.
fn away(autohide: bool, found: impl IntoIterator<Item = bool>) -> bool {
    !autohide && !found.into_iter().any(|on| on)
}

/// The Dock window can cover the entire screen, but only its strip accepts hits. Verify the
/// centre hit against that one window's metadata before looking for the ends.
fn measure(mtm: MainThreadMarker, pid: i32, frame: CGRect, inset: f64) -> Option<(f64, f64)> {
    let width = frame.size.width.round() as i32;
    let at = |x: i32| {
        let point = CGPoint::new(
            frame.origin.x + x as f64 + 0.5,
            frame.origin.y + inset / 2.0,
        );
        NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, 0, mtm)
    };
    let id = at(width / 2);
    if pid <= 0 || id <= 0 {
        return None;
    }
    let list = CGWindowListCopyWindowInfo(CGWindowListOption::OptionIncludingWindow, id as u32)?;
    // CGWindowListCopyWindowInfo returns an array of window dictionaries keyed by CFString.
    let info = unsafe { list.cast_unchecked::<CFDictionary<CFString, CFType>>() }.get(0)?;
    let number = |key: &CFString| info.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
    let level = CGWindowLevelForKey(CGWindowLevelKey::DockWindowLevelKey);
    if number(unsafe { kCGWindowOwnerPID })? != i64::from(pid)
        || number(unsafe { kCGWindowLayer })? != i64::from(level)
    {
        return None;
    }
    span(width, |x| at(x) == id)
}

/// At mid-height the tiles and their gaps form one continuous target. Search each half from
/// the known centre hit. Reject a full-screen target or an end obscured by another window.
fn span(width: i32, hit: impl Fn(i32) -> bool) -> Option<(f64, f64)> {
    let edge = |mut outside: i32| {
        let mut inside = width / 2;
        while inside.abs_diff(outside) > 1 {
            let mid = (inside + outside) / 2;
            if hit(mid) {
                inside = mid;
            } else {
                outside = mid;
            }
        }
        inside
    };
    let left = edge(-1);
    let right = edge(width) + 1;
    (left > 0 && right < width && right - left > 1 && left.abs_diff(width - right) <= 1)
        .then_some((left as f64, (right - left) as f64))
}

fn tile_strings(list: &NSArray, path: &[&NSString]) -> Vec<String> {
    list.iter()
        .filter_map(|tile| {
            let value = path.iter().try_fold(tile, |value, key| {
                value.downcast_ref::<NSDictionary>()?.objectForKey(key)
            })?;
            value.downcast_ref::<NSString>().map(ToString::to_string)
        })
        .collect()
}

/// Reads the Dock's settings and counts Finder, the kept apps that aren't spacers, other running
/// apps, kept folders and the Trash.
pub(crate) fn tiles() -> Tiles {
    let prefs = NSUserDefaults::initWithSuiteName(
        NSUserDefaults::alloc(),
        Some(ns_string!("com.apple.dock")),
    )
    .expect("Dock settings");
    let strings = |key: &NSString, path: &[&NSString]| {
        prefs
            .arrayForKey(key)
            .map(|list| tile_strings(&list, path))
            .unwrap_or_default()
    };
    let pinned = ns_string!("persistent-apps");
    let types = strings(pinned, &[ns_string!("tile-type")]);
    let kept = strings(
        pinned,
        &[ns_string!("tile-data"), ns_string!("bundle-identifier")],
    );
    let apps = types.iter().filter(|t| !t.contains("spacer")).count();
    let others = strings(ns_string!("persistent-others"), &[ns_string!("tile-type")]).len();
    let running = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|app| app.bundleIdentifier().map(|id| id.to_string()))
        .filter(|id| id != "com.apple.finder" && !kept.contains(id))
        .count();
    let recents = prefs.boolForKey(ns_string!("show-recents"));
    let size = prefs.doubleForKey(ns_string!("tilesize"));
    let orientation = prefs.stringForKey(ns_string!("orientation"));
    Tiles {
        edge: match orientation.map(|o| o.to_string()).as_deref() {
            Some("left") => Edge::Left,
            Some("right") => Edge::Right,
            _ => Edge::Bottom,
        },
        autohide: prefs.boolForKey(ns_string!("autohide")),
        // The setting is absent until the user changes the size; 48 errs short if the default
        // differs.
        size: if size > 0.0 { size } else { 48.0 },
        count: 1 + apps + running + others + 1,
        separators: 1 + usize::from(recents && running > 0),
    }
}

pub(crate) type Dock = Arc<Mutex<Option<Rect>>>;

/// The circle that fits the corners of the Dock's glass best where snow lies on them, read off the
/// screen at every other tile size: it grows in steps since macOS 26, with the tiles before.
fn glass_radius(thickness: f64, steps: bool) -> f64 {
    if steps {
        return match thickness {
            ..43. => 11.25,
            ..59. => 14.25,
            ..79. => 21.5,
            ..143. => 27.5,
            _ => 47.75,
        };
    }
    let padding = if thickness < 60. { 11. } else { 15. };
    (0.32 * (thickness - padding)).max(0.)
}

/// The gaps between the glass and its strip: on the left, on the right and below.
fn glass_gaps(strip: Rect) -> [f64; 3] {
    if strip.width > strip.height {
        [0., 0., GAP]
    } else if strip.x <= 0. {
        [GAP, 0., 0.]
    } else {
        [0., GAP, 0.]
    }
}

pub(crate) fn set_snow_dock(snow: &mut effects_render::Snow, dock: Option<Rect>) {
    if snow.dock() == dock {
        return;
    }
    snow.set_dock(dock);
    if let Some(d) = dock {
        let thickness = (d.width.min(d.height) - GAP).max(0.);
        let radius = glass_radius(thickness, objc2::available!(macos = 26.0));
        let radius = radius.min(0.5 * thickness) as f32;
        snow.set_dock_glass(glass_gaps(d).map(|v| v as f32), radius);
    }
}

/// Each screen's Dock, in the order of `NSScreen::screens` and the poller's areas.
static DOCKS: Mutex<Vec<Dock>> = Mutex::new(Vec::new());
/// What the exact path needs from the main thread: the Dock's process and settings, and whether
/// something changed that may have moved it.
static PID: AtomicI32 = AtomicI32::new(0);
static EDGE: AtomicU8 = AtomicU8::new(Edge::Bottom as u8);
static AUTOHIDE: AtomicBool = AtomicBool::new(false);
static STALE: AtomicBool = AtomicBool::new(true);
/// Whether we made the Dock hide, and when we let it back in.
static HIDDEN: AtomicBool = AtomicBool::new(false);
static LET_IN: Mutex<Option<Instant>> = Mutex::new(None);
/// How long it may take to stand there again. On its way it takes hits over less than its width.
const RETURN: Duration = Duration::from_millis(700);
/// As last counted, when an app started or quit: counting takes as long as finding the Dock's ends.
static TILES: Mutex<Option<Tiles>> = Mutex::new(None);
/// What the main thread tells the poller about its hit tests: one is still to come, they have
/// found the Dock's ends before, and the last one found them elsewhere.
static READING: AtomicBool = AtomicBool::new(false);
static MEASURED: AtomicBool = AtomicBool::new(false);
static MOVED: AtomicBool = AtomicBool::new(false);

/// Refreshes each screen's bottom Dock or asks the poller to read it through Accessibility.
pub(crate) fn update(mtm: MainThreadMarker) {
    let mut tiles = tiles();
    tiles.autohide |= HIDDEN.load(Relaxed);
    let pid =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(ns_string!("com.apple.dock"))
            .firstObject()
            .map_or(0, |dock| dock.processIdentifier());
    let was = PID.swap(pid, Relaxed);
    if was != 0 && was != pid {
        crate::stats::event(format!("dock: process {was} gone, now {pid}"));
    }
    EDGE.store(tiles.edge as u8, Relaxed);
    AUTOHIDE.store(tiles.autohide, Relaxed);
    *TILES.lock().unwrap() = Some(tiles);
    STALE.store(true, Relaxed);
    crate::refresh_work_areas(mtm);
    if !crate::ax::on() {
        read_bottom(mtm, pid, tiles);
    }
    crate::windows::poll_now();
}

fn returning() -> bool {
    LET_IN.lock().unwrap().is_some_and(|t| t.elapsed() < RETURN)
}

/// The Dock starts to hide, as if set to, or comes back to where it was.
pub(crate) fn hide(mtm: MainThreadMarker, on: bool) {
    HIDDEN.store(on, Relaxed);
    *LET_IN.lock().unwrap() = (!on).then(Instant::now);
    remember_strips(&DOCKS.lock().unwrap(), on);
    if !on {
        let when = DispatchTime::try_from(RETURN).expect("short delay");
        let _ = DispatchQueue::main().after(when, || {
            update(MainThreadMarker::new().expect("main queue"));
        });
    }
    update(mtm);
}

fn remember_strips(docks: &[Dock], on: bool) {
    // A screen may leave or change position in the list before the Dock comes back.
    thread_local! { static WAS: RefCell<Vec<(Dock, Option<Rect>)>> = const { RefCell::new(Vec::new()) } }
    if on {
        WAS.set(
            docks
                .iter()
                .map(|dock| (dock.clone(), *dock.lock().unwrap()))
                .collect(),
        );
    } else {
        for (dock, was) in WAS.take() {
            *dock.lock().unwrap() = was;
        }
    }
}

fn read_bottom(mtm: MainThreadMarker, pid: i32, tiles: Tiles) {
    if returning() {
        return;
    }
    let docks = DOCKS.lock().unwrap();
    let screens = NSScreen::screens(mtm);
    let inset = |s: &NSScreen| s.visibleFrame().origin.y - s.frame().origin.y;
    if tiles.edge == Edge::Bottom && away(tiles.autohide, screens.iter().map(|s| inset(&s) > 0.)) {
        return;
    }
    for (screen, dock) in screens.iter().zip(docks.iter()) {
        let f = screen.frame();
        let inset = inset(&screen);
        let last = *dock.lock().unwrap();
        let rect = strip(f.size.width, f.size.height, inset, tiles, || {
            let ends = measure(mtm, pid, f, inset);
            let found = MEASURED.fetch_or(ends.is_some(), Relaxed);
            // Another Space or a menu over the Dock hides its ends only for a moment.
            ends.or(last.filter(|_| found).map(|d| (d.x, d.width)))
        });
        if last != rect {
            crate::stats::event(format!("dock (bottom): strip {rect:?}"));
            *dock.lock().unwrap() = rect;
            MOVED.store(true, Relaxed);
            crate::render::check_visit_path();
        }
    }
}

/// Dock support is chosen; it takes effect once the permission is granted.
static SUPPORT: AtomicBool = AtomicBool::new(false);

fn apply_support(on: bool, trusted: bool, update: impl FnOnce(), publish: impl FnOnce()) {
    SUPPORT.store(on, Relaxed);
    let granted = on && trusted;
    let changed = crate::ax::ON.swap(granted, Relaxed) != granted;
    if changed {
        crate::stats::event(format!(
            "dock support: {}",
            if granted { "exact" } else { "estimated" }
        ));
    }
    update();
    if changed {
        publish();
    }
}

/// Dock support: the exact strip, Docks on the sides or hiding, and minimised windows, through
/// Accessibility. Only the user's own menu choice may `ask` for the permission.
pub(crate) fn support(mtm: MainThreadMarker, on: bool, ask: bool) {
    let trusted = on
        && if ask {
            crate::ax::ask()
        } else {
            crate::ax::trusted()
        };
    apply_support(on, trusted, || update(mtm), crate::control::publish);
}

pub(crate) fn supported() -> bool {
    SUPPORT.load(Relaxed)
}

/// Follows `docks` from now on, when the screens change; unchanged screens keep theirs.
pub(crate) fn replace(mtm: MainThreadMarker, docks: Vec<Slot<Dock>>) {
    {
        let mut all = DOCKS.lock().unwrap();
        *all = Slot::assemble(std::mem::take(&mut *all), docks).0;
    }
    update(mtm);
}

/// Each screen's Dock from the strip Accessibility reports, both in window list coordinates: the
/// strip and the gap between it and its screen's edge, relative to the screen. A strip that is not
/// wholly on a screen, as while hidden, stands on none.
pub(crate) fn place(areas: &[Area], strip: Option<Rect>) -> Vec<Option<Rect>> {
    areas
        .iter()
        .map(|area| {
            let (a, s) = (area.frame, strip?);
            let inside = s.x >= a.x - 1.0
                && s.y >= a.y - 1.0
                && s.x + s.width <= a.x + a.width + 1.0
                && s.y + s.height <= a.y + a.height + 1.0;
            if !inside || s.width <= 0.0 || s.height <= 0.0 {
                return None;
            }
            let (x, y) = (s.x - a.x, s.y - a.y);
            let (dock, gap) = if s.width >= s.height {
                let dock = Rect::new(x, y + GLASS, s.width, a.height - y - GLASS);
                (dock, a.height - y - s.height)
            } else if x + s.width / 2.0 < a.width / 2.0 {
                (Rect::new(0.0, y, x + s.width - GLASS, s.height), x)
            } else {
                let dock = Rect::new(x + GLASS, y, a.width - x - GLASS, s.height);
                (dock, a.width - x - s.width)
            };
            // A strip far from the edge is not this screen's Dock: a hidden one on the screen
            // above, say, reported below that screen's edge.
            (gap <= EDGE_GAP).then_some(dock)
        })
        .collect()
}

/// The most room there may be between the Dock and its screen edge (10 pt measured at the bottom).
const EDGE_GAP: f64 = 40.0;

/// How much nearer its screen edge the Dock's glass is than the list Accessibility reports: snow
/// on the strip's top hung this far above the glass (measured on screen, macOS 27, tile size 56,
/// at the bottom and on the left; the top end of a side Dock matches).
const GLASS: f64 = 5.0;

/// The gap between the glass and the screen edge it stands on, at every tile size on macOS 15, 26
/// and 27.
const GAP: f64 = 5.0;

/// How close to its edge the pointer must come for a hidden Dock to show, with room for the Dock
/// itself, and how long after it leaves the Dock may still be sliding away.
const REVEAL: f64 = 160.0;
const SLIDE: Duration = Duration::from_millis(1500);

/// Whether the pointer, in window list coordinates, is where a hidden Dock on `edge` would show:
/// near that edge of its screen, where no other screen continues.
fn near(areas: &[Area], edge: Edge, (x, y): (f64, f64)) -> bool {
    let on =
        |a: &Rect, x: f64, y: f64| x >= a.x && x < a.x + a.width && y >= a.y && y < a.y + a.height;
    let outer = |x: f64, y: f64| !areas.iter().any(|b| on(&b.frame, x, y));
    areas.iter().any(|area| {
        let a = area.frame;
        let (right, bottom) = (a.x + a.width, a.y + a.height);
        on(&a, x, y)
            && match edge {
                Edge::Bottom => y >= bottom - REVEAL && outer(x, bottom),
                Edge::Left => x < a.x + REVEAL && outer(a.x - 1.0, y),
                Edge::Right => x >= right - REVEAL && outer(right, y),
            }
    })
}

/// How closely the poller follows the Dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    Rest,
    /// It may start to move.
    Settling,
    Moving,
}

/// How long to keep reading the Dock after a trigger or a change: it animates as tiles come and go,
/// and one reading can catch it halfway.
const SETTLE: Duration = Duration::from_secs(1);
/// How long two readings may agree while it moves: it starts and stops slowly.
const LULL: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Settle {
    until: Option<Instant>,
    moving_until: Option<Instant>,
}

impl Settle {
    fn trigger(&mut self, now: Instant) {
        self.until = Some(now + SETTLE);
    }

    /// It moves, or is about to, as an app has just started or quit.
    fn moves(&mut self, now: Instant) {
        self.trigger(now);
        self.moving_until = Some(now + LULL);
    }

    fn pace(&self, now: Instant) -> Pace {
        let before = |t: Option<Instant>| t.is_some_and(|t| now < t);
        if before(self.moving_until) {
            Pace::Moving
        } else if before(self.until) {
            Pace::Settling
        } else {
            Pace::Rest
        }
    }
}

/// Finds the Dock again after it quits, on the window poller's thread: not every system says when
/// it starts again (macOS 14 does not).
#[derive(Default)]
pub(crate) struct Watch {
    next: Option<Instant>,
    settle: Settle,
}

impl Watch {
    fn pace(&mut self, now: Instant, moves: bool, changed: bool) -> Pace {
        if moves {
            self.settle.moves(now);
        } else if changed {
            self.settle.trigger(now);
        }
        self.settle.pace(now)
    }

    /// Reads the bottom Dock again while it may be moving: an app started or quit, or `changed`, as
    /// a minimised window has a tile too.
    pub fn refresh_bottom(&mut self, changed: bool) -> Pace {
        if EDGE.load(Relaxed) != Edge::Bottom as u8 || AUTOHIDE.load(Relaxed) {
            return Pace::Rest;
        }
        let moves = STALE.swap(false, Relaxed) | MOVED.swap(false, Relaxed);
        let pace = self.pace(Instant::now(), moves, changed);
        if pace != Pace::Rest && !READING.swap(true, Relaxed) {
            DispatchQueue::main().exec_async(|| {
                READING.store(false, Relaxed);
                let tiles = *TILES.lock().unwrap();
                if let Some(tiles) = tiles.filter(|_| !crate::ax::on()) {
                    let mtm = MainThreadMarker::new().expect("main queue");
                    read_bottom(mtm, PID.load(Relaxed), tiles);
                }
            });
        }
        pace
    }

    pub fn check(&mut self) {
        let now = Instant::now();
        if alive(PID.load(Relaxed)) || self.next.is_some_and(|t| now < t) {
            return;
        }
        self.next = Some(now + Duration::from_secs(1));
        DispatchQueue::main().exec_async(|| update(MainThreadMarker::new().expect("main queue")));
    }
}

fn alive(pid: i32) -> bool {
    pid > 0
        && (unsafe { libc::kill(pid, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH))
}

/// The exact path, on the window poller's thread.
#[derive(Default)]
pub(crate) struct Exact {
    last: Option<Option<Rect>>,
    near_edge: Option<(f64, f64)>,
    sliding_until: Option<Instant>,
    settle: Settle,
}

impl Exact {
    fn needs_read(&mut self, now: Instant, near_edge: Option<(f64, f64)>, changed: bool) -> bool {
        // Follow movement within the reveal zone and the slide away on exit, then let it rest.
        if self.near_edge != near_edge {
            self.near_edge = near_edge;
            self.sliding_until = Some(now + SLIDE);
        }
        if changed {
            self.settle.trigger(now);
        }
        self.last.is_none()
            || self.sliding_until.is_some_and(|t| now < t)
            || self.settle.pace(now) != Pace::Rest
    }

    /// Reads the Dock again when something may have moved it: an app started or quit, the screens
    /// or the Space changed, `windows_changed` (a minimised window has a tile too), or, for a
    /// Dock that hides, the pointer near its edge.
    pub fn follow(
        &mut self,
        areas: &[Area],
        pointer: Option<(f64, f64)>,
        windows_changed: bool,
        current: impl FnOnce() -> bool,
    ) -> Pace {
        let now = Instant::now();
        let edge = match EDGE.load(Relaxed) {
            1 => Edge::Left,
            2 => Edge::Right,
            _ => Edge::Bottom,
        };
        let near_edge = pointer.filter(|&p| AUTOHIDE.load(Relaxed) && near(areas, edge, p));
        if STALE.swap(false, Relaxed) {
            self.settle.moves(now);
        }
        if returning() || !self.needs_read(now, near_edge, windows_changed) {
            return Pace::Rest;
        }
        let strip = crate::ax::dock_strip(PID.load(Relaxed));
        if self.last != Some(strip) {
            crate::stats::event(format!("dock (exact): strip {strip:?}"));
            self.last = Some(strip);
            self.settle.moves(now);
        }
        let mut placed = place(areas, strip);
        if away(AUTOHIDE.load(Relaxed), placed.iter().map(Option::is_some)) {
            placed.clear();
        }
        // The display list, support or the hidden Dock can change while AX is answering.
        let docks = DOCKS.lock().unwrap();
        Self::publish(&docks, placed, crate::ax::on() && current() && !returning());
        match self.settle.pace(now) {
            Pace::Moving => Pace::Moving,
            _ => Pace::Settling,
        }
    }

    fn publish(docks: &[Dock], placed: Vec<Option<Rect>>, current: bool) {
        if !current {
            return;
        }
        for (dock, at) in docks.iter().zip(placed) {
            let mut previous = dock.lock().unwrap();
            if *previous != at {
                *previous = at;
                crate::render::check_visit_path();
            }
        }
    }

    /// Forgets the last reading, so that turning the exact path on again reads at once.
    pub fn stop(&mut self) {
        *self = Self::default();
    }
}

/// Keeps each screen's Dock current: when apps start or quit, and when the screens or the Space
/// change. An app's tile grows in before the app has launched.
pub(crate) fn follow(
    mtm: MainThreadMarker,
    docks: Vec<Slot<Dock>>,
) -> Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>> {
    replace(mtm, docks);
    let block = RcBlock::new(move |_: NonNull<NSNotification>| update(mtm));
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    let observe = |center: &NSNotificationCenter, name| unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
    };
    // Posted when an app is granted or denied Accessibility, a moment before it takes effect.
    let permission = RcBlock::new(move |_: NonNull<NSNotification>| {
        let when = DispatchTime::try_from(Duration::from_secs(1)).expect("short delay");
        let _ = DispatchQueue::main().after(when, || {
            let mtm = MainThreadMarker::new().expect("main queue");
            support(mtm, supported(), false)
        });
    });
    let permission = unsafe {
        NSDistributedNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(ns_string!("com.apple.accessibility.api")),
            None,
            None,
            &permission,
        )
    };
    vec![
        permission,
        observe(&workspace, unsafe {
            NSWorkspaceWillLaunchApplicationNotification
        }),
        observe(&workspace, unsafe {
            NSWorkspaceDidLaunchApplicationNotification
        }),
        observe(&workspace, unsafe {
            NSWorkspaceDidTerminateApplicationNotification
        }),
        observe(&workspace, unsafe {
            NSWorkspaceActiveSpaceDidChangeNotification
        }),
        observe(&NSNotificationCenter::defaultCenter(), unsafe {
            NSApplicationDidChangeScreenParametersNotification
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_dock_tiles_do_not_count_as_apps() {
        use objc2::runtime::AnyObject;
        use objc2_foundation::NSNumber;
        let key = ns_string!("tile-type");
        let data = ns_string!("tile-data");
        let id = ns_string!("bundle-identifier");
        let info = NSDictionary::from_slices(&[id], &[ns_string!("com.example.app")]);
        let app = NSDictionary::<NSString, AnyObject>::from_slices(
            &[key, data],
            &[ns_string!("file-tile"), &info],
        );
        let bad = NSDictionary::<NSString, AnyObject>::from_slices(
            &[key, data],
            &[&*NSNumber::new_i32(7), ns_string!("bad")],
        );
        let tiles = NSArray::<AnyObject>::from_slice(&[ns_string!("bad"), &app, &bad]);
        assert_eq!(tile_strings(&tiles, &[key]), ["file-tile"]);
        assert_eq!(tile_strings(&tiles, &[data, id]), ["com.example.app"]);
    }

    #[test]
    fn the_glass_is_as_round_as_on_screen() {
        // Glass and radius at tile sizes 16, 28, 30, 44, 46, 58, 60, 122 and 124 on macOS 26 and 27.
        for (thickness, read) in [
            (30., 11.25),
            (42., 11.25),
            (44., 14.25),
            (58., 14.25),
            (60., 21.5),
            (78., 21.5),
            (80., 27.5),
            (142., 27.5),
            (144., 47.75),
        ] {
            assert_eq!(glass_radius(thickness, true), read);
        }
        // At 16, 28, 44, 48, 64, 96 and 128 on macOS 15.
        for (thickness, read) in [
            (26., 5.25),
            (39., 8.),
            (55., 13.25),
            (63., 15.25),
            (79., 20.25),
            (111., 30.5),
            (144., 41.5),
        ] {
            let off = glass_radius(thickness, false) - read;
            assert!(off.abs() < 1., "{thickness}: {off}");
        }
    }

    #[test]
    fn the_glass_stands_off_the_edge_its_dock_is_on() {
        assert_eq!(glass_gaps(Rect::new(158., 897., 1196., 85.)), [0., 0., 5.]);
        assert_eq!(glass_gaps(Rect::new(0., 160., 85., 662.)), [5., 0., 0.]);
        assert_eq!(glass_gaps(Rect::new(1427., 160., 85., 662.)), [0., 5., 0.]);
    }

    #[test]
    fn the_dock_is_followed_from_a_trigger_until_it_has_stood_still() {
        let mut watch = Watch::default();
        let now = Instant::now();
        assert_eq!(watch.pace(now, false, false), Pace::Rest);
        assert_eq!(watch.pace(now, false, true), Pace::Settling);
        let moved = now + SETTLE / 2;
        assert_eq!(watch.pace(moved, true, false), Pace::Moving);
        assert_eq!(watch.pace(moved + LULL / 2, false, false), Pace::Moving);
        assert_eq!(watch.pace(moved + LULL, false, false), Pace::Settling);
        assert_eq!(watch.pace(moved + SETTLE, false, false), Pace::Rest);
    }

    #[test]
    fn only_a_running_process_is_alive() {
        assert!(alive(std::process::id() as i32));
        assert!(!alive(0));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id() as i32;
        child.wait().unwrap();
        assert!(!alive(pid));
    }

    const SAMPLE: Tiles = Tiles {
        edge: Edge::Bottom,
        autohide: false,
        size: 56.0,
        count: 12,
        separators: 1,
    };

    #[test]
    fn the_estimate_falls_inside_the_measured_dock() {
        // Measured with Accessibility on a 1512 x 982 screen: x 254 to 1258, top 896 (the glass
        // at 901), with 11 apps, a separator, 4 minimised windows and the Trash.
        let counted = strip(1512.0, 982.0, 82.0, SAMPLE, || None).unwrap();
        assert_eq!(counted, Rect::new(374.5, 901.0, 763.0, 81.0));
        let all = strip(
            1512.0,
            982.0,
            82.0,
            Tiles {
                count: 16,
                ..SAMPLE
            },
            || None,
        )
        .unwrap();
        assert_eq!((all.x, all.width), (254.5, 1003.0));
    }

    #[test]
    fn the_hit_region_includes_minimised_windows_beyond_the_estimate() {
        // At 43 pt above the bottom, this Mac's Dock accepted hits throughout [126, 1386).
        let tiles = Tiles {
            count: 16,
            ..SAMPLE
        };
        let dock = strip(1512.0, 982.0, 86.0, tiles, || {
            span(1512, |x| (126..1386).contains(&x))
        });
        assert_eq!(dock, Some(Rect::new(126.0, 897.0, 1260.0, 85.0)));
    }

    #[test]
    fn an_ambiguous_hit_region_keeps_the_estimate() {
        for hits in [0..1512, 756..757, 126..1100] {
            let dock = strip(1512.0, 982.0, 86.0, SAMPLE, || {
                span(1512, |x| hits.contains(&x))
            });
            assert_eq!(dock, Some(Rect::new(374.5, 897.0, 763.0, 85.0)));
        }
        assert_eq!(
            span(1511, |x| (126..1386).contains(&x)),
            Some((126.0, 1260.0))
        );
    }

    #[test]
    fn a_dock_elsewhere_or_hidden_gives_no_strip() {
        let skip = || panic!("no need to probe");
        assert_eq!(
            strip(1512.0, 982.0, 0.0, SAMPLE, skip),
            None,
            "another screen"
        );
        let side = Tiles {
            edge: Edge::Left,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, side, skip), None);
        let hidden = Tiles {
            autohide: true,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, hidden, skip), None);
        let crowded = Tiles {
            count: 40,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, crowded, || None), None);
        assert_eq!(
            strip(1512.0, 982.0, 82.0, crowded, || Some((6.0, 1500.0))),
            Some(Rect::new(6.0, 901.0, 1500.0, 81.0))
        );
    }

    #[test]
    fn only_a_dock_that_never_hides_waits_on_the_desktop_behind_a_full_screen_space() {
        assert!(away(false, [false, false]));
        assert!(!away(false, [false, true]), "on another screen");
        assert!(!away(true, [false]));
    }

    fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            frame: Rect::new(x, y, width, height),
            menu_bar: 0.0,
        }
    }

    #[test]
    fn an_exact_strip_stands_on_its_screen_with_the_gap_to_the_edge() {
        let screens = [
            area(0.0, 0.0, 1512.0, 982.0),
            area(1512.0, 0.0, 1920.0, 1080.0),
        ];
        // Measured with Accessibility on this Mac: the bottom strip, its glass 5 pt lower.
        let bottom = place(&screens, Some(Rect::new(254.0, 896.0, 1004.0, 76.0)));
        assert_eq!(bottom, [Some(Rect::new(254.0, 901.0, 1004.0, 81.0)), None]);
        let left = place(&screens, Some(Rect::new(1516.0, 200.0, 76.0, 600.0)));
        assert_eq!(left, [None, Some(Rect::new(0.0, 200.0, 75.0, 600.0))]);
        let right = place(&screens, Some(Rect::new(1430.0, 100.0, 76.0, 700.0)));
        assert_eq!(right, [Some(Rect::new(1435.0, 100.0, 77.0, 700.0)), None]);
        // Hidden: Accessibility puts the strip below the screen, as on a full-screen Space.
        let hidden = place(&screens, Some(Rect::new(254.0, 982.0, 1004.0, 76.0)));
        assert_eq!(hidden, [None, None]);
        // Hidden, with a screen below: the strip lands at the top of that screen.
        let stacked = [
            area(0.0, 0.0, 1512.0, 982.0),
            area(0.0, 982.0, 1920.0, 1080.0),
        ];
        let hidden = place(&stacked, Some(Rect::new(254.0, 982.0, 1004.0, 76.0)));
        assert_eq!(hidden, [None, None]);
        let lower = place(&stacked, Some(Rect::new(254.0, 1976.0, 1004.0, 76.0)));
        assert_eq!(lower, [None, Some(Rect::new(254.0, 999.0, 1004.0, 81.0))]);
        assert_eq!(place(&screens, None), [None, None]);
    }

    #[test]
    fn a_dock_hidden_when_a_display_leaves_returns_to_its_own_screen() {
        let strip = Some(Rect::new(300., 900., 800., 82.));
        let kept = Arc::new(Mutex::new(strip));
        let other = Arc::new(Mutex::new(None));
        remember_strips(&[other, kept.clone()], true);
        *kept.lock().unwrap() = None;
        let new = Arc::new(Mutex::new(None));
        remember_strips(&[kept.clone(), new.clone()], false);
        assert_eq!(*kept.lock().unwrap(), strip);
        assert_eq!(*new.lock().unwrap(), None);
    }

    #[test]
    fn a_late_ax_reply_cannot_restore_a_side_dock_after_support_is_off() {
        let docks = [Arc::new(Mutex::new(None))];
        let screens = [area(0., 0., 1512., 982.)];
        let side = place(&screens, Some(Rect::new(4., 200., 76., 600.)));
        Exact::publish(&docks, side.clone(), true);
        assert!(docks[0].lock().unwrap().is_some());

        // Disabling support clears a side Dock while the next AX read is in flight.
        *docks[0].lock().unwrap() = None;
        Exact::publish(&docks, side, false);
        assert_eq!(*docks[0].lock().unwrap(), None);
    }

    #[test]
    fn a_late_ax_reply_cannot_move_the_dock_to_a_replacement_screen() {
        let new = [Arc::new(Mutex::new(None))];
        let old = [area(0., 0., 1512., 982.)];
        let placed = place(&old, Some(Rect::new(254., 896., 1004., 76.)));
        Exact::publish(&new, placed, false);
        assert_eq!(*new[0].lock().unwrap(), None);
    }

    #[test]
    fn a_stationary_pointer_rests_until_it_moves_leaves_or_returns() {
        let mut exact = Exact {
            last: Some(None),
            ..Exact::default()
        };
        let t = Instant::now();
        let near = Some((700.0, 900.0));
        let edge = Some((700.0, 981.0));
        assert!(exact.needs_read(t, near, false));
        assert!(exact.needs_read(t + SLIDE / 2, near, false));
        assert!(!exact.needs_read(t + SLIDE, near, false));
        assert!(exact.needs_read(t + SLIDE, edge, false));
        assert!(!exact.needs_read(t + SLIDE * 2, edge, false));
        assert!(exact.needs_read(t + SLIDE * 2, None, false));
        assert!(!exact.needs_read(t + SLIDE * 3, None, false));
        assert!(exact.needs_read(t + SLIDE * 3, edge, false));
    }

    #[test]
    fn a_trigger_or_restart_refreshes_a_settled_dock() {
        let mut exact = Exact {
            last: Some(None),
            ..Exact::default()
        };
        let t = Instant::now();
        assert!(!exact.needs_read(t, None, false));
        assert!(exact.needs_read(t, None, true));
        assert!(!exact.needs_read(t + SETTLE, None, false));
        exact.stop();
        assert!(exact.needs_read(t + SETTLE, None, false));
    }

    #[test]
    fn a_hidden_dock_is_read_while_the_pointer_is_near_its_edge() {
        let screens = [
            area(0.0, 0.0, 1512.0, 982.0),
            area(1512.0, 0.0, 1920.0, 1080.0),
        ];
        assert!(near(&screens, Edge::Bottom, (700.0, 900.0)));
        assert!(near(&screens, Edge::Bottom, (2000.0, 1000.0)));
        assert!(!near(&screens, Edge::Bottom, (700.0, 500.0)));
        assert!(near(&screens, Edge::Left, (20.0, 500.0)));
        assert!(near(&screens, Edge::Right, (3400.0, 500.0)));
        assert!(
            !near(&screens, Edge::Right, (1500.0, 500.0)),
            "between the screens"
        );
    }

    #[test]
    fn this_macs_dock_can_be_counted() {
        let tiles = tiles();
        println!("{tiles:?}");
        // Finder, the Trash and a separator are always there.
        assert!(tiles.count >= 2 && tiles.separators >= 1 && tiles.size > 0.0);
    }

    #[test]
    fn trust_changes_publish_after_updating_dock_support() {
        let was_support = SUPPORT.swap(false, Relaxed);
        let was_ax = crate::ax::ON.swap(false, Relaxed);
        let events = std::cell::RefCell::new(Vec::new());
        let run = |on, trusted| {
            events.borrow_mut().clear();
            apply_support(
                on,
                trusted,
                || events.borrow_mut().push("update"),
                || events.borrow_mut().push("publish"),
            );
            events.borrow().clone()
        };

        // Turning support on without trust leaves ax::ON unchanged.
        assert_eq!(run(true, false), ["update"]);
        assert!(supported() && !crate::ax::on());
        // Granting Accessibility publishes after updating.
        assert_eq!(run(true, true), ["update", "publish"]);
        assert!(supported() && crate::ax::on());
        // Redundant checks do not republish.
        assert_eq!(run(true, true), ["update"]);
        // Revoking Accessibility publishes again so Home reflects Estimated.
        assert_eq!(run(true, false), ["update", "publish"]);
        assert!(supported() && !crate::ax::on());

        SUPPORT.store(was_support, Relaxed);
        crate::ax::ON.store(was_ax, Relaxed);
    }
}
