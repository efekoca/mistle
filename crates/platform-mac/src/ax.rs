//! Accessibility: the Dock's exact strip, whether a window was minimised, and hiding apps that are
//! not in the Dock. Used only while the user has Dock support on and has granted the permission.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Once;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;

use effects_core::Rect;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGSize,
};

/// Dock support is on and the permission granted: the window poller may use Accessibility.
pub(crate) static ON: AtomicBool = AtomicBool::new(false);

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    fn AXUIElementCreateSystemWide() -> *mut CFType;
    fn AXUIElementCreateApplication(pid: i32) -> *mut CFType;
    fn AXUIElementCopyAttributeValue(
        element: &CFType,
        attribute: &CFString,
        value: *mut *mut CFType,
    ) -> i32;
    fn AXUIElementSetAttributeValue(element: &CFType, attribute: &CFString, value: &CFType) -> i32;
    fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> i32;
    fn AXValueGetValue(value: &CFType, kind: u32, out: *mut c_void) -> u8;
}

const POINT: u32 = 1;
const SIZE: u32 = 2;
/// Seconds a hung app may keep the poller waiting.
const TIMEOUT: f32 = 0.25;

/// Whether the permission is granted. Never asks.
pub(crate) fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Asks the user for the permission unless it is granted. Only for the user's own menu choice.
pub(crate) fn ask() -> bool {
    let prompt = CFString::from_str("AXTrustedCheckOptionPrompt");
    let options = CFDictionary::from_slices(&[&*prompt], &[CFBoolean::new(true)]);
    unsafe { AXIsProcessTrustedWithOptions(CFRetained::as_ptr(&options).as_ptr().cast()) != 0 }
}

fn owned(ptr: *mut CFType) -> Option<CFRetained<CFType>> {
    NonNull::new(ptr).map(|p| unsafe { CFRetained::from_raw(p) })
}

fn app(pid: i32) -> Option<CFRetained<CFType>> {
    static LIMIT: Once = Once::new();
    LIMIT.call_once(|| {
        if let Some(all) = owned(unsafe { AXUIElementCreateSystemWide() }) {
            unsafe { AXUIElementSetMessagingTimeout(&all, TIMEOUT) };
        }
    });
    owned(unsafe { AXUIElementCreateApplication(pid) })
}

fn attr(element: &CFType, name: &str) -> Option<CFRetained<CFType>> {
    let name = CFString::from_str(name);
    let mut value = std::ptr::null_mut();
    let err = unsafe { AXUIElementCopyAttributeValue(element, &name, &mut value) };
    if err == 0 { owned(value) } else { None }
}

fn items(element: &CFType, name: &str) -> Option<Vec<CFRetained<CFType>>> {
    let value = attr(element, name)?;
    let array = value.downcast_ref::<CFArray>()?;
    Some(
        (0..array.count())
            .filter_map(|i| NonNull::new(unsafe { array.value_at_index(i) } as *mut CFType))
            .map(|p| unsafe { CFRetained::retain(p) })
            .collect(),
    )
}

fn text(element: &CFType, name: &str) -> Option<String> {
    attr(element, name)?
        .downcast_ref::<CFString>()
        .map(|s| s.to_string())
}

fn flag(element: &CFType, name: &str) -> bool {
    attr(element, name)
        .and_then(|v| v.downcast_ref::<CFBoolean>().map(|b| b.as_bool()))
        .unwrap_or(false)
}

/// In window list coordinates.
fn frame(element: &CFType) -> Option<Rect> {
    let mut origin = CGPoint::default();
    let mut size = CGSize::default();
    let read = |name, kind, out: *mut c_void| {
        attr(element, name).is_some_and(|v| unsafe { AXValueGetValue(&v, kind, out) } != 0)
    };
    (read("AXPosition", POINT, (&raw mut origin).cast())
        && read("AXSize", SIZE, (&raw mut size).cast()))
    .then(|| Rect::new(origin.x, origin.y, size.width, size.height))
}

/// The Dock's icon strip, wherever it is, even off screen while hidden.
pub(crate) fn dock_strip(dock: i32) -> Option<Rect> {
    let dock = app(dock)?;
    items(&dock, "AXChildren")?
        .iter()
        .find(|c| text(c, "AXRole").as_deref() == Some("AXList"))
        .and_then(|list| frame(list))
}

/// App `pid`'s windows, as whether minimised and frame; `None` if the app did not answer.
pub(crate) fn windows(pid: i32) -> Option<Vec<(bool, Rect)>> {
    let app = app(pid)?;
    Some(
        items(&app, "AXWindows")?
            .iter()
            .filter_map(|w| Some((flag(w, "AXMinimized"), frame(w)?)))
            .collect(),
    )
}

/// Has app `pid` hide its own windows or show them again.
pub(crate) fn set_hidden(pid: i32, hidden: bool) {
    if let Some(app) = app(pid) {
        let name = CFString::from_str("AXHidden");
        unsafe { AXUIElementSetAttributeValue(&app, &name, CFBoolean::new(hidden)) };
    }
}

pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}
