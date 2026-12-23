//! Per-monitor click-through Win32 window created and owned on the UI (message-loop) thread.
//!
//! Extended styles used:
//! `WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`.
//! - `WS_EX_NOREDIRECTIONBITMAP` stops DWM from allocating a full-screen GDI redirection bitmap
//!   behind DirectComposition.
//! - `WS_EX_LAYERED | WS_EX_TRANSPARENT` are both required for cross-process mouse click-through
//!   in `user32`/`win32k` (`WS_EX_TRANSPARENT` alone only affects sibling painting order, and
//!   `WM_NCHITTEST -> HTTRANSPARENT` only skips windows on the same thread).
//! - `SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)` initializes the layered
//!   window's scalar opacity to 255 (`1.0`) so DWM composites the attached DirectComposition
//!   visual tree with per-pixel `DXGI_ALPHA_MODE_PREMULTIPLIED` alpha (`WS_EX_LAYERED` windows
//!   remain hidden until layered attributes are set, and `UpdateLayeredWindow` cannot be used
//!   without a redirection bitmap).
//! - `WS_EX_TOPMOST`, `WS_EX_NOACTIVATE` and `WS_EX_TOOLWINDOW` keep the overlay above normal
//!   windows, prevent activation, and hide it from Alt-Tab and the taskbar.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{HBRUSH, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA,
    MA_NOACTIVATE, RegisterClassExW, RemovePropW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SetLayeredWindowAttributes, SetPropW, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_MOUSEACTIVATE, WM_NCDESTROY,
    WM_NCHITTEST, WM_PAINT, WNDCLASS_STYLES, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::{
    Error, HTTRANSPARENT_RAW, MA_NOACTIVATE_RAW, PixelRect, WM_ERASEBKGND_RAW,
    WM_MOUSEACTIVATE_RAW, WM_NCHITTEST_RAW, WM_PAINT_RAW, WindowMessageAction,
    handle_window_message,
};
use crate::system::close_requested;

const _: () = {
    assert!(WM_PAINT_RAW == WM_PAINT);
    assert!(super::WM_DPICHANGED_RAW == WM_DPICHANGED);
    assert!(WM_NCHITTEST_RAW == WM_NCHITTEST);
    assert!(WM_MOUSEACTIVATE_RAW == WM_MOUSEACTIVATE);
    assert!(WM_ERASEBKGND_RAW == WM_ERASEBKGND);
    assert!(HTTRANSPARENT_RAW == HTTRANSPARENT as isize);
    assert!(MA_NOACTIVATE_RAW == MA_NOACTIVATE as isize);
};

const CLASS_NAME: PCWSTR = w!("MistleOverlayWindow");
/// Windows Shell property telling Explorer and `SHQueryUserNotificationState` that this
/// monitor-sized window is not a full-screen ("rude") application.
const NON_RUDE_HWND_PROP: PCWSTR = w!("NonRudeHWND");

const OVERLAY_EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(
    WS_EX_NOREDIRECTIONBITMAP.0
        | WS_EX_LAYERED.0
        | WS_EX_TRANSPARENT.0
        | WS_EX_TOPMOST.0
        | WS_EX_NOACTIVATE.0
        | WS_EX_TOOLWINDOW.0,
);

static CLASS_REGISTERED: OnceLock<Result<(), u32>> = OnceLock::new();

/// Enables Per-Monitor DPI Awareness v2 for the process. Call once at startup before creating any
/// windows; logs failure without panicking.
///
/// When the application manifest already declares `PerMonitorV2`, Windows rejects a redundant
/// `SetProcessDpiAwarenessContext` call with `ERROR_ACCESS_DENIED`; treat that as success once the
/// active awareness context is confirmed to be Per-Monitor v2.
pub fn enable_per_monitor_dpi() -> bool {
    match unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        Ok(()) => true,
        Err(err) => {
            let current = unsafe { GetThreadDpiAwarenessContext() };
            if unsafe {
                AreDpiAwarenessContextsEqual(current, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            }
            .as_bool()
            {
                return true;
            }
            eprintln!("Could not enable Per-Monitor DPI Awareness v2: {err}");
            false
        }
    }
}

fn ensure_class_registered() -> Result<HINSTANCE, Error> {
    let module = unsafe { GetModuleHandleW(None) }.map_err(|err| {
        eprintln!("GetModuleHandleW failed: {err}");
        Error::Window(err)
    })?;
    let instance = HINSTANCE(module.0);

    let result = CLASS_REGISTERED.get_or_init(|| {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            // No CS_OWNDC / CS_CLASSDC: both are incompatible with WS_EX_LAYERED.
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hbrBackground: HBRUSH::default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if unsafe { RegisterClassExW(&wc) } != 0 {
            return Ok(());
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_CLASS_ALREADY_EXISTS {
            Ok(())
        } else {
            Err(err.0)
        }
    });

    if let Err(code) = *result {
        let err = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code));
        eprintln!("RegisterClassExW failed for overlay class: {err}");
        return Err(Error::Window(err));
    }
    Ok(instance)
}

thread_local! {
    // All overlay windows on the UI thread share one composition device.
    static ON_PAINT: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

pub(crate) fn set_paint_handler(handler: Option<Box<dyn Fn()>>) {
    ON_PAINT.set(handler);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = unsafe { RemovePropW(hwnd, NON_RUDE_HWND_PROP) };
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_CLOSE {
        return close_requested();
    }
    match handle_window_message(msg) {
        WindowMessageAction::Paint => {
            if !unsafe { ValidateRect(Some(hwnd), None) }.as_bool() {
                eprintln!("ValidateRect failed for overlay");
            }
            ON_PAINT.with_borrow(|handler| {
                if let Some(notify) = handler {
                    notify();
                }
            });
            LRESULT(0)
        }
        WindowMessageAction::DpiChanged => {
            // A watcher on the primary display can miss a secondary display's DPI change.
            crate::app::on_watcher_change(crate::system::Change::ScreensChanged);
            LRESULT(0)
        }
        WindowMessageAction::Return(value) => LRESULT(value),
        WindowMessageAction::Default => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// UI-thread handle to one monitor's click-through overlay window (`HWND`).
///
/// `!Send` and `!Sync`: Win32 requires `DestroyWindow` to run on the thread that created the
/// window, and `SetWindowPos` should stay on the UI thread to avoid cross-thread message deadlocks.
pub struct OverlayWindow {
    hwnd: HWND,
    rect: PixelRect,
    _ui_thread_only: PhantomData<*mut ()>,
}

impl OverlayWindow {
    /// Creates and shows a click-through, non-activating topmost overlay covering `rect_px`.
    /// Must be called on the UI (message-loop) thread.
    pub fn new(rect_px: PixelRect) -> Result<Self, Error> {
        Self::create(rect_px, true)
    }

    /// Creates the overlay window without showing it on screen. Useful for headless tests.
    pub fn new_hidden(rect_px: PixelRect) -> Result<Self, Error> {
        Self::create(rect_px, false)
    }

    fn create(rect_px: PixelRect, show: bool) -> Result<Self, Error> {
        let instance = ensure_class_registered()?;
        let (width, height) = rect_px.win32_size();
        // Created without WS_VISIBLE so layered attributes are configured before the window is
        // ever shown, and showing goes through ShowWindow(SW_SHOWNOACTIVATE).
        let hwnd = unsafe {
            CreateWindowExW(
                OVERLAY_EX_STYLE,
                CLASS_NAME,
                w!("Mistle Overlay"),
                WS_POPUP,
                rect_px.x,
                rect_px.y,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|err| {
            eprintln!("CreateWindowExW failed for overlay: {err}");
            Error::Window(err)
        })?;

        if let Err(err) = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) } {
            eprintln!("SetLayeredWindowAttributes(LWA_ALPHA=255) failed on overlay window: {err}");
        }

        // Mark the monitor-sized overlay as non-rude before showing it so Explorer and
        // `SHQueryUserNotificationState` do not classify Mistle as a full-screen application
        // (`QUNS_BUSY`), which would pause Mistle itself and suppress system notifications and
        // auto-hide taskbars.
        if let Err(err) = unsafe {
            SetPropW(
                hwnd,
                NON_RUDE_HWND_PROP,
                Some(HANDLE(std::ptr::without_provenance_mut(1))),
            )
        } {
            eprintln!("SetPropW(NonRudeHWND) failed on overlay window: {err}");
        }

        if show {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            if let Err(err) = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    rect_px.x,
                    rect_px.y,
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            } {
                eprintln!("SetWindowPos(HWND_TOPMOST) failed on overlay show: {err}");
            }
        }

        Ok(Self {
            hwnd,
            rect: rect_px,
            _ui_thread_only: PhantomData,
        })
    }

    /// Moves and resizes the window in physical pixels without activating it. UI thread only.
    pub fn move_to(&mut self, rect_px: PixelRect) -> Result<(), Error> {
        let (width, height) = rect_px.win32_size();
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                rect_px.x,
                rect_px.y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        }
        .map_err(|err| {
            eprintln!("SetWindowPos failed while moving overlay: {err}");
            Error::Window(err)
        })?;
        self.rect = rect_px;
        Ok(())
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn rect(&self) -> PixelRect {
        self.rect
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        let _ = unsafe { RemovePropW(self.hwnd, NON_RUDE_HWND_PROP) };
        if let Err(err) = unsafe { DestroyWindow(self.hwnd) } {
            eprintln!("DestroyWindow failed for overlay: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::GetPropW;

    use super::*;

    #[test]
    fn overlay_window_sets_non_rude_property_and_per_monitor_dpi_is_idempotent() {
        assert!(enable_per_monitor_dpi());
        assert!(enable_per_monitor_dpi());

        let rect = PixelRect::new(0, 0, 64, 64).expect("valid overlay rect");
        let window = OverlayWindow::new_hidden(rect).expect("hidden overlay window");
        let prop = unsafe { GetPropW(window.hwnd(), NON_RUDE_HWND_PROP) };
        assert_eq!(prop.0 as usize, 1);
    }
}
