//! Measurement helper: an opaque, light app window over the main screen, for the measurement scenes
//! "a screen-covering window on the desktop Space" (the visible frame, like a maximised window) and
//! "a full-screen app" (`full`: the window goes full screen in its own Space).
//!
//! Usage: cover <seconds> [full]

use std::ptr::NonNull;

use block2::RcBlock;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSScreen, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSTimer};

pub(super) fn run() {
    let mut args = std::env::args().skip(1);
    let seconds: f64 = args
        .next()
        .and_then(|s| s.parse().ok())
        .expect("usage: cover <seconds> [full]");
    let full = args.next().as_deref() == Some("full");
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApplication::sharedApplication(mtm);
    // Full screen needs a regular app that can own the key window.
    app.setActivationPolicy(if full {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    });
    let frame = NSScreen::mainScreen(mtm).expect("screen").visibleFrame();
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setFrame_display(frame, true);
    window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
        0.92, 0.92, 0.92, 1.0,
    )));
    if full {
        window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
        app.activate();
        window.makeKeyAndOrderFront(None);
        let window = window.clone();
        let go = RcBlock::new(move |_: NonNull<NSTimer>| window.toggleFullScreen(None));
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, false, &go) };
    } else {
        window.orderFrontRegardless();
    }
    let finish = RcBlock::new(|_: NonNull<NSTimer>| std::process::exit(0));
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, false, &finish) };
    let _keep = window;
    app.run();
}
