//! Where the Dock is, without Accessibility permission. Its edge and thickness come from the
//! screen's visible frame; its length from the Dock's settings and the running apps, counted short:
//! a pile that stops before the Dock's ends is better than one past them. Minimised windows can't
//! be counted this way.

use std::ptr::NonNull;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use effects_core::Rect;

use crate::Slot;
use crate::windows::Area;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSApplicationDidChangeScreenParametersNotification,
    NSRunningApplication, NSScreen, NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidLaunchApplicationNotification, NSWorkspaceDidTerminateApplicationNotification,
};
use objc2_foundation::{
    NSArray, NSDistributedNotificationCenter, NSNotification, NSNotificationCenter,
    NSObjectNSKeyValueCoding, NSObjectProtocol, NSString, NSUserDefaults, ns_string,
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
/// above the bottom, in the screen's coordinates. `None` when the Dock is not along this bottom, or
/// too full to estimate: macOS then shrinks its tiles below the set size.
pub(crate) fn strip(width: f64, height: f64, inset: f64, tiles: Tiles) -> Option<Rect> {
    if tiles.edge != Edge::Bottom || tiles.autohide || inset <= 0.0 {
        return None;
    }
    // Measured once, at tile size 56 on macOS 27: tiles 4 pt apart, 27 pt separators, 8 pt at each
    // end, and the Dock's list 4 pt above the visible frame. Spacing scales down only, so that other
    // sizes err short.
    let k = (tiles.size / 56.0).min(1.0);
    let length =
        16.0 * k + tiles.count as f64 * (tiles.size + 4.0 * k) + tiles.separators as f64 * 27.0 * k;
    if length > width {
        return None;
    }
    let top = height - inset - 4.0 + GLASS;
    Some(Rect::new((width - length) / 2.0, top, length, height - top))
}

/// Reads the Dock's settings and counts Finder, the kept apps that aren't spacers, other running
/// apps, kept folders and the Trash.
pub(crate) fn tiles() -> Tiles {
    let prefs = NSUserDefaults::initWithSuiteName(
        NSUserDefaults::alloc(),
        Some(ns_string!("com.apple.dock")),
    )
    .expect("Dock settings");
    let strings = |key: &str, path: &NSString| -> Vec<String> {
        let Some(list) = prefs.arrayForKey(&NSString::from_str(key)) else {
            return Vec::new();
        };
        let values = list.valueForKeyPath(path);
        values
            .and_then(|v| v.downcast::<NSArray>().ok())
            .map(|v| {
                v.iter()
                    .map(|s| {
                        s.downcast::<NSString>()
                            .map_or_else(|_| String::new(), |s| s.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let types = strings("persistent-apps", ns_string!("tile-type"));
    let kept = strings("persistent-apps", ns_string!("tile-data.bundle-identifier"));
    let apps = types.iter().filter(|t| !t.contains("spacer")).count();
    let others = strings("persistent-others", ns_string!("tile-type")).len();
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

/// Each screen's Dock, in the order of `NSScreen::screens` and the poller's areas.
static DOCKS: Mutex<Vec<Dock>> = Mutex::new(Vec::new());
/// What the exact path needs from the main thread: the Dock's process and settings, and whether
/// something changed that may have moved it.
static PID: AtomicI32 = AtomicI32::new(0);
static EDGE: AtomicU8 = AtomicU8::new(Edge::Bottom as u8);
static AUTOHIDE: AtomicBool = AtomicBool::new(false);
static STALE: AtomicBool = AtomicBool::new(true);

/// Estimates each screen's Dock, or has the poller read it exactly.
pub(crate) fn update(mtm: MainThreadMarker) {
    let tiles = tiles();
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
    if crate::ax::on() {
        STALE.store(true, Relaxed);
        crate::windows::poll_now();
        return;
    }
    let docks = DOCKS.lock().unwrap();
    for (screen, dock) in NSScreen::screens(mtm).iter().zip(docks.iter()) {
        let (f, v) = (screen.frame(), screen.visibleFrame());
        let inset = v.origin.y - f.origin.y;
        *dock.lock().unwrap() = strip(f.size.width, f.size.height, inset, tiles);
    }
}

/// Dock support is chosen; it takes effect once the permission is granted.
static SUPPORT: AtomicBool = AtomicBool::new(false);

/// Dock support: the exact strip, Docks on the sides or hiding, and minimised windows, through
/// Accessibility. Only the user's own menu choice may `ask` for the permission.
pub(crate) fn support(mtm: MainThreadMarker, on: bool, ask: bool) {
    SUPPORT.store(on, Relaxed);
    let granted = on
        && if ask {
            crate::ax::ask()
        } else {
            crate::ax::trusted()
        };
    if crate::ax::ON.swap(granted, Relaxed) != granted {
        crate::stats::event(format!(
            "dock support: {}",
            if granted { "exact" } else { "estimated" }
        ));
    }
    update(mtm);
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

/// Finds the Dock again after it quits, on the window poller's thread: not every system says when
/// it starts again (macOS 14 does not).
#[derive(Default)]
pub(crate) struct Watch {
    next: Option<Instant>,
}

impl Watch {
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
    sliding_until: Option<Instant>,
    settling_until: Option<Instant>,
}

/// How long to keep reading the Dock after a trigger or a change: it animates as tiles come and go,
/// and one reading can catch it halfway.
const SETTLE: Duration = Duration::from_secs(1);

impl Exact {
    /// Reads the Dock again when something may have moved it: an app started or quit, the screens
    /// or the Space changed, `windows_changed` (a minimised window has a tile too), or, for a
    /// Dock that hides, the pointer near its edge. Returns whether it keeps reading: the Dock may be
    /// moving.
    pub fn follow(
        &mut self,
        areas: &[Area],
        pointer: Option<(f64, f64)>,
        windows_changed: bool,
    ) -> bool {
        let now = Instant::now();
        let edge = match EDGE.load(Relaxed) {
            1 => Edge::Left,
            2 => Edge::Right,
            _ => Edge::Bottom,
        };
        if AUTOHIDE.load(Relaxed) && pointer.is_some_and(|p| near(areas, edge, p)) {
            self.sliding_until = Some(now + SLIDE);
        }
        if STALE.swap(false, Relaxed) || windows_changed {
            self.settling_until = Some(now + SETTLE);
        }
        let reading = |e: &Self| {
            [e.sliding_until, e.settling_until]
                .iter()
                .any(|t| t.is_some_and(|t| now < t))
        };
        if !(reading(self) || self.last.is_none()) {
            return false;
        }
        let strip = crate::ax::dock_strip(PID.load(Relaxed));
        if self.last != Some(strip) {
            crate::stats::event(format!("dock (exact): strip {strip:?}"));
            self.last = Some(strip);
            self.settling_until = Some(now + SETTLE);
        }
        let placed = place(areas, strip);
        for (dock, at) in DOCKS.lock().unwrap().iter().zip(placed) {
            *dock.lock().unwrap() = at;
        }
        reading(self)
    }

    /// Forgets the last reading, so that turning the exact path on again reads at once.
    pub fn stop(&mut self) {
        self.last = None;
    }
}

/// Keeps each screen's Dock current: when apps start or quit, and when the screens or the Space
/// change.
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
        let counted = strip(1512.0, 982.0, 82.0, SAMPLE).unwrap();
        assert_eq!(counted, Rect::new(374.5, 901.0, 763.0, 81.0));
        let all = strip(
            1512.0,
            982.0,
            82.0,
            Tiles {
                count: 16,
                ..SAMPLE
            },
        )
        .unwrap();
        assert_eq!((all.x, all.width), (254.5, 1003.0));
    }

    #[test]
    fn a_dock_elsewhere_or_hidden_gives_no_strip() {
        assert_eq!(strip(1512.0, 982.0, 0.0, SAMPLE), None, "another screen");
        let side = Tiles {
            edge: Edge::Left,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, side), None);
        let hidden = Tiles {
            autohide: true,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, hidden), None);
        let crowded = Tiles {
            count: 40,
            ..SAMPLE
        };
        assert_eq!(strip(1512.0, 982.0, 82.0, crowded), None);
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
}
