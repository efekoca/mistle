//! macOS system layer. The only crate allowed to call AppKit/CoreGraphics via `objc2`.

mod ax;
mod control;
mod dock;
mod hit;
mod ipc;
mod menu;
mod overlay;
mod pause;
mod piles;
mod render;
mod snow;
pub mod stats;
#[cfg(test)]
mod still;
mod wallpaper;
mod windows;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use effects_core::{DENSITIES, Settings, WINDS};
use effects_render::Snow;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy,
    NSApplicationDidChangeScreenParametersNotification, NSScreen, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{CGDisplayModelNumber, CGDisplaySerialNumber, CGDisplayVendorNumber};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNumber, NSObjectProtocol, ns_string,
};
use objc2_metal::{MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice};
use objc2_quartz_core::CAFrameRateRange;
use windows::Windows;

pub struct Options {
    pub fps: f32,
    /// What to start with; command-line choices may differ from the saved file.
    pub settings: Settings,
    /// Where changes are saved, with the socket Home reaches the agent at beside it; `None` saves
    /// nothing and listens nowhere.
    pub path: Option<PathBuf>,
}

/// The settings file in the user's Application Support folder.
pub fn settings_path() -> PathBuf {
    let home = std::env::var_os("HOME").expect("HOME");
    PathBuf::from(home).join("Library/Application Support/Mistle/settings.json")
}

/// Keeps `render::REDUCE_MOTION` in step with the system setting.
fn follow_reduce_motion() -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let read = move || {
        let reduce = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        if render::REDUCE_MOTION.swap(reduce, Relaxed) != reduce {
            stats::event(format!("reduce motion: {reduce}"));
        }
    };
    read();
    let block = RcBlock::new(move |_: NonNull<NSNotification>| read());
    unsafe {
        workspace
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                None,
                None,
                &block,
            )
    }
}

/// Runs the agent until it quits: a status item, and snow over every screen.
pub fn run(options: Options) {
    let mtm = MainThreadMarker::new().expect("run on the main thread");
    stats::name_thread(c"main");
    stats::since_start();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let settings = options.settings;
    control::install(settings.clone(), options.path.clone());
    dock::support(mtm, settings.dock_support, false);
    hit::load(options.path.clone());
    hit::install(mtm);
    let _menu = menu::install(mtm);
    let _reduce_motion = follow_reduce_motion();

    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let windows = Windows::default();
    let (name, density) = DENSITIES[settings.density()];
    stats::SETUP.lock().unwrap().push(format!(
        "snow: {name} ({} flakes) · wind {} · {} fps · dock support {}",
        density.flakes,
        WINDS[settings.wind()].0,
        options.fps,
        if !settings.dock_support {
            "off"
        } else if ax::ON.load(Relaxed) {
            "exact"
        } else {
            "estimated (no Accessibility)"
        }
    ));
    let rig = Rig {
        device,
        queue,
        windows: windows.clone(),
        fps: options.fps,
    };
    let overlays = build(mtm, &rig, &[]);
    let _docks = dock::follow(mtm, overlays.docks);
    render::spawn(
        overlays.links,
        overlays.areas.iter().map(|a| a.frame).collect(),
    );
    pause::install(
        Slot::assemble(Vec::new(), overlays.paused).0,
        settings.paused,
        &settings.screens_off,
    );
    windows::set_areas(0, overlays.areas);
    windows::poll(windows, pause::report());
    let _presses = windows::follow_presses(mtm);
    let _screens = follow_screens(mtm, rig);
    control::tour_once();
    app.run();
}

/// What every screen's overlay is made from.
struct Rig {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    windows: Windows,
    fps: f32,
}

/// Every screen's overlay, in the order of `NSScreen::screens`.
struct Overlays {
    areas: Vec<windows::Area>,
    docks: Vec<Slot<dock::Dock>>,
    paused: Vec<Slot<pause::Screen>>,
    links: Vec<Slot<render::Link>>,
}

/// A screen's piece of an overlay after the screens change: kept from the old screen at an index,
/// when that screen is unchanged, or new.
pub(crate) enum Slot<T> {
    Kept(usize),
    New(T),
}

impl<T> Slot<T> {
    /// The pieces in the order of `slots`, kept ones taken from `old`; and the old ones left over.
    pub fn assemble(old: Vec<T>, slots: Vec<Self>) -> (Vec<T>, Vec<T>) {
        let mut old: Vec<Option<T>> = old.into_iter().map(Some).collect();
        let pieces = slots
            .into_iter()
            .map(|slot| match slot {
                Slot::Kept(i) => old[i].take().expect("each old piece kept once"),
                Slot::New(piece) => piece,
            })
            .collect();
        (pieces, old.into_iter().flatten().collect())
    }
}

/// A screen's display, frame and scale.
type Placement = (u32, [f64; 4], f64);

/// For each screen of `now`, the screen of `before` it is unchanged from, if any.
fn unchanged(before: &[Placement], now: &[Placement]) -> Vec<Option<usize>> {
    now.iter()
        .map(|screen| before.iter().position(|b| b == screen))
        .collect()
}

pub(crate) fn display(screen: &NSScreen) -> u32 {
    screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))
        .and_then(|n| n.downcast::<NSNumber>().ok())
        .map_or(0, |n| n.unsignedIntValue())
}

/// Names a screen's display across replugging and launches: its vendor, model and serial number.
/// Two alike displays without a serial number share one.
pub(crate) fn screen_key(screen: &NSScreen) -> String {
    let id = display(screen);
    format!(
        "{:x}-{:x}-{:x}",
        CGDisplayVendorNumber(id),
        CGDisplayModelNumber(id),
        CGDisplaySerialNumber(id)
    )
}

/// Each screen's display, frame and scale: what tells one arrangement of the screens from another.
fn arrangement(mtm: MainThreadMarker) -> Vec<Placement> {
    NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.frame();
            let frame = [f.origin.x, f.origin.y, f.size.width, f.size.height];
            (display(&s), frame, s.backingScaleFactor())
        })
        .collect()
}

/// Each screen in window list coordinates, with its menu bar.
fn areas(mtm: MainThreadMarker) -> Vec<windows::Area> {
    let screens = NSScreen::screens(mtm);
    let main_height = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
    screens
        .iter()
        .map(|screen| windows::Area::new(screen.frame(), screen.visibleFrame(), main_height))
        .collect()
}

/// Builds an overlay, paused until the first poll, for every screen not in `kept`, which says
/// which old screen each one is unchanged from.
fn build(mtm: MainThreadMarker, rig: &Rig, kept: &[Option<usize>]) -> Overlays {
    let fps = rig.fps;
    let density = control::DENSITY.load(Relaxed);
    let wind = control::WIND.load(Relaxed);
    let areas = areas(mtm);
    let mut docks = Vec::new();
    let mut paused = Vec::new();
    let mut links = Vec::new();
    for (index, (screen, area)) in NSScreen::screens(mtm).iter().zip(&areas).enumerate() {
        if let Some(old) = kept.get(index).copied().flatten() {
            docks.push(Slot::Kept(old));
            paused.push(Slot::Kept(old));
            links.push(Slot::Kept(old));
            continue;
        }
        let frame = screen.frame();
        let scale = screen.backingScaleFactor();
        let pixels = CGSize::new(frame.size.width * scale, frame.size.height * scale);
        let target = overlay::Target::new(&rig.device, pixels, scale);
        let panel = overlay::panel(mtm, frame, &target.layer);
        let mut snow = Snow::new(
            frame.size.width as f32,
            frame.size.height as f32,
            DENSITIES[density].1,
            fps,
        );
        snow.set_wind(WINDS[wind].1);
        let scene = snow::Scene::new(&rig.device, &rig.queue, snow.params());
        // Measured: about the middle of the refresh interval, clear of the compositor's start.
        let refresh = screen.maximumFramesPerSecond();
        let phase = if refresh >= 100 { 0.003 } else { 0.007 };
        stats::SETUP.lock().unwrap().push(format!(
            "screen {}x{} pt @{scale}x · max {refresh} fps · commit phase +{} ms",
            frame.size.width,
            frame.size.height,
            phase * 1e3
        ));
        let key = screen_key(&screen);
        let gate = Arc::new(AtomicBool::new(true));
        let dock = Arc::new(Mutex::new(None));
        docks.push(Slot::New(dock.clone()));
        let ticker = render::Ticker::new(render::ScreenRender {
            queue: rig.queue.clone(),
            screen: Cell::new(index),
            key: key.clone(),
            hover: Cell::new(None),
            target,
            scene,
            snow: RefCell::new(snow),
            density: Cell::new(density),
            wind: Cell::new(wind),
            reduce_motion: Cell::new(false),
            windows: rig.windows.clone(),
            dock,
            frame: Cell::new(area.frame),
            phase,
            interval: 1.0 / fps as f64,
            last_commit: Cell::new(0.0),
            paused: gate.clone(),
        });
        let link = unsafe { screen.displayLinkWithTarget_selector(&ticker, sel!(tick:)) };
        link.setPreferredFrameRateRange(CAFrameRateRange {
            minimum: fps,
            maximum: fps,
            preferred: fps,
        });
        paused.push(Slot::New(pause::Screen::new(
            key,
            panel,
            overlay::sentinel(mtm, frame),
            link.clone(),
            gate,
        )));
        links.push(Slot::New((link, ticker)));
    }
    Overlays {
        areas,
        docks,
        paused,
        links,
    }
}

/// Builds overlays anew when a screen is added, removed, moved, resized or rescaled: for the
/// screens that changed, whose piles start over. Unchanged screens keep their overlays and piles.
/// Other changes, such as the menu bar's, only refresh the screens' areas. Keep the observer
/// alive.
fn follow_screens(
    mtm: MainThreadMarker,
    rig: Rig,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let current = RefCell::new(arrangement(mtm));
    let number = Cell::new(0);
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        let now = arrangement(mtm);
        if *current.borrow() == now {
            windows::set_areas(number.get(), areas(mtm));
            return;
        }
        let kept = unchanged(&current.borrow(), &now);
        current.replace(now);
        number.set(number.get() + 1);
        let overlays = build(mtm, &rig, &kept);
        let frames = overlays.areas.iter().map(|a| a.frame).collect();
        windows::set_areas(number.get(), overlays.areas);
        dock::replace(mtm, overlays.docks);
        pause::replace(number.get(), overlays.paused);
        render::replace(overlays.links, frames);
        control::screens_changed(mtm);
    });
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidChangeScreenParametersNotification),
            None,
            None,
            &block,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unchanged_screens_keep_their_overlays() {
        let built_in = (1, [0.0, 0.0, 1512.0, 982.0], 2.0);
        let external = (2, [1512.0, 0.0, 2560.0, 1440.0], 1.0);
        let both = [built_in, external];
        // Plugged in, then unplugged: the built-in screen stays.
        assert_eq!(unchanged(&[built_in], &both), [Some(0), None]);
        assert_eq!(unchanged(&both, &[built_in]), [Some(0)]);
        // Listed in another order.
        assert_eq!(unchanged(&both, &[external, built_in]), [Some(1), Some(0)]);
        // Rescaled, moved, or another display in the same place.
        for other in [
            (2, external.1, 2.0),
            (2, [-2560.0, 0.0, 2560.0, 1440.0], 1.0),
            (3, external.1, 1.0),
        ] {
            assert_eq!(unchanged(&both, &[built_in, other]), [Some(0), None]);
        }
    }

    #[test]
    fn kept_pieces_come_from_the_old_screens_and_the_rest_are_left_over() {
        let slots = vec![Slot::Kept(2), Slot::New("d"), Slot::Kept(0)];
        let (pieces, left) = Slot::assemble(vec!["a", "b", "c"], slots);
        assert_eq!(pieces, ["c", "d", "a"]);
        assert_eq!(left, ["b"]);
    }
}
