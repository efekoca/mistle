//! macOS system layer. The only crate allowed to call AppKit/CoreGraphics via `objc2`.

#![cfg(target_os = "macos")]

mod ambient;
mod ax;
mod control;
mod crash;
mod dock;
mod games;
mod hide;
mod hit;
mod ipc;
mod launch;
mod lazy;
mod login;
mod menu;
mod overlay;
mod pause;
mod power;
mod purr;
mod render;
mod snow;
pub mod stats;
#[cfg(test)]
mod still;
mod updates;
mod wallpaper;
mod windows;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use effects_core::retry::{RetryBackoff, now_ns};
use effects_core::screens::{Area, Display, DisplayKeys, Placement, Slot, unchanged};
use effects_core::{DENSITIES, Language, Rect, Settings, WINDS, tr, tr_with};
use effects_render::Snow;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSApplicationDidChangeScreenParametersNotification, NSApplicationWillTerminateNotification,
    NSModalResponse, NSScreen, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::{
    CGDisplayModelNumber, CGDisplaySerialNumber, CGDisplayUnitNumber, CGDisplayVendorNumber,
};
use objc2_foundation::{
    NSArray, NSBundle, NSHomeDirectory, NSNotification, NSNotificationCenter, NSNotificationName,
    NSNumber, NSObjectProtocol, NSString, NSSystemClockDidChangeNotification,
    NSSystemTimeZoneDidChangeNotification, NSUserDefaults, ns_string,
};
use objc2_metal::{MTLCommandQueue, MTLCopyAllDevices, MTLCreateSystemDefaultDevice, MTLDevice};
use objc2_quartz_core::CACurrentMediaTime;
use windows::Windows;

pub struct Options {
    /// What to start with; command-line choices may differ from the saved file.
    pub settings: Settings,
    /// Where changes are saved, with the socket Home reaches the agent at beside it; `None` saves
    /// nothing and listens nowhere.
    pub path: Option<PathBuf>,
}

/// Brings an accessory-app alert to the front, then yields focus back to the prior app.
pub(crate) fn run_alert(alert: &NSAlert) -> NSModalResponse {
    let app = NSApplication::sharedApplication(MainThreadMarker::from(alert));
    let previous = (!app.isActive())
        .then(|| NSWorkspace::sharedWorkspace().frontmostApplication())
        .flatten()
        .filter(|other| other.processIdentifier() != std::process::id() as i32);
    app.activate();
    let response = alert.runModal();
    if let Some(previous) = previous {
        app.yieldActivationToApplication(&previous);
        previous.activateWithOptions(NSApplicationActivationOptions::empty());
    }
    response
}

/// The settings file in the user's Application Support folder.
pub fn settings_path() -> PathBuf {
    settings_in(std::env::var_os("HOME").map(PathBuf::from))
}

fn settings_in(home: Option<PathBuf>) -> PathBuf {
    home.filter(|path| path.is_absolute())
        .unwrap_or_else(|| PathBuf::from(NSHomeDirectory().to_string()))
        .join("Library/Application Support/Mistle/settings.json")
}

struct Observers {
    center: Retained<NSNotificationCenter>,
    tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for Observers {
    fn drop(&mut self) {
        for token in &self.tokens {
            unsafe { self.center.removeObserver(token.as_ref()) };
        }
    }
}

fn observe(
    center: Retained<NSNotificationCenter>,
    names: &[&NSNotificationName],
    refresh: fn(),
) -> Observers {
    // Process notifications can arrive on a background thread.
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        DispatchQueue::main().exec_async(refresh);
    });
    let tokens = names
        .iter()
        .map(|name| unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
        })
        .collect();
    Observers { center, tokens }
}

/// Keeps `render::REDUCE_MOTION` in step with the system setting.
fn follow_reduce_motion() -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let read = move || {
        let reduce = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        if render::REDUCE_MOTION.swap(reduce, Relaxed) != reduce {
            stats::event(format!("reduce motion: {reduce}"));
            DispatchQueue::main().exec_async(pause::refresh_motion);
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

/// Speaks `language`, and has what AppKit and Sparkle bring along speak it from the next start on.
/// They would follow the system's language otherwise.
fn speak(language: Language) {
    language.speak();
    if NSBundle::mainBundle().bundleIdentifier().is_some() {
        let languages = NSArray::from_retained_slice(&[NSString::from_str(language.code())]);
        let own = NSUserDefaults::standardUserDefaults();
        unsafe { own.setObject_forKey(Some(&languages), ns_string!("AppleLanguages")) };
    }
}

fn startup_alert(error: &std::io::Error) -> (&'static str, String) {
    if error.kind() == std::io::ErrorKind::AddrInUse {
        (
            tr("Mistle Is Already Running"),
            tr("Look for Mistle in the menu bar.").into(),
        )
    } else {
        (
            tr("Mistle Couldn’t Start"),
            tr_with(
                "Couldn’t access Mistle’s Application Support folder. {0}",
                &[error],
            ),
        )
    }
}

/// Runs the agent until it quits: a status item, and snow over every screen.
pub fn run(options: Options) {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("Cannot start Mistle off the main thread.");
        return;
    };
    stats::name_thread(c"main");
    stats::since_start();
    let settings = options.settings;
    speak(settings.language);
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if options.path.is_some() && !launch::installed(&app) {
        return;
    }
    if let Err(error) = control::install(settings.clone(), options.path.clone()) {
        eprintln!("Cannot start Mistle: {error}");
        if options.path.is_some() && !cfg!(test) {
            let (title, message) = startup_alert(&error);
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&NSString::from_str(title));
            alert.setInformativeText(&NSString::from_str(&message));
            run_alert(&alert);
        }
        return;
    }
    // Only the process holding the socket lock owns the crash marker.
    control::start_reports();
    // Menu bar apps come back only through Accessibility.
    dock::support(mtm, settings.dock_support, false);
    if options.path.is_some() {
        hide::repair();
    }
    let _clock = observe(
        NSNotificationCenter::defaultCenter(),
        &[unsafe { NSSystemClockDidChangeNotification }, unsafe {
            NSSystemTimeZoneDidChangeNotification
        }],
        control::check_break,
    );
    control::check_break();
    let Some(rig) = Rig::new(gpu()) else {
        control::finish_reports();
        eprintln!("Cannot start Mistle: Metal device or command queue unavailable.");
        return;
    };
    hit::load(options.path.clone());
    hit::install(mtm);
    let _menu = menu::install(mtm);
    let _delegate = launch::follow(&app);
    let _reduce_motion = follow_reduce_motion();

    let windows = rig.windows.clone();
    let (name, density) = DENSITIES[settings.density()];
    stats::setup(format!(
        "snow: {name} ({} flakes) · wind {} · {} fps · dock support {}",
        density.flakes,
        WINDS[settings.wind()].0,
        settings.fps(),
        if !settings.dock_support {
            "off"
        } else if ax::ON.load(Relaxed) {
            "exact"
        } else {
            "estimated (no Accessibility)"
        }
    ));
    let mut initial = arrangement(mtm);
    let overlays = build(mtm, &rig, &[]).unwrap_or_else(|| {
        initial.clear();
        Overlays::default()
    });
    let _docks = dock::follow(mtm, overlays.docks);
    render::spawn(
        overlays.links,
        overlays.areas.iter().map(|a| a.frame).collect(),
        overlays.work_areas,
    );
    pause::install(
        Slot::assemble(Vec::new(), overlays.paused).0,
        &control::settings(),
    );
    let _power = power::follow();
    let _games = games::follow();
    windows::set_areas(0, overlays.areas);
    // The first window poll can resume the screens, so apply the thermal limit first.
    power::refresh(move |state| {
        stats::setup(power::describe(state));
        windows::poll(windows, pause::report());
    });
    let _presses = windows::follow_presses(mtm);
    let _screens = follow_screens(mtm, rig, initial);
    let _spaces = observe(
        NSWorkspace::sharedWorkspace().notificationCenter(),
        &[unsafe { NSWorkspaceActiveSpaceDidChangeNotification }],
        control::desktop_changed,
    );
    control::desktop_changed();
    control::tour_once();
    // Queued object and memory writes must reach the disk before the process exits.
    let flush = RcBlock::new(|_: NonNull<NSNotification>| {
        hide::finish();
        hit::flush();
        control::flush_settings();
        control::finish_reports();
    });
    let _flush = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationWillTerminateNotification),
            None,
            None,
            &flush,
        )
    };
    if options.path.is_some() {
        updates::start(mtm);
    }
    app.run();
    control::finish_reports();
}

/// A Mac with two GPUs would keep the fast one, its default, awake for as long as snow falls.
fn gpu() -> Option<Retained<ProtocolObject<dyn MTLDevice>>> {
    MTLCopyAllDevices()
        .iter()
        .find(|gpu| gpu.isLowPower() && !gpu.isRemovable() && !gpu.isHeadless())
        .or_else(|| MTLCreateSystemDefaultDevice())
}

/// What every screen's overlay is made from.
struct Rig {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    windows: Windows,
}

impl Rig {
    fn new(device: Option<Retained<ProtocolObject<dyn MTLDevice>>>) -> Option<Self> {
        let device = device?;
        Some(Self {
            queue: device.newCommandQueue()?,
            device,
            windows: Windows::default(),
        })
    }
}

/// Every screen's overlay, in the order of `NSScreen::screens`.
#[derive(Default)]
struct Overlays {
    areas: Vec<Area>,
    work_areas: Vec<Rect>,
    docks: Vec<Slot<dock::Dock>>,
    paused: Vec<Slot<pause::Screen>>,
    links: Vec<Slot<render::Link>>,
}

pub(crate) fn display(screen: &NSScreen) -> u32 {
    screen
        .deviceDescription()
        .objectForKey(ns_string!("NSScreenNumber"))
        .and_then(|n| n.downcast::<NSNumber>().ok())
        .map_or(0, |n| n.unsignedIntValue())
}

#[derive(Default)]
struct Displays {
    active: Vec<(Retained<NSScreen>, Display, String)>,
    keys: DisplayKeys,
}

thread_local! {
    static DISPLAYS: RefCell<Displays> = RefCell::default();
}

fn identity(screen: &NSScreen) -> Display {
    let id = display(screen);
    Display {
        vendor: CGDisplayVendorNumber(id),
        model: CGDisplayModelNumber(id),
        serial: CGDisplaySerialNumber(id),
        unit: CGDisplayUnitNumber(id),
        id,
    }
}

pub(crate) fn screen_key(screen: &NSScreen) -> String {
    DISPLAYS.with_borrow(|displays| {
        let active = &displays.active;
        if let Some((_, _, key)) = active.iter().find(|(s, _, _)| std::ptr::eq(&**s, screen)) {
            return key.clone();
        }
        let d = identity(screen);
        if let Some((_, _, key)) = active.iter().find(|(_, other, _)| *other == d) {
            return key.clone();
        }
        // A wallpaper query can precede the screen-change notification.
        let before: Vec<_> = active.iter().map(|(_, d, _)| *d).collect();
        let mut now = vec![d];
        now.extend(
            NSScreen::screens(screen.mtm())
                .iter()
                .map(|s| identity(&s))
                .filter(|&other| other != d),
        );
        displays.keys.clone().resolve(&before, &now).swap_remove(0)
    })
}

type Arrangement = Vec<(Placement, String)>;

fn arrangement(mtm: MainThreadMarker) -> Arrangement {
    let screens = NSScreen::screens(mtm);
    let now: Vec<_> = screens.iter().map(|s| identity(&s)).collect();
    let before: Vec<_> =
        DISPLAYS.with_borrow(|old| old.active.iter().map(|(_, d, _)| *d).collect());
    let mut saved = control::settings().display_keys;
    let previous = saved.clone();
    let keys = saved.resolve(&before, &now);
    let displays: Vec<_> = screens
        .iter()
        .zip(now)
        .zip(keys)
        .map(|((s, d), key)| (s, d, key))
        .collect();
    let arrangement = displays
        .iter()
        .map(|(s, d, key)| {
            let f = s.frame();
            let frame = [f.origin.x, f.origin.y, f.size.width, f.size.height];
            ((d.id, frame, s.backingScaleFactor()), key.clone())
        })
        .collect();
    DISPLAYS.set(Displays {
        active: displays,
        keys: saved.clone(),
    });
    if saved != previous {
        control::remember_displays(saved);
    }
    arrangement
}

/// Each screen in window list coordinates, with its menu bar and perchable work area.
/// Keep trees and perches below the camera housing even when the user hides the menu bar.
fn areas(mtm: MainThreadMarker) -> (Vec<Area>, Vec<Rect>) {
    let screens = NSScreen::screens(mtm);
    let main_height = screens.firstObject().map_or(0.0, |s| s.frame().size.height);
    let mut areas = Vec::with_capacity(screens.len());
    let mut work_areas = Vec::with_capacity(screens.len());
    let mut insets = Vec::with_capacity(screens.len());
    for screen in screens.iter() {
        let (frame, visible) = (screen.frame(), screen.visibleFrame());
        let safe_top = screen.safeAreaInsets().top;
        let area = windows::area(frame, visible, main_height);
        let work = windows::perch_area(frame, visible, safe_top);
        insets.push((screen_key(&screen), work.y));
        areas.push(area);
        work_areas.push(work);
    }
    hit::set_top_insets(insets);
    (areas, work_areas)
}

pub(crate) fn refresh_work_areas(mtm: MainThreadMarker) {
    let work_areas = NSScreen::screens(mtm)
        .iter()
        .map(|screen| {
            windows::perch_area(
                screen.frame(),
                screen.visibleFrame(),
                screen.safeAreaInsets().top,
            )
        })
        .collect();
    render::set_work_areas(work_areas);
}

// Measured: about the middle of the refresh interval, clear of the compositor's start.
fn commit_phase(refresh: isize) -> f64 {
    if refresh >= 100 { 0.003 } else { 0.007 }
}

fn refresh_rates(mtm: MainThreadMarker) -> Vec<isize> {
    NSScreen::screens(mtm)
        .iter()
        .map(|screen| screen.maximumFramesPerSecond())
        .collect()
}

/// Builds an overlay, paused until the first poll, for every screen not in `kept`, which says
/// which old screen each one is unchanged from. None while Metal refuses a scene.
fn build(mtm: MainThreadMarker, rig: &Rig, kept: &[Option<usize>]) -> Option<Overlays> {
    let screens = NSScreen::screens(mtm);
    let old = |index: usize| kept.get(index).copied().flatten();
    // Before the first panel, which would otherwise stay behind.
    let mut scenes = (0..screens.len())
        .filter(|&index| old(index).is_none())
        .map(|_| snow::Scene::try_new(&rig.device))
        .collect::<Option<Vec<_>>>()?
        .into_iter();
    let fps = control::FPS.load(Relaxed) as f32;
    let power_scale = f32::from_bits(render::POWER_SCALE.load(Relaxed));
    let weather = render::weather(CACurrentMediaTime());
    let settings = control::settings();
    let (areas, work_areas) = areas(mtm);
    let mut docks = Vec::new();
    let mut paused = Vec::new();
    let mut links = Vec::new();
    for (index, ((screen, area), work_area)) in
        screens.iter().zip(&areas).zip(&work_areas).enumerate()
    {
        if let Some(old) = old(index) {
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
            weather.density,
            fps,
        );
        // CGWindowBounds gives us a rectangle. Use the standard titled window
        // radius for this generation of AppKit, once per screen.
        if objc2::available!(macos = 26.0) {
            snow.set_window_corner_radius(16.0);
        }
        snow.set_wind(weather.wind);
        snow.set_flakes(settings.flake_mode(), settings.flake_size());
        snow.set_power_scale(power_scale);
        let scene = scenes.next()?;
        scene.set_tree_gifts(settings.tree_gifts());
        let refresh = screen.maximumFramesPerSecond();
        let phase = commit_phase(refresh);
        stats::setup(format!(
            "screen {}x{} pt @{scale}x · max {refresh} fps · commit phase +{} ms",
            frame.size.width,
            frame.size.height,
            phase * 1e3
        ));
        let key = screen_key(&screen);
        let gate = Arc::new(AtomicBool::new(true));
        let pausing = Arc::new(AtomicBool::new(true));
        let enabled = Arc::new(AtomicBool::new(true));
        let ready = target.ready.clone();
        let dock = Arc::new(Mutex::new(None));
        docks.push(Slot::New(dock.clone()));
        let ticker = render::Ticker::new(render::ScreenRender {
            queue: rig.queue.clone(),
            screen: Cell::new(index),
            key: Arc::from(key.as_str()),
            previous_pointer: Cell::default(),
            hover: Cell::new(None),
            target,
            ambient: RefCell::default(),
            scene,
            snow: RefCell::new(snow),
            plow: RefCell::default(),
            visit: RefCell::default(),
            weather: Cell::new(weather),
            reduce_motion: Cell::new(false),
            power_scale: Cell::new(power_scale),
            windows: rig.windows.clone(),
            local: RefCell::default(),
            dock,
            frame: Cell::new(area.frame),
            work_area: Cell::new(*work_area),
            phase: Cell::new(phase),
            refresh: Cell::new(refresh as f32),
            following: Cell::new(false),
            interval: Cell::new(1.0 / f64::from(fps)),
            last_commit: Cell::new(0.0),
            paused: gate.clone(),
            pausing: pausing.clone(),
            enabled: enabled.clone(),
        });
        let link = unsafe { screen.displayLinkWithTarget_selector(&ticker, sel!(tick:)) };
        link.setPreferredFrameRateRange(render::frame_rate(fps));
        paused.push(Slot::New(pause::Screen::new(
            key,
            panel,
            overlay::sentinel(mtm, frame),
            ambient::Motion::new(rig.device.clone()),
            link.clone(),
            pause::Gates {
                paused: gate,
                pausing,
                enabled,
                ready,
            },
        )));
        links.push(Slot::New((link, ticker)));
    }
    Some(Overlays {
        areas,
        work_areas,
        docks,
        paused,
        links,
    })
}

struct Screens {
    rig: Rig,
    current: RefCell<Arrangement>,
    number: Cell<u64>,
    later: RefCell<Later>,
}

/// One later try at most, however often the screens change until then.
struct Later {
    backoff: RetryBackoff,
    due: Option<u64>,
}

impl Default for Later {
    fn default() -> Self {
        Self {
            backoff: RetryBackoff::REFUSED,
            due: None,
        }
    }
}

impl Later {
    /// When the next try is due and in how long, unless one is waited for.
    fn after_failure(&mut self, now: u64) -> Option<(u64, Duration)> {
        if self.due.is_some() {
            return None;
        }
        let delay = Duration::from_nanos(self.backoff.record_failure(now));
        self.due = self.backoff.next_retry_ns();
        Some((self.due?, delay))
    }

    /// Whether the try of that time is still wanted, which it is once.
    fn is_wanted(&mut self, due: u64) -> bool {
        self.due.take_if(|next| *next == due).is_some()
    }
}

impl Screens {
    /// Builds overlays anew when a screen is added, removed, moved, resized or rescaled: for the
    /// screens that changed, whose piles start over. Unchanged screens keep their overlays and
    /// piles. Other changes, such as the menu bar's, only refresh the screens' areas.
    fn refresh(self: &Rc<Self>, mtm: MainThreadMarker) {
        let now = arrangement(mtm);
        let number = self.number.get();
        if *self.current.borrow() == now {
            self.later.take();
            let (areas, work_areas) = areas(mtm);
            windows::set_areas(number, areas);
            render::set_work_areas(work_areas);
            render::set_rates(refresh_rates(mtm));
            return;
        }
        let kept = unchanged(&self.current.borrow(), &now);
        let Some(overlays) = build(mtm, &self.rig, &kept) else {
            self.try_later(mtm);
            return;
        };
        self.later.take();
        let number = number + 1;
        self.number.set(number);
        self.current.replace(now);
        let frames = overlays.areas.iter().map(|a| a.frame).collect();
        windows::set_areas(number, overlays.areas);
        dock::replace(mtm, overlays.docks);
        pause::replace(number, overlays.paused);
        render::replace(overlays.links, frames, overlays.work_areas);
        render::set_rates(refresh_rates(mtm));
        control::screens_changed(mtm);
    }

    fn try_later(self: &Rc<Self>, mtm: MainThreadMarker) {
        let Some((due, delay)) = self.later.borrow_mut().after_failure(now_ns()) else {
            return;
        };
        eprintln!("Could not prepare the snow. Trying again in {delay:?}.");
        let screens = MainThreadBound::new(self.clone(), mtm);
        let when = DispatchTime::try_from(delay).expect("short delay");
        let _ = DispatchQueue::main().after(when, move || {
            let mtm = MainThreadMarker::new().expect("main queue");
            let screens = screens.get(mtm);
            if screens.later.borrow_mut().is_wanted(due) {
                screens.refresh(mtm);
            }
        });
    }
}

/// Keep the observer alive.
fn follow_screens(
    mtm: MainThreadMarker,
    rig: Rig,
    initial: Arrangement,
) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let screens = Rc::new(Screens {
        rig,
        current: RefCell::new(initial),
        number: Cell::new(0),
        later: RefCell::default(),
    });
    if screens.current.borrow().is_empty() {
        // Metal refused the snow at launch.
        screens.refresh(mtm);
    }
    let block = RcBlock::new(move |_: NonNull<NSNotification>| screens.refresh(mtm));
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
    fn missing_or_relative_home_uses_the_system_home_directory() {
        let fallback = settings_in(None);
        assert!(fallback.is_absolute());
        assert_eq!(settings_in(Some("relative".into())), fallback);
        assert_eq!(
            settings_in(Some("/tmp/profile".into())),
            PathBuf::from("/tmp/profile/Library/Application Support/Mistle/settings.json")
        );
    }

    #[test]
    fn the_only_gpu_is_the_default_one() {
        if MTLCopyAllDevices().count() == 1 {
            let id =
                |gpu: Option<Retained<ProtocolObject<dyn MTLDevice>>>| gpu.unwrap().registryID();
            assert_eq!(id(gpu()), id(MTLCreateSystemDefaultDevice()));
        }
    }

    #[test]
    fn no_metal_device_prevents_overlay_startup() {
        assert!(Rig::new(None).is_none());
    }

    #[test]
    fn displays_that_came_up_leave_no_old_try_behind() {
        let mut later = Later::default();
        let mut now = 0;
        for _ in 0..5 {
            now = later.after_failure(now).unwrap().0;
            assert!(later.is_wanted(now) && !later.is_wanted(now));
        }
        let (old, delay) = later.after_failure(now).unwrap();
        assert_eq!(delay, Duration::from_secs(60));
        assert_eq!(later.after_failure(now), None, "a second try for one wait");

        later = Later::default();
        let (next, delay) = later.after_failure(now + 1).unwrap();
        assert_eq!(delay, Duration::from_secs(2));
        assert!(!later.is_wanted(old));
        assert!(later.is_wanted(next));
    }

    #[test]
    fn startup_alert_distinguishes_an_existing_instance_from_folder_errors() {
        let running =
            std::io::Error::new(std::io::ErrorKind::AddrInUse, "another agent is listening");
        let (title, body) = startup_alert(&running);
        assert_eq!(title, "Mistle Is Already Running");
        assert!(body.contains("menu bar"));

        let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "permission denied");
        let (title, body) = startup_alert(&denied);
        assert_eq!(title, "Mistle Couldn’t Start");
        assert!(body.contains("permission denied"));
    }

    #[test]
    fn commit_phase_switches_at_100_hz() {
        for refresh in [48, 60, 99] {
            assert_eq!(commit_phase(refresh), 0.007);
        }
        for refresh in [100, 120, 144] {
            assert_eq!(commit_phase(refresh), 0.003);
        }
    }
}
