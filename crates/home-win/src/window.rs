//! Win32 top-level host window: Per-Monitor V2 DPI, single-instance focus, dark/light/high-
//! contrast/reduce-motion theme synchronization, visibility & activation gates, and message loop.

use crate::protocol::PreviewMode;

/// Default logical width in DIPs, matching Mac Home (`520`).
pub const DEFAULT_WIDTH_DIP: i32 = 520;
/// Minimum logical width in DIPs.
pub const MIN_WIDTH_DIP: i32 = 520;
/// Maximum logical width in DIPs (locked width, vertical resize, matching Mac Home).
pub const MAX_WIDTH_DIP: i32 = 520;
/// Minimum logical height in DIPs, matching Mac Home (`420`).
pub const MIN_HEIGHT_DIP: i32 = 420;
/// Ideal startup logical height in DIPs, matching Mac Home (`760`).
pub const IDEAL_HEIGHT_DIP: i32 = 760;
/// Top and bottom work-area margin in DIPs for the opening window height, matching Mac Home (`24`).
pub const WORK_AREA_MARGIN_Y_DIP: i32 = 24;
/// Maximum logical viewport width in DIPs for the expanded wallpaper preview, matching Mac Home.
pub const PREVIEW_MAX_WIDTH_DIP: i32 = 1280;
/// Horizontal work-area margin in DIPs for the expanded wallpaper preview.
pub const PREVIEW_WORK_MARGIN_X_DIP: i32 = 80;
/// Vertical work-area margin in DIPs for the expanded wallpaper preview.
pub const PREVIEW_WORK_MARGIN_Y_DIP: i32 = 156;
/// Extra client height in DIPs below the 16:9 viewport for the single-row preview control bar.
pub const PREVIEW_CONTROLS_HEIGHT_DIP: i32 = 76;
/// Minimum logical height in DIPs while in expanded or fullscreen preview mode.
pub const PREVIEW_MIN_HEIGHT_DIP: i32 = 340;

/// Light canvas color (`#F1F4F9`) from `assets/art/tokens.json`.
pub const LIGHT_CANVAS_RGB: (u8, u8, u8) = (0xF1, 0xF4, 0xF9);
/// Dark canvas color (`#122135`) from `assets/art/tokens.json`.
pub const DARK_CANVAS_RGB: (u8, u8, u8) = (0x12, 0x21, 0x35);
/// Windows 11 DWM sentinel restoring default system titlebar caption styling (`DWMWA_COLOR_DEFAULT`).
pub const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// Accessibility and theme signals observed from Windows and forwarded in `HostToUi::HostInfo`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThemeSignals {
    pub dark_mode: bool,
    pub high_contrast: bool,
    pub reduce_motion: bool,
}

/// Returns the `(R, G, B)` canvas color matching `assets/art/tokens.json`.
pub const fn canvas_rgb(dark_mode: bool) -> (u8, u8, u8) {
    if dark_mode {
        DARK_CANVAS_RGB
    } else {
        LIGHT_CANVAS_RGB
    }
}

/// Packs an `(R, G, B)` tuple into a Win32 GDI `COLORREF` (`0x00BBGGRR`).
pub const fn rgb_to_colorref(rgb: (u8, u8, u8)) -> u32 {
    (rgb.0 as u32) | ((rgb.1 as u32) << 8) | ((rgb.2 as u32) << 16)
}

/// Unpacks a Win32 GDI `COLORREF` (`0x00BBGGRR`) into `(R, G, B)`.
pub const fn colorref_to_rgb(colorref: u32) -> (u8, u8, u8) {
    (
        (colorref & 0xFF) as u8,
        ((colorref >> 8) & 0xFF) as u8,
        ((colorref >> 16) & 0xFF) as u8,
    )
}

/// Returns the Win32 GDI `COLORREF` (`0x00BBGGRR`) for the current light/dark canvas color.
pub const fn canvas_colorref(dark_mode: bool) -> u32 {
    rgb_to_colorref(canvas_rgb(dark_mode))
}

/// Resolves the window/WebView2 backing RGB color for `theme` and `mode`, using
/// `high_contrast_window_rgb` when High Contrast is active.
pub const fn resolve_effective_canvas_rgb(
    theme: ThemeSignals,
    mode: PreviewMode,
    high_contrast_window_rgb: (u8, u8, u8),
) -> (u8, u8, u8) {
    if theme.high_contrast {
        high_contrast_window_rgb
    } else {
        match mode {
            PreviewMode::Fullscreen => (0, 0, 0),
            PreviewMode::Expanded => DARK_CANVAS_RGB,
            PreviewMode::Normal => canvas_rgb(theme.dark_mode),
        }
    }
}

/// Returns the active backing RGB color for the host window brush and WebView2 surface so preview
/// transitions, resizes, and Windows High Contrast themes never flash a mismatched background.
pub fn effective_canvas_rgb(theme: ThemeSignals, mode: PreviewMode) -> (u8, u8, u8) {
    #[cfg(windows)]
    let hc_window_rgb = if theme.high_contrast {
        // SAFETY: Queries the active Windows `COLOR_WINDOW` system `COLORREF`.
        colorref_to_rgb(unsafe {
            windows::Win32::Graphics::Gdi::GetSysColor(windows::Win32::Graphics::Gdi::COLOR_WINDOW)
        })
    } else {
        (0, 0, 0)
    };
    #[cfg(not(windows))]
    let hc_window_rgb = canvas_rgb(theme.dark_mode);
    resolve_effective_canvas_rgb(theme, mode, hc_window_rgb)
}

/// Returns whether the Win32 titlebar chrome should use dark winter styling.
///
/// Entering `PreviewMode::Expanded` in Light Mode switches the titlebar to dark winter navy
/// (`#122135`) to match `.modal-dialog.dark-surface`, unless High Contrast is active.
pub const fn effective_titlebar_dark(
    dark_mode: bool,
    high_contrast: bool,
    preview_mode: PreviewMode,
) -> bool {
    dark_mode || (!high_contrast && matches!(preview_mode, PreviewMode::Expanded))
}

/// Returns the Windows 11 `DWMWA_CAPTION_COLOR` value (`COLORREF` `0x00BBGGRR`), or
/// `DWMWA_COLOR_DEFAULT` under High Contrast so OS accessibility styling is preserved.
pub const fn titlebar_caption_color(
    dark_mode: bool,
    high_contrast: bool,
    preview_mode: PreviewMode,
) -> u32 {
    if high_contrast {
        DWMWA_COLOR_DEFAULT
    } else {
        canvas_colorref(effective_titlebar_dark(
            dark_mode,
            high_contrast,
            preview_mode,
        ))
    }
}

/// Scales a logical DIP value by `dpi` (96 = 100%).
pub fn scale_dip(dip: i32, dpi: u32) -> i32 {
    let dpi = i64::from(dpi.max(96));
    let scaled = (i64::from(dip) * dpi + 48) / 96;
    scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn usable_vertical_bounds(work_top: i32, work_bottom: i32, margin_y: i32) -> (i32, i32, i32) {
    let raw_h = (work_bottom - work_top).max(1);
    let margin = margin_y.max(0);
    let inset = if i64::from(raw_h) > i64::from(margin) * 2 {
        margin
    } else {
        0
    };
    let top = work_top + inset;
    let bottom = work_bottom - inset;
    (top, bottom, (bottom - top).max(1))
}

/// Centers a `(width, height)` window rectangle inside a monitor work area `(left, top, right,
/// bottom)` inset vertically by `margin_y` at top and bottom, clamping dimensions if the usable
/// area is smaller than the target window size.
pub fn centered_in_work_area(
    width: i32,
    height: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin_y: i32,
) -> (i32, i32, i32, i32) {
    let avail_w = (work_right - work_left).max(1);
    let (usable_top, _, usable_h) = usable_vertical_bounds(work_top, work_bottom, margin_y);
    let w = width.min(avail_w).max(1);
    let h = height.min(usable_h).max(1);
    let x = work_left + (avail_w - w) / 2;
    let y = usable_top + (usable_h - h) / 2;
    (x, y, w, h)
}

/// Clamps a saved normal window rectangle into a target monitor work area inset vertically by
/// `margin_y` at top and bottom, enforcing the DPI-scaled locked normal width (`target_w`) and at
/// least the DPI-scaled ideal outer height (`ideal_h`) capped to the usable height. Keeps the
/// saved top edge where possible before clamping fully inside the usable area.
#[allow(clippy::too_many_arguments)]
pub fn clamp_restored_normal_rect(
    saved_left: i32,
    saved_top: i32,
    saved_h: i32,
    target_w: i32,
    ideal_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    margin_y: i32,
) -> (i32, i32, i32, i32) {
    let avail_w = (work_right - work_left).max(1);
    let (usable_top, usable_bottom, usable_h) =
        usable_vertical_bounds(work_top, work_bottom, margin_y);
    let w = target_w.clamp(1, avail_w);
    let h = saved_h.max(ideal_h).clamp(1, usable_h);
    let max_x = (work_right - w).max(work_left);
    let max_y = (usable_bottom - h).max(usable_top);
    let x = saved_left.clamp(work_left, max_x);
    let y = saved_top.clamp(usable_top, max_y);
    (x, y, w, h)
}

/// Computes the expanded wallpaper preview `(client_width, client_height)` in physical pixels
/// for a monitor work area `(work_w, work_h)` at `dpi`, matching Mac `WallpaperPreview.previewSize`.
pub fn expanded_preview_client_size(work_w: i32, work_h: i32, dpi: u32) -> (i32, i32) {
    let max_w = i64::from(scale_dip(PREVIEW_MAX_WIDTH_DIP, dpi));
    let avail_w = i64::from(work_w) - i64::from(scale_dip(PREVIEW_WORK_MARGIN_X_DIP, dpi));
    let avail_h = i64::from(work_h) - i64::from(scale_dip(PREVIEW_WORK_MARGIN_Y_DIP, dpi));
    let by_height = (avail_h * 16) / 9;
    let min_w = i64::from(scale_dip(MIN_WIDTH_DIP, dpi));
    let vp_w = max_w.min(avail_w).min(by_height).max(min_w);
    let vp_h = (vp_w * 9) / 16;
    let client_h = vp_h + i64::from(scale_dip(PREVIEW_CONTROLS_HEIGHT_DIP, dpi));
    (
        vp_w.clamp(1, i64::from(i32::MAX)) as i32,
        client_h.clamp(1, i64::from(i32::MAX)) as i32,
    )
}

#[cfg(windows)]
mod win {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::mem::size_of;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex, mpsc};

    use effects_core::ipc::Command;
    use effects_core::ipc::server::MAX_QUEUED;
    use windows::Win32::Foundation::{
        COLORREF, CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
        ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
        RECT, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HBRUSH, HDC, HGDIOBJ,
        InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, MonitorFromRect,
        MonitorFromWindow,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor,
        GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
        SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
        DispatchMessageW, FindWindowW, GWL_STYLE, GWLP_USERDATA, GetClientRect, GetCursorPos,
        GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HICON, ICON_BIG,
        ICON_SMALL, IDC_ARROW, IMAGE_FLAGS, IMAGE_ICON, IsIconic, IsWindowVisible, KillTimer,
        LR_DEFAULTCOLOR, LR_SHARED, LoadCursorW, LoadImageW, MB_ICONERROR, MB_OK, MINMAXINFO, MSG,
        MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW, SIZE_MINIMIZED, SM_CXICON,
        SM_CXSMICON, SM_CYICON, SM_CYSMICON, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
        SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SYSTEM_METRICS_INDEX,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, SetTimer,
        SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage,
        WA_ACTIVE, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_NCDESTROY, WM_SETICON,
        WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE, WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_CAPTION,
        WS_EX_APPWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        WS_VISIBLE,
    };
    use windows::core::{BOOL, PCWSTR, w};

    use super::{
        DEFAULT_WIDTH_DIP, IDEAL_HEIGHT_DIP, MAX_WIDTH_DIP, MIN_HEIGHT_DIP, MIN_WIDTH_DIP,
        PREVIEW_MIN_HEIGHT_DIP, ThemeSignals, WORK_AREA_MARGIN_Y_DIP, centered_in_work_area,
        clamp_restored_normal_rect, effective_canvas_rgb, effective_titlebar_dark,
        expanded_preview_client_size, rgb_to_colorref, scale_dip, titlebar_caption_color,
    };
    use crate::args::LaunchArgs;
    use crate::bridge::{self, SaveOutcome};
    use crate::client::{ClientState, agent_pipe_name, home_mutex_name, home_window_class};
    use crate::paths::{self, AssetDirs};
    use crate::pipe_client::{PipeClient, PipeEvent, current_user_sid};
    use crate::protocol::{HostToUi, PreviewMode, UiToHost, WallpaperPreviewInfo};
    use crate::video::{Mp4ExportParams, Mp4Exporter, VideoEvent};
    use crate::webview::{self, SharedFrameRing, WebViewCallbacks, WebViewConfig, WebViewHost};

    const WINDOW_STYLE_FLAGS: WINDOW_STYLE = WINDOW_STYLE(
        WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_THICKFRAME.0,
    );
    const WINDOW_EX_STYLE_FLAGS: WINDOW_EX_STYLE = WS_EX_APPWINDOW;

    const IPC_IDLE: u8 = 0;
    const IPC_POSTED: u8 = 1;
    const IPC_MISSED: u8 = 2;

    const WM_APP_IPC_EVENT: u32 = WM_APP + 1;
    const WM_APP_VIDEO_EVENT: u32 = WM_APP + 2;
    const WM_APP_ACTIVATE_INSTANCE: u32 = WM_APP + 3;
    const WM_APP_UI_MESSAGE: u32 = WM_APP + 4;
    const WM_APP_WEBVIEW_FAILED: u32 = WM_APP + 5;

    const REVEAL_TIMER_ID: usize = 1;
    const REVEAL_FALLBACK_MS: u32 = 800;
    const APP_ICON_RESOURCE_ID: usize = 1;

    fn to_wide_z(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct OwnedIcon(HICON);
    impl Drop for OwnedIcon {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Exclusively owns a non-shared `HICON` created by `LoadImageW`.
                let _ = unsafe { DestroyIcon(self.0) };
            }
        }
    }

    fn icon_metric_for_dpi(metric: SYSTEM_METRICS_INDEX, fallback_dip: i32, dpi: u32) -> i32 {
        let dpi = dpi.max(96);
        // SAFETY: Queries standard Win32 icon metric scaled to `dpi`.
        match unsafe { GetSystemMetricsForDpi(metric, dpi) } {
            px if px > 0 => px,
            _ => scale_dip(fallback_dip, dpi).max(1),
        }
    }

    fn load_app_icon(hinstance: HINSTANCE, cx: i32, cy: i32, flags: IMAGE_FLAGS) -> Option<HICON> {
        // SAFETY: Loads embedded `RT_GROUP_ICON` resource ID `1` from this module.
        let handle = unsafe {
            LoadImageW(
                Some(hinstance),
                PCWSTR(std::ptr::without_provenance(APP_ICON_RESOURCE_ID)),
                IMAGE_ICON,
                cx,
                cy,
                flags,
            )
        }
        .ok()?;
        let hicon = HICON(handle.0);
        (!hicon.is_invalid()).then_some(hicon)
    }

    struct OleGuard;
    impl OleGuard {
        fn init() -> Result<Self, String> {
            // SAFETY: Initializes STA OLE/COM for WebView2, clipboard, and `IFileSaveDialog`.
            let hr = unsafe { OleInitialize(None) };
            if hr.is_err() {
                return Err(format!("OleInitialize failed: {hr:?}"));
            }
            Ok(Self)
        }
    }
    impl Drop for OleGuard {
        fn drop(&mut self) {
            // SAFETY: Balances `OleInitialize` on the UI thread.
            unsafe { OleUninitialize() };
        }
    }

    struct MutexGuard(HANDLE);
    impl Drop for MutexGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: Owned mutex handle created by `CreateMutexW`.
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    enum SingleInstance {
        Owned(MutexGuard),
        AlreadyRunning,
    }

    fn acquire_single_instance(
        mutex_name: &str,
        window_class: &str,
        tour: bool,
    ) -> Result<SingleInstance, String> {
        let wide_mutex = to_wide_z(mutex_name);
        // SAFETY: `wide_mutex` is NUL-terminated UTF-16.
        match unsafe { CreateMutexW(None, false, PCWSTR(wide_mutex.as_ptr())) } {
            Ok(handle) => {
                let guard = MutexGuard(handle);
                // SAFETY: Reads thread-local Win32 last error immediately after `CreateMutexW`.
                if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                    focus_existing_instance(window_class, tour);
                    Ok(SingleInstance::AlreadyRunning)
                } else {
                    Ok(SingleInstance::Owned(guard))
                }
            }
            Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => {
                focus_existing_instance(window_class, tour);
                Ok(SingleInstance::AlreadyRunning)
            }
            Err(err) => Err(format!("CreateMutexW failed: {err}")),
        }
    }

    fn focus_existing_instance(window_class: &str, tour: bool) {
        let wide_class = to_wide_z(window_class);
        // SAFETY: Looks up this user's existing Home top-level window by per-user class name.
        if let Ok(existing) = unsafe { FindWindowW(PCWSTR(wide_class.as_ptr()), PCWSTR::null()) }
            && !existing.is_invalid()
        {
            let mut existing_pid = 0u32;
            // SAFETY: Queries the process ID owning `existing` to grant foreground activation rights.
            let _ = unsafe { GetWindowThreadProcessId(existing, Some(&mut existing_pid)) };
            if existing_pid != 0 {
                // SAFETY: Allows the existing Home process to raise its window into the foreground.
                let _ = unsafe { AllowSetForegroundWindow(existing_pid) };
            }
            // SAFETY: Sends custom activation message to the existing Home instance.
            let _ = unsafe {
                PostMessageW(
                    Some(existing),
                    WM_APP_ACTIVATE_INSTANCE,
                    WPARAM(usize::from(tour)),
                    LPARAM(0),
                )
            };
            // SAFETY: Best-effort bring-to-front from the launching process as well.
            if unsafe { IsIconic(existing) }.as_bool() {
                let _ = unsafe { ShowWindow(existing, SW_RESTORE) };
            }
            let _ = unsafe { SetForegroundWindow(existing) };
        }
    }

    fn query_theme_signals() -> ThemeSignals {
        ThemeSignals {
            dark_mode: query_dark_mode(),
            high_contrast: query_high_contrast(),
            reduce_motion: query_reduce_motion(),
        }
    }

    fn query_dark_mode() -> bool {
        let mut value = 1u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: Reads `REG_DWORD` `AppsUseLightTheme` into stack `u32`.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut value as *mut u32).cast()),
                Some(&mut size),
            )
        };
        status.is_ok() && value == 0
    }

    fn query_high_contrast() -> bool {
        let mut hc = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // SAFETY: `cbSize` matches `size_of::<HIGHCONTRASTW>()`.
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                hc.cbSize,
                Some((&mut hc as *mut HIGHCONTRASTW).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && (hc.dwFlags & HCF_HIGHCONTRASTON) != Default::default()
    }

    fn query_reduce_motion() -> bool {
        let mut enabled = BOOL(1);
        // SAFETY: Queries client-area animation flag into stack `BOOL`.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut BOOL).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && !enabled.as_bool()
    }

    const DWMWA_CAPTION_COLOR: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(35);

    fn apply_dwm_dark_mode(hwnd: HWND, theme: ThemeSignals, preview_mode: PreviewMode) {
        let effective_dark =
            effective_titlebar_dark(theme.dark_mode, theme.high_contrast, preview_mode);
        let value = BOOL::from(effective_dark);
        // SAFETY: `DWMWA_USE_IMMERSIVE_DARK_MODE` takes a `BOOL` (4 bytes) on Win10 1903+/Win11.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&value as *const BOOL).cast(),
                size_of::<BOOL>() as u32,
            )
        };
        let caption_color =
            titlebar_caption_color(theme.dark_mode, theme.high_contrast, preview_mode);
        // SAFETY: `DWMWA_CAPTION_COLOR` (`DWMWINDOWATTRIBUTE(35)`) takes a `COLORREF` (`u32`,
        // 4 bytes) on Windows 11; errors are ignored so Windows 10 degrades gracefully.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&caption_color as *const u32).cast(),
                size_of::<u32>() as u32,
            )
        };
    }

    fn make_solid_brush(rgb: (u8, u8, u8)) -> HBRUSH {
        // SAFETY: Creates a GDI solid brush from `COLORREF`.
        unsafe { CreateSolidBrush(COLORREF(rgb_to_colorref(rgb))) }
    }

    fn window_frame_size_for_client(client_w: i32, client_h: i32, dpi: u32) -> (i32, i32) {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: client_w,
            bottom: client_h,
        };
        // SAFETY: Computes outer window frame dimensions for the given DPI and style flags.
        let _ = unsafe {
            AdjustWindowRectExForDpi(
                &mut rect,
                WINDOW_STYLE_FLAGS,
                false,
                WINDOW_EX_STYLE_FLAGS,
                dpi,
            )
        };
        (rect.right - rect.left, rect.bottom - rect.top)
    }

    fn primary_work_area() -> RECT {
        let mut cursor = POINT::default();
        // SAFETY: Reads pointer coordinates; falls back to origin `(0, 0)` on failure.
        let _ = unsafe { GetCursorPos(&mut cursor) };
        // SAFETY: Selects monitor nearest to cursor (or primary monitor).
        let monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `cbSize` matches `size_of::<MONITORINFO>()`.
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 800,
            }
        }
    }

    fn monitor_info_for_window(hwnd: HWND) -> MONITORINFO {
        // SAFETY: Queries the monitor nearest to `hwnd`.
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `cbSize` matches `size_of::<MONITORINFO>()`.
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            info
        } else {
            let fallback = RECT {
                left: 0,
                top: 0,
                right: 1280,
                bottom: 800,
            };
            MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                rcMonitor: fallback,
                rcWork: fallback,
                dwFlags: 0,
            }
        }
    }

    fn show_error_box(parent: Option<HWND>, message: &str) {
        let body = to_wide_z(message);
        // SAFETY: NUL-terminated UTF-16 strings.
        unsafe {
            MessageBoxW(
                parent,
                PCWSTR(body.as_ptr()),
                w!("Mistle"),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    struct SaveDialogGuard<'a>(&'a Cell<bool>);
    impl<'a> SaveDialogGuard<'a> {
        fn enter(flag: &'a Cell<bool>) -> Self {
            flag.set(true);
            Self(flag)
        }
    }
    impl Drop for SaveDialogGuard<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    struct HostState {
        hwnd: HWND,
        hinstance: HINSTANCE,
        local_app_data: PathBuf,
        tour_path: PathBuf,
        assets: AssetDirs,
        app_version: String,
        wallpapers_available: Vec<WallpaperPreviewInfo>,
        theme: Cell<ThemeSignals>,
        tour_completed: Cell<bool>,
        start_tour: Cell<bool>,
        ui_ready: Cell<bool>,
        revealed: Cell<bool>,
        visible: Cell<bool>,
        closing: Cell<bool>,
        pending_close: Cell<bool>,
        preview_mode: Cell<PreviewMode>,
        saved_normal_rect: Cell<Option<RECT>>,
        save_dialog_open: Cell<bool>,
        pending_mp4_dialog: Cell<Option<(u64, bool)>>,
        exit_code: Cell<i32>,
        bg_rgb: Cell<(u8, u8, u8)>,
        bg_brush: Cell<HBRUSH>,
        icon_big: RefCell<Option<OwnedIcon>>,
        icon_small: RefCell<Option<OwnedIcon>>,
        webview: RefCell<Option<WebViewHost>>,
        client_state: RefCell<ClientState>,
        // Drop the receiver before the worker, which can be waiting for room.
        ipc_queue: RefCell<Option<mpsc::Receiver<PipeEvent>>>,
        ipc_wake: Arc<AtomicU8>,
        pipe_client: RefCell<Option<PipeClient>>,
        video_queue: Arc<Mutex<VecDeque<VideoEvent>>>,
        ui_queue: Mutex<VecDeque<UiToHost>>,
        fatal_error: Mutex<Option<String>>,
        video_exporter: RefCell<Mp4Exporter>,
        active_shared_ring: RefCell<Option<SharedFrameRing>>,
        active_mp4_target: RefCell<Option<(u64, PathBuf)>>,
        last_saved_postcard: RefCell<Option<PathBuf>>,
    }

    impl HostState {
        fn apply_window_icons(&self, dpi: u32) {
            if self.closing.get() {
                return;
            }
            let big_cx = icon_metric_for_dpi(SM_CXICON, 32, dpi);
            let big_cy = icon_metric_for_dpi(SM_CYICON, 32, dpi);
            if let Some(big) = load_app_icon(self.hinstance, big_cx, big_cy, LR_DEFAULTCOLOR) {
                let owned = OwnedIcon(big);
                // SAFETY: Installs the new large icon on `hwnd` before destroying the old handle.
                let _ = unsafe {
                    SendMessageW(
                        self.hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_BIG as usize)),
                        Some(LPARAM(owned.0.0 as isize)),
                    )
                };
                let previous = self.icon_big.borrow_mut().replace(owned);
                drop(previous);
            }

            let small_cx = icon_metric_for_dpi(SM_CXSMICON, 16, dpi);
            let small_cy = icon_metric_for_dpi(SM_CYSMICON, 16, dpi);
            if let Some(small) = load_app_icon(self.hinstance, small_cx, small_cy, LR_DEFAULTCOLOR)
            {
                let owned = OwnedIcon(small);
                // SAFETY: Installs the new small icon on `hwnd` before destroying the old handle.
                let _ = unsafe {
                    SendMessageW(
                        self.hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_SMALL as usize)),
                        Some(LPARAM(owned.0.0 as isize)),
                    )
                };
                let previous = self.icon_small.borrow_mut().replace(owned);
                drop(previous);
            }
        }

        fn release_window_icons(&self) {
            let big = self.icon_big.borrow_mut().take();
            let small = self.icon_small.borrow_mut().take();
            drop(big);
            drop(small);
        }

        fn post_to_ui(&self, message: &HostToUi) {
            if !self.ui_ready.get() || self.closing.get() {
                return;
            }
            if let Some(webview) = self.webview.borrow().as_ref() {
                webview.post_message(message);
            }
        }

        fn enqueue_ui_message(&self, msg: UiToHost) {
            if self.closing.get() {
                return;
            }
            if let Ok(mut queue) = self.ui_queue.lock() {
                queue.push_back(msg);
            }
            // SAFETY: Posts to our UI-thread window so UI actions execute outside WebView2 COM callbacks.
            let _ =
                unsafe { PostMessageW(Some(self.hwnd), WM_APP_UI_MESSAGE, WPARAM(0), LPARAM(0)) };
        }

        fn drain_ui_messages(&self) {
            loop {
                if self.closing.get() {
                    break;
                }
                let next = match self.ui_queue.lock() {
                    Ok(mut queue) => queue.pop_front(),
                    Err(_) => None,
                };
                let Some(msg) = next else {
                    break;
                };
                self.handle_ui_message(msg);
            }
        }

        fn record_fatal_error(&self, err: String) {
            self.exit_code.set(1);
            if let Ok(mut slot) = self.fatal_error.lock()
                && slot.is_none()
            {
                *slot = Some(err);
            }
            if !self.closing.get() {
                // SAFETY: Defers modal `MessageBoxW` and `DestroyWindow` out of WebView2 callbacks.
                let _ = unsafe {
                    PostMessageW(Some(self.hwnd), WM_APP_WEBVIEW_FAILED, WPARAM(0), LPARAM(0))
                };
            }
        }

        fn handle_webview_failed(&self) {
            if self.closing.get() {
                return;
            }
            let err = match self.fatal_error.lock() {
                Ok(mut slot) => slot.take(),
                Err(_) => None,
            };
            let Some(err) = err else {
                return;
            };
            self.exit_code.set(1);
            // SAFETY: Cancels fallback reveal timer so an empty window does not flash over the error box.
            let _ = unsafe { KillTimer(Some(self.hwnd), REVEAL_TIMER_ID) };
            show_error_box(Some(self.hwnd), &err);
            if !self.closing.get() {
                self.closing.set(true);
                // SAFETY: Closes the host window cleanly after fatal WebView2 init failure.
                let _ = unsafe { DestroyWindow(self.hwnd) };
            }
        }

        fn build_host_info(&self, start_tour: bool) -> HostToUi {
            let theme = self.theme.get();
            HostToUi::HostInfo {
                app_version: self.app_version.clone(),
                tour_completed: self.tour_completed.get(),
                start_tour,
                dark_mode: theme.dark_mode,
                high_contrast: theme.high_contrast,
                reduce_motion: theme.reduce_motion,
                can_start_agent: self.assets.agent_exe.as_ref().is_some_and(|p| p.is_file()),
                wallpapers_available: self.wallpapers_available.clone(),
            }
        }

        fn reveal_window(&self) {
            if self.closing.get() || self.exit_code.get() != 0 || self.revealed.replace(true) {
                return;
            }
            // SAFETY: Cancels fallback reveal timer on our UI-thread window.
            let _ = unsafe { KillTimer(Some(self.hwnd), REVEAL_TIMER_ID) };
            // SAFETY: Reveals window once WebView2 is painted to avoid white flash.
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOW) };
            let _ = unsafe { SetForegroundWindow(self.hwnd) };
            self.set_visible(true);
            if let Some(webview) = self.webview.borrow().as_ref() {
                webview.focus();
            }
        }

        fn set_visible(&self, visible: bool) {
            if self.visible.replace(visible) != visible {
                self.post_to_ui(&HostToUi::WindowVisibility { visible });
            }
        }

        fn sync_surface_colors(&self) {
            let rgb = effective_canvas_rgb(self.theme.get(), self.preview_mode.get());
            let brush_missing = self.bg_brush.get().0.is_null();
            if brush_missing || self.bg_rgb.get() != rgb {
                self.bg_rgb.set(rgb);
                let old_brush = self.bg_brush.replace(make_solid_brush(rgb));
                if !old_brush.0.is_null() {
                    // SAFETY: Releases previous GDI brush owned by `HostState`.
                    let _ = unsafe { DeleteObject(HGDIOBJ(old_brush.0)) };
                }
                if let Some(webview) = self.webview.borrow().as_ref() {
                    webview.set_background_rgb(rgb);
                }
                // SAFETY: Repaints window background with the updated canvas color.
                let _ = unsafe { InvalidateRect(Some(self.hwnd), None, true) };
            } else if let Some(webview) = self.webview.borrow().as_ref() {
                webview.set_background_rgb(rgb);
            }
        }

        fn set_preview_mode(&self, mode: PreviewMode) {
            if self.closing.get() {
                return;
            }
            let prev = self.preview_mode.get();
            if prev == mode {
                return;
            }

            if prev == PreviewMode::Normal {
                // SAFETY: Queries iconic state and outer rectangle of our live window.
                let iconic = unsafe { IsIconic(self.hwnd) }.as_bool();
                if !iconic {
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(self.hwnd, &mut rect) }.is_ok()
                        && rect.right > rect.left
                        && rect.bottom > rect.top
                    {
                        self.saved_normal_rect.set(Some(rect));
                    }
                }
            }

            // Update mode and backing surface colors before changing style or size so
            // `WM_GETMINMAXINFO` unlocks bounds and `WM_ERASEBKGND` / WebView2 never flash.
            self.preview_mode.set(mode);
            self.sync_surface_colors();

            // SAFETY: Preserves current visibility bit when rewriting `GWL_STYLE`.
            let visible_flag = if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
                WS_VISIBLE.0
            } else {
                0
            };

            match mode {
                PreviewMode::Normal => {
                    if prev == PreviewMode::Fullscreen {
                        let style = WINDOW_STYLE(WINDOW_STYLE_FLAGS.0 | visible_flag);
                        // SAFETY: Restores standard framed window style on our UI-thread window.
                        unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, style.0 as isize) };
                    }
                    apply_dwm_dark_mode(self.hwnd, self.theme.get(), mode);
                    let (x, y, w, h) = if let Some(saved) = self.saved_normal_rect.take() {
                        // SAFETY: Finds the monitor nearest to `saved` even if the original
                        // monitor was unplugged during preview.
                        let monitor = unsafe { MonitorFromRect(&saved, MONITOR_DEFAULTTONEAREST) };
                        let mut info = MONITORINFO {
                            cbSize: size_of::<MONITORINFO>() as u32,
                            ..Default::default()
                        };
                        // SAFETY: `cbSize` matches `size_of::<MONITORINFO>()`.
                        let work = if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                            info.rcWork
                        } else {
                            monitor_info_for_window(self.hwnd).rcWork
                        };
                        let mut dpi_x = 0u32;
                        let mut dpi_y = 0u32;
                        // SAFETY: Queries effective DPI of the target monitor, falling back to
                        // current window DPI.
                        let dpi = if unsafe {
                            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y)
                        }
                        .is_ok()
                            && dpi_x >= 96
                        {
                            dpi_x
                        } else {
                            unsafe { GetDpiForWindow(self.hwnd) }.max(96)
                        };
                        let (target_w, ideal_h) = window_frame_size_for_client(
                            scale_dip(DEFAULT_WIDTH_DIP, dpi),
                            scale_dip(IDEAL_HEIGHT_DIP, dpi),
                            dpi,
                        );
                        let margin_y = scale_dip(WORK_AREA_MARGIN_Y_DIP, dpi);
                        clamp_restored_normal_rect(
                            saved.left,
                            saved.top,
                            saved.bottom - saved.top,
                            target_w,
                            ideal_h,
                            work.left,
                            work.top,
                            work.right,
                            work.bottom,
                            margin_y,
                        )
                    } else {
                        let work = monitor_info_for_window(self.hwnd).rcWork;
                        // SAFETY: Queries current DPI for our live window.
                        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
                        let (outer_w, outer_h) = window_frame_size_for_client(
                            scale_dip(DEFAULT_WIDTH_DIP, dpi),
                            scale_dip(IDEAL_HEIGHT_DIP, dpi),
                            dpi,
                        );
                        let margin_y = scale_dip(WORK_AREA_MARGIN_Y_DIP, dpi);
                        centered_in_work_area(
                            outer_w,
                            outer_h,
                            work.left,
                            work.top,
                            work.right,
                            work.bottom,
                            margin_y,
                        )
                    };
                    // SAFETY: Restores normal window geometry and refreshes non-client frame.
                    let _ = unsafe {
                        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_FRAMECHANGED | SWP_NOZORDER)
                    };
                }
                PreviewMode::Expanded => {
                    // SAFETY: Reads current `GWL_STYLE` of our live top-level window.
                    let current_style = unsafe { GetWindowLongPtrW(self.hwnd, GWL_STYLE) } as u32;
                    let needs_style = prev == PreviewMode::Fullscreen
                        || (current_style & WS_POPUP.0) != 0
                        || (current_style & WINDOW_STYLE_FLAGS.0) != WINDOW_STYLE_FLAGS.0;
                    if needs_style {
                        let style = WINDOW_STYLE(WINDOW_STYLE_FLAGS.0 | visible_flag);
                        // SAFETY: Restores framed top-level style when leaving fullscreen.
                        unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, style.0 as isize) };
                    }
                    apply_dwm_dark_mode(self.hwnd, self.theme.get(), mode);
                    let work = monitor_info_for_window(self.hwnd).rcWork;
                    // SAFETY: Queries current DPI for our live window.
                    let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
                    let work_w = work.right - work.left;
                    let work_h = work.bottom - work.top;
                    let (client_w, client_h) = expanded_preview_client_size(work_w, work_h, dpi);
                    let (outer_w, outer_h) = window_frame_size_for_client(client_w, client_h, dpi);
                    let (x, y, w, h) = centered_in_work_area(
                        outer_w,
                        outer_h,
                        work.left,
                        work.top,
                        work.right,
                        work.bottom,
                        0,
                    );
                    // SAFETY: Resizes and centers our window on the current monitor work area.
                    let _ = unsafe {
                        SetWindowPos(self.hwnd, None, x, y, w, h, SWP_FRAMECHANGED | SWP_NOZORDER)
                    };
                }
                PreviewMode::Fullscreen => {
                    let mon = monitor_info_for_window(self.hwnd).rcMonitor;
                    let style = WINDOW_STYLE(WS_POPUP.0 | visible_flag);
                    // SAFETY: Switches our top-level window to borderless fullscreen popup style.
                    unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, style.0 as isize) };
                    // SAFETY: Resizes window to cover the full monitor rect (`rcMonitor`).
                    let _ = unsafe {
                        SetWindowPos(
                            self.hwnd,
                            None,
                            mon.left,
                            mon.top,
                            mon.right - mon.left,
                            mon.bottom - mon.top,
                            SWP_FRAMECHANGED | SWP_NOZORDER,
                        )
                    };
                }
            }

            let mut client_rect = RECT::default();
            // SAFETY: Syncs WebView2 client bounds immediately after style/size transitions.
            let _ = unsafe { GetClientRect(self.hwnd, &mut client_rect) };
            if let Some(webview) = self.webview.borrow().as_ref() {
                webview.set_bounds(client_rect);
            }
        }

        fn update_theme_if_changed(&self) {
            let next = query_theme_signals();
            let prev = self.theme.replace(next);
            if prev == next {
                if next.high_contrast {
                    // High Contrast palette switches can change `COLOR_WINDOW` without toggling flags.
                    self.sync_surface_colors();
                }
                return;
            }
            if prev.dark_mode != next.dark_mode || prev.high_contrast != next.high_contrast {
                apply_dwm_dark_mode(self.hwnd, next, self.preview_mode.get());
                self.sync_surface_colors();
            }
            self.post_to_ui(&self.build_host_info(false));
        }

        fn drain_ipc_events(&self) {
            self.ipc_wake.swap(IPC_IDLE, Ordering::AcqRel);
            let events: Vec<PipeEvent> = match self.ipc_queue.borrow().as_ref() {
                Some(queue) => queue.try_iter().take(MAX_QUEUED).collect(),
                None => return,
            };
            let mut outbound = Vec::new();
            let mut drop_pipe = false;
            {
                let mut state = self.client_state.borrow_mut();
                for event in events {
                    match event {
                        PipeEvent::Opened => state.on_pipe_opened(),
                        PipeEvent::Line(line) => {
                            let outcome = state.on_agent_line(&line);
                            outbound.extend(outcome.messages);
                            if outcome.drop_connection {
                                drop_pipe = true;
                            }
                        }
                        PipeEvent::Disconnected => {
                            outbound.extend(state.on_disconnected());
                        }
                    }
                }
            }
            if drop_pipe && let Some(pipe) = self.pipe_client.borrow().as_ref() {
                pipe.reconnect();
            }
            for msg in &outbound {
                self.post_to_ui(msg);
            }
        }

        fn drain_video_events(&self) {
            let events: Vec<VideoEvent> = match self.video_queue.lock() {
                Ok(mut queue) => queue.drain(..).collect(),
                Err(_) => return,
            };
            for event in events {
                let msg = match event {
                    VideoEvent::Progress { job_id, fraction } => {
                        HostToUi::ExportProgress { job_id, fraction }
                    }
                    VideoEvent::Done {
                        job_id,
                        ok,
                        cancelled,
                        error,
                    } => {
                        {
                            let mut ring_slot = self.active_shared_ring.borrow_mut();
                            if ring_slot.as_ref().is_some_and(|r| r.job_id() == job_id) {
                                *ring_slot = None;
                            }
                        }
                        let completed_path = {
                            let mut target_slot = self.active_mp4_target.borrow_mut();
                            if target_slot.as_ref().is_some_and(|(id, _)| *id == job_id) {
                                target_slot.take().map(|(_, path)| path)
                            } else {
                                None
                            }
                        };
                        if ok && let Some(path) = completed_path {
                            *self.last_saved_postcard.borrow_mut() = Some(path);
                        }
                        HostToUi::ExportDone {
                            job_id,
                            ok,
                            cancelled,
                            error,
                        }
                    }
                };
                self.post_to_ui(&msg);
            }
        }

        fn video_callback(&self) -> Arc<dyn Fn(VideoEvent) + Send + Sync> {
            let queue = self.video_queue.clone();
            let hwnd_raw = self.hwnd.0 as usize;
            Arc::new(move |event| {
                if let Ok(mut q) = queue.lock() {
                    q.push_back(event);
                }
                // SAFETY: `PostMessageW` is thread-safe; `hwnd_raw` is the UI thread window.
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(hwnd_raw as *mut std::ffi::c_void)),
                        WM_APP_VIDEO_EVENT,
                        WPARAM(0),
                        LPARAM(0),
                    )
                };
            })
        }

        fn send_action_result(&self, request_id: u64, res: Result<(), String>) {
            let msg = match res {
                Ok(()) => HostToUi::ActionResult {
                    request_id,
                    ok: true,
                    error: None,
                },
                Err(err) => HostToUi::ActionResult {
                    request_id,
                    ok: false,
                    error: Some(err),
                },
            };
            self.post_to_ui(&msg);
        }

        fn handle_ui_message(&self, msg: UiToHost) {
            match msg {
                UiToHost::Ready => {
                    self.ui_ready.set(true);
                    let trigger_tour = self.start_tour.replace(false);
                    self.post_to_ui(&self.build_host_info(trigger_tour));
                    let snapshot = self.client_state.borrow().snapshot_for_ready();
                    for item in &snapshot {
                        self.post_to_ui(item);
                    }
                    self.post_to_ui(&HostToUi::WindowVisibility {
                        visible: self.visible.get(),
                    });
                    self.reveal_window();
                }
                UiToHost::CloseWindow => {
                    if !self.closing.get() {
                        // SAFETY: Posts `WM_CLOSE` to our UI-thread window so teardown follows the
                        // normal close path (including deferring while a Save dialog is open).
                        let _ = unsafe {
                            PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                    }
                }
                UiToHost::SendCommand { command } => {
                    if !self.client_state.borrow().can_send_command() {
                        return;
                    }
                    if let Some(pipe) = self.pipe_client.borrow().as_ref() {
                        let _ = pipe.send_command(&command);
                    }
                }
                UiToHost::SetWallpaperTime { time } => {
                    if !self.client_state.borrow().can_send_command() {
                        return;
                    }
                    if let Some(pipe) = self.pipe_client.borrow().as_ref() {
                        let _ = pipe.send_wallpaper_time(time);
                    }
                }
                UiToHost::SetTreeGifts { gifts } => {
                    if !self.client_state.borrow().can_send_command() {
                        return;
                    }
                    if let Some(pipe) = self.pipe_client.borrow().as_ref()
                        && let Err(err) = pipe.send_command(&Command::SetTreeGifts { gifts })
                    {
                        eprintln!("Failed to send set_tree_gifts: {err:?}");
                    }
                }
                UiToHost::Reconnect => {
                    let updates = self.client_state.borrow_mut().on_manual_reconnect();
                    for item in &updates {
                        self.post_to_ui(item);
                    }
                    if let Some(pipe) = self.pipe_client.borrow().as_ref() {
                        pipe.reconnect();
                    }
                }
                UiToHost::StartAgent { request_id } => {
                    let res = bridge::start_agent(self.assets.agent_exe.as_deref());
                    if res.is_ok() {
                        // Drain any stale pre-spawn `Disconnected` events before entering `Connecting`.
                        self.drain_ipc_events();
                        let updates = self.client_state.borrow_mut().on_manual_reconnect();
                        for item in &updates {
                            self.post_to_ui(item);
                        }
                        if let Some(pipe) = self.pipe_client.borrow().as_ref() {
                            pipe.reconnect_after_agent_start();
                        }
                    }
                    if let Some(id) = request_id {
                        self.send_action_result(id, res);
                    }
                }
                UiToHost::SetTourCompleted { completed } => {
                    self.tour_completed.set(completed);
                    if completed {
                        self.start_tour.set(false);
                    }
                    if let Err(err) = paths::save_tour_completed(&self.tour_path, completed) {
                        eprintln!("Failed to save home-tour.json: {err}");
                    }
                }
                UiToHost::SetPreviewMode { mode } => {
                    self.set_preview_mode(mode);
                }
                UiToHost::OpenStartupSettings { request_id } => {
                    let res = bridge::open_startup_settings(self.hwnd);
                    if let Some(id) = request_id {
                        self.send_action_result(id, res);
                    }
                }
                UiToHost::ShowCrashReport {
                    request_id,
                    report_ms,
                } => {
                    let res = bridge::show_crash_report(&self.local_app_data, report_ms);
                    if let Some(id) = request_id {
                        self.send_action_result(id, res);
                    }
                }
                UiToHost::CopyCrashReport {
                    request_id,
                    report_ms,
                } => {
                    let res = bridge::copy_crash_report(self.hwnd, &self.local_app_data, report_ms);
                    self.send_action_result(request_id, res);
                }
                UiToHost::CopyText { request_id, text } => {
                    let res = bridge::copy_text(self.hwnd, &text);
                    self.send_action_result(request_id, res);
                }
                UiToHost::ReadClipboardText { request_id } => {
                    let text = bridge::read_clipboard_text(self.hwnd).ok().flatten();
                    self.post_to_ui(&HostToUi::ClipboardText { request_id, text });
                }
                UiToHost::CopyPng {
                    request_id,
                    png_base64,
                } => {
                    let res = bridge::copy_png(self.hwnd, &png_base64);
                    self.send_action_result(request_id, res);
                }
                UiToHost::SavePng {
                    request_id,
                    suggested_name,
                    png_base64,
                } => {
                    if self.closing.get() {
                        return;
                    }
                    if self.save_dialog_open.get() {
                        self.send_action_result(
                            request_id,
                            Err("A save dialog is already open.".into()),
                        );
                        return;
                    }
                    let png_bytes =
                        match bridge::decode_base64_bounded(&png_base64, bridge::MAX_PNG_BYTES)
                            .and_then(|bytes| bridge::validate_png_bytes(&bytes).map(|_| bytes))
                        {
                            Ok(bytes) => bytes,
                            Err(err) => {
                                self.send_action_result(request_id, Err(err));
                                return;
                            }
                        };
                    let safe_name = bridge::sanitize_suggested_filename(
                        &suggested_name,
                        ".png",
                        "Postcard.png",
                    );
                    let pick_res = {
                        let _guard = SaveDialogGuard::enter(&self.save_dialog_open);
                        bridge::pick_save_path(
                            self.hwnd,
                            "Save Postcard",
                            "PNG Image",
                            "*.png",
                            "png",
                            &safe_name,
                        )
                    };
                    if self.pending_close.take() {
                        // SAFETY: Replays deferred `WM_CLOSE` now that `IFileSaveDialog::Show` has
                        // unwound off the stack.
                        let _ = unsafe {
                            PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                        return;
                    }
                    if self.closing.get() {
                        return;
                    }
                    match pick_res {
                        Ok(SaveOutcome::Saved(path)) => {
                            let write_res = paths::atomic_write(&path, &png_bytes)
                                .map_err(|e| format!("Could not save PNG file: {e}"));
                            if write_res.is_ok() {
                                *self.last_saved_postcard.borrow_mut() = Some(path);
                            }
                            self.send_action_result(request_id, write_res);
                        }
                        Ok(SaveOutcome::Cancelled) => {
                            self.post_to_ui(&HostToUi::ActionResult {
                                request_id,
                                ok: false,
                                error: None,
                            });
                        }
                        Err(err) => self.send_action_result(request_id, Err(err)),
                    }
                }
                UiToHost::OpenLastSavedPostcard { request_id } => {
                    let saved = self.last_saved_postcard.borrow().clone();
                    let res = match saved {
                        Some(path) => bridge::open_saved_file(self.hwnd, &path),
                        None => Err("No saved postcard is available to open.".into()),
                    };
                    self.send_action_result(request_id, res);
                }
                UiToHost::ShowLastSavedPostcard { request_id } => {
                    let saved = self.last_saved_postcard.borrow().clone();
                    let res = match saved {
                        Some(path) => bridge::show_saved_file(&path),
                        None => Err("No saved postcard is available to show.".into()),
                    };
                    self.send_action_result(request_id, res);
                }
                UiToHost::BeginMp4Export {
                    job_id,
                    width,
                    height,
                    fps,
                    total_frames,
                    suggested_name,
                } => {
                    if self.closing.get() {
                        return;
                    }
                    let params = match Mp4ExportParams::validate(width, height, fps, total_frames) {
                        Ok(params) => params,
                        Err(err) => {
                            self.post_to_ui(&HostToUi::ExportDone {
                                job_id,
                                ok: false,
                                cancelled: false,
                                error: Some(err),
                            });
                            return;
                        }
                    };
                    if self.save_dialog_open.get() {
                        self.post_to_ui(&HostToUi::ExportDone {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some("A save dialog is already open.".into()),
                        });
                        return;
                    }
                    if self.video_exporter.borrow_mut().has_active_job() {
                        self.post_to_ui(&HostToUi::ExportDone {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some("Another clip export is already in progress.".into()),
                        });
                        return;
                    }

                    let safe_name = bridge::sanitize_suggested_filename(
                        &suggested_name,
                        ".mp4",
                        "Postcard.mp4",
                    );
                    self.pending_mp4_dialog.set(Some((job_id, false)));
                    let pick_res = {
                        let _guard = SaveDialogGuard::enter(&self.save_dialog_open);
                        bridge::pick_save_path(
                            self.hwnd,
                            "Save Postcard Clip",
                            "MP4 Video",
                            "*.mp4",
                            "mp4",
                            &safe_name,
                        )
                    };
                    let cancelled_during_dialog = self
                        .pending_mp4_dialog
                        .replace(None)
                        .is_some_and(|(id, cancelled)| id == job_id && cancelled);

                    if self.pending_close.take() {
                        // SAFETY: Replays deferred `WM_CLOSE` now that `IFileSaveDialog::Show` has
                        // unwound off the stack.
                        let _ = unsafe {
                            PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                        return;
                    }
                    if self.closing.get() {
                        return;
                    }
                    if cancelled_during_dialog {
                        self.post_to_ui(&HostToUi::ExportDone {
                            job_id,
                            ok: false,
                            cancelled: true,
                            error: None,
                        });
                        return;
                    }

                    let target_path = match pick_res {
                        Ok(SaveOutcome::Saved(path)) => path,
                        Ok(SaveOutcome::Cancelled) => {
                            self.post_to_ui(&HostToUi::ExportDone {
                                job_id,
                                ok: false,
                                cancelled: true,
                                error: None,
                            });
                            return;
                        }
                        Err(err) => {
                            self.post_to_ui(&HostToUi::ExportDone {
                                job_id,
                                ok: false,
                                cancelled: false,
                                error: Some(err),
                            });
                            return;
                        }
                    };

                    if self.video_exporter.borrow_mut().has_active_job() {
                        self.post_to_ui(&HostToUi::ExportDone {
                            job_id,
                            ok: false,
                            cancelled: false,
                            error: Some("Another clip export is already in progress.".into()),
                        });
                        return;
                    }

                    *self.active_shared_ring.borrow_mut() = None;
                    *self.active_mp4_target.borrow_mut() = Some((job_id, target_path.clone()));
                    let ring = self.webview.borrow().as_ref().and_then(|wv| {
                        wv.create_mp4_shared_ring(job_id, params.frame_byte_len(), 2)
                    });
                    *self.active_shared_ring.borrow_mut() = ring;

                    let cb = self.video_callback();
                    self.video_exporter.borrow_mut().start_with_path(
                        job_id,
                        params,
                        target_path,
                        cb,
                    );
                }
                UiToHost::PushMp4Frame {
                    job_id,
                    frame_index,
                    rgba_base64,
                } => {
                    let cb = self.video_callback();
                    self.video_exporter.borrow_mut().push_frame(
                        job_id,
                        frame_index,
                        &rgba_base64,
                        &cb,
                    );
                }
                UiToHost::PushMp4FrameSlot {
                    job_id,
                    frame_index,
                    slot,
                } => {
                    let cb = self.video_callback();
                    let ring_ref = self.active_shared_ring.borrow();
                    if let Some(ring) = ring_ref.as_ref().filter(|r| r.job_id() == job_id)
                        && let Some(slice) = ring.slot_slice(slot)
                    {
                        self.video_exporter.borrow_mut().push_frame_bytes(
                            job_id,
                            frame_index,
                            slice,
                            &cb,
                        );
                    } else {
                        drop(ring_ref);
                        self.video_exporter.borrow_mut().cancel(job_id);
                    }
                }
                UiToHost::FinishMp4Export { job_id } => {
                    self.video_exporter.borrow_mut().finish(job_id);
                }
                UiToHost::CancelMp4Export { job_id } => {
                    if let Some((pending_id, _)) = self.pending_mp4_dialog.get()
                        && pending_id == job_id
                    {
                        self.pending_mp4_dialog.set(Some((pending_id, true)));
                    }
                    self.video_exporter.borrow_mut().cancel(job_id);
                }
            }
        }

        fn teardown(&self) {
            self.closing.set(true);
            if let Ok(mut queue) = self.ui_queue.lock() {
                queue.clear();
            }
            self.video_exporter.borrow_mut().shutdown();
            *self.active_shared_ring.borrow_mut() = None;
            *self.active_mp4_target.borrow_mut() = None;
            let webview = self.webview.borrow_mut().take();
            if let Some(webview) = webview {
                webview.close();
            }
            self.ipc_queue.take();
            let pipe = self.pipe_client.borrow_mut().take();
            if let Some(mut pipe) = pipe {
                pipe.shutdown();
            }
            let brush = self.bg_brush.replace(HBRUSH::default());
            if !brush.0.is_null() {
                // SAFETY: Releases GDI brush owned by `HostState`.
                let _ = unsafe { DeleteObject(HGDIOBJ(brush.0)) };
            }
        }
    }

    /// Runs the Windows Home host window until closed.
    pub fn run(args: LaunchArgs) -> i32 {
        // SAFETY: Best-effort Per-Monitor V2 DPI awareness before any window creation.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

        let _ole = match OleGuard::init() {
            Ok(guard) => guard,
            Err(err) => {
                eprintln!("{err}");
                return 1;
            }
        };

        let user_sid = match current_user_sid() {
            Ok(sid) => sid,
            Err(err) => {
                show_error_box(None, &format!("Could not identify Windows user SID: {err}"));
                return 1;
            }
        };
        let Some(mutex_name) = home_mutex_name(&user_sid) else {
            show_error_box(None, "Invalid Windows user SID for single-instance lock.");
            return 1;
        };
        let Some(window_class) = home_window_class(&user_sid) else {
            show_error_box(None, "Invalid Windows user SID for window class.");
            return 1;
        };
        let Some(pipe_path) = agent_pipe_name(&user_sid) else {
            show_error_box(None, "Invalid Windows user SID for named pipe.");
            return 1;
        };

        let _instance_guard = match acquire_single_instance(&mutex_name, &window_class, args.tour) {
            Ok(SingleInstance::Owned(guard)) => guard,
            Ok(SingleInstance::AlreadyRunning) => return 0,
            Err(err) => {
                show_error_box(None, &err);
                return 1;
            }
        };

        if !webview::check_runtime_available() {
            webview::prompt_missing_runtime(None);
            return 1;
        }

        let local_app_data = paths::resolve_local_app_data();
        let user_data_dir = paths::user_data_folder(&local_app_data);
        let tour_path = paths::tour_flag_path(&local_app_data);
        let tour_completed = paths::load_tour_completed(&tour_path);
        let start_tour = paths::should_show_tour(args.tour, tour_completed);

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        let assets = paths::resolve_asset_dirs(&exe_dir);
        let Some(ui_dir) = assets.ui_dir.clone() else {
            show_error_box(
                None,
                "Mistle Home UI assets could not be found. Reinstall Mistle to restore them.",
            );
            return 1;
        };
        let wallpapers_available = assets
            .wallpapers_dir
            .as_deref()
            .map(paths::discover_wallpaper_previews)
            .unwrap_or_default();

        let initial_theme = query_theme_signals();
        let initial_bg_rgb = effective_canvas_rgb(initial_theme, PreviewMode::Normal);
        let initial_brush = make_solid_brush(initial_bg_rgb);
        let hinstance = match unsafe { GetModuleHandleW(None) } {
            Ok(module) => HINSTANCE::from(module),
            Err(err) => {
                show_error_box(None, &format!("GetModuleHandleW failed: {err}"));
                return 1;
            }
        };

        // SAFETY: Queries system DPI for initial shared window-class icons.
        let class_dpi = unsafe { GetDpiForSystem() }.max(96);
        let class_icon_big = load_app_icon(
            hinstance,
            icon_metric_for_dpi(SM_CXICON, 32, class_dpi),
            icon_metric_for_dpi(SM_CYICON, 32, class_dpi),
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .unwrap_or_default();
        let class_icon_small = load_app_icon(
            hinstance,
            icon_metric_for_dpi(SM_CXSMICON, 16, class_dpi),
            icon_metric_for_dpi(SM_CYSMICON, 16, class_dpi),
            LR_DEFAULTCOLOR | LR_SHARED,
        )
        .unwrap_or_default();

        let class_w = to_wide_z(&window_class);
        // SAFETY: Loads standard arrow cursor.
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
        let wnd_class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: class_icon_big,
            hCursor: cursor,
            // Background painting is owned exclusively by `WM_ERASEBKGND` using `HostState::bg_brush`
            // so the class never holds a dangling GDI handle after a live light/dark theme switch.
            hbrBackground: HBRUSH::default(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            hIconSm: class_icon_small,
            ..Default::default()
        };
        // SAFETY: Registers per-user window class for Mistle Home.
        if unsafe { RegisterClassExW(&wnd_class) } == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_CLASS_ALREADY_EXISTS {
                show_error_box(None, &format!("RegisterClassExW failed: {err:?}"));
                return 1;
            }
        }

        let work = primary_work_area();
        let (outer_w, outer_h) =
            window_frame_size_for_client(DEFAULT_WIDTH_DIP, IDEAL_HEIGHT_DIP, 96);
        let (init_x, init_y, init_w, init_h) = centered_in_work_area(
            outer_w,
            outer_h,
            work.left,
            work.top,
            work.right,
            work.bottom,
            WORK_AREA_MARGIN_Y_DIP,
        );

        // Create window initially hidden; reveal as soon as WebView2 paints (`Ready` or timeout).
        // SAFETY: `class_w` is registered; window starts hidden without `WS_VISIBLE`.
        let hwnd = match unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE_FLAGS,
                PCWSTR(class_w.as_ptr()),
                w!("Mistle"),
                WINDOW_STYLE_FLAGS,
                init_x,
                init_y,
                init_w,
                init_h,
                None,
                None,
                Some(hinstance),
                None,
            )
        } {
            Ok(hwnd) => hwnd,
            Err(err) => {
                show_error_box(None, &format!("CreateWindowExW failed: {err}"));
                return 1;
            }
        };

        // Re-size precisely for the actual monitor DPI now that `hwnd` exists.
        // SAFETY: `hwnd` is a live top-level window.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let (dpi_w, dpi_h) = window_frame_size_for_client(
            scale_dip(DEFAULT_WIDTH_DIP, dpi),
            scale_dip(IDEAL_HEIGHT_DIP, dpi),
            dpi,
        );
        let margin_y = scale_dip(WORK_AREA_MARGIN_Y_DIP, dpi);
        let (x, y, w, h) = centered_in_work_area(
            dpi_w,
            dpi_h,
            work.left,
            work.top,
            work.right,
            work.bottom,
            margin_y,
        );
        // SAFETY: Moves hidden window to exact DPI-scaled centered rectangle.
        let _ = unsafe { SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        apply_dwm_dark_mode(hwnd, initial_theme, PreviewMode::Normal);

        let (ipc_sender, ipc_queue) = mpsc::sync_channel(MAX_QUEUED);
        let ipc_wake = Arc::new(AtomicU8::new(IPC_IDLE));
        let video_queue = Arc::new(Mutex::new(VecDeque::new()));
        let state = Rc::new(HostState {
            hwnd,
            hinstance,
            local_app_data,
            tour_path,
            assets: assets.clone(),
            app_version: paths::current_app_version(),
            wallpapers_available,
            theme: Cell::new(initial_theme),
            tour_completed: Cell::new(tour_completed),
            start_tour: Cell::new(start_tour),
            ui_ready: Cell::new(false),
            revealed: Cell::new(false),
            visible: Cell::new(true),
            closing: Cell::new(false),
            pending_close: Cell::new(false),
            preview_mode: Cell::new(PreviewMode::Normal),
            saved_normal_rect: Cell::new(None),
            save_dialog_open: Cell::new(false),
            pending_mp4_dialog: Cell::new(None),
            exit_code: Cell::new(0),
            bg_rgb: Cell::new(initial_bg_rgb),
            bg_brush: Cell::new(initial_brush),
            icon_big: RefCell::new(None),
            icon_small: RefCell::new(None),
            webview: RefCell::new(None),
            client_state: RefCell::new(ClientState::new()),
            pipe_client: RefCell::new(None),
            ipc_queue: RefCell::new(Some(ipc_queue)),
            ipc_wake: Arc::clone(&ipc_wake),
            video_queue,
            ui_queue: Mutex::new(VecDeque::new()),
            fatal_error: Mutex::new(None),
            video_exporter: RefCell::new(Mp4Exporter::new()),
            active_shared_ring: RefCell::new(None),
            active_mp4_target: RefCell::new(None),
            last_saved_postcard: RefCell::new(None),
        });

        // SAFETY: `GWLP_USERDATA` owns one `Rc<HostState>` reference freed on `WM_NCDESTROY`.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(state.clone()) as isize) };

        // SAFETY: Queries final DPI after positioning `hwnd` on the target monitor.
        let icon_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        state.apply_window_icons(icon_dpi);

        let hwnd_raw = hwnd.0 as usize;
        match PipeClient::start(pipe_path, move |event| {
            if ipc_sender.send(event).is_err()
                || ipc_wake.swap(IPC_POSTED, Ordering::AcqRel) == IPC_POSTED
            {
                return;
            }
            // SAFETY: `PostMessageW` is thread-safe.
            let posted = unsafe {
                PostMessageW(
                    Some(HWND(hwnd_raw as *mut std::ffi::c_void)),
                    WM_APP_IPC_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            if posted.is_err() {
                ipc_wake.store(IPC_MISSED, Ordering::Release);
            }
        }) {
            Ok(client) => *state.pipe_client.borrow_mut() = Some(client),
            Err(err) => eprintln!("Could not start IPC pipe client: {err}"),
        }

        let mut client_rect = RECT::default();
        // SAFETY: Queries client bounds of `hwnd`.
        let _ = unsafe { GetClientRect(hwnd, &mut client_rect) };

        let state_created = state.clone();
        let state_msg = state.clone();
        let state_nav = state.clone();
        let state_fail = state.clone();

        if let Err(err) = webview::create_host(
            WebViewConfig {
                hwnd,
                user_data_dir,
                ui_dir,
                art_dir: assets.art_dir,
                wallpapers_dir: assets.wallpapers_dir,
                initial_bounds: client_rect,
                initial_bg_rgb,
            },
            WebViewCallbacks {
                on_created: Box::new(move |host| {
                    if state_created.closing.get() {
                        host.close();
                        return;
                    }
                    let mut rect = RECT::default();
                    // SAFETY: Syncs WebView2 bounds with latest window client area.
                    let _ = unsafe { GetClientRect(state_created.hwnd, &mut rect) };
                    host.set_bounds(rect);
                    *state_created.webview.borrow_mut() = Some(host);
                    state_created.sync_surface_colors();
                }),
                on_message: Rc::new(move |msg| {
                    state_msg.enqueue_ui_message(msg);
                }),
                on_navigation_completed: Rc::new(move || {
                    state_nav.reveal_window();
                }),
                on_failed: Box::new(move |err| {
                    state_fail.record_fatal_error(err);
                }),
            },
        ) {
            state.exit_code.set(1);
            show_error_box(Some(hwnd), &err);
            let _ = unsafe { DestroyWindow(hwnd) };
            return 1;
        }

        // SAFETY: Safety-net timer ensures window always reveals even if `Ready` is delayed.
        let _ = unsafe { SetTimer(Some(hwnd), REVEAL_TIMER_ID, REVEAL_FALLBACK_MS, None) };

        let mut msg = MSG::default();
        // SAFETY: Standard Win32 STA message pump until `WM_QUIT` (`0`) or error (`< 0`).
        loop {
            // A full message queue can refuse the pipe's wake while Home is busy.
            if state.ipc_wake.load(Ordering::Acquire) == IPC_MISSED {
                state.drain_ipc_events();
            }
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
            if ret > 0 {
                let _ = unsafe { TranslateMessage(&msg) };
                unsafe { DispatchMessageW(&msg) };
            } else {
                if ret < 0 {
                    // SAFETY: Reads thread-local Win32 error immediately after `GetMessageW` failed.
                    let err = unsafe { GetLastError() };
                    eprintln!("GetMessageW failed: {err:?}");
                    return 1;
                }
                break;
            }
        }
        msg.wParam.0 as i32
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: Reads the `Rc<HostState>` pointer installed in `GWLP_USERDATA`.
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        if msg == WM_NCDESTROY {
            let state = if ptr != 0 {
                // SAFETY: Consumes the single `Rc` reference owned by `GWLP_USERDATA`.
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                Some(unsafe { Rc::from_raw(ptr as *const HostState) })
            } else {
                None
            };
            // SAFETY: Finishes non-client teardown before destroying per-window `HICON` handles.
            let res = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            if let Some(state) = state {
                state.release_window_icons();
            }
            return res;
        }
        if ptr != 0 {
            // Clone an `Rc` for the duration of dispatch so re-entrant destroy cannot UAF.
            // SAFETY: `ptr` remains live until `WM_NCDESTROY`.
            let state = unsafe {
                Rc::increment_strong_count(ptr as *const HostState);
                Rc::from_raw(ptr as *const HostState)
            };
            if let Some(res) = handle_window_message(&state, hwnd, msg, wparam, lparam) {
                return res;
            }
        }
        // SAFETY: Delegates unhandled messages to Win32 default window procedure.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn handle_window_message(
        state: &HostState,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        match msg {
            WM_SIZE => {
                let mut rect = RECT::default();
                // SAFETY: Reads client area of `hwnd`.
                let _ = unsafe { GetClientRect(hwnd, &mut rect) };
                if let Some(webview) = state.webview.borrow().as_ref() {
                    webview.set_bounds(rect);
                }
                let minimized = wparam.0 as u32 == SIZE_MINIMIZED;
                // SAFETY: Queries window visibility.
                let shown = unsafe { IsWindowVisible(hwnd) }.as_bool();
                state.set_visible(shown && !minimized);
                Some(LRESULT(0))
            }
            WM_SHOWWINDOW => {
                // SAFETY: Queries iconic state.
                let minimized = unsafe { IsIconic(hwnd) }.as_bool();
                state.set_visible(wparam.0 != 0 && !minimized);
                None
            }
            WM_ACTIVATE => {
                let activation = (wparam.0 & 0xFFFF) as u32;
                let minimized = ((wparam.0 >> 16) & 0xFFFF) != 0;
                if activation != WA_INACTIVE {
                    if state.client_state.borrow().can_send_command()
                        && let Some(pipe) = state.pipe_client.borrow().as_ref()
                    {
                        let _ = pipe.send_command(&Command::Refresh);
                    }
                    if activation == WA_ACTIVE
                        && !minimized
                        && !state.save_dialog_open.get()
                        && let Some(webview) = state.webview.borrow().as_ref()
                    {
                        webview.focus();
                    }
                }
                None
            }
            WM_GETMINMAXINFO => {
                let info_ptr = lparam.0 as *mut MINMAXINFO;
                if !info_ptr.is_null() {
                    // SAFETY: `hwnd` is live; `info_ptr` is provided by Win32 for `WM_GETMINMAXINFO`.
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                    let preview_mode = state.preview_mode.get();
                    if preview_mode == PreviewMode::Normal {
                        let (min_w, min_h) = window_frame_size_for_client(
                            scale_dip(MIN_WIDTH_DIP, dpi),
                            scale_dip(MIN_HEIGHT_DIP, dpi),
                            dpi,
                        );
                        let (max_w, _) = window_frame_size_for_client(
                            scale_dip(MAX_WIDTH_DIP, dpi),
                            scale_dip(MIN_HEIGHT_DIP, dpi),
                            dpi,
                        );
                        // SAFETY: `info_ptr` is a valid Win32 `MINMAXINFO` pointer.
                        unsafe {
                            (*info_ptr).ptMinTrackSize.x = min_w;
                            (*info_ptr).ptMinTrackSize.y = min_h;
                            (*info_ptr).ptMaxTrackSize.x = max_w;
                        }
                    } else {
                        let (min_w, min_h) = if preview_mode == PreviewMode::Fullscreen {
                            (
                                scale_dip(MIN_WIDTH_DIP, dpi),
                                scale_dip(PREVIEW_MIN_HEIGHT_DIP, dpi),
                            )
                        } else {
                            window_frame_size_for_client(
                                scale_dip(MIN_WIDTH_DIP, dpi),
                                scale_dip(PREVIEW_MIN_HEIGHT_DIP, dpi),
                                dpi,
                            )
                        };
                        let mon = monitor_info_for_window(hwnd).rcMonitor;
                        let mon_w = (mon.right - mon.left).max(min_w);
                        let mon_h = (mon.bottom - mon.top).max(min_h);
                        // SAFETY: `info_ptr` is a valid Win32 `MINMAXINFO` pointer.
                        unsafe {
                            (*info_ptr).ptMinTrackSize.x = min_w;
                            (*info_ptr).ptMinTrackSize.y = min_h;
                            (*info_ptr).ptMaxTrackSize.x = (*info_ptr).ptMaxTrackSize.x.max(mon_w);
                            (*info_ptr).ptMaxTrackSize.y = (*info_ptr).ptMaxTrackSize.y.max(mon_h);
                        }
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            WM_DPICHANGED => {
                let suggested = lparam.0 as *const RECT;
                if !suggested.is_null() {
                    // SAFETY: `suggested` is a Win32-supplied monitor-scaled target rect.
                    let r = unsafe { *suggested };
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOZORDER | SWP_NOACTIVATE,
                        )
                    };
                }
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                let dpi = if new_dpi >= 96 {
                    new_dpi
                } else {
                    // SAFETY: Falls back to querying the window's DPI if `wparam` is invalid.
                    unsafe { GetDpiForWindow(hwnd) }.max(96)
                };
                state.apply_window_icons(dpi);
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => {
                let hdc = HDC(wparam.0 as *mut std::ffi::c_void);
                let mut rect = RECT::default();
                let brush = state.bg_brush.get();
                if !brush.0.is_null() {
                    // SAFETY: Fills client area with current canvas brush so resize never flashes.
                    unsafe {
                        let _ = GetClientRect(hwnd, &mut rect);
                        let _ = FillRect(hdc, &rect, brush);
                    }
                    return Some(LRESULT(1));
                }
                None
            }
            WM_TIMECHANGE => {
                // The local break time can change while the agent's deadline stays the same.
                state.post_to_ui(&state.build_host_info(false));
                None
            }
            WM_SETTINGCHANGE => {
                state.update_theme_if_changed();
                None
            }
            WM_TIMER if wparam.0 == REVEAL_TIMER_ID => {
                state.reveal_window();
                Some(LRESULT(0))
            }
            WM_APP_IPC_EVENT => {
                state.drain_ipc_events();
                Some(LRESULT(0))
            }
            WM_APP_VIDEO_EVENT => {
                state.drain_video_events();
                Some(LRESULT(0))
            }
            WM_APP_UI_MESSAGE => {
                state.drain_ui_messages();
                Some(LRESULT(0))
            }
            WM_APP_WEBVIEW_FAILED => {
                state.handle_webview_failed();
                Some(LRESULT(0))
            }
            WM_APP_ACTIVATE_INSTANCE => {
                state.reveal_window();
                // SAFETY: Restores and focuses the running Home instance.
                if unsafe { IsIconic(hwnd) }.as_bool() {
                    let _ = unsafe { ShowWindow(hwnd, SW_RESTORE) };
                }
                let _ = unsafe { SetForegroundWindow(hwnd) };
                if wparam.0 != 0 {
                    if state.ui_ready.get() {
                        state.post_to_ui(&state.build_host_info(true));
                    } else {
                        state.start_tour.set(true);
                    }
                }
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                if state.save_dialog_open.get() {
                    state.pending_close.set(true);
                    return Some(LRESULT(0));
                }
                state.closing.set(true);
                // SAFETY: Destroying the window proceeds to `WM_DESTROY` and exits cleanly.
                let _ = unsafe { DestroyWindow(hwnd) };
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                state.teardown();
                // SAFETY: Exits the Win32 message loop so Home uses 0 MB RAM when closed.
                unsafe { PostQuitMessage(state.exit_code.get()) };
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

#[cfg(windows)]
pub use win::run;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_colors_match_tokens_json() {
        assert_eq!(canvas_rgb(false), (0xF1, 0xF4, 0xF9));
        assert_eq!(canvas_rgb(true), (0x12, 0x21, 0x35));
        assert_eq!(canvas_colorref(false), 0x00F9_F4F1);
        assert_eq!(canvas_colorref(true), 0x0035_2112);
    }

    #[test]
    fn titlebar_dwm_colors_follow_theme_high_contrast_and_preview_mode() {
        assert!(!effective_titlebar_dark(false, false, PreviewMode::Normal));
        assert!(effective_titlebar_dark(true, false, PreviewMode::Normal));
        assert!(effective_titlebar_dark(false, false, PreviewMode::Expanded));
        assert!(effective_titlebar_dark(true, false, PreviewMode::Expanded));
        assert!(!effective_titlebar_dark(
            false,
            false,
            PreviewMode::Fullscreen
        ));
        assert!(effective_titlebar_dark(
            true,
            false,
            PreviewMode::Fullscreen
        ));
        // Light High Contrast themes never force dark titlebars in Expanded preview.
        assert!(!effective_titlebar_dark(false, true, PreviewMode::Normal));
        assert!(!effective_titlebar_dark(false, true, PreviewMode::Expanded));
        assert!(!effective_titlebar_dark(
            false,
            true,
            PreviewMode::Fullscreen
        ));
        assert!(effective_titlebar_dark(true, true, PreviewMode::Normal));
        assert!(effective_titlebar_dark(true, true, PreviewMode::Expanded));
        assert!(effective_titlebar_dark(true, true, PreviewMode::Fullscreen));

        assert_eq!(
            titlebar_caption_color(false, false, PreviewMode::Normal),
            0x00F9_F4F1
        );
        assert_eq!(
            titlebar_caption_color(true, false, PreviewMode::Normal),
            0x0035_2112
        );
        assert_eq!(
            titlebar_caption_color(false, false, PreviewMode::Expanded),
            0x0035_2112
        );
        assert_eq!(
            titlebar_caption_color(true, false, PreviewMode::Expanded),
            0x0035_2112
        );
        assert_eq!(
            titlebar_caption_color(false, true, PreviewMode::Normal),
            DWMWA_COLOR_DEFAULT
        );
        assert_eq!(
            titlebar_caption_color(false, true, PreviewMode::Expanded),
            DWMWA_COLOR_DEFAULT
        );
        assert_eq!(
            titlebar_caption_color(true, true, PreviewMode::Normal),
            DWMWA_COLOR_DEFAULT
        );
    }

    #[test]
    fn effective_canvas_colors_follow_preview_mode_and_high_contrast() {
        let light = ThemeSignals {
            dark_mode: false,
            high_contrast: false,
            reduce_motion: false,
        };
        let dark = ThemeSignals {
            dark_mode: true,
            high_contrast: false,
            reduce_motion: false,
        };
        let hc_light = ThemeSignals {
            dark_mode: false,
            high_contrast: true,
            reduce_motion: false,
        };
        let hc_sys = (0xFF, 0xFF, 0xF0);

        assert_eq!(
            resolve_effective_canvas_rgb(light, PreviewMode::Normal, hc_sys),
            LIGHT_CANVAS_RGB
        );
        assert_eq!(
            resolve_effective_canvas_rgb(light, PreviewMode::Expanded, hc_sys),
            DARK_CANVAS_RGB
        );
        assert_eq!(
            resolve_effective_canvas_rgb(light, PreviewMode::Fullscreen, hc_sys),
            (0, 0, 0)
        );
        assert_eq!(
            resolve_effective_canvas_rgb(dark, PreviewMode::Normal, hc_sys),
            DARK_CANVAS_RGB
        );
        assert_eq!(
            resolve_effective_canvas_rgb(dark, PreviewMode::Expanded, hc_sys),
            DARK_CANVAS_RGB
        );
        assert_eq!(
            resolve_effective_canvas_rgb(dark, PreviewMode::Fullscreen, hc_sys),
            (0, 0, 0)
        );
        assert_eq!(
            resolve_effective_canvas_rgb(hc_light, PreviewMode::Normal, hc_sys),
            hc_sys
        );
        assert_eq!(
            resolve_effective_canvas_rgb(hc_light, PreviewMode::Expanded, hc_sys),
            hc_sys
        );
        assert_eq!(
            resolve_effective_canvas_rgb(hc_light, PreviewMode::Fullscreen, hc_sys),
            hc_sys
        );
        assert_eq!(colorref_to_rgb(rgb_to_colorref(hc_sys)), hc_sys);
    }

    #[test]
    fn restored_normal_rect_grows_to_ideal_and_clamps_to_usable_work_area() {
        // Saved short frame (448) grows to ideal (760) while preserving its top edge.
        assert_eq!(
            clamp_restored_normal_rect(60, 112, 448, 520, 760, 0, 0, 1512, 949, 24),
            (60, 112, 520, 760)
        );
        // Saved short frame near bottom slides up into the bottom margin.
        assert_eq!(
            clamp_restored_normal_rect(60, 401, 448, 520, 760, 0, 0, 1512, 949, 24),
            (60, 165, 520, 760)
        );
        // Saved tall frame within usable height (901) is kept; taller frames are capped.
        assert_eq!(
            clamp_restored_normal_rect(60, 40, 850, 520, 760, 0, 0, 1512, 949, 24),
            (60, 40, 520, 850)
        );
        assert_eq!(
            clamp_restored_normal_rect(60, 10, 940, 520, 760, 0, 0, 1512, 949, 24),
            (60, 24, 520, 901)
        );
        // 900px saved frame on an 879px work area (949 minus 70px taskbar) caps to 831px.
        assert_eq!(
            clamp_restored_normal_rect(60, 10, 900, 520, 760, 0, 0, 1512, 879, 24),
            (60, 24, 520, 831)
        );
        // Small screen (usable height 652 < 760) caps to the usable height inside margins.
        assert_eq!(
            clamp_restored_normal_rect(100, 150, 448, 520, 760, 0, 0, 1280, 700, 24),
            (100, 24, 520, 652)
        );
        // Unplugged secondary monitor at x = 2200 clamps onto primary 1920x1040 work area.
        assert_eq!(
            clamp_restored_normal_rect(2200, 120, 680, 536, 799, 0, 0, 1920, 1040, 24),
            (1384, 120, 536, 799)
        );
        // Saved rect above/left of work area clamps inside top margin and uses target DPI width.
        assert_eq!(
            clamp_restored_normal_rect(-300, -100, 300, 780, 760, 0, 0, 1920, 1040, 24),
            (0, 24, 780, 760)
        );
        // Very short display clamps height safely inside top/bottom margins.
        assert_eq!(
            clamp_restored_normal_rect(100, 200, 800, 536, 799, 0, 0, 1366, 400, 24),
            (100, 24, 536, 352)
        );
    }

    #[test]
    fn dpi_scaling_and_work_area_centering_stay_in_bounds() {
        assert_eq!(scale_dip(520, 96), 520);
        assert_eq!(scale_dip(520, 144), 780);
        assert_eq!(scale_dip(520, 192), 1040);
        assert_eq!(scale_dip(760, 120), 950);
        assert_eq!(scale_dip(24, 144), 36);
        // Bogus low DPI clamps safely to 96.
        assert_eq!(scale_dip(520, 0), 520);

        // Normal desktop centers cleanly at ideal height within top/bottom margins.
        assert_eq!(
            centered_in_work_area(520, 760, 0, 0, 1920, 1040, 24),
            (700, 140, 520, 760)
        );
        // Small display caps height to usable height (728 - 48 = 680) inside top/bottom margins.
        assert_eq!(
            centered_in_work_area(520, 760, 0, 0, 1366, 728, 24),
            (423, 24, 520, 680)
        );
        // Expanded preview centering with zero extra margin keeps full work area height.
        assert_eq!(
            centered_in_work_area(520, 800, 0, 0, 1366, 728, 0),
            (423, 0, 520, 728)
        );
    }

    #[test]
    fn expanded_preview_client_size_matches_mac_formula_across_displays() {
        // 1080p work area at 100% DPI hits the 1280px cap (1280x720 + 76px control bar).
        assert_eq!(expanded_preview_client_size(1920, 1040, 96), (1280, 796));
        // 1366x728 laptop at 100% DPI is height-limited: (728 - 156) * 16 / 9 = 1016.
        assert_eq!(expanded_preview_client_size(1366, 728, 96), (1016, 647));
        // 1080p work area at 150% DPI (144) is height-limited: (1040 - 234) * 16 / 9 = 1432.
        assert_eq!(expanded_preview_client_size(1920, 1040, 144), (1432, 919));
        // 4K work area at 200% DPI (192) hits the scaled 1280 DIP cap (2560x1440 + 152px bar).
        assert_eq!(expanded_preview_client_size(3840, 2080, 192), (2560, 1592));
        // Narrow work area is width-limited: 900 - 80 = 820.
        assert_eq!(expanded_preview_client_size(900, 900, 96), (820, 537));
        // Tiny display never shrinks below the 520 DIP minimum width.
        assert_eq!(expanded_preview_client_size(400, 300, 96), (520, 368));
    }
}
