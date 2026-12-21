//! Spike: signals for pausing a screen. Every 250 ms it samples the on-screen window list (a layer-0
//! window covering the screen below the menu bar, menu bar and Dock windows) and the occlusion state of
//! two empty panels, one at overlay level and one just above the desktop icons (the hybrid layout's back
//! panel). It logs only changes while it walks its own test window through normal, maximised (zoomed to
//! the visible frame), full-screen and closed states, then opens Mission Control and Show Desktop.
//! Usage: pause_probe <report-path>

#[path = "../common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::process::Command;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

use block2::RcBlock;
use common::*;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSPanel, NSScreen,
    NSWindow, NSWindowCollectionBehavior, NSWindowOcclusionState, NSWindowStyleMask, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGWindowLevelForKey, CGWindowLevelKey, CGWindowListOption};
use objc2_foundation::{MainThreadMarker, NSNotification, NSTimer};

#[derive(Clone, Copy)]
enum Step {
    Show,
    Zoom,
    FullScreen,
    Close,
    MissionControl,
    ShowDesktop,
    End,
}

/// Seconds from start and the step taken then; full screen and the two Mission Control views toggle.
const SCRIPT: [(f64, Step); 11] = [
    (3.0, Step::Show),
    (6.0, Step::Zoom),
    (9.0, Step::FullScreen),
    (16.0, Step::FullScreen),
    (22.0, Step::Close),
    (25.0, Step::MissionControl),
    (29.0, Step::MissionControl),
    (33.0, Step::ShowDesktop),
    (37.0, Step::ShowDesktop),
    (41.0, Step::End),
    (f64::INFINITY, Step::End),
];

struct State {
    start: Instant,
    next: usize,
    last: String,
    report: Vec<String>,
    window: Retained<NSWindow>,
    panels: [Retained<NSPanel>; 2],
    /// The main screen in window-list coordinates.
    screen: CGRect,
    visible: CGRect,
    menu_bar: f64,
}

impl State {
    fn log(&mut self, line: String) {
        let line = format!("{:6.2} s  {line}", self.start.elapsed().as_secs_f64());
        println!("{line}");
        self.report.push(line);
    }

    fn sample(&self) -> String {
        let wins = parse(&copy_list(CGWindowListOption::OptionOnScreenOnly, 0));
        let level = |key| CGWindowLevelForKey(key);
        let s = self.screen;
        let covers = |r: CGRect| {
            r.origin.x <= s.origin.x
                && r.size.width >= s.size.width
                && r.origin.y <= self.menu_bar
                && r.origin.y + r.size.height >= s.size.height
        };
        let covering: Vec<i32> = wins
            .iter()
            .filter(|w| w.layer == 0 && covers(w.bounds))
            .map(|w| w.pid)
            .collect();
        let count = |key| wins.iter().filter(|w| w.layer == level(key)).count();
        let visible = |p: &NSPanel| p.occlusionState().contains(NSWindowOcclusionState::Visible);
        format!(
            "layer-0 windows covering the screen below the menu bar (pid) {covering:?} · menu bar windows {} · Dock windows {} · layer-0 windows {} · overlay panel visible {} · back panel visible {}",
            count(CGWindowLevelKey::MainMenuWindowLevelKey),
            count(CGWindowLevelKey::DockWindowLevelKey),
            wins.iter().filter(|w| w.layer == 0).count(),
            visible(&self.panels[0]),
            visible(&self.panels[1]),
        )
    }

    fn run(&mut self, step: Step) {
        // Running the Mission Control binary directly does nothing when spawned from here; `open` works.
        let mission_control = |arg: Option<&str>| {
            Command::new("open")
                .args(["-a", "Mission Control"])
                .args(arg.map(|a| ["--args", a]).into_iter().flatten())
                .spawn()
                .map(drop)
        };
        let outcome = match step {
            Step::Show => {
                self.window.makeKeyAndOrderFront(None);
                Ok(())
            }
            Step::Zoom => {
                self.window.setFrame_display(self.visible, true);
                Ok(())
            }
            Step::FullScreen => {
                self.window.toggleFullScreen(None);
                Ok(())
            }
            Step::Close => {
                self.window.close();
                Ok(())
            }
            Step::MissionControl => mission_control(None),
            Step::ShowDesktop => mission_control(Some("1")),
            Step::End => {
                let path = std::env::args().nth(1).expect("report path");
                std::fs::write(path, self.report.join("\n") + "\n").expect("write report");
                std::process::exit(0);
            }
        };
        let label = match step {
            Step::Show => "show test window",
            Step::Zoom => "zoom test window to the visible frame",
            Step::FullScreen => "toggle full screen",
            Step::Close => "close test window",
            Step::MissionControl => "toggle Mission Control",
            Step::ShowDesktop => "toggle Show Desktop",
            Step::End => "end",
        };
        self.log(format!("step: {label} {outcome:?}"));
    }

    fn tick(&mut self) {
        let elapsed = self.start.elapsed().as_secs_f64();
        while elapsed >= SCRIPT[self.next].0 {
            self.next += 1;
            self.run(SCRIPT[self.next - 1].1);
        }
        let now = self.sample();
        if now != self.last {
            self.log(now.clone());
            self.last = now;
        }
    }
}

fn panel(
    mtm: MainThreadMarker,
    frame: CGRect,
    level: CGWindowLevelKey,
    offset: i32,
) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        frame,
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setIgnoresMouseEvents(true);
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setHasShadow(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setLevel((CGWindowLevelForKey(level) + offset) as isize);
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    panel.orderFrontRegardless();
    panel
}

pub(super) fn run() {
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    // Full screen needs a regular app that can own the key window.
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let screen = NSScreen::mainScreen(mtm).expect("screen");
    let frame = screen.frame();
    let flip = |r: CGRect| {
        CGRect::new(
            CGPoint::new(r.origin.x, frame.size.height - r.origin.y - r.size.height),
            r.size,
        )
    };

    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            CGRect::new(CGPoint::new(200.0, 200.0), CGSize::new(600.0, 400.0)),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
    app.activate();

    let state = Rc::new(RefCell::new(State {
        start: Instant::now(),
        next: 0,
        last: String::new(),
        report: vec![
            "# pause probe".into(),
            header(),
            permissions(),
            format!("own pid {}", std::process::id()),
        ],
        window,
        panels: [
            panel(mtm, frame, CGWindowLevelKey::OverlayWindowLevelKey, 0),
            panel(mtm, frame, CGWindowLevelKey::DesktopIconWindowLevelKey, 1),
        ],
        screen: flip(frame),
        visible: screen.visibleFrame(),
        menu_bar: frame.size.height
            - (screen.visibleFrame().origin.y + screen.visibleFrame().size.height),
    }));

    let spaces = {
        let state = state.clone();
        RcBlock::new(move |_: NonNull<NSNotification>| {
            state
                .borrow_mut()
                .log("notification: active Space changed".into())
        })
    };
    let _observer = unsafe {
        NSWorkspace::sharedWorkspace()
            .notificationCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceActiveSpaceDidChangeNotification),
                None,
                None,
                &spaces,
            )
    };
    let tick = RcBlock::new(move |_: NonNull<NSTimer>| state.borrow_mut().tick());
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.25, true, &tick) };
    app.run();
}
