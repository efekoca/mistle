//! Sparkle is optional outside the distributed app. All updater calls run on the main thread.

use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;

use dispatch2::DispatchQueue;
use effects_core::ipc::Updates;
use effects_core::tr;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSBundle, NSDate, NSError, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration,
    NSObjectProtocol, NSString, ns_string,
};

use crate::{control, menu};

struct Sparkle {
    _controller: Retained<AnyObject>,
    // Both delegate references in Sparkle are weak.
    _delegate: Retained<Delegate>,
    updater: Retained<NSObject>,
}

thread_local! {
    static SPARKLE: OnceCell<Sparkle> = const { OnceCell::new() };
    static VERSION: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn refresh() {
    // Sparkle may still be changing canCheckForUpdates inside the callback.
    DispatchQueue::main().exec_async(control::publish);
    menu::refresh_panel();
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleUpdateDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(supportsGentleScheduledUpdateReminders))]
        fn gentle(&self) -> bool { true }

        #[unsafe(method(standardUserDriverShouldHandleShowingScheduledUpdate:andInImmediateFocus:))]
        fn show_scheduled(&self, _item: &AnyObject, _immediate: bool) -> bool { false }

        #[unsafe(method(standardUserDriverWillHandleShowingUpdate:forUpdate:state:))]
        fn showing(&self, _handled: bool, item: &AnyObject, _state: &AnyObject) {
            let version: Retained<NSString> = unsafe { msg_send![item, displayVersionString] };
            VERSION.set(Some(version.to_string()));
            refresh();
        }

        #[unsafe(method(standardUserDriverWillFinishUpdateSession))]
        fn finished(&self) {
            VERSION.set(None);
            refresh();
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn can_check_changed(&self, _key: &NSString, _object: &AnyObject, _change: &AnyObject, _context: *mut c_void) {
            refresh();
        }

        #[unsafe(method(updater:didFinishUpdateCycleForUpdateCheck:error:))]
        fn checked(&self, _updater: &AnyObject, _check: isize, _error: Option<&NSError>) {
            refresh();
        }

        #[unsafe(method(updater:willInstallUpdate:))]
        fn installing(&self, _updater: &AnyObject, _item: &AnyObject) {
            // Sparkle terminates the agent through AppKit after this callback.
            control::close_home();
        }
    }
);

pub(crate) fn start(mtm: MainThreadMarker) {
    if let Some(sparkle) = load(mtm) {
        SPARKLE.with(|cell| {
            let _ = cell.set(sparkle);
        });
    }
}

fn load(mtm: MainThreadMarker) -> Option<Sparkle> {
    let url = NSBundle::mainBundle()
        .privateFrameworksURL()?
        .URLByAppendingPathComponent(ns_string!("Sparkle.framework"))?;
    let bundle = NSBundle::bundleWithURL(&url)?;
    unsafe {
        if !bundle.load() {
            return None;
        }
        let class = bundle.classNamed(ns_string!("SPUStandardUpdaterController"))?;
        let delegate: Retained<Delegate> = msg_send![Delegate::alloc(mtm), init];
        let controller: Allocated<AnyObject> = msg_send![class, alloc];
        let controller: Retained<AnyObject> = msg_send![controller,
            initWithStartingUpdater: false,
            updaterDelegate: &*delegate,
            userDriverDelegate: &*delegate,
        ];
        let updater: Retained<NSObject> = msg_send![&*controller, updater];
        let started: Result<(), Retained<NSError>> = msg_send![&*updater, startUpdater: _];
        if let Err(error) = started {
            eprintln!("Cannot start Sparkle: {error}");
            return None;
        }
        updater.addObserver_forKeyPath_options_context(
            &delegate,
            ns_string!("canCheckForUpdates"),
            NSKeyValueObservingOptions::empty(),
            std::ptr::null_mut(),
        );
        Some(Sparkle {
            _controller: controller,
            _delegate: delegate,
            updater,
        })
    }
}

fn updater() -> Result<Retained<NSObject>, String> {
    SPARKLE
        .with(|cell| cell.get().map(|s| s.updater.clone()))
        .ok_or_else(|| tr("Updates are unavailable in this build.").into())
}

pub(crate) fn available() -> bool {
    VERSION.with_borrow(Option::is_some)
}

pub(crate) fn state() -> Option<Updates> {
    let updater = updater().ok()?;
    unsafe {
        let date: Option<Retained<NSDate>> = msg_send![&*updater, lastUpdateCheckDate];
        Some(Updates {
            automatic: msg_send![&*updater, automaticallyChecksForUpdates],
            can_check: msg_send![&*updater, canCheckForUpdates],
            last_check_ms: date.map(|d| (d.timeIntervalSince1970() * 1000.) as u64),
            available_version: VERSION.with_borrow(Clone::clone),
        })
    }
}

pub(crate) fn set_automatic(on: bool) -> Result<(), String> {
    let updater = updater()?;
    unsafe {
        let _: () = msg_send![&*updater, setAutomaticallyChecksForUpdates: on];
    }
    control::publish();
    Ok(())
}

pub(crate) fn check() -> Result<(), String> {
    let updater = updater()?;
    unsafe {
        let ready: bool = msg_send![&*updater, canCheckForUpdates];
        if ready {
            let _: () = msg_send![&*updater, checkForUpdates];
        }
    }
    Ok(())
}
