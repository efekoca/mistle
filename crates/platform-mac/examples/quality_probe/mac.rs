//! Spike: how the window server composites an IOSurface layer's premultiplied pixels, and whether a
//! colour space tag on the surface is honoured. An opaque grey backdrop window sits under a transparent
//! overlay panel whose surface holds patches written by the CPU; the screen is captured from outside
//! (`screencapture`) while the probe runs. Patch centres in screen pixels go to stdout.
//! Usage: quality_probe <backdrop-grey 0-255> <seconds> [none|srgb|p3]

#[path = "../common/mod.rs"]
mod common;

use std::ffi::c_void;
use std::ptr::NonNull;

use block2::RcBlock;
use common::new_surface;
use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSPanel, NSScreen,
    NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFType, CGSize};
use objc2_core_graphics::{
    CGColorSpace, CGWindowLevelForKey, CGWindowLevelKey, kCGColorSpaceDisplayP3, kCGColorSpaceSRGB,
};
use objc2_foundation::{MainThreadMarker, NSString, NSTimer};
use objc2_quartz_core::CALayer;

type Ref = *const c_void;

/// Shown on the current Space, full-screen ones included.
const ALL_SPACES: NSWindowCollectionBehavior = NSWindowCollectionBehavior::CanJoinAllSpaces
    .union(NSWindowCollectionBehavior::FullScreenAuxiliary);

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    fn IOSurfaceLock(surface: Ref, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(surface: Ref, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(surface: Ref) -> *mut u8;
    fn IOSurfaceGetBytesPerRow(surface: Ref) -> usize;
    fn IOSurfaceSetValue(surface: Ref, key: Ref, value: Ref);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCopyPropertyList(space: Ref) -> Ref;
}

const PATCH: f64 = 100.0;
const GAP: f64 = 30.0;
const PER_ROW: usize = 5;

fn srgb_encode(x: f64) -> f64 {
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn byte(x: f64) -> u8 {
    (x * 255.0).round() as u8
}

/// Name and premultiplied BGRA bytes.
fn patches() -> Vec<(String, [u8; 4])> {
    let mut p: Vec<(String, [u8; 4])> = [0.1, 0.25, 0.5, 0.75, 1.0]
        .iter()
        .map(|&a| (format!("white a={a}"), [byte(a); 4]))
        .collect();
    // What the snow shader writes today: linear premultiplied white into an sRGB render target, which
    // encodes the colour channels and stores alpha as is.
    for a in [0.18, 0.5] {
        let c = byte(srgb_encode(a));
        p.push((format!("shader white a={a}"), [c, c, c, byte(a)]));
    }
    p.push(("grey 128 a=0.5".into(), [64, 64, 64, 128]));
    p.push(("red".into(), [0, 0, 255, 255]));
    p.push(("green".into(), [0, 255, 0, 255]));
    // Inside both gamuts, so a honoured colour space tag shows up after any conversion.
    p.push(("orange".into(), [50, 100, 200, 255]));
    p
}

fn tag(surface: Ref, name: &str) {
    let space = match name {
        "srgb" => unsafe { kCGColorSpaceSRGB },
        "p3" => unsafe { kCGColorSpaceDisplayP3 },
        _ => return,
    };
    let space = CGColorSpace::with_name(Some(space)).expect("colour space");
    let key = NSString::from_str("IOSurfaceColorSpace");
    unsafe {
        let list = CGColorSpaceCopyPropertyList((&raw const *space).cast());
        IOSurfaceSetValue(surface, Retained::as_ptr(&key).cast(), list);
    }
}

pub(super) fn run() {
    let args: Vec<String> = std::env::args().collect();
    let grey: f64 = args
        .get(1)
        .and_then(|s| s.parse().ok())
        .expect("backdrop grey 0-255");
    let seconds: f64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(8.0);
    let space = args.get(3).map_or("none", String::as_str);

    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let screen = NSScreen::mainScreen(mtm).expect("screen");
    let (frame, scale) = (screen.frame(), screen.backingScaleFactor());

    let backdrop = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    let g = grey / 255.0;
    backdrop.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
        g, g, g, 1.0,
    )));
    backdrop.setIgnoresMouseEvents(true);
    backdrop.setLevel(CGWindowLevelForKey(CGWindowLevelKey::FloatingWindowLevelKey) as isize);
    backdrop.setCollectionBehavior(ALL_SPACES);
    unsafe { backdrop.setReleasedWhenClosed(false) };
    backdrop.orderFrontRegardless();

    let width = (frame.size.width * scale) as usize;
    let surface = new_surface(CGSize::new(
        frame.size.width * scale,
        frame.size.height * scale,
    ));
    let raw: Ref = (&raw const *surface).cast();
    tag(raw, space);
    let patches = patches();
    let rows = patches.len().div_ceil(PER_ROW);
    let x0 = (frame.size.width - PER_ROW as f64 * (PATCH + GAP) + GAP) / 2.0;
    let y0 = (frame.size.height - rows as f64 * (PATCH + GAP) + GAP) / 2.0;
    unsafe {
        IOSurfaceLock(raw, 0, std::ptr::null_mut());
        let base = IOSurfaceGetBaseAddress(raw);
        let stride = IOSurfaceGetBytesPerRow(raw);
        let height = (frame.size.height * scale) as usize;
        std::ptr::write_bytes(base, 0, stride * height);
        for (i, (name, bgra)) in patches.iter().enumerate() {
            let x = x0 + (i % PER_ROW) as f64 * (PATCH + GAP);
            let y = y0 + (i / PER_ROW) as f64 * (PATCH + GAP);
            let px = |v: f64| (v * scale) as usize;
            for row in px(y)..px(y + PATCH) {
                for col in px(x)..px(x + PATCH).min(width) {
                    let at = base.add(row * stride + col * 4);
                    std::ptr::copy_nonoverlapping(bgra.as_ptr(), at, 4);
                }
            }
            println!(
                "patch {name}|{}|{}|{:?}",
                px(x + PATCH / 2.0),
                px(y + PATCH / 2.0),
                bgra
            );
        }
        IOSurfaceUnlock(raw, 0, std::ptr::null_mut());
    }
    println!(
        "patch backdrop|{}|{}|-",
        (x0 / 2.0 * scale) as usize,
        (y0 * scale) as usize
    );

    let layer = CALayer::new();
    layer.setOpaque(false);
    layer.setContentsScale(scale);
    let contents: &CFType = &surface;
    unsafe { layer.setContents(Some(contents.as_ref())) };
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
    panel.setLevel(CGWindowLevelForKey(CGWindowLevelKey::OverlayWindowLevelKey) as isize);
    panel.setCollectionBehavior(ALL_SPACES);
    let view = panel.contentView().expect("content view");
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);
    panel.orderFrontRegardless();

    let finish = RcBlock::new(|_: NonNull<NSTimer>| std::process::exit(0));
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &finish) };
    let _keep = (backdrop, panel, surface);
    app.run();
}
