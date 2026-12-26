//! Hidden top-level Win32 window receiving power, session, accessibility and display broadcasts.

use std::cell::{Cell, RefCell};
use std::io;
use std::mem::size_of;
use std::ptr::addr_of;
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    GetSystemPowerStatus, HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    SYSTEM_POWER_STATUS, UnregisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
};
use windows::Win32::UI::Shell::{
    QUNS_ACCEPTS_NOTIFICATIONS, QUNS_APP, QUNS_BUSY, QUNS_NOT_PRESENT, QUNS_PRESENTATION_MODE,
    QUNS_QUIET_TIME, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, KillTimer, PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, PostQuitMessage,
    RegisterClassExW, SPI_GETCLIENTAREAANIMATION, SPI_SETLOGICALDPIOVERRIDE, SPI_SETWORKAREA,
    SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer,
    SetWindowLongPtrW, SystemParametersInfoW, USER_TIMER_MINIMUM, WM_CLOSE, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_NCDESTROY, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WNDPROC, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    WTS_CONSOLE_CONNECT, WTS_CONSOLE_DISCONNECT, WTS_REMOTE_CONNECT, WTS_REMOTE_DISCONNECT,
    WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{BOOL, GUID, PCWSTR, w};

use super::{
    Change, NOTIFICATION_POLL_INTERVAL, NotificationState, PowerSetting, StateTracker, SystemState,
};
use crate::instance::win32_to_io;

const CLASS_NAME: PCWSTR = w!("MistleSystemSignals");
const NOTIFICATION_TIMER_ID: usize = 1;
const NOTIFICATION_FOLLOWUP_TIMER_ID: usize = 2;
/// Short one-shot follow-up delay after a foreground switch so transitions into `QUNS_BUSY`
/// (e.g. Alt-Tabbing to a full-screen window) are caught without waiting a full second.
const NOTIFICATION_FOLLOWUP_DELAY_MS: u32 = 200;
/// Windows 11 24H2+ Energy Saver status GUID (not yet in `windows` 0.62.2).
const GUID_ENERGY_SAVER_STATUS: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);

/// Registers `class_name` and creates a hidden top-level broadcast window (never shown; not
/// `HWND_MESSAGE` because message-only windows miss system broadcasts like `WM_SETTINGCHANGE`).
pub(crate) fn create_hidden_window(class_name: PCWSTR, proc: WNDPROC) -> io::Result<HWND> {
    let hinstance = HINSTANCE::from(unsafe { GetModuleHandleW(None) }.map_err(win32_to_io)?);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: proc,
        hInstance: hinstance,
        lpszClassName: class_name,
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_CLASS_ALREADY_EXISTS {
            return Err(io::Error::from_raw_os_error(err.0 as i32));
        }
    }
    unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("Mistle"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(win32_to_io)
}

/// A close request can reach any of our windows. Closing only that one would leave Mistle running
/// without its snow, so each of them ends the message loop instead.
pub(crate) fn close_requested() -> LRESULT {
    unsafe { PostQuitMessage(0) };
    LRESULT(0)
}

/// Dispatches messages for a hidden window whose `GWLP_USERDATA` owns one `Rc<T>` count.
pub(crate) unsafe fn dispatch_window<T>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    handle: fn(&T, u32, WPARAM, LPARAM) -> Option<LRESULT>,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if msg == WM_CLOSE {
        return close_requested();
    }
    if msg == WM_NCDESTROY {
        if ptr != 0 {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            drop(unsafe { Rc::from_raw(ptr as *const T) });
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if ptr != 0 {
        // Clone a local `Rc` so `T` stays alive if a callback destroys the owning handle.
        let state = unsafe {
            Rc::increment_strong_count(ptr as *const T);
            Rc::from_raw(ptr as *const T)
        };
        if let Some(res) = handle(&state, msg, wparam, lparam) {
            return res;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub(crate) fn setting_section(lparam: LPARAM) -> Option<String> {
    (lparam.0 != 0).then(|| {
        let raw = PCWSTR(lparam.0 as *const u16);
        String::from_utf16_lossy(unsafe { raw.as_wide() })
    })
}

pub(crate) fn is_screens_setting_change(wparam: WPARAM, section: Option<&str>) -> bool {
    matches!(
        SYSTEM_PARAMETERS_INFO_ACTION(wparam.0 as u32),
        SPI_SETWORKAREA | SPI_SETLOGICALDPIOVERRIDE
    ) || section.is_some_and(|s| s.eq_ignore_ascii_case("WindowMetrics"))
}

struct WindowState {
    hwnd: HWND,
    tracker: RefCell<StateTracker>,
    on_change: Rc<dyn Fn(Change)>,
    /// Suppressed during `Watcher::new` so synchronous initial notifications do not fire early.
    notifying: Cell<bool>,
}

impl WindowState {
    fn emit(&self, change: Change) {
        if self.notifying.get() {
            (self.on_change)(change);
        }
    }

    fn update(&self, f: impl FnOnce(&mut StateTracker) -> bool) {
        let next = {
            let mut tracker = self.tracker.borrow_mut();
            f(&mut tracker).then(|| tracker.state())
        };
        if let Some(state) = next {
            self.emit(Change::State(state));
        }
    }

    fn refresh_power_status(&self) {
        if let Some((ac, saver)) = query_power_status() {
            self.update(|t| t.apply_system_power_status(ac, saver));
        }
    }

    fn poll_notification(&self, foreground_changed: bool) {
        let now = Instant::now();
        if !self
            .tracker
            .borrow()
            .should_poll_notification(now, foreground_changed)
        {
            return;
        }
        let next = query_notification_state();
        self.update(|t| {
            t.mark_notification_polled(now);
            next.is_some_and(|n| t.set(|s| s.notification = n))
        });
    }
}

/// UI-thread signal watcher backed by a hidden top-level window so system broadcasts reach it.
pub struct Watcher {
    hwnd: HWND,
    inner: Rc<WindowState>,
    power_handles: Vec<HPOWERNOTIFY>,
    wts_registered: bool,
    /// Whether the shell is asked for the notification state once a second.
    asking: Cell<bool>,
}

fn initial_tracker() -> StateTracker {
    let mut tracker = StateTracker::default();
    if let Some((ac, saver)) = query_power_status() {
        tracker.apply_system_power_status(ac, saver);
    }
    if let Some(next) = query_notification_state() {
        tracker.set(|s| s.notification = next);
        tracker.mark_notification_polled(Instant::now());
    }
    if let Some(animations) = query_client_area_animation() {
        tracker.set(|s| s.reduce_motion = !animations);
    }
    tracker
}

/// One-shot snapshot of power, notification state and Reduce Motion, without a window.
pub fn read_current_state() -> SystemState {
    initial_tracker().state()
}

impl Watcher {
    pub fn new(on_change: impl Fn(Change) + 'static) -> io::Result<Self> {
        let initial = initial_tracker();
        let hwnd = create_hidden_window(CLASS_NAME, Some(wnd_proc))?;
        let inner = Rc::new(WindowState {
            hwnd,
            tracker: RefCell::new(initial),
            on_change: Rc::new(on_change),
            notifying: Cell::new(false),
        });
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(inner.clone()) as isize) };

        let mut power_handles = Vec::with_capacity(4);
        for (guid, optional) in [
            (GUID_ACDC_POWER_SOURCE, false),
            (GUID_POWER_SAVING_STATUS, false),
            (GUID_ENERGY_SAVER_STATUS, true),
            (GUID_CONSOLE_DISPLAY_STATE, false),
        ] {
            match unsafe {
                RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE)
            } {
                Ok(handle) => power_handles.push(handle),
                Err(e) if !optional => {
                    eprintln!("RegisterPowerSettingNotification({guid:?}) failed: {e}");
                }
                Err(_) => {}
            }
        }

        let wts_registered =
            unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }
                .inspect_err(|e| eprintln!("WTSRegisterSessionNotification failed: {e}"))
                .is_ok();
        inner.notifying.set(true);
        let watcher = Self {
            hwnd,
            inner,
            power_handles,
            wts_registered,
            asking: Cell::new(false),
        };
        watcher.ask_shell(true);
        Ok(watcher)
    }

    pub fn state(&self) -> SystemState {
        self.inner.tracker.borrow().state()
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Starts or stops the poll of `SHQueryUserNotificationState` once a second. The last answer is
    /// old when it starts again, so the first question comes at once.
    pub fn ask_shell(&self, on: bool) {
        if self.asking.replace(on) == on {
            return;
        }
        let window = Some(self.hwnd);
        if !on {
            let _ = unsafe { KillTimer(window, NOTIFICATION_TIMER_ID) };
            return;
        }
        let second = NOTIFICATION_POLL_INTERVAL.as_millis() as u32;
        if unsafe { SetTimer(window, NOTIFICATION_TIMER_ID, second, None) } == 0 {
            eprintln!("SetTimer for notification state polling failed");
        }
        unsafe {
            SetTimer(
                window,
                NOTIFICATION_FOLLOWUP_TIMER_ID,
                USER_TIMER_MINIMUM,
                None,
            )
        };
    }

    /// Polls `SHQueryUserNotificationState` immediately after a foreground-window change, and
    /// schedules a single short follow-up poll unless already in an authoritative exclusive D3D
    /// full-screen or presentation state so transient `QUNS_BUSY` states settle promptly.
    pub fn on_foreground_changed(&self) {
        self.inner.poll_notification(true);
        let notification = self.state().notification;
        if notification.is_d3d_fullscreen() || notification.is_presentation() {
            let _ = unsafe { KillTimer(Some(self.hwnd), NOTIFICATION_FOLLOWUP_TIMER_ID) };
        } else {
            let _ = unsafe {
                SetTimer(
                    Some(self.hwnd),
                    NOTIFICATION_FOLLOWUP_TIMER_ID,
                    NOTIFICATION_FOLLOWUP_DELAY_MS,
                    None,
                )
            };
        }
    }

    /// Queries `SHQueryUserNotificationState` immediately without waiting for the 1 s throttle and
    /// schedules a single short follow-up poll so transient shell/MSIX launch states settle.
    pub fn poll_notification_and_schedule_followup(&self) {
        self.inner.poll_notification(true);
        let _ = unsafe {
            SetTimer(
                Some(self.hwnd),
                NOTIFICATION_FOLLOWUP_TIMER_ID,
                NOTIFICATION_FOLLOWUP_DELAY_MS,
                None,
            )
        };
    }

    /// Queries `SHQueryUserNotificationState` immediately without waiting for the 1 s throttle.
    pub fn poll_notification_now(&self) {
        self.inner.poll_notification(true);
    }

    pub fn poll_notification_if_due(&self) {
        self.inner.poll_notification(false);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.inner.notifying.set(false);
        let _ = unsafe { KillTimer(Some(self.hwnd), NOTIFICATION_FOLLOWUP_TIMER_ID) };
        self.ask_shell(false);
        if self.wts_registered
            && let Err(e) = unsafe { WTSUnRegisterSessionNotification(self.hwnd) }
        {
            eprintln!("WTSUnRegisterSessionNotification failed: {e}");
        }
        for handle in self.power_handles.drain(..) {
            if let Err(e) = unsafe { UnregisterPowerSettingNotification(handle) } {
                eprintln!("UnregisterPowerSettingNotification failed: {e}");
            }
        }
        if let Err(e) = unsafe { DestroyWindow(self.hwnd) } {
            eprintln!("DestroyWindow on signal window failed: {e}");
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { dispatch_window(hwnd, msg, wparam, lparam, handle_message) }
}

fn handle_message(
    state: &WindowState,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    match msg {
        WM_POWERBROADCAST => {
            handle_power_broadcast(state, wparam.0 as u32, lparam);
            // MSDN: return `TRUE` after handling `WM_POWERBROADCAST`.
            Some(LRESULT(1))
        }
        WM_WTSSESSION_CHANGE => {
            match wparam.0 as u32 {
                WTS_SESSION_LOCK => state.update(|t| t.set(|s| s.session_locked = true)),
                WTS_SESSION_UNLOCK => state.update(|t| t.set(|s| s.session_locked = false)),
                WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                    state.update(|t| t.set(|s| s.session_active = true))
                }
                WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                    state.update(|t| t.set(|s| s.session_active = false))
                }
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == NOTIFICATION_TIMER_ID => {
            state.poll_notification(false);
            Some(LRESULT(0))
        }
        WM_TIMER if wparam.0 == NOTIFICATION_FOLLOWUP_TIMER_ID => {
            let _ = unsafe { KillTimer(Some(state.hwnd), NOTIFICATION_FOLLOWUP_TIMER_ID) };
            state.poll_notification(true);
            Some(LRESULT(0))
        }
        WM_SETTINGCHANGE => {
            if let Some(animations) = query_client_area_animation() {
                state.update(|t| t.set(|s| s.reduce_motion = !animations));
            }
            let section = setting_section(lparam);
            if is_screens_setting_change(wparam, section.as_deref()) {
                state.emit(Change::ScreensChanged);
            }
            None
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            state.emit(Change::ScreensChanged);
            Some(LRESULT(0))
        }
        _ => None,
    }
}

fn handle_power_broadcast(state: &WindowState, event: u32, lparam: LPARAM) {
    match event {
        PBT_POWERSETTINGCHANGE => {
            let ptr = lparam.0 as *const POWERBROADCAST_SETTING;
            if ptr.is_null() {
                return;
            }
            // Read unaligned via raw pointers: `lparam` alignment is not guaranteed and `Data` is
            // a trailing flexible array member (`[u8; 1]`).
            let guid = unsafe { addr_of!((*ptr).PowerSetting).read_unaligned() };
            let setting = match guid {
                GUID_ACDC_POWER_SOURCE => PowerSetting::AcDcPowerSource,
                GUID_POWER_SAVING_STATUS => PowerSetting::PowerSavingStatus,
                GUID_ENERGY_SAVER_STATUS => PowerSetting::EnergySaverStatus,
                GUID_CONSOLE_DISPLAY_STATE => PowerSetting::ConsoleDisplayState,
                _ => return,
            };
            let data_len = unsafe { addr_of!((*ptr).DataLength).read_unaligned() } as usize;
            if data_len < size_of::<u32>() {
                return;
            }
            let data_ptr = unsafe { addr_of!((*ptr).Data).cast::<u8>() };
            let mut payload = [0u8; size_of::<u32>()];
            // Copy only the `u32` payload we consume; never form a slice from an unbounded length.
            unsafe {
                std::ptr::copy_nonoverlapping(data_ptr, payload.as_mut_ptr(), payload.len());
            }
            state.update(|t| t.apply_power_setting(setting, &payload));
        }
        PBT_APMSUSPEND => state.update(|t| t.set(|s| s.system_sleeping = true)),
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
            state.update(|t| t.set(|s| s.system_sleeping = false));
            state.refresh_power_status();
        }
        PBT_APMPOWERSTATUSCHANGE => state.refresh_power_status(),
        _ => {}
    }
}

fn query_power_status() -> Option<(u8, u8)> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }
        .inspect_err(|e| eprintln!("GetSystemPowerStatus failed: {e}"))
        .ok()
        .map(|()| (status.ACLineStatus, status.SystemStatusFlag))
}

fn query_notification_state() -> Option<NotificationState> {
    let raw = unsafe { SHQueryUserNotificationState() }
        .inspect_err(|e| eprintln!("SHQueryUserNotificationState failed: {e}"))
        .ok()?;
    match raw {
        QUNS_NOT_PRESENT => Some(NotificationState::NotPresent),
        QUNS_BUSY => Some(NotificationState::Busy),
        QUNS_RUNNING_D3D_FULL_SCREEN => Some(NotificationState::RunningD3dFullScreen),
        QUNS_PRESENTATION_MODE => Some(NotificationState::PresentationMode),
        QUNS_ACCEPTS_NOTIFICATIONS => Some(NotificationState::AcceptsNotifications),
        QUNS_QUIET_TIME => Some(NotificationState::QuietTime),
        QUNS_APP => Some(NotificationState::App),
        _ => None,
    }
}

fn query_client_area_animation() -> Option<bool> {
    let mut enabled = BOOL::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .inspect_err(|e| eprintln!("SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION) failed: {e}"))
    .ok()
    .map(|()| enabled.as_bool())
}

#[cfg(test)]
mod tests {
    use effects_core::power::Thermal;

    use super::*;

    #[test]
    fn watcher_creates_hidden_window_reads_initial_state_and_drops_cleanly() {
        let watcher = Watcher::new(|_| {}).expect("create signal watcher");
        assert!(!watcher.hwnd().is_invalid());
        assert_eq!(watcher.state().power.thermal, Thermal::Nominal);
        watcher.on_foreground_changed();
        watcher.poll_notification_and_schedule_followup();
        watcher.poll_notification_now();
        watcher.poll_notification_if_due();
        for on in [false, false, true, true] {
            watcher.ask_shell(on);
        }
    }
}
