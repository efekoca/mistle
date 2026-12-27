//! Isolated Windows desktop wallpaper host thread (`ambient-ui`).
//!
//! Cross-process `SetParent` onto `explorer.exe`'s `Progman` or `WorkerW` implicitly attaches
//! Win32 input queues (`AttachThreadInput`). Keeping every desktop-parented child `HWND`, its
//! DirectComposition targets and its lightweight motion-only D3D11 device on a dedicated thread
//! isolates the main agent UI thread from Explorer stalls and lets idle runs allocate zero GPU
//! resources.

use std::cell::Cell;
use std::ffi::c_void;
use std::iter;
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use effects_core::retry::RetryBackoff;
use effects_core::wallpaper::skein::{self, Sky, Strip, Watch};
use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND,
    LPARAM, LRESULT, NO_ERROR, POINT, RECT, SetLastError, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
    WPARAM,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::DirectComposition::{
    DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, IDCompositionScaleTransform,
    IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGISwapChain2,
};
use windows::Win32::Graphics::Gdi::{
    HBRUSH, InvalidateRect, MapWindowPoints, UpdateWindow, ValidateRect,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CancelWaitableTimer, CreateEventW,
    CreateWaitableTimerExW, CreateWaitableTimerW, INFINITE, SetEvent, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{
    AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
    DPI_AWARENESS_CONTEXT_UNAWARE, DPI_AWARENESS_CONTEXT_UNAWARE_GDISCALED,
    GetWindowDpiAwarenessContext, PhysicalToLogicalPointForPerMonitorDPI,
    SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows, FindWindowExW,
    FindWindowW, GA_PARENT, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW, GetClientRect,
    GetWindowLongW, HTTRANSPARENT, HWND_TOP, IsWindow, LWA_ALPHA, LWA_COLORKEY, MA_NOACTIVATE, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage,
    QS_ALLINPUT, RegisterClassExW, SMTO_NORMAL, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageTimeoutW, SetLayeredWindowAttributes, SetParent,
    SetWindowLongW, SetWindowPos, TranslateMessage, WINDOW_EX_STYLE, WM_ERASEBKGND,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT, WM_QUIT, WNDCLASS_STYLES, WNDCLASSEXW, WS_CHILD,
    WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, Interface, PCWSTR, w};

use super::{
    CappedSurface, ChildWindow, GPU_RETRY_INITIAL_NS, GPU_RETRY_MAX_NS, GPU_STEADY_NS, IdleWait,
    Light, MotionClock, MotionState, PlannedMotion, ShellTopology, ShellWindowSnapshot,
    TopLevelWindow, build_uniforms, classify_topology, disabled_by_env, due, flock_pixels,
    flock_surface, has_eligible_target, motion_driver_preference, next_frame_wait_ms,
    plan_idle_wait_ms, plan_monitor_motion, plan_wait_ms, raised_progman_z_order_drifted,
    resolve_logical_rect, surface_for_client_size, wait_ms,
};
use crate::geometry::PixelRect;
use crate::gpu::{DCompDevice, DeviceLoss, Driver, Gpu};
use crate::overlay::shutdown::{Wake, wait_for_exit};
use crate::overlay::{
    BeginAction, LatencyGate, PresentOutcome, classify_overlay_device_loss,
    classify_present_hresult, resolve_overlay_device_loss,
};
use crate::scene::aurora::MotionRenderer;
use crate::stats;

const _: () = assert!(WS_EX_NOREDIRECTIONBITMAP.0 == super::WS_EX_NOREDIRECTIONBITMAP);

const BACKDROP_CLASS_NAME: PCWSTR = w!("MistleAmbientBackdrop");

const WM_SPAWN_WORKER: u32 = 0x052C;
const SPAWN_WORKER_TIMEOUT_MS: u32 = 1_000;
const MAX_ENUM_CHILDREN: usize = 256;
const SWAP_CHAIN_BUFFERS: u32 = 2;
const MAX_FRAME_LATENCY: u32 = 1;

const TOPOLOGY_RETRY_INITIAL_NS: u64 = 2_000_000_000;
const TOPOLOGY_RETRY_MAX_NS: u64 = 30_000_000_000;
/// Periodic fallback interval for validating desktop host topology and Win11 `Progman` Z-order
/// when no geometry/state/explorer change occurred.
const RECONCILE_INTERVAL_NS: u64 = 3_000_000_000;

const BACKDROP_EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(
    WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0,
);

static BACKDROP_CLASS_REGISTERED: OnceLock<Result<(), u32>> = OnceLock::new();

thread_local! {
    static DCOMP_CHECK_NEEDED: Cell<bool> = const { Cell::new(false) };
}

fn hwnd_from_raw(raw: usize) -> HWND {
    HWND(raw as *mut c_void)
}

fn hwnd_to_raw(hwnd: HWND) -> usize {
    hwnd.0 as usize
}

fn local_minutes_of_day() -> u16 {
    // SAFETY: `GetLocalTime` writes a `SYSTEMTIME` value by value.
    let st = unsafe { GetLocalTime() };
    st.wHour.saturating_mul(60).saturating_add(st.wMinute)
}

fn read_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    let count = (len as usize).min(buf.len());
    String::from_utf16_lossy(&buf[..count])
}

fn enumerate_direct_children(parent: HWND) -> Vec<ChildWindow> {
    let mut children = Vec::new();
    let mut prev: Option<HWND> = None;
    for _ in 0..MAX_ENUM_CHILDREN {
        let Ok(next) =
            (unsafe { FindWindowExW(Some(parent), prev, PCWSTR::null(), PCWSTR::null()) })
        else {
            break;
        };
        let raw = hwnd_to_raw(next);
        if raw == 0 || children.iter().any(|c: &ChildWindow| c.hwnd == raw) {
            break;
        }
        let ex_style = unsafe { GetWindowLongW(next, GWL_EXSTYLE) } as u32;
        children.push(ChildWindow {
            hwnd: raw,
            class_name: read_class_name(next),
            ex_style,
        });
        prev = Some(next);
    }
    children
}

unsafe extern "system" fn enum_shell_top_level_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if lparam.0 == 0 || hwnd.0.is_null() {
        return BOOL(1);
    }
    let class_name = read_class_name(hwnd);
    if !class_name.eq_ignore_ascii_case("WorkerW") && !class_name.eq_ignore_ascii_case("Progman") {
        return BOOL(1);
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let children = enumerate_direct_children(hwnd);
    // SAFETY: `lparam` carries a valid `&mut Vec<TopLevelWindow>` for the duration of `EnumWindows`.
    let list = unsafe { &mut *(lparam.0 as *mut Vec<TopLevelWindow>) };
    list.push(TopLevelWindow {
        hwnd: hwnd_to_raw(hwnd),
        class_name,
        ex_style,
        children,
    });
    BOOL(1)
}

fn snapshot_shell_windows(progman: HWND) -> ShellWindowSnapshot {
    let progman_window = TopLevelWindow {
        hwnd: hwnd_to_raw(progman),
        class_name: read_class_name(progman),
        ex_style: unsafe { GetWindowLongW(progman, GWL_EXSTYLE) } as u32,
        children: enumerate_direct_children(progman),
    };
    let mut top_level = Vec::new();
    let _ = unsafe {
        EnumWindows(
            Some(enum_shell_top_level_proc),
            LPARAM((&mut top_level as *mut Vec<TopLevelWindow>) as isize),
        )
    };
    ShellWindowSnapshot {
        progman: Some(progman_window),
        top_level,
    }
}

fn send_spawn_worker(progman: HWND, wparam: usize, lparam: isize) {
    let mut result: usize = 0;
    let _ = unsafe {
        SendMessageTimeoutW(
            progman,
            WM_SPAWN_WORKER,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_NORMAL,
            SPAWN_WORKER_TIMEOUT_MS,
            Some(&mut result),
        )
    };
}

fn discover_topology() -> ShellTopology {
    let Ok(progman) = (unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }) else {
        return ShellTopology::Unsupported;
    };
    if progman.0.is_null() {
        return ShellTopology::Unsupported;
    }

    // Standard Win10 / Win11 24H2 non-blocking trigger, followed by legacy (0, 0) fallback if needed.
    send_spawn_worker(progman, 0x0D, 0x01);
    let topo = classify_topology(&snapshot_shell_windows(progman));
    if topo != ShellTopology::Unsupported {
        return topo;
    }

    send_spawn_worker(progman, 0, 0);
    classify_topology(&snapshot_shell_windows(progman))
}

fn topology_still_valid(topology: ShellTopology) -> bool {
    match topology {
        ShellTopology::Win11RaisedProgman {
            progman,
            def_view,
            child_worker_w,
        } => {
            let p = hwnd_from_raw(progman);
            let d = hwnd_from_raw(def_view);
            if !unsafe { IsWindow(Some(p)) }.as_bool() || !unsafe { IsWindow(Some(d)) }.as_bool() {
                return false;
            }
            if unsafe { GetAncestor(d, GA_PARENT) } != p {
                return false;
            }
            if let Some(worker) = child_worker_w
                && !unsafe { IsWindow(Some(hwnd_from_raw(worker))) }.as_bool()
            {
                return false;
            }
            true
        }
        ShellTopology::LegacyWorkerW {
            def_view_host,
            def_view,
            worker_w,
        } => {
            let host = hwnd_from_raw(def_view_host);
            let d = hwnd_from_raw(def_view);
            let w = hwnd_from_raw(worker_w);
            unsafe { IsWindow(Some(host)) }.as_bool()
                && unsafe { IsWindow(Some(d)) }.as_bool()
                && unsafe { IsWindow(Some(w)) }.as_bool()
                && unsafe { GetAncestor(d, GA_PARENT) } == host
        }
        ShellTopology::Unsupported => false,
    }
}

fn refresh_worker_w(worker_w: HWND) {
    if !worker_w.0.is_null() && unsafe { IsWindow(Some(worker_w)) }.as_bool() {
        let _ = unsafe { InvalidateRect(Some(worker_w), None, true) };
        let _ = unsafe { UpdateWindow(worker_w) };
    }
}

fn ensure_backdrop_class() -> Result<HINSTANCE, String> {
    let module = unsafe { GetModuleHandleW(None) }
        .map_err(|err| format!("GetModuleHandleW failed: {err}"))?;
    let instance = HINSTANCE(module.0);

    let registered = BACKDROP_CLASS_REGISTERED.get_or_init(|| {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(backdrop_wnd_proc),
            hInstance: instance,
            hbrBackground: HBRUSH::default(),
            lpszClassName: BACKDROP_CLASS_NAME,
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

    if let Err(code) = *registered {
        let err = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code));
        return Err(format!("RegisterClassExW failed: {err}"));
    }
    Ok(instance)
}

unsafe extern "system" fn backdrop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            DCOMP_CHECK_NEEDED.set(true);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

struct OwnedHwnd(HWND);

impl Drop for OwnedHwnd {
    fn drop(&mut self) {
        if !self.0.0.is_null() && unsafe { IsWindow(Some(self.0)) }.as_bool() {
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }
}

struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel event/semaphore handles may be closed from the owning thread.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct ThreadDpiGuard {
    previous: DPI_AWARENESS_CONTEXT,
}

impl ThreadDpiGuard {
    fn enter(target: DPI_AWARENESS_CONTEXT) -> Option<Self> {
        if target.0.is_null() {
            return None;
        }
        let canonical = canonical_dpi_context(target);
        let previous = unsafe { SetThreadDpiAwarenessContext(canonical) };
        if previous.0.is_null() {
            return None;
        }
        Some(Self { previous })
    }
}

impl Drop for ThreadDpiGuard {
    fn drop(&mut self) {
        let _ = unsafe { SetThreadDpiAwarenessContext(self.previous) };
    }
}

fn canonical_dpi_context(ctx: DPI_AWARENESS_CONTEXT) -> DPI_AWARENESS_CONTEXT {
    for candidate in [
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
        DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
        DPI_AWARENESS_CONTEXT_UNAWARE_GDISCALED,
        DPI_AWARENESS_CONTEXT_UNAWARE,
    ] {
        if unsafe { AreDpiAwarenessContextsEqual(ctx, candidate) }.as_bool() {
            return candidate;
        }
    }
    ctx
}

fn enter_parent_dpi(parent: HWND) -> Result<(DPI_AWARENESS_CONTEXT, ThreadDpiGuard), String> {
    let parent_dpi = unsafe { GetWindowDpiAwarenessContext(parent) };
    if parent_dpi.0.is_null() {
        return Err("GetWindowDpiAwarenessContext(parent) returned null".into());
    }
    let guard = ThreadDpiGuard::enter(parent_dpi)
        .ok_or_else(|| "SetThreadDpiAwarenessContext failed to match desktop parent".to_owned())?;
    Ok((parent_dpi, guard))
}

/// Maps physical monitor coordinates into `parent`'s client coordinate space.
///
/// Must be called while [`ThreadDpiGuard`] is active for `parent_dpi` so `MapWindowPoints`
/// operates in the exact same DPI awareness context as `parent` and the child HWND.
fn map_rect_to_parent_client(
    parent: HWND,
    parent_dpi: DPI_AWARENESS_CONTEXT,
    rect: PixelRect,
) -> Result<PixelRect, String> {
    if rect.is_empty() {
        return Err("monitor rectangle is empty".into());
    }
    let screen_rect = if unsafe {
        AreDpiAwarenessContextsEqual(parent_dpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
    }
    .as_bool()
    {
        rect
    } else {
        let mut top_left = POINT {
            x: rect.left,
            y: rect.top,
        };
        if !unsafe { PhysicalToLogicalPointForPerMonitorDPI(Some(parent), &mut top_left) }.as_bool()
        {
            return Err("PhysicalToLogicalPointForPerMonitorDPI(top-left) failed".into());
        }
        let mut center = POINT {
            x: rect.left.saturating_add(rect.width() / 2),
            y: rect.top.saturating_add(rect.height() / 2),
        };
        if !unsafe { PhysicalToLogicalPointForPerMonitorDPI(Some(parent), &mut center) }.as_bool() {
            return Err("PhysicalToLogicalPointForPerMonitorDPI(center) failed".into());
        }
        let mut exclusive_br = POINT {
            x: rect.right,
            y: rect.bottom,
        };
        let exclusive =
            unsafe { PhysicalToLogicalPointForPerMonitorDPI(Some(parent), &mut exclusive_br) }
                .as_bool()
                .then_some((exclusive_br.x, exclusive_br.y));
        resolve_logical_rect(
            rect,
            (top_left.x, top_left.y),
            (center.x, center.y),
            exclusive,
        )
        .ok_or_else(|| "logical desktop rectangle resolution failed".to_owned())?
    };

    let mut pts = [
        POINT {
            x: screen_rect.left,
            y: screen_rect.top,
        },
        POINT {
            x: screen_rect.right,
            y: screen_rect.bottom,
        },
    ];
    unsafe { SetLastError(NO_ERROR) };
    let mapped = unsafe { MapWindowPoints(None, Some(parent), &mut pts) };
    if mapped == 0 && unsafe { GetLastError() } != NO_ERROR {
        return Err("MapWindowPoints to desktop parent failed".into());
    }
    let out = PixelRect::new(pts[0].x, pts[0].y, pts[1].x, pts[1].y);
    if out.is_empty() {
        return Err("mapped desktop child rectangle is empty".into());
    }
    Ok(out)
}

fn child_client_size(hwnd: HWND, fallback: PixelRect) -> [i32; 2] {
    let mut rc = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
        let w = rc.right.saturating_sub(rc.left);
        let h = rc.bottom.saturating_sub(rc.top);
        if w > 0 && h > 0 {
            return [w, h];
        }
    }
    [fallback.width(), fallback.height()]
}

fn create_attached_child(
    topology: ShellTopology,
    pixel_rect: PixelRect,
) -> Result<(OwnedHwnd, PixelRect, [i32; 2]), String> {
    let parent_raw = topology
        .parent_hwnd()
        .ok_or_else(|| "cannot attach child to Unsupported topology".to_owned())?;
    let parent = hwnd_from_raw(parent_raw);
    if !unsafe { IsWindow(Some(parent)) }.as_bool() {
        return Err("desktop parent HWND is no longer valid".into());
    }

    // Match the desktop parent's DPI awareness context on this dedicated UI thread before mapping
    // coordinates, creating, reparenting, and positioning the child HWND so SetParent never
    // triggers a cross-process DPI mismatch and coordinates stay in parent's DPI space.
    let (parent_dpi, _dpi_guard) = enter_parent_dpi(parent)?;
    let mapped = map_rect_to_parent_client(parent, parent_dpi, pixel_rect)?;

    let instance = ensure_backdrop_class()?;

    // Create hidden and unparented first so DPI parity is verified BEFORE SetParent.
    let hwnd = unsafe {
        CreateWindowExW(
            BACKDROP_EX_STYLE,
            BACKDROP_CLASS_NAME,
            w!("Mistle Ambient"),
            WS_POPUP | WS_CLIPSIBLINGS,
            0,
            0,
            mapped.width(),
            mapped.height(),
            None,
            None,
            Some(instance),
            None,
        )
    }
    .map_err(|err| format!("CreateWindowExW(ambient child) failed: {err}"))?;
    let owned = OwnedHwnd(hwnd);

    let child_dpi = unsafe { GetWindowDpiAwarenessContext(hwnd) };
    if child_dpi.0.is_null()
        || !unsafe { AreDpiAwarenessContextsEqual(child_dpi, parent_dpi) }.as_bool()
    {
        return Err("DPI awareness parity check failed before SetParent".into());
    }

    // Color-key black keeps any unpainted GDI redirection surface completely transparent while
    // LWA_ALPHA=255 preserves full premultiplied alpha for the DirectComposition visual tree.
    unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_COLORKEY | LWA_ALPHA) }
        .map_err(|err| format!("SetLayeredWindowAttributes failed on ambient child: {err}"))?;

    // Per Microsoft SetParent docs, replace WS_POPUP with WS_CHILD | WS_CLIPSIBLINGS before SetParent.
    let prev_style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let child_style = (prev_style & !WS_POPUP.0) | WS_CHILD.0 | WS_CLIPSIBLINGS.0;
    unsafe { SetWindowLongW(hwnd, GWL_STYLE, child_style as i32) };

    unsafe { SetLastError(NO_ERROR) };
    let parent_res = unsafe { SetParent(hwnd, Some(parent)) };
    if unsafe { GetAncestor(hwnd, GA_PARENT) } != parent {
        let detail = match parent_res {
            Ok(_) => "parent mismatch after SetParent".to_owned(),
            Err(err) => err.to_string(),
        };
        return Err(format!("SetParent to desktop host failed: {detail}"));
    }

    position_attached_child(hwnd, topology, mapped)?;
    let client_size = child_client_size(hwnd, mapped);
    Ok((owned, mapped, client_size))
}

fn position_attached_child(
    hwnd: HWND,
    topology: ShellTopology,
    mapped: PixelRect,
) -> Result<(), String> {
    let insert_after = match topology.insert_after_hwnd() {
        Some(def_view) => hwnd_from_raw(def_view),
        None => HWND_TOP,
    };
    unsafe {
        SetWindowPos(
            hwnd,
            Some(insert_after),
            mapped.left,
            mapped.top,
            mapped.width(),
            mapped.height(),
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        )
    }
    .map_err(|err| format!("SetWindowPos on ambient child failed: {err}"))
}

#[derive(Debug)]
enum SurfaceError {
    DeviceLost(DeviceLoss),
    Failed(String),
}

/// Converts a positive wait duration in milliseconds into a negative 100-nanosecond relative due
/// time for `SetWaitableTimer`.
const fn wait_due_time_100ns_from_ms(ms: u32) -> i64 {
    -(ms as i64).saturating_mul(10_000)
}

fn create_frame_timer() -> Option<OwnedHandle> {
    match unsafe {
        CreateWaitableTimerExW(
            None,
            PCWSTR::null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
    } {
        Ok(handle) => Some(OwnedHandle(handle)),
        Err(hi_err) => {
            eprintln!(
                "ambient-ui high-resolution waitable timer unavailable ({hi_err}); falling back to CreateWaitableTimerW."
            );
            match unsafe { CreateWaitableTimerW(None, false, PCWSTR::null()) } {
                Ok(handle) => Some(OwnedHandle(handle)),
                Err(err) => {
                    eprintln!(
                        "ambient-ui CreateWaitableTimerW failed ({err}); falling back to MsgWait timeout."
                    );
                    None
                }
            }
        }
    }
}

fn create_back_buffer_rtv(
    swap_chain: &IDXGISwapChain2,
    gpu: &Gpu,
) -> Result<ID3D11RenderTargetView, SurfaceError> {
    let back_buffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
        .map_err(|err| map_dxgi_err("IDXGISwapChain::GetBuffer(0)", err, gpu))?;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    unsafe {
        gpu.device()
            .CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))
    }
    .map_err(|err| map_dxgi_err("CreateRenderTargetView", err, gpu))?;
    rtv.ok_or_else(|| SurfaceError::Failed("CreateRenderTargetView returned null RTV".into()))
}

/// A composition swap chain on a visual of its own, stretched cleanly via
/// `IDCompositionScaleTransform`.
struct Layer {
    // Drop order: rtv -> visual -> scale -> parent -> swap_chain -> waitable -> dcomp.
    rtv: Option<ID3D11RenderTargetView>,
    visual: IDCompositionVisual,
    scale: IDCompositionScaleTransform,
    parent: IDCompositionVisual,
    swap_chain: IDXGISwapChain2,
    waitable: OwnedHandle,
    dcomp: DCompDevice,
    size: CappedSurface,
    gate: LatencyGate,
}

impl Layer {
    /// Adds a layer to `parent`, in front of its child `behind`. `top` is in buffer pixels.
    fn new(
        gpu: &Gpu,
        parent: &IDCompositionVisual,
        behind: Option<&IDCompositionVisual>,
        size: CappedSurface,
        top: f32,
    ) -> Result<Self, SurfaceError> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.buffer_width,
            Height: size.buffer_height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: SWAP_CHAIN_BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
        };
        let sc1 = unsafe {
            gpu.factory()
                .CreateSwapChainForComposition(gpu.device(), &desc, None)
        }
        .map_err(|err| map_dxgi_err("CreateSwapChainForComposition", err, gpu))?;
        let swap_chain: IDXGISwapChain2 = sc1
            .cast()
            .map_err(|err| map_dxgi_err("cast IDXGISwapChain2", err, gpu))?;
        unsafe { swap_chain.SetMaximumFrameLatency(MAX_FRAME_LATENCY) }
            .map_err(|err| map_dxgi_err("SetMaximumFrameLatency", err, gpu))?;
        let raw_waitable = unsafe { swap_chain.GetFrameLatencyWaitableObject() };
        if raw_waitable.is_invalid() {
            return Err(SurfaceError::Failed(
                "GetFrameLatencyWaitableObject returned invalid handle".into(),
            ));
        }
        let waitable = OwnedHandle(raw_waitable);
        let rtv = create_back_buffer_rtv(&swap_chain, gpu)?;

        let (visual, scale) = gpu
            .dcomp()
            .with(|dcomp| -> windows::core::Result<_> {
                let visual = unsafe { dcomp.CreateVisual() }?;
                let scale = unsafe { dcomp.CreateScaleTransform() }?;
                unsafe {
                    scale.SetScaleX2(size.scale_x)?;
                    scale.SetScaleY2(size.scale_y)?;
                    // The transform applies after the offset, so it scales `top` as well.
                    visual.SetOffsetY2(top)?;
                    visual.SetTransform(&scale)?;
                    visual.SetBitmapInterpolationMode(
                        DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR,
                    )?;
                    visual.SetContent(&swap_chain)?;
                    parent.AddVisual(&visual, true, behind)?;
                    dcomp.Commit()?;
                }
                Ok((visual, scale))
            })
            .map_err(|err| map_dcomp_err("DirectComposition layer setup", err, gpu))?;

        Ok(Self {
            rtv: Some(rtv),
            visual,
            scale,
            parent: parent.clone(),
            swap_chain,
            waitable,
            dcomp: gpu.dcomp().clone(),
            size,
            gate: LatencyGate::new(),
        })
    }

    fn resize(&mut self, gpu: &Gpu, next: CappedSurface) -> Result<(), SurfaceError> {
        if self.size == next {
            return Ok(());
        }
        let buffers_changed = self.size.buffer_width != next.buffer_width
            || self.size.buffer_height != next.buffer_height;
        if buffers_changed {
            // Release cached back-buffer RTV before `ResizeBuffers` so no back-buffer references
            // remain on the swap chain or immediate context.
            self.rtv = None;
            unsafe {
                gpu.context().ClearState();
                gpu.context().Flush();
                self.swap_chain.ResizeBuffers(
                    SWAP_CHAIN_BUFFERS,
                    next.buffer_width,
                    next.buffer_height,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
                )
            }
            .map_err(|err| map_dxgi_err("IDXGISwapChain::ResizeBuffers", err, gpu))?;
            self.rtv = Some(create_back_buffer_rtv(&self.swap_chain, gpu)?);
        }
        self.dcomp
            .with(|dcomp| unsafe {
                self.scale.SetScaleX2(next.scale_x)?;
                self.scale.SetScaleY2(next.scale_y)?;
                dcomp.Commit()
            })
            .map_err(|err| map_dcomp_err("DirectComposition scale update", err, gpu))?;
        self.size = next;
        Ok(())
    }

    /// Acquires the back buffer non-blockingly, draws on it via `paint`, and presents.
    ///
    /// Returns `Ok(true)` when a frame was presented, `Ok(false)` when skipped because the
    /// previous frame was still in flight.
    fn draw_and_present(
        &mut self,
        gpu: &Gpu,
        paint: impl FnOnce(&ID3D11RenderTargetView, u32, u32) -> bool,
    ) -> Result<bool, SurfaceError> {
        match self.gate.begin_action() {
            BeginAction::SkipPaused => return Ok(false),
            BeginAction::ReuseHeldToken => {}
            BeginAction::PollWaitable => {
                let status = unsafe { WaitForSingleObject(self.waitable.0, 0) };
                if status == WAIT_TIMEOUT {
                    return Ok(false);
                }
                if status != WAIT_OBJECT_0 {
                    return Err(SurfaceError::Failed(format!(
                        "WaitForSingleObject(ambient waitable) failed: {}",
                        status.0
                    )));
                }
                self.gate.note_wait_acquired();
            }
        }

        if self.rtv.is_none() {
            self.rtv = Some(create_back_buffer_rtv(&self.swap_chain, gpu)?);
        }
        let rtv = self.rtv.as_ref().expect("cached back-buffer RTV");
        if !paint(rtv, self.size.buffer_width, self.size.buffer_height) {
            return Err(gpu.device_loss().map_or_else(
                || SurfaceError::Failed("the picture could not be drawn".into()),
                SurfaceError::DeviceLost,
            ));
        }

        let hr = unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)) };
        let outcome = match classify_present_hresult(hr.0) {
            PresentOutcome::DeviceLost(_) | PresentOutcome::Failed(_) => {
                match resolve_overlay_device_loss(hr.0, gpu.device_loss()) {
                    Some(loss) => PresentOutcome::DeviceLost(loss),
                    None => PresentOutcome::Failed(hr.0),
                }
            }
            other => other,
        };
        if outcome.consumes_latency_token() {
            self.gate.note_presented();
        }
        gpu.poll_debug_messages();
        match outcome {
            PresentOutcome::Presented | PresentOutcome::Occluded => Ok(true),
            PresentOutcome::Busy => Ok(false),
            PresentOutcome::DeviceLost(loss) => {
                self.gate.note_presented();
                Err(SurfaceError::DeviceLost(loss))
            }
            PresentOutcome::Failed(code) => {
                let err = windows::core::Error::from_hresult(windows::core::HRESULT(code));
                Err(SurfaceError::Failed(format!(
                    "IDXGISwapChain::Present failed: {err}"
                )))
            }
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        let _ = self.dcomp.with(|dcomp| unsafe {
            let _ = self.visual.SetContent(None);
            let _ = self.parent.RemoveVisual(&self.visual);
            dcomp.Commit()
        });
    }
}

/// The visual tree of one monitor: the motion on a small buffer (`<= 1152 px`) and, only while
/// they cross, the geese in front of it on a strip at full resolution.
struct AmbientSurface {
    // Drop order: flock -> motion -> root -> target -> dcomp.
    flock: Option<(Strip, Layer)>,
    motion: Layer,
    root: IDCompositionVisual,
    target: IDCompositionTarget,
    dcomp: DCompDevice,
}

impl AmbientSurface {
    fn new(gpu: &Gpu, hwnd: HWND, size: CappedSurface) -> Result<Self, SurfaceError> {
        let (target, root) = gpu
            .dcomp()
            .with(|dcomp| -> windows::core::Result<_> {
                let target = unsafe { dcomp.CreateTargetForHwnd(hwnd, false) }?;
                let root = unsafe { dcomp.CreateVisual() }?;
                unsafe { target.SetRoot(&root) }?;
                Ok((target, root))
            })
            .map_err(|err| map_dcomp_err("DirectComposition ambient setup", err, gpu))?;
        let motion = Layer::new(gpu, &root, None, size, 0.0)?;
        Ok(Self {
            flock: None,
            motion,
            root,
            target,
            dcomp: gpu.dcomp().clone(),
        })
    }

    fn resize(&mut self, gpu: &Gpu, next: CappedSurface) -> Result<(), SurfaceError> {
        if self.motion.size != next {
            self.flock = None;
        }
        self.motion.resize(gpu, next)
    }

    /// `screen` is the size of the monitor in the pixels that `strip` counts.
    fn draw_flock(
        &mut self,
        mgpu: &MotionGpu,
        screen: [f32; 2],
        strip: Strip,
        uniforms: [f32; skein::UNIFORM_FLOATS],
    ) -> Result<bool, SurfaceError> {
        if self.flock.as_ref().is_some_and(|(old, _)| *old != strip) {
            self.flock = None;
        }
        if self.flock.is_none() {
            let size = flock_surface(self.motion.size, screen, strip);
            let behind = Some(&self.motion.visual);
            let layer = Layer::new(&mgpu.gpu, &self.root, behind, size, strip.top)?;
            stats::event(format!(
                "geese on {}x{}",
                size.buffer_width, size.buffer_height
            ));
            self.flock = Some((strip, layer));
        }
        let Some((_, layer)) = &mut self.flock else {
            return Ok(false);
        };
        layer.draw_and_present(&mgpu.gpu, |rtv, width, height| {
            mgpu.renderer.draw_skein(rtv, width, height, uniforms)
        })
    }
}

impl Drop for AmbientSurface {
    fn drop(&mut self) {
        let _ = self.dcomp.with(|dcomp| unsafe {
            let _ = self.target.SetRoot(None);
            dcomp.Commit()
        });
    }
}

fn map_dxgi_err(op: &str, err: windows::core::Error, gpu: &Gpu) -> SurfaceError {
    gpu.poll_debug_messages();
    if let Some(loss) = resolve_overlay_device_loss(err.code().0, gpu.device_loss()) {
        return SurfaceError::DeviceLost(loss);
    }
    SurfaceError::Failed(format!("{op} failed: {err}"))
}

fn map_dcomp_err(op: &str, err: windows::core::Error, gpu: &Gpu) -> SurfaceError {
    if let Some(loss) = resolve_overlay_device_loss(err.code().0, gpu.device_loss()) {
        return SurfaceError::DeviceLost(loss);
    }
    if let Some(loss) = classify_overlay_device_loss(err.code().0) {
        return SurfaceError::DeviceLost(loss);
    }
    SurfaceError::Failed(format!("{op} failed: {err}"))
}

struct AmbientMonitor {
    // Drop `surface` before `child_hwnd` so DirectComposition detaches before `DestroyWindow`.
    surface: AmbientSurface,
    child_hwnd: OwnedHwnd,
    key: String,
    planned: PlannedMotion,
    mapped_rect: PixelRect,
    clock: Option<MotionClock>,
    light: Light,
    watch: Watch,
    first_frame_logged: bool,
}

impl AmbientMonitor {
    fn draw_geese(
        &mut self,
        mgpu: &MotionGpu,
        now: f64,
        power_saving: bool,
    ) -> Result<(), SurfaceError> {
        let screen = flock_pixels(self.planned.screen_size);
        let daylight = self.light.daylight;
        let artwork = self.planned.artwork;
        match self
            .watch
            .look(now, artwork, screen, daylight, power_saving)
        {
            Sky::Empty => self.surface.flock = None,
            Sky::Unchanged => {}
            Sky::Frame(strip, uniforms) => {
                self.surface.draw_flock(mgpu, screen, strip, uniforms)?;
            }
        }
        Ok(())
    }

    /// A new scene comes to life from the start.
    fn plan(&mut self, planned: PlannedMotion) {
        if self.planned.scene != planned.scene {
            self.clock = None;
            self.light = planned.light;
        }
        self.planned = planned;
    }
}

struct MotionGpu {
    renderer: MotionRenderer,
    gpu: Gpu,
}

struct Inbox {
    latest_state: Option<MotionState>,
    explorer_restarted: bool,
    shutdown: bool,
}

struct SharedControl {
    inbox: Mutex<Inbox>,
    wake: OwnedHandle,
}

impl SharedControl {
    fn new() -> Result<Self, String> {
        let handle = unsafe { CreateEventW(None, false, false, None) }
            .map_err(|err| format!("CreateEventW(ambient wake) failed: {err}"))?;
        Ok(Self {
            inbox: Mutex::new(Inbox {
                latest_state: None,
                explorer_restarted: false,
                shutdown: false,
            }),
            wake: OwnedHandle(handle),
        })
    }

    fn signal(&self) {
        if let Err(err) = unsafe { SetEvent(self.wake.0) } {
            eprintln!("SetEvent(ambient wake) failed: {err}");
        }
    }
}

struct HostState {
    control: Arc<SharedControl>,
    frame_timer: Option<OwnedHandle>,
    start: Instant,
    state: MotionState,
    topology: ShellTopology,
    topology_retry: RetryBackoff,
    gpu: Option<MotionGpu>,
    gpu_was_hardware: bool,
    gpu_retry: RetryBackoff,
    monitors: Vec<AmbientMonitor>,
    frame_busy: bool,
    geometry_dirty: bool,
    reconcile_needed: bool,
    last_reconcile_ns: Option<u64>,
    idle_wait: IdleWait,
}

impl HostState {
    fn new(control: Arc<SharedControl>) -> Self {
        Self {
            control,
            frame_timer: create_frame_timer(),
            start: Instant::now(),
            state: MotionState::default(),
            topology: ShellTopology::Unsupported,
            topology_retry: RetryBackoff::new(TOPOLOGY_RETRY_INITIAL_NS, TOPOLOGY_RETRY_MAX_NS),
            gpu: None,
            gpu_was_hardware: false,
            gpu_retry: RetryBackoff::new(GPU_RETRY_INITIAL_NS, GPU_RETRY_MAX_NS),
            monitors: Vec::new(),
            frame_busy: false,
            geometry_dirty: false,
            reconcile_needed: true,
            last_reconcile_ns: None,
            idle_wait: IdleWait::Disabled,
        }
    }

    fn now_ns(&self) -> u64 {
        self.start.elapsed().as_nanos().min(u64::MAX as u128) as u64
    }

    fn record_topology_failure(&mut self, now_ns: u64) {
        self.topology_retry.record_failure(now_ns);
        let deadline = self.topology_retry.next_retry_ns().unwrap_or(now_ns);
        self.idle_wait = IdleWait::Retry(deadline);
    }

    fn record_gpu_failure(&mut self, now_ns: u64) {
        self.gpu_retry.record_failure(now_ns);
        let deadline = self.gpu_retry.next_retry_ns().unwrap_or(now_ns);
        self.idle_wait = IdleWait::Retry(deadline);
    }

    fn run(mut self) {
        stats::name_thread("ambient-ui");
        DCOMP_CHECK_NEEDED.set(false);

        loop {
            if pump_messages() {
                break;
            }

            let (next_state, explorer_restarted, shutdown) = {
                let mut inbox = self.control.inbox.lock().unwrap_or_else(|e| e.into_inner());
                let state = inbox.latest_state.take();
                let restarted = std::mem::take(&mut inbox.explorer_restarted);
                let stop = inbox.shutdown;
                (state, restarted, stop)
            };
            if shutdown {
                break;
            }

            if let Some(new_state) = next_state {
                // Any state delivery (including forced `sync_ambient(true)` after wallpaper
                // changes) requests a monitor/Z-order reconciliation.
                self.reconcile_needed = true;
                if new_state != self.state {
                    let became_enabled = new_state.enabled && !self.state.enabled;
                    let became_eligible =
                        has_eligible_target(&new_state) && !has_eligible_target(&self.state);
                    let targets_changed = new_state.targets != self.state.targets;
                    self.state = new_state;
                    if became_enabled || became_eligible || targets_changed {
                        self.topology_retry.reset();
                    }
                    if became_enabled || became_eligible {
                        self.gpu_retry.reset();
                    }
                    if targets_changed {
                        self.geometry_dirty = true;
                    }
                }
            }

            if explorer_restarted {
                stats::event(
                    "scene motion · explorer restarted, re-discovering desktop host".into(),
                );
                self.teardown_surfaces_and_topology(false);
                self.topology_retry.reset();
                self.reconcile_needed = true;
            }

            if DCOMP_CHECK_NEEDED.replace(false) && !self.check_dcomp_device_state() {
                self.handle_device_loss("DirectComposition device invalidated");
            }

            self.step();

            if !self.wait_for_next() {
                break;
            }
        }

        self.teardown_all();
    }

    fn check_dcomp_device_state(&self) -> bool {
        let Some(mgpu) = &self.gpu else {
            return true;
        };
        match mgpu
            .gpu
            .dcomp()
            .with(|dcomp| unsafe { dcomp.CheckDeviceState() })
        {
            Ok(valid) => valid.as_bool(),
            Err(err) => {
                eprintln!("ambient-ui CheckDeviceState failed: {err}");
                false
            }
        }
    }

    fn handle_device_loss(&mut self, reason: &str) {
        stats::event(format!(
            "scene motion · GPU device loss ({reason}); recovering"
        ));
        self.teardown_surfaces(true);
        self.gpu = None;
        let now_ns = self.now_ns();
        self.record_gpu_failure(now_ns);
    }

    fn teardown_surfaces(&mut self, refresh_legacy_worker: bool) {
        let had_monitors = !self.monitors.is_empty();
        self.monitors.clear();
        self.frame_busy = false;
        self.geometry_dirty = false;
        self.reconcile_needed = true;
        self.last_reconcile_ns = None;
        if had_monitors
            && refresh_legacy_worker
            && self.topology.needs_worker_refresh_on_detach()
            && let Some(worker_w) = self.topology.parent_hwnd()
        {
            refresh_worker_w(hwnd_from_raw(worker_w));
        }
        if had_monitors {
            stats::event("scene motion stopped".into());
        }
    }

    fn teardown_surfaces_and_topology(&mut self, refresh_legacy_worker: bool) {
        self.teardown_surfaces(refresh_legacy_worker);
        self.topology = ShellTopology::Unsupported;
    }

    fn teardown_all(&mut self) {
        self.teardown_surfaces_and_topology(true);
        self.gpu = None;
        self.topology_retry.reset();
        self.gpu_retry.reset();
        self.idle_wait = IdleWait::Disabled;
    }

    fn step(&mut self) {
        if !has_eligible_target(&self.state) {
            self.teardown_all();
            return;
        }

        let minutes = local_minutes_of_day();
        let mut desired: Vec<(String, PlannedMotion)> = Vec::new();
        for target in &self.state.targets {
            if desired.iter().any(|(k, _)| k == &target.key) {
                continue;
            }
            if let Some(planned) = plan_monitor_motion(&self.state, target, minutes) {
                desired.push((target.key.clone(), planned));
            }
        }

        if desired.is_empty() {
            self.teardown_surfaces_and_topology(true);
            self.gpu = None;
            self.topology_retry.reset();
            self.gpu_retry.reset();
            self.idle_wait = IdleWait::Disabled;
            return;
        }

        let now_ns = self.now_ns();
        let monitors_match_desired = self.monitors.len() == desired.len()
            && desired.iter().all(|(key, planned)| {
                self.monitors.iter().any(|m| {
                    &m.key == key
                        && m.planned.pixel_rect == planned.pixel_rect
                        && m.planned.surface == planned.surface
                })
            });
        let periodic_due = self
            .last_reconcile_ns
            .is_none_or(|last| now_ns.saturating_sub(last) >= RECONCILE_INTERVAL_NS);
        let mut need_reconcile =
            self.reconcile_needed || self.geometry_dirty || !monitors_match_desired || periodic_due;

        // Verify cached desktop host topology on dirty/periodic ticks, or discover under backoff.
        if self.topology != ShellTopology::Unsupported
            && need_reconcile
            && !topology_still_valid(self.topology)
        {
            stats::event("scene motion · desktop host window changed; detaching".into());
            self.teardown_surfaces_and_topology(false);
            self.topology_retry.reset();
        }

        if self.topology == ShellTopology::Unsupported {
            if !self.topology_retry.is_due(now_ns) {
                let deadline = self.topology_retry.next_retry_ns().unwrap_or(now_ns);
                self.idle_wait = IdleWait::Retry(deadline);
                return;
            }
            let discovered = discover_topology();
            if discovered == ShellTopology::Unsupported {
                self.record_topology_failure(now_ns);
                return;
            }
            self.topology = discovered;
            need_reconcile = true;
            stats::event(format!("scene motion · attached topology {discovered:?}"));
        }

        // Ensure lightweight motion-only D3D11 + DirectComposition device is ready.
        if self.gpu.is_none() {
            if !self.gpu_retry.is_due(now_ns) {
                let deadline = self.gpu_retry.next_retry_ns().unwrap_or(now_ns);
                self.idle_wait = IdleWait::Retry(deadline);
                return;
            }
            let preference =
                motion_driver_preference(self.gpu_retry.failures(), self.gpu_was_hardware);
            match Gpu::new_with_preference(preference)
                .map_err(|err| err.to_string())
                .and_then(|gpu| {
                    // A card that comes up has had its turn, whatever fails on it next.
                    self.gpu_was_hardware = gpu.info().driver == Driver::Hardware;
                    let renderer = MotionRenderer::new(gpu.device(), gpu.context())?;
                    Ok(MotionGpu { renderer, gpu })
                }) {
                Ok(mgpu) => {
                    self.gpu = Some(mgpu);
                    need_reconcile = true;
                }
                Err(err) => {
                    eprintln!("ambient-ui GPU initialization failed: {err}");
                    self.record_gpu_failure(now_ns);
                    return;
                }
            }
        }

        if need_reconcile {
            if !self.reconcile_monitors(&desired) {
                return;
            }
            self.topology_retry.reset();
            self.reconcile_needed = false;
            self.last_reconcile_ns = Some(now_ns);
        } else {
            for (key, planned) in &desired {
                if let Some(mon) = self.monitors.iter_mut().find(|m| &m.key == key) {
                    mon.plan(*planned);
                }
            }
        }

        self.render_due_frames();
    }

    fn ensure_raised_progman_z_order(&mut self) -> bool {
        let ShellTopology::Win11RaisedProgman {
            progman, def_view, ..
        } = self.topology
        else {
            return true;
        };
        if self.monitors.is_empty() {
            return true;
        }
        let parent = hwnd_from_raw(progman);
        let def_hwnd = hwnd_from_raw(def_view);
        let children = enumerate_direct_children(parent);
        let ambient_hwnds: Vec<usize> = self
            .monitors
            .iter()
            .map(|m| hwnd_to_raw(m.child_hwnd.0))
            .collect();
        if !raised_progman_z_order_drifted(&children, def_view, &ambient_hwnds) {
            return true;
        }

        let _dpi_guard = match enter_parent_dpi(parent) {
            Ok((_, guard)) => guard,
            Err(err) => {
                eprintln!("ambient-ui z-order enter_parent_dpi failed: {err}");
                self.teardown_surfaces_and_topology(false);
                let now_ns = self.now_ns();
                self.record_topology_failure(now_ns);
                return false;
            }
        };
        for mon in &self.monitors {
            if let Err(err) = unsafe {
                SetWindowPos(
                    mon.child_hwnd.0,
                    Some(def_hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            } {
                eprintln!("ambient-ui z-order reassert({}) failed: {err}", mon.key);
                drop(_dpi_guard);
                self.teardown_surfaces_and_topology(false);
                let now_ns = self.now_ns();
                self.record_topology_failure(now_ns);
                return false;
            }
        }
        stats::event("scene motion · re-asserted Win11 Progman Z-order".into());
        true
    }

    fn reconcile_monitors(&mut self, desired: &[(String, PlannedMotion)]) -> bool {
        let topology = self.topology;
        let Some(parent_raw) = topology.parent_hwnd() else {
            self.teardown_surfaces_and_topology(false);
            let now_ns = self.now_ns();
            self.record_topology_failure(now_ns);
            return false;
        };
        let parent = hwnd_from_raw(parent_raw);

        // Remove monitors no longer desired or whose child HWND was reparented/destroyed externally.
        let before = self.monitors.len();
        self.monitors.retain(|mon| {
            desired.iter().any(|(k, _)| k == &mon.key)
                && unsafe { IsWindow(Some(mon.child_hwnd.0)) }.as_bool()
                && unsafe { GetAncestor(mon.child_hwnd.0, GA_PARENT) } == parent
        });
        if self.monitors.len() < before && topology.needs_worker_refresh_on_detach() {
            refresh_worker_w(parent);
        }

        let geometry_dirty = self.geometry_dirty;

        // Update existing monitors and create newly active ones.
        for (key, planned) in desired {
            if let Some(idx) = self.monitors.iter().position(|m| &m.key == key) {
                let rect_changed = self.monitors[idx].planned.pixel_rect != planned.pixel_rect;
                let surface_changed = self.monitors[idx].planned.surface != planned.surface;
                if rect_changed || surface_changed || geometry_dirty {
                    let child_hwnd = self.monitors[idx].child_hwnd.0;
                    let prev_mapped = self.monitors[idx].mapped_rect;
                    let updated = (|| -> Result<(PixelRect, [i32; 2]), String> {
                        let (parent_dpi, _dpi_guard) = enter_parent_dpi(parent)?;
                        let mapped =
                            map_rect_to_parent_client(parent, parent_dpi, planned.pixel_rect)?;
                        if mapped != prev_mapped {
                            position_attached_child(child_hwnd, topology, mapped)?;
                        }
                        let client_size = child_client_size(child_hwnd, mapped);
                        Ok((mapped, client_size))
                    })();
                    let (mapped, client_size) = match updated {
                        Ok(pair) => pair,
                        Err(err) => {
                            eprintln!("ambient-ui reposition({key}): {err}");
                            self.teardown_surfaces_and_topology(false);
                            let now_ns = self.now_ns();
                            self.record_topology_failure(now_ns);
                            return false;
                        }
                    };
                    self.monitors[idx].mapped_rect = mapped;
                    let window_surface =
                        surface_for_client_size(planned.surface, client_size[0], client_size[1]);
                    if let Some(mgpu) = &self.gpu
                        && let Err(err) =
                            self.monitors[idx].surface.resize(&mgpu.gpu, window_surface)
                    {
                        match err {
                            SurfaceError::DeviceLost(loss) => {
                                self.handle_device_loss(&loss.to_string());
                                return false;
                            }
                            SurfaceError::Failed(msg) => {
                                eprintln!("ambient-ui resize({key}): {msg}");
                                self.handle_device_loss(&msg);
                                return false;
                            }
                        }
                    }
                }
                self.monitors[idx].plan(*planned);
                continue;
            }

            if self.gpu.is_none() {
                let now_ns = self.now_ns();
                self.record_gpu_failure(now_ns);
                return false;
            }
            let (child_hwnd, mapped_rect, client_size) =
                match create_attached_child(topology, planned.pixel_rect) {
                    Ok(triple) => triple,
                    Err(err) => {
                        eprintln!("ambient-ui attach({key}) fell back to static wallpaper: {err}");
                        self.teardown_surfaces_and_topology(true);
                        let now_ns = self.now_ns();
                        self.record_topology_failure(now_ns);
                        return false;
                    }
                };
            let window_surface =
                surface_for_client_size(planned.surface, client_size[0], client_size[1]);
            let surface = {
                let Some(mgpu) = &self.gpu else {
                    let now_ns = self.now_ns();
                    self.record_gpu_failure(now_ns);
                    return false;
                };
                match AmbientSurface::new(&mgpu.gpu, child_hwnd.0, window_surface) {
                    Ok(s) => s,
                    Err(SurfaceError::DeviceLost(loss)) => {
                        drop(child_hwnd);
                        if topology.needs_worker_refresh_on_detach() {
                            refresh_worker_w(parent);
                        }
                        self.handle_device_loss(&loss.to_string());
                        return false;
                    }
                    Err(SurfaceError::Failed(msg)) => {
                        drop(child_hwnd);
                        if topology.needs_worker_refresh_on_detach() {
                            refresh_worker_w(parent);
                        }
                        eprintln!("ambient-ui surface({key}) failed: {msg}");
                        self.teardown_surfaces(true);
                        self.gpu = None;
                        let now_ns = self.now_ns();
                        self.record_gpu_failure(now_ns);
                        return false;
                    }
                }
            };
            self.monitors.push(AmbientMonitor {
                surface,
                child_hwnd,
                key: key.clone(),
                planned: *planned,
                mapped_rect,
                clock: None,
                light: planned.light,
                watch: Watch::default(),
                first_frame_logged: false,
            });
        }

        self.geometry_dirty = false;
        self.ensure_raised_progman_z_order()
    }

    fn render_due_frames(&mut self) {
        let now = stats::since_start();
        let mut device_loss_reason: Option<String> = None;
        let mut presented = false;
        self.frame_busy = false;
        let wind = self.state.weather.at(now, 1.0).presets.1;

        if let Some(mgpu) = &self.gpu {
            for mon in &mut self.monitors {
                match mon.draw_geese(mgpu, now, self.state.power_saving) {
                    Ok(()) => {}
                    Err(SurfaceError::DeviceLost(loss)) => {
                        device_loss_reason = Some(loss.to_string());
                        break;
                    }
                    Err(SurfaceError::Failed(msg)) => {
                        // The rest of the scene goes on without this flight.
                        eprintln!("ambient-ui geese({}) failed: {msg}", mon.key);
                        mon.surface.flock = None;
                        mon.watch = Watch::default();
                    }
                }
                if !due(mon.clock.map(|c| c.last), now, self.state.power_saving) {
                    continue;
                }
                let next_clock =
                    MotionClock::sample(mon.clock, now, self.state.level, wind, self.state.details);
                let passed = mon.clock.map_or(0.0, |old| now - old.last);
                let light = mon.light.toward(mon.planned.light, passed);
                let uniforms = build_uniforms(
                    mon.planned.artwork,
                    mon.planned.scene,
                    light,
                    now,
                    &next_clock,
                );
                let detail_mix = next_clock.detail_mix as f32;
                match mon
                    .surface
                    .motion
                    .draw_and_present(&mgpu.gpu, |rtv, width, height| {
                        mgpu.renderer.draw(rtv, width, height, uniforms, detail_mix)
                    }) {
                    Ok(true) => {
                        if !mon.first_frame_logged {
                            mon.first_frame_logged = true;
                            stats::event(format!(
                                "scene motion first frame · {} {}x{} -> {}x{} · {:?}",
                                mon.key,
                                mon.planned.screen_size[0],
                                mon.planned.screen_size[1],
                                mon.planned.surface.buffer_width,
                                mon.planned.surface.buffer_height,
                                self.state.level
                            ));
                        }
                        mon.clock = Some(next_clock);
                        mon.light = light;
                        presented = true;
                    }
                    Ok(false) => {
                        self.frame_busy = true;
                    }
                    Err(SurfaceError::DeviceLost(loss)) => {
                        device_loss_reason = Some(loss.to_string());
                        break;
                    }
                    Err(SurfaceError::Failed(msg)) => {
                        eprintln!("ambient-ui present({}) failed: {msg}", mon.key);
                        device_loss_reason = Some(msg);
                        break;
                    }
                }
            }
        }

        if let Some(reason) = device_loss_reason {
            self.handle_device_loss(&reason);
        } else if presented {
            // A device that came up can still fail with every surface, or with the second frame.
            self.gpu_retry.record_success(self.now_ns(), GPU_STEADY_NS);
        }
    }

    fn next_wait_ms(&self) -> Option<u32> {
        if !self.monitors.is_empty() {
            let now = stats::since_start();
            let waits = self.monitors.iter().flat_map(|mon| {
                let motion =
                    next_frame_wait_ms(mon.clock.map(|c| c.last), now, self.state.power_saving);
                let geese = mon.watch.next_frame().map(|due| wait_ms(due - now));
                iter::once(motion).chain(geese)
            });
            return plan_wait_ms(waits, self.frame_busy, self.idle_wait, 0);
        }
        plan_idle_wait_ms(self.idle_wait, self.now_ns())
    }

    fn wait_for_next(&self) -> bool {
        let wake_handle = self.control.wake.0;
        let wait_ms = self.next_wait_ms();
        let status = match (wait_ms, self.frame_timer.as_ref()) {
            (Some(ms), Some(timer)) => {
                let due = wait_due_time_100ns_from_ms(ms);
                if let Err(err) = unsafe { SetWaitableTimer(timer.0, &due, 0, None, None, false) } {
                    eprintln!("ambient-ui SetWaitableTimer failed: {err}");
                    unsafe {
                        MsgWaitForMultipleObjectsEx(
                            Some(&[wake_handle]),
                            ms,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE,
                        )
                    }
                } else {
                    let handles = [wake_handle, timer.0];
                    unsafe {
                        MsgWaitForMultipleObjectsEx(
                            Some(&handles),
                            INFINITE,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE,
                        )
                    }
                }
            }
            (None, Some(timer)) => {
                let _ = unsafe { CancelWaitableTimer(timer.0) };
                unsafe {
                    MsgWaitForMultipleObjectsEx(
                        Some(&[wake_handle]),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    )
                }
            }
            (Some(ms), None) => unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[wake_handle]),
                    ms,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            },
            (None, None) => unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[wake_handle]),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            },
        };
        if status == WAIT_FAILED {
            eprintln!(
                "ambient-ui MsgWaitForMultipleObjectsEx failed: {:?}",
                unsafe { GetLastError() }
            );
            return false;
        }
        true
    }
}

fn pump_messages() -> bool {
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return true;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    false
}

fn pump_shutdown(thread: HANDLE, timeout_ms: u32) -> Wake {
    let status = unsafe {
        MsgWaitForMultipleObjectsEx(
            Some(&[thread]),
            timeout_ms,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        )
    };
    match status {
        WAIT_OBJECT_0 => return Wake::Exited,
        WAIT_TIMEOUT => return Wake::Timeout,
        WAIT_FAILED => {
            eprintln!("ambient-ui shutdown wait failed: {:?}", unsafe {
                GetLastError()
            });
            return Wake::Failed;
        }
        input if input.0 == WAIT_OBJECT_0.0 + 1 => {}
        other => {
            eprintln!("ambient-ui unexpected shutdown wait status: {other:?}");
            return Wake::Failed;
        }
    }

    let mut msg = MSG::default();
    if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return Wake::Quit(msg.wParam.0 as i32);
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Wake::Input
}

/// Non-blocking handle to the dedicated `ambient-ui` desktop wallpaper host thread.
pub struct Controller {
    control: Option<Arc<SharedControl>>,
    thread: Option<JoinHandle<()>>,
}

impl Controller {
    /// Creates a new desktop wallpaper-motion controller.
    ///
    /// When `MISTLE_NO_DESKTOP_MOTION` is set (`1`/`true`/`yes`), no background thread is spawned.
    /// Otherwise spawns the lightweight `ambient-ui` thread, which allocates zero windows or GPU
    /// resources until wallpaper motion is enabled and active.
    pub fn new() -> Self {
        if disabled_by_env() {
            stats::event(format!(
                "scene motion disabled by {}",
                super::DISABLE_ENV_VAR
            ));
            return Self {
                control: None,
                thread: None,
            };
        }

        let control = match SharedControl::new() {
            Ok(c) => Arc::new(c),
            Err(err) => {
                eprintln!("ambient-ui control setup failed: {err}");
                return Self {
                    control: None,
                    thread: None,
                };
            }
        };
        let thread_control = Arc::clone(&control);
        match thread::Builder::new()
            .name("ambient-ui".to_owned())
            .spawn(move || HostState::new(thread_control).run())
        {
            Ok(handle) => Self {
                control: Some(control),
                thread: Some(handle),
            },
            Err(err) => {
                eprintln!("failed to spawn ambient-ui thread: {err}");
                Self {
                    control: None,
                    thread: None,
                }
            }
        }
    }

    /// True when desktop wallpaper motion is active and not disabled by `MISTLE_NO_DESKTOP_MOTION`
    /// or thread creation failure.
    pub fn is_available(&self) -> bool {
        self.control.is_some()
    }

    /// Synchronizes desired wallpaper-motion state to `ambient-ui` without blocking.
    pub fn sync(&mut self, state: MotionState) {
        let Some(control) = &self.control else {
            return;
        };
        {
            let mut inbox = control.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.latest_state = Some(state);
        }
        control.signal();
    }

    /// Notifies `ambient-ui` that `explorer.exe` restarted so it re-discovers and re-attaches.
    pub fn notify_explorer_restarted(&mut self) {
        let Some(control) = &self.control else {
            return;
        };
        {
            let mut inbox = control.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.explorer_restarted = true;
        }
        control.signal();
    }

    /// Signals `ambient-ui` to tear down desktop host windows and joins it with a bounded wait.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        let Some(handle) = self.thread.take() else {
            return;
        };
        if let Some(control) = self.control.take() {
            {
                let mut inbox = control.inbox.lock().unwrap_or_else(|e| e.into_inner());
                inbox.shutdown = true;
            }
            control.signal();
        }
        let start = Instant::now();
        let thread = HANDLE(handle.as_raw_handle());
        if wait_for_exit(
            || start.elapsed(),
            |ms| pump_shutdown(thread, ms),
            |code| unsafe { PostQuitMessage(code) },
        ) && handle.join().is_err()
        {
            eprintln!("ambient-ui thread panicked during shutdown");
        }
    }
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use effects_core::MotionLevel;
    use effects_core::wallpaper::MotionScene;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        ID3D11RenderTargetView, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

    use super::super::{
        Light, MAX_SURFACE_SIDE, MonitorMotionTarget, MotionClock, MotionState, artwork_params,
        build_uniforms, capped_surface_size,
    };
    use super::*;
    use crate::gpu::readback_bgra;
    use crate::gpu::test_support::{create_warp_device, open_warp_gpu_for_composition};

    #[test]
    fn warp_motion_renderer_draws_all_four_scenes_premultiplied_within_1152_cap() {
        let surface = capped_surface_size(1920, 1080).expect("capped 1080p surface");
        assert!(surface.buffer_width <= MAX_SURFACE_SIDE);
        assert!(surface.buffer_height <= MAX_SURFACE_SIDE);

        let (device, context, _debug) = create_warp_device();
        let desc = D3D11_TEXTURE2D_DESC {
            Width: surface.buffer_width,
            Height: surface.buffer_height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut target: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut target)) }
            .expect("create motion target");
        let target = target.unwrap();
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv)) }
            .expect("create motion RTV");
        let rtv = rtv.unwrap();

        let renderer = MotionRenderer::new(&device, &context).expect("create MotionRenderer");
        let artwork = artwork_params([1920, 1080], [3840, 2160]);
        let clock = MotionClock::sample(None, 2.5, MotionLevel::Natural, 1, true);
        let night = Light::at(0);

        // Zero-sized viewport skips cleanly.
        let fjord_uniforms = build_uniforms(artwork, MotionScene::AuroraFjord, night, 2.5, &clock);
        assert!(!renderer.draw(&rtv, 0, surface.buffer_height, fjord_uniforms, 1.0));

        for scene in [
            MotionScene::AuroraFjord,
            MotionScene::AlpineVillage,
            MotionScene::PineValley,
            MotionScene::LanternBridge,
        ] {
            let uniforms = build_uniforms(artwork, scene, night, 2.5, &clock);
            assert!(
                renderer.draw(
                    &rtv,
                    surface.buffer_width,
                    surface.buffer_height,
                    uniforms,
                    clock.detail_mix as f32,
                ),
                "MotionRenderer::draw failed for {scene:?}"
            );
            let (w, h, pixels) =
                readback_bgra(&device, &context, &target).expect("readback motion frame");
            assert_eq!((w, h), (surface.buffer_width, surface.buffer_height));
            assert!(
                pixels.chunks_exact(4).any(|px| px[3] > 0),
                "{scene:?} rendered zero alpha everywhere"
            );
            let (translucent, over) = effects_render::premultiplied_check(&pixels);
            assert!(translucent > 0, "expected translucent pixels for {scene:?}");
            assert_eq!(over, 0, "non-premultiplied pixels for {scene:?}: {over}");
        }

        let mut watch = Watch::default();
        let mut look = |now| watch.look(now, artwork, [1920.0, 1080.0], 1.0, false);
        assert!(matches!(look(0.0), Sky::Frame(..)));
        let Sky::Frame(_, uniforms) = look(6.0) else {
            panic!("no geese in the middle of a flight");
        };
        let (width, height) = (surface.buffer_width, surface.buffer_height);
        assert!(renderer.draw_skein(&rtv, width, height, uniforms));
        let (_, _, pixels) =
            readback_bgra(&device, &context, &target).expect("readback geese frame");
        let birds = pixels.chunks_exact(4).filter(|px| px[3] > 0).count();
        assert!(birds > 200, "geese cover {birds} pixels");
        assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
    }

    #[test]
    fn a_picture_that_could_not_be_drawn_is_not_taken_for_a_busy_queue() {
        let Some(gpu) = open_warp_gpu_for_composition() else {
            return;
        };
        let root = (gpu.dcomp().with(|dcomp| unsafe { dcomp.CreateVisual() })).expect("root");
        let size = capped_surface_size(640, 360).unwrap();
        let mut layer = Layer::new(&gpu, &root, None, size, 0.0).expect("layer");
        let failed = layer.draw_and_present(&gpu, |_, _, _| false);
        assert!(matches!(failed, Err(SurfaceError::Failed(_))), "{failed:?}");
        let presented = layer.draw_and_present(&gpu, |_, _, _| true);
        assert!(matches!(presented, Ok(true)), "{presented:?}");
    }

    #[test]
    fn controller_lifecycle_completes_cleanly_on_headless_or_interactive_windows() {
        assert_eq!(wait_due_time_100ns_from_ms(67), -670_000);
        assert!(create_frame_timer().is_some());

        let mut controller = Controller::new();
        controller.sync(MotionState {
            enabled: true,
            scene: "aurora-fjord".to_owned(),
            level: MotionLevel::Natural,
            details: true,
            weather: Default::default(),
            power_saving: false,
            reduce_motion: false,
            wallpaper_time: crate::wallpaper::WallpaperTime::Auto,
            targets: vec![MonitorMotionTarget {
                key: "test-monitor".to_owned(),
                pixel_rect: PixelRect::from_xywh(0, 0, 1920, 1080),
                variant_size: Some([3840, 2160]),
                active: true,
            }],
        });
        thread::sleep(Duration::from_millis(50));
        controller.notify_explorer_restarted();
        thread::sleep(Duration::from_millis(25));
        controller.sync(MotionState::default());
        controller.shutdown();
    }
}
