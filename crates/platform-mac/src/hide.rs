//! "Hide Everything Else": other apps' windows, the desktop's icons and widgets, the Dock and the
//! menu bar go out of sight, until Esc or a switch to another app brings them back.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use dispatch2::{DispatchQueue, DispatchTime, MainThreadBound};
use effects_core::panel::Action;
use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy as Policy,
    NSApplicationDidChangeScreenParametersNotification, NSApplicationDidResignActiveNotification,
    NSApplicationPresentationOptions as Options, NSBackingStoreType, NSColor, NSEvent, NSEventType,
    NSPanel, NSRunningApplication, NSScreen, NSWindowStyleMask, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGWindowLevelKey;
use objc2_foundation::{
    NSArray, NSDictionary, NSMutableDictionary, NSNotificationCenter, NSNumber, NSProcessInfo,
    NSString, NSUserDefaults, ns_string,
};

use crate::{Observers, ax, dock, games, menu, observe, overlay, pause, windows};

const ESCAPE: u16 = 53;
/// How long to wait for an app to come to the front or to show its windows.
const PATIENCE: Duration = Duration::from_millis(250);
const STEP: Duration = Duration::from_millis(10);
/// How long the bar stays after the pointer has left it.
const STAY: Duration = Duration::from_secs(4);
/// How long, and how often, to try to get the menu bar back for an app that launches.
const LAUNCH: Duration = Duration::from_secs(30);
const TRIES: u32 = 3;

define_class!(
    /// Hears Esc, and keeps a click on the wallpaper from bringing Finder to the front.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleCurtain"]
    struct Curtain;

    impl Curtain {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool { true }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if event.keyCode() == ESCAPE {
                end();
            }
        }

        // `mouseDown:` misses the first click on a curtain that isn't key.
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if event.r#type() == NSEventType::LeftMouseDown {
                self.take_keys();
                show_bar();
            }
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
        }
    }
);

impl Curtain {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let curtain: Retained<Self> = unsafe {
            msg_send![Self::alloc(mtm),
                initWithContentRect: frame, styleMask: style, backing: NSBackingStoreType::Buffered, defer: false
            ]
        };
        overlay::lay(&curtain, CGWindowLevelKey::DesktopIconWindowLevelKey, 1);
        curtain.setIgnoresMouseEvents(false);
        // Fully clear, the window server would pass clicks through.
        curtain.setBackgroundColor(Some(&NSColor::colorWithWhite_alpha(0.0, 1.0 / 255.0)));
        curtain.setTitle(ns_string!(
            "Everything else is hidden. Press Escape to show it again."
        ));
        curtain
    }

    /// An alert of macOS takes the keys without AppKit hearing of it: to AppKit the curtain stays
    /// key, and it asks for nothing until the curtain has been away.
    fn take_keys(&self) {
        self.orderOut(None);
        self.orderFrontRegardless();
        self.makeKeyWindow();
    }
}

/// A hidden app. Once it has quit, another one can get its number.
#[derive(Clone, Copy, Debug, PartialEq)]
struct App {
    pid: i32,
    started: Option<u64>,
}

impl App {
    fn new(pid: i32) -> Self {
        let started = games::started(pid);
        Self { pid, started }
    }

    fn still_runs(&self) -> bool {
        *self == Self::new(self.pid)
    }

    fn show(&self) {
        if self.still_runs() {
            set_hidden(&self.pid, false);
        }
    }

    /// How it is noted for after a crash, unless macOS doesn't tell which one it is.
    fn note(&self) -> Option<String> {
        Some(format!("{} {}", self.pid, self.started?))
    }

    fn noted(note: &str) -> Option<Self> {
        let (pid, started) = note.split_once(' ')?;
        Some(Self {
            pid: pid.parse().ok()?,
            started: Some(started.parse().ok()?),
        })
    }
}

struct Away {
    /// The apps hidden, front to back; `None` until Mistle is in front.
    apps: Option<Vec<App>>,
    /// The app in use before.
    front: Option<i32>,
    curtains: Vec<Retained<Curtain>>,
    bar: menu::Bar,
    /// When the bar was last asked for.
    asked: Cell<Instant>,
    _follow: [Observers; 3],
}

thread_local! {
    static AWAY: RefCell<Option<Away>> = const { RefCell::new(None) };
    /// The apps that still have to come back, front to back.
    static LEFT: RefCell<Vec<App>> = const { RefCell::new(Vec::new()) };
    static NOTED: Cell<bool> = const { Cell::new(false) };
}

fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("main thread")
}

fn after(delay: Duration, f: impl FnOnce() + Send + 'static) {
    let when = DispatchTime::try_from(delay).expect("short delay");
    let _ = DispatchQueue::main().after(when, f);
}

/// Runs `then` as soon as it is `ready`, or when it doesn't get there.
fn once(ready: fn() -> bool, since: Instant, then: impl FnOnce() + Send + 'static) {
    if ready() || since.elapsed() > PATIENCE {
        then();
    } else {
        after(STEP, move || once(ready, since, then));
    }
}

fn in_front() -> Option<i32> {
    let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    Some(front.processIdentifier()).filter(|&pid| pid != std::process::id() as i32)
}

pub(crate) fn active() -> bool {
    AWAY.with_borrow(Option::is_some)
}

pub(crate) fn start(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    // macOS gives Mistle the front when it opens, and goes on counting it as an accessory app for
    // as long as it stays there. So the app whose menus are up takes the front once more first.
    if !active()
        && app.isActive()
        && let Some(front) = NSWorkspace::sharedWorkspace().menuBarOwningApplication()
    {
        hand_over(&app, &front.processIdentifier());
    }
    begin(Instant::now());
}

/// Starts as soon as another app is in front.
fn begin(since: Instant) {
    if active() {
        return;
    }
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    if app.isActive() && since.elapsed() < PATIENCE {
        after(STEP, move || begin(since));
        return;
    }
    AWAY.set(Some(Away {
        apps: None,
        front: in_front(),
        curtains: Vec::new(),
        bar: menu::Bar::new(mtm, choose),
        asked: Cell::new(Instant::now()),
        _follow: [
            observe(
                NSNotificationCenter::defaultCenter(),
                &[unsafe { NSApplicationDidResignActiveNotification }],
                end,
            ),
            observe(
                NSNotificationCenter::defaultCenter(),
                &[unsafe { NSApplicationDidChangeScreenParametersNotification }],
                cover,
            ),
            observe(
                NSWorkspace::sharedWorkspace().notificationCenter(),
                &[unsafe { NSWorkspaceActiveSpaceDidChangeNotification }],
                follow_space,
            ),
        ],
    }));
    // When the app that was in front hides, macOS brings the next one forward even though an
    // accessory app is before it. Only an ordinary app keeps its place.
    app.setActivationPolicy(Policy::Regular);
    // macOS 27 doesn't listen to `activate` after a key press.
    #[expect(deprecated)]
    app.activateIgnoringOtherApps(true);
    cover();
    clear(Instant::now());
}

/// Lays a curtain on each display, now and when the displays change.
fn cover() {
    let mtm = main_thread();
    let screens = NSScreen::screens(mtm);
    let frames = || screens.iter().map(|screen| screen.frame());
    let covers = |away: &Away| away.curtains.iter().map(|c| c.frame()).eq(frames());
    if AWAY.with_borrow(|away| away.as_ref().is_none_or(covers)) {
        return;
    }
    let curtains: Vec<_> = frames().map(|frame| Curtain::new(mtm, frame)).collect();
    for curtain in &curtains {
        curtain.orderFrontRegardless();
    }
    let before = AWAY.with_borrow_mut(|away| {
        let away = away.as_mut()?;
        Some(std::mem::replace(&mut away.curtains, curtains))
    });
    focus();
    for curtain in before.into_iter().flatten() {
        curtain.orderOut(None);
    }
}

/// Lets Esc work again after the control panel had the keys.
pub(crate) fn focus() {
    AWAY.with_borrow(|away| {
        if let Some(curtain) = away.as_ref().and_then(|a| a.curtains.first()) {
            curtain.makeKeyWindow();
        }
    });
}

/// Hides everything once Mistle is in front: only then does the Dock hide for it, and macOS does
/// not pick another app to take over from the one that was.
fn clear(since: Instant) {
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    if AWAY.with_borrow(|away| away.as_ref().is_none_or(|a| a.apps.is_some())) {
        return;
    }
    // `isActive` can say so before macOS has agreed.
    if !app.isActive() || in_front().is_some() {
        if since.elapsed() < 4 * PATIENCE {
            after(STEP, move || clear(since));
        } else {
            end();
        }
        return;
    }
    let own = NSUserDefaults::standardUserDefaults();
    clear_strip(&own);
    // The gentler `AutoHideMenuBar` leaves the bar there on macOS 27.
    app.setPresentationOptions(Options::HideDock | Options::HideMenuBar);
    AWAY.with_borrow_mut(|away| {
        if let Some(away) = away {
            away.apps = Some(Vec::new());
        }
    });
    hide_apps(LEFT.take());
    hide_items(&desktop(), &own);
    dock::hide(mtm, true);
    show_bar();
}

/// Hides the apps of the Space that came up, such as the desktop behind a full-screen app. macOS
/// may give one of them the front, which ends the mode, so it goes first.
fn follow_space() {
    after(PATIENCE, || {
        if NSApplication::sharedApplication(main_thread()).isActive() {
            hide_apps(Vec::new());
        }
    });
}

/// Hides the apps with windows on show and `more`.
fn hide_apps(more: Vec<App>) {
    let shown = windows::owners().concat().into_iter().map(App::new);
    let found: Vec<_> = shown.chain(more).collect();
    let apps = AWAY.with_borrow_mut(|away| {
        let apps = away.as_mut()?.apps.as_mut()?;
        for app in &found {
            if !apps.contains(app) {
                apps.push(*app);
            }
        }
        Some(apps.clone())
    });
    let Some(apps) = apps else { return };
    note(&apps);
    for app in &found {
        set_hidden(&app.pid, true);
    }
}

/// Keeps the wallpaper beside the camera housing. By default macOS blackens that strip while an
/// app hides the menu bar.
fn clear_strip(own: &NSUserDefaults) {
    let shield = ns_string!("NSApplicationAutomaticShieldSafeAreas");
    let off = NSNumber::new_bool(false);
    unsafe { own.registerDefaults(&NSDictionary::from_slices(&[shield], &[off.as_ref()])) };
}

/// Offers what still works and tells how to get back, when the mode starts and on a click on the
/// wallpaper.
fn show_bar() {
    AWAY.with_borrow(|away| {
        if let Some(away) = away {
            away.bar.show();
        }
    });
    stay();
}

/// Leaves the bar there until the pointer has been away from it for a while.
fn stay() {
    AWAY.with_borrow(|away| {
        if let Some(away) = away {
            away.asked.set(Instant::now());
        }
    });
    after(STAY, || {
        let stays = AWAY.with_borrow(|away| {
            let away = away.as_ref().filter(|a| a.asked.get().elapsed() >= STAY)?;
            let stays = away.bar.has_pointer();
            if !stays {
                away.bar.fade();
            }
            Some(stays)
        });
        if stays == Some(true) {
            stay();
        }
    });
}

/// A tile on the bar. Whoever is called gets the whole stage.
fn choose(action: Action) {
    if action == Action::Make {
        stay();
    } else {
        AWAY.with_borrow(|away| {
            if let Some(away) = away {
                away.bar.fade();
            }
        });
    }
    menu::run(action);
    focus();
}

pub(crate) fn refresh() {
    AWAY.with_borrow(|away| {
        if let Some(away) = away {
            away.bar.update();
        }
    });
}

/// Brings everything back.
pub(crate) fn end() {
    let Some(away) = AWAY.take() else { return };
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    away.bar.close();
    let mut left = LEFT.take();
    left.splice(..0, away.apps.unwrap_or_default());
    let taken = !app.isActive();
    let front = if taken {
        in_front()
    } else {
        let still_runs = |pid: &i32| running(pid).is_some();
        away.front
            .filter(still_runs)
            .or_else(|| left.first().map(|app| app.pid))
    };
    app.setPresentationOptions(Options::Default);
    show_items();
    dock::hide(mtm, false);
    let coming = front.filter(|&pid| left.iter().any(|app| app.pid == pid));
    LEFT.set(left);
    // While the menu bar is on its way back, macOS may give the front to another display's app.
    let can_leave = || {
        let app = NSApplication::sharedApplication(main_thread());
        !front_per_display() || !app.isActive() || windows::menu_bar()
    };
    let curtains = MainThreadBound::new(away.curtains, mtm);
    once(can_leave, Instant::now(), move || {
        let mtm = main_thread();
        // Without a window, Mistle doesn't keep the front.
        for curtain in curtains.get(mtm) {
            curtain.orderOut(None);
        }
        if !active()
            && let Some(front) = &front
        {
            hand_over(&NSApplication::sharedApplication(mtm), front);
        }
        bring_back(coming.map(|pid| (pid, Instant::now())), front, taken);
    });
}

/// Shows the app `front`, and lets it take the front from us.
fn hand_over(app: &NSApplication, front: &i32) {
    set_hidden(front, false);
    if app.isActive()
        && let Some(front) = running(front)
    {
        app.yieldActivationToApplication(&front);
        front.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}

/// Shows the apps in `LEFT` one after the other, `coming` being on its way. `taken` tells whether
/// the app `front` took the front, rather than being given it.
fn bring_back(mut coming: Option<(i32, Instant)>, front: Option<i32>, taken: bool) {
    // Started again: the rest stays hidden.
    if active() {
        return;
    }
    let app = NSApplication::sharedApplication(main_thread());
    // Before another app has the front, macOS would pick one itself.
    if !app.isActive() && !taken {
        app.setActivationPolicy(Policy::Accessory);
    }
    let [windows, panels] = windows::owners();
    let shown = |pid| windows.contains(&pid) || panels.contains(&pid);
    if coming.is_none_or(|(pid, since)| shown(pid) || since.elapsed() > PATIENCE) {
        let mut left = LEFT.take();
        left.retain(|app| coming.is_none_or(|(came, _)| came != app.pid));
        if left.is_empty() {
            note(&[]);
            match front.filter(lost_front) {
                Some(front) => pass(front, || return_bar(Instant::now(), None, 0)),
                None if taken => return_bar(Instant::now(), None, 0),
                None => step_down(),
            }
            return;
        }
        let app = left[next(left.len(), windows.is_empty())];
        LEFT.set(left);
        app.show();
        coming = Some((app.pid, Instant::now()));
    }
    after(STEP, move || bring_back(coming, front, taken));
}

/// Whether macOS gave the front to another display's app instead of `pid`.
fn lost_front(pid: &i32) -> bool {
    front_per_display() && ordinary(pid) && in_front().is_some_and(|front| front != *pid)
}

/// Whether macOS remembers an app in front for each display, as it does since version 27.
fn front_per_display() -> bool {
    let macos = NSProcessInfo::processInfo().operatingSystemVersion();
    macos.majorVersion >= 27 && NSScreen::screens(main_thread()).len() > 1
}

/// Takes the front for a moment and gives it to the app `pid`.
fn pass(pid: i32, then: impl FnOnce() + Send + 'static) {
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(Policy::Regular);
    let frame = NSScreen::mainScreen(mtm).map_or(CGRect::ZERO, |screen| screen.frame());
    // Without a window, macOS doesn't let Mistle to the front again.
    let curtain = Curtain::new(mtm, frame);
    curtain.setTitle(ns_string!(""));
    curtain.orderFrontRegardless();
    curtain.makeKeyWindow();
    #[expect(deprecated)]
    app.activateIgnoringOtherApps(true);
    let curtain = MainThreadBound::new(curtain, mtm);
    once(owns_menu_bar, Instant::now(), move || {
        let mtm = main_thread();
        curtain.get(mtm).orderOut(None);
        hand_over(&NSApplication::sharedApplication(mtm), &pid);
        after(PATIENCE, then);
    });
}

/// macOS 27 often leaves the menu bar hidden behind an app that took the front while it was still
/// launching. The bar follows the next ordinary app in front, so once `ready` has launched and the
/// bar isn't back by itself, Mistle goes there for a moment.
fn return_bar(since: Instant, ready: Option<i32>, tries: u32) {
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    let done = !bar_missing(&app) || app.isActive();
    if done || active() || tries == TRIES || since.elapsed() > LAUNCH {
        step_down();
        return;
    }
    let ready_to_use = |pid: &i32| running(pid).is_some_and(|app| app.isFinishedLaunching());
    let front = in_front().filter(ready_to_use);
    let Some(pid) = front.filter(|_| front == ready) else {
        after(PATIENCE, move || return_bar(since, front, tries));
        return;
    };
    if !ordinary(&pid) {
        step_down();
        return;
    }
    pass(pid, move || return_bar(since, None, tries + 1));
}

/// Whether the menu bar is away although nobody hides it: neither the user's settings, nor the app
/// in front, nor a full-screen Space.
fn bar_missing(app: &NSApplication) -> bool {
    let hidden = Options::HideMenuBar | Options::AutoHideMenuBar;
    !windows::menu_bar()
        && pause::on_desktop(None)
        && !app.currentSystemPresentationOptions().intersects(hidden)
        && !NSUserDefaults::standardUserDefaults().boolForKey(ns_string!("_HIHideMenuBar"))
}

fn owns_menu_bar() -> bool {
    let owner = NSWorkspace::sharedWorkspace().menuBarOwningApplication();
    owner.is_some_and(|owner| owner.processIdentifier() == std::process::id() as i32)
}

/// Mistle becomes an accessory app again.
fn step_down() {
    if !active() {
        NSApplication::sharedApplication(main_thread()).setActivationPolicy(Policy::Accessory);
    }
}

/// Which of `count` apps, front to back, comes back next. Its windows go right behind the front
/// one, so the rearmost has to come before the others, but the front one first of all.
fn next(count: usize, empty: bool) -> usize {
    if empty { 0 } else { count - 1 }
}

/// Leaves nothing hidden when Mistle quits.
pub(crate) fn finish() {
    let mut left = LEFT.take();
    if let Some(Away {
        apps: Some(apps),
        front,
        ..
    }) = AWAY.take()
    {
        show_items();
        if let Some(front) = &front {
            hand_over(&NSApplication::sharedApplication(main_thread()), front);
        }
        left = apps;
    }
    for app in left.iter().rev() {
        app.show();
    }
    // A measurement run can quit alongside the agent that owns the recovery list.
    if NOTED.get() || !left.is_empty() {
        note(&[]);
    }
}

/// Brings back what a run that ended early left hidden.
pub(crate) fn repair() {
    show_items();
    let own = NSUserDefaults::standardUserDefaults();
    let Some(apps) = own.arrayForKey(ns_string!(HIDDEN)) else {
        return;
    };
    NOTED.set(true);
    let apps = apps
        .iter()
        .filter_map(|app| App::noted(&app.downcast_ref::<NSString>()?.to_string()))
        .filter(App::still_runs);
    LEFT.set(apps.collect());
    bring_back(None, None, false);
}

/// The apps that are hidden, kept until they are back, in case we crash.
const HIDDEN: &str = "HiddenApps";

fn note(apps: &[App]) {
    NOTED.set(!apps.is_empty());
    let own = NSUserDefaults::standardUserDefaults();
    let apps: Vec<_> = apps
        .iter()
        .filter_map(|app| Some(NSString::from_str(&app.note()?)))
        .collect();
    if apps.is_empty() {
        own.removeObjectForKey(ns_string!(HIDDEN));
    } else {
        let apps = NSArray::from_retained_slice(&apps);
        unsafe { own.setObject_forKey(Some(&apps), ns_string!(HIDDEN)) };
    }
    // The process may be about to exit.
    own.synchronize();
}

fn set_hidden(pid: &i32, hidden: bool) {
    let Some(app) = running(pid) else { return };
    if hidden {
        app.hide();
    } else {
        app.unhide();
    }
    // macOS leaves menu bar apps alone, but with Accessibility they hide their panels themselves.
    let system = || {
        app.bundleURL()
            .and_then(|url| url.path())
            .is_none_or(|path| path.hasPrefix(ns_string!("/System/")))
    };
    if ax::on() && app.activationPolicy() == Policy::Accessory && !system() {
        ax::set_hidden(*pid, hidden);
    }
}

/// Whether `pid` still runs and has a place in the Dock and a menu bar of its own.
fn ordinary(pid: &i32) -> bool {
    running(pid).is_some_and(|app| app.activationPolicy() == Policy::Regular)
}

fn running(pid: &i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(*pid)
}

/// What we changed in WindowManager's settings, kept until it is back, in case we crash.
const TOUCHED: &str = "HiddenDesktopItems";

/// Where WindowManager keeps whether icons and widgets lie on the desktop. It follows a change at
/// once.
fn desktop() -> Retained<NSUserDefaults> {
    let suite = ns_string!("com.apple.WindowManager");
    NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(suite))
        .expect("WindowManager settings")
}

const STAGE_ITEMS: [&str; 2] = ["HideDesktop", "StageManagerHideWidgets"];
const STANDARD_ITEMS: [&str; 2] = ["StandardHideDesktopIcons", "StandardHideWidgets"];

fn hide_items(desktop: &NSUserDefaults, own: &NSUserDefaults) {
    let keys = if desktop.boolForKey(ns_string!("GloballyEnabled")) {
        STAGE_ITEMS
    } else {
        STANDARD_ITEMS
    };
    let touched = NSMutableDictionary::<NSString, NSNumber>::new();
    for key in keys.map(NSString::from_str) {
        if !desktop.boolForKey(&key) {
            let set = desktop.objectForKey(&key).is_some();
            touched.insert(&*key, &*NSNumber::new_bool(set));
        }
    }
    if touched.is_empty() {
        return;
    }
    unsafe { own.setObject_forKey(Some(&touched), &NSString::from_str(TOUCHED)) };
    for key in touched.keys() {
        desktop.setBool_forKey(true, &key);
    }
}

/// Shows the icons and widgets that were hidden, by this run or by one that ended early.
fn show_items() {
    restore_items(&desktop(), &NSUserDefaults::standardUserDefaults());
}

fn saved_items(
    touched: &NSDictionary<NSString, objc2::runtime::AnyObject>,
) -> impl Iterator<Item = (Retained<NSString>, bool)> {
    STAGE_ITEMS
        .into_iter()
        .chain(STANDARD_ITEMS)
        .filter_map(|name| {
            let key = NSString::from_str(name);
            let value = touched.objectForKey(&key)?;
            Some((key, value.downcast_ref::<NSNumber>()?.as_bool()))
        })
}

fn restore_items(desktop: &NSUserDefaults, own: &NSUserDefaults) {
    let marker = NSString::from_str(TOUCHED);
    let Some(touched) = own.dictionaryForKey(&marker) else {
        return;
    };
    for (key, set) in saved_items(&touched) {
        if set {
            desktop.setBool_forKey(false, &key);
        } else {
            desktop.removeObjectForKey(&key);
        }
    }
    own.removeObjectForKey(&marker);
    // The process may be about to exit.
    desktop.synchronize();
    own.synchronize();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_only_touches_settings_that_hiding_can_change() {
        let saved = NSMutableDictionary::<NSString, objc2::runtime::AnyObject>::new();
        saved.insert(ns_string!("GloballyEnabled"), &*NSNumber::new_bool(true));
        saved.insert(ns_string!("HideDesktop"), &*NSNumber::new_bool(false));
        saved.insert(
            ns_string!("StandardHideWidgets"),
            &*NSArray::<NSNumber>::new(),
        );
        let items: Vec<_> = saved_items(&saved).collect();
        assert_eq!(items, [(NSString::from_str("HideDesktop"), false)]);
    }

    #[test]
    fn a_number_that_another_app_has_by_now_shows_nothing() {
        let own = App::new(std::process::id() as i32);
        assert_eq!(App::noted(&own.note().unwrap()), Some(own));
        assert!(own.still_runs());
        let gone = App {
            started: own.started.map(|at| at - 1),
            ..own
        };
        assert!(!gone.still_runs());
        let unknown = App {
            started: None,
            ..own
        };
        assert_eq!(unknown.note(), None);
        for unreadable in ["", "501", "x 1", "501 y"] {
            assert_eq!(App::noted(unreadable), None);
        }
    }

    /// Each window that comes back goes right behind the front one.
    #[test]
    fn apps_come_back_in_the_order_they_had() {
        for before in [vec![1], vec![1, 2, 3, 4]] {
            // The app in use comes first, or none that has windows.
            for front in [Some(1), None] {
                let mut left = before.clone();
                let mut shown: Vec<i32> = Vec::new();
                if let Some(front) = front {
                    left.retain(|&pid| pid != front);
                    shown.push(front);
                }
                while !left.is_empty() {
                    let pid = left.remove(next(left.len(), shown.is_empty()));
                    shown.insert(shown.len().min(1), pid);
                }
                assert_eq!(shown, before);
            }
        }
    }

    #[test]
    fn only_the_items_that_were_shown_are_hidden_and_they_return_as_they_were_set() {
        // macOS keeps an emptied preferences file, so the same names serve every run.
        let suites = [
            ns_string!("app.getmistle.test.desktop"),
            ns_string!("app.getmistle.test.own"),
        ];
        let [desktop, own] = suites.map(|name| {
            let store =
                NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(name)).unwrap();
            store.removePersistentDomainForName(name);
            store
        });
        let [icons, widgets] = [
            ns_string!("StandardHideDesktopIcons"),
            ns_string!("StandardHideWidgets"),
        ];
        for (icons_before, widgets_before) in [
            (Some(true), Some(false)),
            (Some(false), None),
            (None, Some(true)),
            (Some(true), Some(true)),
        ] {
            for (key, value) in [(icons, icons_before), (widgets, widgets_before)] {
                match value {
                    Some(on) => desktop.setBool_forKey(on, key),
                    None => desktop.removeObjectForKey(key),
                }
            }
            hide_items(&desktop, &own);
            assert!(desktop.boolForKey(icons) && desktop.boolForKey(widgets));
            // A crash leaves the marker: hiding again must not forget what was there.
            restore_items(&desktop, &own);
            for (key, value) in [(icons, icons_before), (widgets, widgets_before)] {
                assert_eq!(desktop.objectForKey(key).is_some(), value.is_some());
                assert_eq!(desktop.boolForKey(key), value == Some(true));
            }
            assert!(own.dictionaryForKey(&NSString::from_str(TOUCHED)).is_none());
        }
        for (store, name) in [&desktop, &own].into_iter().zip(suites) {
            store.removePersistentDomainForName(name);
        }
    }
}
