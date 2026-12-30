//! Opening Mistle from the disk image, and opening it again while it runs.

use std::ffi::CString;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationDelegate};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol, NSString};

use effects_core::tr;

use crate::control;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MistleAppDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        // A notch can hide the menu bar icon, and this is then the only way to the settings.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            control::open_home(false);
            false
        }
    }
);

/// AppKit holds its delegate weakly, so the caller keeps this one.
pub(crate) fn follow(app: &NSApplication) -> Retained<NSObject> {
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(app.mtm()), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    delegate.into_super()
}

fn read_only(path: &str) -> bool {
    let Ok(path) = CString::new(path) else {
        return false;
    };
    let mut volume = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` ends in NUL, and `volume` is read only after `statfs` filled it in.
    unsafe {
        libc::statfs(path.as_ptr(), volume.as_mut_ptr()) == 0
            && volume.assume_init().f_flags & libc::MNT_RDONLY as u32 != 0
    }
}

/// Asks to install Mistle first when it was opened from the disk image, or from a download that
/// macOS runs at a temporary path. Returns whether to go on.
pub(crate) fn installed(app: &NSApplication) -> bool {
    if !read_only(&NSBundle::mainBundle().bundlePath().to_string()) {
        return true;
    }
    let alert = NSAlert::new(MainThreadMarker::from(app));
    alert.setMessageText(&NSString::from_str(tr("Move Mistle to Applications")));
    alert.setInformativeText(&NSString::from_str(tr(
        "Mistle can’t update itself or keep your wallpaper while it runs from the disk image. Drag it to the Applications folder, then open it there.",
    )));
    alert.addButtonWithTitle(&NSString::from_str(tr("Quit")));
    alert.addButtonWithTitle(&NSString::from_str(tr("Continue Anyway")));
    crate::run_alert(&alert) != NSAlertFirstButtonReturn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_read_only_volume_asks_for_an_install() {
        assert!(read_only("/System/Library"));
        assert!(!read_only("/Applications"));
        assert!(!read_only(std::env::temp_dir().to_str().unwrap()));
        assert!(!read_only("/no/such/path"));
    }
}
