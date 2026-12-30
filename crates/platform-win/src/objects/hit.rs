//! Win32 interactive hit-target window and Windows input helpers for desktop objects.
//!
//! One tiny non-activating layered popup window (`MistleHitWindow`) follows the tight bounding box
//! of the desktop object under the pointer (tree, Cozy Box, snowballs, snowmen, or cat) so
//! clicks and drags reach Mistle without stealing focus or appearing in Alt-Tab or the taskbar.

use std::cell::RefCell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use effects_core::ipc::Snowballs;
use effects_core::{ObjectLayer, tr, tr_with};
use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetLastInputInfo, LASTINPUTINFO, ReleaseCapture, SetCapture,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, HCBT_ACTIVATE, HTCLIENT, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST,
    IDC_HAND, IDC_SIZEALL, IDNO, IDYES, IsWindow, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE,
    MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    RegisterClassExW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetCursor, SetDlgItemTextW, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, SetWindowTextW, SetWindowsHookExW, ShowWindow, UnhookWindowsHookEx, WH_CBT,
    WINDOW_EX_STYLE, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CLOSE, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCDESTROY, WM_NCHITTEST, WM_SETCURSOR,
    WNDCLASS_STYLES, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::{DesktopStore, HitArea, HitKind, hit_area_to_pixel_rect};
use crate::geometry::Monitor;
use crate::stats::since_start;
use crate::system::close_requested;

const CLASS_NAME: PCWSTR = w!("MistleHitWindow");

const HIT_EX_STYLE: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0);

static CLASS_REGISTERED: OnceLock<Result<(), u32>> = OnceLock::new();

/// Returns how long since the last keyboard or pointer input in the active desktop session.
///
/// Uses `GetLastInputInfo` and `GetTickCount` with wrap-safe 32-bit subtraction, requiring no
/// allocations, hooks, or input observation.
pub fn system_idle_duration() -> Option<Duration> {
    let mut lii = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `lii.cbSize` is initialized to `size_of::<LASTINPUTINFO>()` as required by Win32.
    if !unsafe { GetLastInputInfo(&mut lii) }.as_bool() {
        return None;
    }
    // Sample `GetTickCount` after `GetLastInputInfo` so concurrent input cannot advance
    // `lii.dwTime` ahead of `now_tick` and underflow the 32-bit difference.
    // SAFETY: `GetTickCount` has no preconditions.
    let now_tick = unsafe { GetTickCount() };
    Some(Duration::from_millis(u64::from(
        now_tick.wrapping_sub(lii.dwTime),
    )))
}

fn remove_prompt_text(counts: Snowballs, all_displays: bool) -> String {
    let sentence = if all_displays {
        tr("Remove {0} across all displays?")
    } else {
        tr("Remove {0} from this display?")
    };
    tr_with(sentence, &[&counts.text()])
}

/// Windows labels the buttons of a message box in its own language. This puts them in Mistle's.
unsafe extern "system" fn name_buttons(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32 {
        let dialog = HWND(wparam.0 as *mut c_void);
        for (button, label) in [(IDYES, tr("&Yes")), (IDNO, tr("&No"))] {
            // SAFETY: `dialog` is the window being activated on this thread. One without the button
            // makes the call fail, which is fine.
            _ = unsafe { SetDlgItemTextW(dialog, button.0, &HSTRING::from(label)) };
        }
    }
    // SAFETY: Passes the hook's own arguments on.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Shows a native Yes/No confirmation prompt before removing snowballs or snowmen.
///
/// Uses `None` as the `MessageBoxW` owner so the dialog renders with standard top-level framing
/// rather than anchoring to a hidden 0×0 tool window at `(0, 0)`.
pub fn confirm_remove_snowballs(counts: Snowballs, all_displays: bool) -> bool {
    let body = HSTRING::from(remove_prompt_text(counts, all_displays));
    let title = HSTRING::from(tr("Remove Snowballs"));
    // SAFETY: Both texts are NUL-terminated and live for the duration of the modal dialog. The hook
    // watches this thread only and goes away with the dialog.
    let result = unsafe {
        let hook = SetWindowsHookExW(WH_CBT, Some(name_buttons), None, GetCurrentThreadId());
        let result = MessageBoxW(
            None,
            &body,
            &title,
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST,
        );
        if let Ok(hook) = hook {
            _ = UnhookWindowsHookEx(hook);
        }
        result
    };
    result == IDYES
}

fn ensure_class_registered() -> Result<HINSTANCE, String> {
    // SAFETY: Passing `None` queries the current executable's module handle without changing its
    // reference count.
    let module = unsafe { GetModuleHandleW(None) }
        .map_err(|err| format!("GetModuleHandleW failed for hit window: {err}"))?;
    let instance = HINSTANCE(module.0);

    let result = CLASS_REGISTERED.get_or_init(|| {
        // SAFETY: `BLACK_BRUSH` is a stock GDI brush that does not need to be deleted.
        let background = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            // No CS_OWNDC / CS_CLASSDC: both are incompatible with WS_EX_LAYERED.
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            hbrBackground: background,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // SAFETY: `wc` is fully initialized with a static class name and valid `wnd_proc`.
        if unsafe { RegisterClassExW(&wc) } != 0 {
            return Ok(());
        }
        // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
        let err = unsafe { GetLastError() };
        if err == ERROR_CLASS_ALREADY_EXISTS {
            Ok(())
        } else {
            Err(err.0)
        }
    });

    if let Err(code) = *result {
        let err = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(code));
        return Err(format!("RegisterClassExW failed for hit window: {err}"));
    }
    Ok(instance)
}

#[derive(Clone)]
struct HitTarget {
    key: Arc<str>,
    monitor: Monitor,
    kind: HitKind,
    layer: ObjectLayer,
}

struct HitState {
    target: Option<HitTarget>,
    pressed: bool,
    topmost: bool,
    last_drag: [f64; 2],
}

struct HitContext {
    store: Arc<DesktopStore>,
    on_undo_discarded: Box<dyn Fn()>,
    on_toy: Box<dyn Fn(String)>,
    state: RefCell<HitState>,
}

impl HitContext {
    fn hide(&self, hwnd: HWND) {
        // SAFETY: The UI thread owns the hit window. No state borrow spans the call.
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        self.store
            .hidden_at
            .store(since_start().to_bits(), super::Relaxed);
    }
}

/// UI-thread owned interactive hit-target window (`HWND`).
///
/// `!Send` and `!Sync`: Win32 requires window creation, Z-order updates, mouse capture, and
/// `DestroyWindow` to run on the thread that created the window.
pub struct HitWindow {
    hwnd: HWND,
    context: Rc<HitContext>,
    cat_label: HSTRING,
    showing_cat: bool,
    _ui_thread_only: PhantomData<*mut ()>,
}

impl HitWindow {
    /// Creates a hidden, non-activating, layered hit-target window on the calling UI thread.
    pub fn new(
        store: Arc<DesktopStore>,
        cat_label: &str,
        on_undo_discarded: Box<dyn Fn()>,
        on_toy: Box<dyn Fn(String)>,
    ) -> Result<Self, String> {
        let instance = ensure_class_registered()?;
        // Created hidden (no `WS_VISIBLE`) so layered attributes are configured before any hover
        // positions and displays the window.
        // SAFETY: Class is registered for `instance`; arguments describe a 1x1 hidden popup.
        let hwnd = unsafe {
            CreateWindowExW(
                HIT_EX_STYLE,
                CLASS_NAME,
                w!("Mistle Hit Target"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(|err| format!("CreateWindowExW failed for hit window: {err}"))?;

        // Alpha `1` (1/255) matches macOS's `1.0 / 255.0`: visually imperceptible while still
        // hit-testable by `user32` (alpha `0` would pass pointer input through).
        // SAFETY: `hwnd` was created with `WS_EX_LAYERED`.
        if let Err(err) = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA) } {
            // SAFETY: Cleaning up the newly created window before returning the error.
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(format!(
                "SetLayeredWindowAttributes(LWA_ALPHA=1) failed for hit window: {err}"
            ));
        }

        let context = Rc::new(HitContext {
            store,
            on_undo_discarded,
            on_toy,
            state: RefCell::new(HitState {
                target: None,
                pressed: false,
                topmost: false,
                last_drag: [0.; 2],
            }),
        });
        let raw = Rc::into_raw(Rc::clone(&context)) as isize;
        // SAFETY: Transfers one strong `Rc` count into `GWLP_USERDATA`; balanced in `WM_NCDESTROY`.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw) };

        Ok(Self {
            hwnd,
            context,
            cat_label: HSTRING::from(cat_label),
            showing_cat: false,
            _ui_thread_only: PhantomData,
        })
    }

    #[cfg(test)]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn set_cat_label(&mut self, label: &str) {
        self.cat_label = HSTRING::from(label);
        if self.showing_cat {
            self.update_label();
        }
    }

    fn update_label(&self) {
        // The standard Win32 accessibility provider reads the popup's title.
        let label = if self.showing_cat {
            PCWSTR(self.cat_label.as_ptr())
        } else {
            w!("Mistle Hit Target")
        };
        if let Err(err) = unsafe { SetWindowTextW(self.hwnd, label) } {
            eprintln!("SetWindowTextW failed for hit window: {err}");
        }
    }

    pub fn is_pressed(&self) -> bool {
        self.context.state.borrow().pressed
    }

    /// Repositions and shows the hit window over `area`, or hides it when `area` is `None`.
    ///
    /// Ignored while a drag gesture is active so the grabbed object keeps capture until button up.
    pub fn hover(&mut self, key: Arc<str>, monitor: Monitor, area: Option<(HitArea, ObjectLayer)>) {
        if self.is_pressed() {
            return;
        }
        match area {
            Some((HitArea { rect, kind }, layer)) => {
                // Drop stale hover notifications queued before the user changed the object layer.
                if layer != self.context.store.layer() {
                    return;
                }
                let Some(px) = hit_area_to_pixel_rect(&monitor, rect).filter(|r| !r.is_empty())
                else {
                    self.hide_if_key(&key);
                    return;
                };
                if self.showing_cat != (kind == HitKind::Cat) {
                    self.showing_cat = kind == HitKind::Cat;
                    self.update_label();
                }
                let want_topmost = layer == ObjectLayer::Front;
                let was_topmost = {
                    let mut state = self.context.state.borrow_mut();
                    state.target = Some(HitTarget {
                        key,
                        monitor,
                        kind,
                        layer,
                    });
                    std::mem::replace(&mut state.topmost, want_topmost)
                };
                if want_topmost {
                    // SAFETY: `self.hwnd` is owned by this UI thread; `RefCell` borrow is dropped.
                    if let Err(err) = unsafe {
                        SetWindowPos(
                            self.hwnd,
                            Some(HWND_TOPMOST),
                            px.left,
                            px.top,
                            px.width(),
                            px.height(),
                            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                        )
                    } {
                        eprintln!("SetWindowPos(HWND_TOPMOST) failed for hit window: {err}");
                    }
                } else {
                    if was_topmost
                        && let Err(err) = unsafe {
                            SetWindowPos(
                                self.hwnd,
                                Some(HWND_NOTOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                            )
                        }
                    {
                        eprintln!("SetWindowPos(HWND_NOTOPMOST) failed for hit window: {err}");
                    }
                    // Place below all normal app windows while staying above the desktop shell.
                    // SAFETY: `self.hwnd` is owned by this UI thread; `RefCell` borrow is dropped.
                    if let Err(err) = unsafe {
                        SetWindowPos(
                            self.hwnd,
                            Some(HWND_BOTTOM),
                            px.left,
                            px.top,
                            px.width(),
                            px.height(),
                            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
                        )
                    } {
                        eprintln!("SetWindowPos(HWND_BOTTOM) failed for hit window: {err}");
                    }
                }
            }
            None => self.hide_if_key(&key),
        }
    }

    /// Cancels any active cat interaction or hover on `key` (or every display when `None`).
    pub fn cancel_cat(&mut self, key: Option<&str>) {
        self.context.store.cancel_cat(key);
        let cat = self
            .context
            .state
            .borrow()
            .target
            .as_ref()
            .is_some_and(|t| t.kind == HitKind::Cat && key.is_none_or(|k| t.key.as_ref() == k));
        if cat {
            self.cancel_hold();
        }
    }

    pub fn cancel_hold(&mut self) {
        {
            let mut state = self.context.state.borrow_mut();
            state.pressed = false;
            state.target = None;
        }
        // SAFETY: Drop the borrow before ReleaseCapture synchronously sends WM_CAPTURECHANGED.
        if unsafe { GetCapture() } == self.hwnd {
            let _ = unsafe { ReleaseCapture() };
        }
        self.context.hide(self.hwnd);
    }

    /// Cancels any active drag or hover targeting monitor `key` when that monitor stops drawing.
    pub fn stopped(&mut self, key: &str) {
        self.cancel_cat(Some(key));
        let stopped_target = {
            let mut state = self.context.state.borrow_mut();
            if state.target.as_ref().is_some_and(|t| t.key.as_ref() == key) {
                let was_pressed = state.pressed;
                state.pressed = false;
                state.target.take().map(|target| (target, was_pressed))
            } else {
                None
            }
        };
        let Some((target, was_pressed)) = stopped_target else {
            return;
        };
        if was_pressed {
            self.context
                .store
                .desk(key, target.monitor.size_points(), |d, _, _, _| {
                    d.cancel_drag(since_start());
                });
        }
        // SAFETY: `RefCell` borrow is dropped before `ReleaseCapture` / `ShowWindow`.
        if unsafe { GetCapture() } == self.hwnd {
            let _ = unsafe { ReleaseCapture() };
        }
        self.context.hide(self.hwnd);
    }

    fn hide_if_key(&self, key: &str) {
        let should_hide = {
            let mut state = self.context.state.borrow_mut();
            if state.target.as_ref().is_some_and(|t| t.key.as_ref() == key) {
                state.target = None;
                true
            } else {
                false
            }
        };
        if should_hide {
            // SAFETY: `self.hwnd` is owned by this UI thread; `RefCell` borrow is dropped.
            self.context.hide(self.hwnd);
        }
    }
}

impl Drop for HitWindow {
    fn drop(&mut self) {
        let active_drag = {
            let mut state = self.context.state.borrow_mut();
            let was_pressed = state.pressed;
            state.pressed = false;
            let target = state.target.take();
            was_pressed.then_some(target).flatten()
        };
        if let Some(target) = active_drag {
            self.context
                .store
                .desk(&target.key, target.monitor.size_points(), |d, _, _, _| {
                    d.cancel_drag(since_start());
                });
        }
        // SAFETY: `RefCell` borrow is dropped before `ReleaseCapture` / `ShowWindow` /
        // `DestroyWindow`.
        if unsafe { GetCapture() } == self.hwnd {
            let _ = unsafe { ReleaseCapture() };
        }
        if unsafe { IsWindow(Some(self.hwnd)) }.as_bool() {
            self.context.hide(self.hwnd);
            if let Err(err) = unsafe { DestroyWindow(self.hwnd) } {
                eprintln!("DestroyWindow failed for hit window: {err}");
            }
        }
    }
}

fn apply_cursor(pressed: bool) {
    let cursor_id = if pressed { IDC_SIZEALL } else { IDC_HAND };
    // SAFETY: `cursor_id` is a predefined Win32 system cursor identifier.
    if let Ok(cursor) = unsafe { LoadCursorW(None, cursor_id) } {
        // SAFETY: `cursor` is a valid shared system cursor handle.
        unsafe { SetCursor(Some(cursor)) };
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        // SAFETY: Atomically swap `GWLP_USERDATA` to 0 so the window's `Rc<HitContext>` is dropped
        // at most once and never leaves a dangling pointer.
        let prev = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        if prev != 0 {
            // SAFETY: `prev` was created by `Rc::into_raw` in `HitWindow::new`.
            drop(unsafe { Rc::from_raw(prev as *const HitContext) });
        }
        // SAFETY: Forwarding `WM_NCDESTROY` to the default window procedure.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match msg {
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => return close_requested(),
        _ => {}
    }

    // SAFETY: Reading the raw `HitContext` pointer associated with `hwnd`.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if ptr == 0 {
        // SAFETY: No state is attached yet; delegate to the default window procedure.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // Clone a local `Rc` for the duration of this dispatch so `HitContext` stays alive even if a
    // callback or re-entrant message destroys `HitWindow`.
    // SAFETY: `ptr` is non-zero and owned by `GWLP_USERDATA` until `WM_NCDESTROY`.
    let ctx = unsafe {
        let raw = ptr as *const HitContext;
        Rc::increment_strong_count(raw);
        Rc::from_raw(raw)
    };
    handle_message(hwnd, &ctx, msg, wparam, lparam).unwrap_or_else(|| {
        // SAFETY: Forwarding unhandled messages to the default window procedure.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    })
}

fn mouse_position(hwnd: HWND, lparam: LPARAM, monitor: Monitor) -> Option<[f64; 2]> {
    let [x, y] = super::message_point(lparam.0);
    let mut pt = POINT { x, y };
    // Capture can deliver negative client coordinates. Convert before hiding the window.
    unsafe { ClientToScreen(hwnd, &mut pt) }
        .as_bool()
        .then(|| monitor.pixel_point_to_local(pt.x, pt.y))
}

fn handle_message(
    hwnd: HWND,
    ctx: &HitContext,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match msg {
        WM_SETCURSOR => {
            let pressed = ctx.state.borrow().pressed;
            apply_cursor(pressed);
            Some(LRESULT(1))
        }
        WM_LBUTTONDOWN => {
            let target = {
                let state = ctx.state.borrow();
                if state.pressed {
                    return Some(LRESULT(0));
                }
                state.target.clone()
            };
            let Some(target) = target else {
                // SAFETY: `RefCell` borrow is dropped.
                ctx.hide(hwnd);
                return Some(LRESULT(0));
            };
            let Some(local) = mouse_position(hwnd, lparam, target.monitor) else {
                ctx.state.borrow_mut().target = None;
                // SAFETY: `RefCell` borrow is dropped.
                ctx.hide(hwnd);
                return Some(LRESULT(0));
            };
            let now = since_start();
            let (grabbed, check_undo) = ctx.store.desk(
                &target.key,
                target.monitor.size_points(),
                |d, _, layer, _| {
                    let grabbed = target.layer == layer
                        && d.hit_area(local, &[], None, layer, false)
                            .is_some_and(|a| a.kind == target.kind)
                        && d.grab(local, now);
                    let check_undo = grabbed && d.holding_ball();
                    (grabbed, check_undo)
                },
            );
            if grabbed {
                {
                    let mut state = ctx.state.borrow_mut();
                    state.last_drag = local;
                    state.pressed = true;
                }
                // SAFETY: `RefCell` borrow is dropped before `SetCapture` and callbacks.
                unsafe { SetCapture(hwnd) };
                apply_cursor(true);
                if check_undo && ctx.store.discard_edited_removal() {
                    (ctx.on_undo_discarded)();
                }
            } else {
                ctx.state.borrow_mut().target = None;
                // SAFETY: `RefCell` borrow is dropped.
                ctx.hide(hwnd);
            }
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE if wparam.0 & MK_LBUTTON.0 as usize != 0 => {
            let target = {
                let state = ctx.state.borrow();
                if !state.pressed {
                    return Some(LRESULT(0));
                }
                state.target.clone()
            };
            let Some(target) = target else {
                return Some(LRESULT(0));
            };
            let Some(local) = mouse_position(hwnd, lparam, target.monitor) else {
                return Some(LRESULT(0));
            };
            ctx.state.borrow_mut().last_drag = local;
            let now = since_start();
            let check_undo =
                ctx.store
                    .desk(&target.key, target.monitor.size_points(), |d, _, _, _| {
                        let check_undo = d.holding_ball() && !d.moved_balls();
                        d.drag(local, now);
                        check_undo
                    });
            if check_undo && ctx.store.discard_edited_removal() {
                (ctx.on_undo_discarded)();
            }
            Some(LRESULT(0))
        }
        // A release can be lost, as to the lock screen: the pointer then moves without the button.
        WM_LBUTTONUP | WM_MOUSEMOVE => {
            let (target, last) = {
                let mut state = ctx.state.borrow_mut();
                if !state.pressed {
                    return Some(LRESULT(0));
                }
                state.pressed = false;
                (state.target.take(), state.last_drag)
            };
            let local = target
                .as_ref()
                .filter(|_| msg == WM_LBUTTONUP)
                .and_then(|t| mouse_position(hwnd, lparam, t.monitor));
            // Release capture and hide before calling into the desk or user callbacks;
            // `pressed` is already false so the synchronous `WM_CAPTURECHANGED` is a no-op.
            // SAFETY: `RefCell` borrow is dropped.
            if unsafe { GetCapture() } == hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            ctx.hide(hwnd);
            let Some(target) = target else {
                return Some(LRESULT(0));
            };
            let now = since_start();
            let (toy, check_undo) =
                ctx.store
                    .desk(&target.key, target.monitor.size_points(), |d, _, _, _| {
                        d.release_at(local.filter(|&at| at != last), now)
                    });
            if check_undo && ctx.store.discard_edited_removal() {
                (ctx.on_undo_discarded)();
            }
            if toy {
                (ctx.on_toy)(target.key.to_string());
            }
            Some(LRESULT(0))
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            if msg == WM_CAPTURECHANGED && HWND(lparam.0 as *mut c_void) == hwnd {
                return Some(LRESULT(0));
            }
            let target = {
                let mut state = ctx.state.borrow_mut();
                if !state.pressed {
                    return Some(LRESULT(0));
                }
                state.pressed = false;
                state.target.take()
            };
            // SAFETY: `RefCell` borrow is dropped; `pressed` is already false so `ReleaseCapture`
            // cannot re-enter cancellation.
            if msg == WM_CANCELMODE && unsafe { GetCapture() } == hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            if let Some(target) = target {
                ctx.store
                    .desk(&target.key, target.monitor.size_points(), |d, _, _, _| {
                        d.cancel_drag(since_start());
                    });
            }
            ctx.hide(hwnd);
            Some(LRESULT(0))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use effects_core::screens::Display;
    use effects_core::tree::Tree;
    use effects_core::{Rect, SnowmanStyle};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetLayeredWindowAttributes, GetWindowLongW,
        GetWindowRect, IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS, SendMessageW,
        WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };

    use super::*;
    use crate::geometry::PixelRect;

    fn sample_monitor() -> Monitor {
        Monitor {
            handle: 1,
            frame: PixelRect::new(0, 0, 1920, 1080),
            work_area: PixelRect::new(0, 0, 1920, 1040),
            scale: 1.0,
            dpi_confirmed: true,
            primary: true,
            display: Display {
                vendor: 0,
                model: 0,
                serial: 0,
                unit: 0,
                id: 1,
            },
        }
    }

    #[test]
    fn system_idle_duration_returns_some() {
        assert!(system_idle_duration().is_some());
    }

    #[test]
    fn hit_window_styles_hover_stopped_and_drop() {
        let store = DesktopStore::open(None, false, None, 0, || {});
        let mut window = HitWindow::new(
            Arc::clone(&store),
            &effects_core::Settings::default().cat_label(),
            Box::new(|| {}),
            Box::new(|_| {}),
        )
        .expect("create hit window");
        let hwnd = window.hwnd();

        assert!(unsafe { IsWindow(Some(hwnd)) }.as_bool());
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert!(!window.is_pressed());

        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(ex_style & WS_EX_LAYERED.0, 0);
        assert_ne!(ex_style & WS_EX_NOACTIVATE.0, 0);
        assert_ne!(ex_style & WS_EX_TOOLWINDOW.0, 0);
        assert_eq!(ex_style & WS_EX_TRANSPARENT.0, 0);

        let mut alpha = 0u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }
            .expect("GetLayeredWindowAttributes");
        assert_eq!(alpha, 1);
        assert_eq!(flags, LWA_ALPHA);

        assert_eq!(
            unsafe { SendMessageW(hwnd, WM_NCHITTEST, None, None) },
            LRESULT(HTCLIENT as isize)
        );
        assert_eq!(
            unsafe { SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None) },
            LRESULT(MA_NOACTIVATE as isize)
        );
        assert_eq!(
            unsafe { SendMessageW(hwnd, WM_ERASEBKGND, None, None) },
            LRESULT(1)
        );

        let monitor = sample_monitor();
        let key: Arc<str> = Arc::from("primary");
        let area_rect = Rect::new(100.0, 200.0, 48.0, 64.0);
        let expected = hit_area_to_pixel_rect(&monitor, area_rect).expect("valid pixel rect");

        // Stale hover for the opposite layer must not show the window.
        let area = |layer| {
            Some((
                HitArea {
                    rect: area_rect,
                    kind: HitKind::Object {
                        front: layer == ObjectLayer::Front,
                    },
                },
                layer,
            ))
        };
        let stale = if store.layer() == ObjectLayer::Front {
            ObjectLayer::Behind
        } else {
            ObjectLayer::Front
        };
        window.hover(Arc::clone(&key), monitor, area(stale));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        // Matching hover positions and shows the window without activating it.
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert_ne!(unsafe { GetForegroundWindow() }, hwnd);
        assert_ne!(unsafe { GetActiveWindow() }, hwnd);

        let mut actual = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut actual) }.expect("GetWindowRect");
        assert_eq!(actual.left, expected.left);
        assert_eq!(actual.top, expected.top);
        assert_eq!(actual.right, expected.right);
        assert_eq!(actual.bottom, expected.bottom);

        // Front layer promotes to topmost; switching back to Behind demotes out of topmost.
        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Front,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        let front_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(front_ex_style & WS_EX_TOPMOST.0, 0);

        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Behind,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        let behind_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(behind_ex_style & WS_EX_TOPMOST.0, 0);

        // Stopping an unrelated screen leaves the active target visible; stopping the target hides it.
        window.stopped("other");
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
        window.stopped(&key);
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        // Dropping destroys the HWND cleanly.
        drop(window);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn a_move_without_the_button_ends_a_drag_whose_release_was_lost() {
        let store = DesktopStore::open(None, false, None, 0, || {});
        let tree = Tree {
            enabled: true,
            ..Tree::default()
        };
        store.set_objects(tree, 100, ObjectLayer::Behind, SnowmanStyle::default());
        let mut window = HitWindow::new(
            Arc::clone(&store),
            &effects_core::Settings::default().cat_label(),
            Box::new(|| {}),
            Box::new(|_| {}),
        )
        .expect("create hit window");
        let hwnd = window.hwnd();
        let monitor = sample_monitor();
        let key: Arc<str> = Arc::from("primary");
        let base = || {
            store
                .desk(&key, monitor.size_points(), |d, _, _, _| d.tree_base())
                .expect("a tree")
        };
        store.desk(&key, monitor.size_points(), |d, _, _, _| {
            d.step_on_desktop(1.0, None, &[]);
        });
        let send = |msg, buttons, aside: i16| {
            let at = LPARAM((5 << 16) | (5 + aside) as isize);
            unsafe { SendMessageW(hwnd, msg, Some(WPARAM(buttons)), Some(at)) };
        };
        let left = MK_LBUTTON.0 as usize;
        let mut pick_up = || {
            let [x, floor] = base();
            let trunk = HitArea {
                rect: Rect::new(x - 5.0, floor - 15.0, 10.0, 10.0),
                kind: HitKind::Object { front: false },
            };
            window.hover(
                Arc::clone(&key),
                monitor,
                Some((trunk, ObjectLayer::Behind)),
            );
            send(WM_LBUTTONDOWN, left, 0);
            assert!(window.is_pressed() && store.holding());
            [x, floor]
        };

        let [x, floor] = pick_up();
        send(WM_MOUSEMOVE, left, 200);
        assert!(store.holding());
        send(WM_MOUSEMOVE, 0, 700);
        assert!(!store.holding());
        assert_eq!(base(), [x + 200.0, floor]);

        pick_up();
        send(WM_LBUTTONUP, 0, 0);
        assert!(!store.holding() && !window.is_pressed());
    }

    #[test]
    fn hit_window_cat_topmost_follows_object_layer() {
        let store = DesktopStore::open(None, false, None, 0, || {});
        let mut window = HitWindow::new(
            Arc::clone(&store),
            &effects_core::Settings::default().cat_label(),
            Box::new(|| {}),
            Box::new(|_| {}),
        )
        .expect("create hit window");
        let hwnd = window.hwnd();
        let monitor = sample_monitor();
        let key: Arc<str> = Arc::from("primary");
        let area = |layer| {
            Some((
                HitArea {
                    rect: Rect::new(100.0, 200.0, 48.0, 64.0),
                    kind: HitKind::Cat,
                },
                layer,
            ))
        };

        // Front layer promotes the cat hit window to WS_EX_TOPMOST without activating it.
        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Front,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(ObjectLayer::Behind));
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert_ne!(unsafe { GetForegroundWindow() }, hwnd);
        assert_ne!(unsafe { GetActiveWindow() }, hwnd);
        let front_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(front_ex_style & WS_EX_TOPMOST.0, 0);

        let title = || {
            let mut buf = [0u16; 128];
            let n =
                unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(hwnd, &mut buf) };
            String::from_utf16_lossy(&buf[..n as usize])
        };
        assert_eq!(title(), effects_core::Settings::default().cat_label());
        window.set_cat_label("Patik 🐾, cat");
        assert_eq!(title(), "Patik 🐾, cat");

        // Switching to Behind demotes the cat hit window back out of topmost (HWND_BOTTOM).
        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Behind,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
        let behind_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(behind_ex_style & WS_EX_TOPMOST.0, 0);

        // Moving keeps the cat hit window non-topmost; switching back to Front promotes it again.
        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Moving,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        let moving_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(moving_ex_style & WS_EX_TOPMOST.0, 0);

        store.set_objects(
            Tree::default(),
            100,
            ObjectLayer::Front,
            SnowmanStyle::default(),
        );
        window.hover(Arc::clone(&key), monitor, area(store.layer()));
        let re_front_ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(re_front_ex_style & WS_EX_TOPMOST.0, 0);

        drop(window);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn remove_prompt_text_formats_single_and_all_displays() {
        let counts = Snowballs {
            loose: 2,
            snowmen: 1,
        };
        assert_eq!(
            remove_prompt_text(counts, false),
            "Remove 2 snowballs and 1 snowman from this display?"
        );
        assert_eq!(
            remove_prompt_text(counts, true),
            "Remove 2 snowballs and 1 snowman across all displays?"
        );
        assert_eq!(
            remove_prompt_text(
                Snowballs {
                    loose: 1,
                    snowmen: 0,
                },
                true
            ),
            "Remove 1 snowball across all displays?"
        );
        assert_eq!(
            remove_prompt_text(
                Snowballs {
                    loose: 0,
                    snowmen: 2,
                },
                true
            ),
            "Remove 2 snowmen across all displays?"
        );
    }
}
