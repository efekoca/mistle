//! Spike: Dock geometry with and without Accessibility.
//! Without permission: screen frame vs visible frame, Dock preferences and the Dock's own windows.
//! With Accessibility: the icon strip and its items from the Dock's AX tree, and the cost of reading it.
//! Usage: dock_probe <report-path>. Shows the system Accessibility prompt when not trusted.

#[path = "../common/mod.rs"]
mod common;

use std::ffi::c_void;
use std::fmt::Write as _;
use std::time::Instant;

use common::*;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSRunningApplication, NSScreen};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGWindowListOption;
use objc2_foundation::{MainThreadMarker, NSDictionary, NSNumber, NSString, NSUserDefaults};

type Ref = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: Ref) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    fn AXValueGetValue(value: Ref, kind: u32, out: *mut c_void) -> u8;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
}

const AX_POINT: u32 = 1;
const AX_SIZE: u32 = 2;

// Copied attribute values are leaked: the probe runs once and exits.
fn attr(element: Ref, name: &str) -> Option<Ref> {
    let name = NSString::from_str(name);
    let mut value = std::ptr::null();
    let err = unsafe {
        AXUIElementCopyAttributeValue(element, Retained::as_ptr(&name).cast(), &mut value)
    };
    (err == 0 && !value.is_null()).then_some(value)
}

fn text(element: Ref, name: &str) -> String {
    attr(element, name)
        .map(|s| unsafe { &*s.cast::<NSString>() }.to_string())
        .unwrap_or_default()
}

fn frame(element: Ref) -> Option<CGRect> {
    let mut origin = CGPoint::default();
    let mut size = CGSize::default();
    let ok = unsafe {
        AXValueGetValue(
            attr(element, "AXPosition")?,
            AX_POINT,
            (&raw mut origin).cast(),
        ) != 0
            && AXValueGetValue(attr(element, "AXSize")?, AX_SIZE, (&raw mut size).cast()) != 0
    };
    ok.then_some(CGRect { origin, size })
}

fn children(element: Ref) -> Vec<Ref> {
    attr(element, "AXChildren")
        .map(|a| {
            (0..unsafe { CFArrayGetCount(a) })
                .map(|i| unsafe { CFArrayGetValueAtIndex(a, i) })
                .collect()
        })
        .unwrap_or_default()
}

fn rect(r: CGRect) -> String {
    format!(
        "x {:.0} y {:.0} w {:.0} h {:.0}",
        r.origin.x, r.origin.y, r.size.width, r.size.height
    )
}

/// The strip frame and its items as (subrole, title, frame).
type Strip = (CGRect, Vec<(String, String, CGRect)>);

/// The icon strip and its items.
fn strip(dock: Ref) -> Option<Strip> {
    let list = children(dock)
        .into_iter()
        .find(|&c| text(c, "AXRole") == "AXList")?;
    let items = children(list)
        .into_iter()
        .filter_map(|i| Some((text(i, "AXSubrole"), text(i, "AXTitle"), frame(i)?)))
        .collect();
    Some((frame(list)?, items))
}

pub(super) fn run() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: dock_probe <report-path>");
    let mtm = MainThreadMarker::new().expect("main thread");
    let _app = NSApplication::sharedApplication(mtm);
    let mut r = String::new();
    writeln!(r, "# dock probe\n{}\n{}", header(), permissions()).unwrap();

    for (i, screen) in NSScreen::screens(mtm).iter().enumerate() {
        let (f, v) = (screen.frame(), screen.visibleFrame());
        writeln!(
            r,
            "screen {i} (Cocoa coordinates): frame {} · visible {} · insets bottom {:.0}, left {:.0}, right {:.0}, top (menu bar) {:.0}",
            rect(f),
            rect(v),
            v.origin.y - f.origin.y,
            v.origin.x - f.origin.x,
            (f.origin.x + f.size.width) - (v.origin.x + v.size.width),
            (f.origin.y + f.size.height) - (v.origin.y + v.size.height)
        )
        .unwrap();
    }

    let prefs = NSUserDefaults::initWithSuiteName(
        NSUserDefaults::alloc(),
        Some(&NSString::from_str("com.apple.dock")),
    )
    .expect("dock defaults");
    let key = NSString::from_str;
    let count = |k: &str| prefs.arrayForKey(&key(k)).map_or(0, |a| a.count());
    writeln!(
        r,
        "dock prefs: orientation {:?} · tilesize {} · autohide {} · magnification {} (largesize {}) · show-recents {} · persistent-apps {} · persistent-others {} · recent-apps {}",
        prefs.stringForKey(&key("orientation")).map(|s| s.to_string()),
        prefs.doubleForKey(&key("tilesize")),
        prefs.boolForKey(&key("autohide")),
        prefs.boolForKey(&key("magnification")),
        prefs.doubleForKey(&key("largesize")),
        prefs.boolForKey(&key("show-recents")),
        count("persistent-apps"),
        count("persistent-others"),
        count("recent-apps"),
    )
    .unwrap();

    let dock_pid =
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&key("com.apple.dock"))
            .firstObject()
            .expect("Dock is running")
            .processIdentifier();
    for w in parse(&copy_list(CGWindowListOption::OptionAll, 0))
        .iter()
        .filter(|w| w.pid == dock_pid)
    {
        writeln!(
            r,
            "dock window {}: layer {} · onscreen {} · {} (CG coordinates)",
            w.id,
            w.layer,
            w.onscreen,
            rect(w.bounds)
        )
        .unwrap();
    }

    let prompt = NSDictionary::from_slices(
        &[&*key("AXTrustedCheckOptionPrompt")],
        &[&*NSNumber::new_bool(true)],
    );
    if unsafe { AXIsProcessTrustedWithOptions(Retained::as_ptr(&prompt).cast()) } == 0 {
        writeln!(
            r,
            "accessibility not granted: prompt shown, AX part skipped"
        )
        .unwrap();
    } else {
        let dock = unsafe { AXUIElementCreateApplication(dock_pid) };
        match strip(dock) {
            None => writeln!(r, "AX: no icon strip found").unwrap(),
            Some((list, items)) => {
                writeln!(
                    r,
                    "AX strip (CG coordinates): {} · {} items",
                    rect(list),
                    items.len()
                )
                .unwrap();
                for (subrole, title, f) in &items {
                    writeln!(r, "  {subrole} {title:?}: {}", rect(*f)).unwrap();
                }
            }
        }
        let (mut cpu, mut wall) = (Vec::new(), Vec::new());
        for _ in 0..50 {
            let (c0, t0) = (thread_cpu_ns(), Instant::now());
            std::hint::black_box(strip(dock));
            cpu.push((thread_cpu_ns() - c0) as f64 / 1e3);
            wall.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        let (c, w) = (stats(&mut cpu), stats(&mut wall));
        writeln!(
            r,
            "AX strip read, 50 times: active CPU p50 {:.0} µs, p95 {:.0} µs · elapsed p50 {:.0} µs, p95 {:.0} µs",
            c.p50, c.p95, w.p50, w.p95
        )
        .unwrap();
    }

    print!("{r}");
    std::fs::write(path, r).expect("write report");
}
