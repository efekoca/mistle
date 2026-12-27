//! Win32 UI-thread orchestration: control window, signal/window coordination, screen rebuilds,
//! device-loss recovery, tray, wallpaper lifecycle, launch at login and shutdown.

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::thread::LocalKey;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use effects_core::effects_break::Clock;
use effects_core::hesper_schedule::{self, Activity, Calendar};
use effects_core::ipc::server::{Client, Event as ServerEvent, MAX_QUEUED, Server};
use effects_core::ipc::{Command, Message, Snowballs, State};
use effects_core::panel::{Action, Event, Panel, State as PanelState, Status};
use effects_core::retry::RetryBackoff;
use effects_core::{Rect, Settings};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME, GetLastError, HANDLE, HWND,
    INVALID_HANDLE_VALUE, LPARAM, LRESULT, NO_ERROR, POINT, RECT, SYSTEMTIME, SetLastError, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::SystemInformation::{GetTickCount64, OSVERSIONINFOW};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::System::Time::{
    DYNAMIC_TIME_ZONE_INFORMATION, FileTimeToSystemTime, GetDynamicTimeZoneInformation,
    SystemTimeToTzSpecificLocalTime, SystemTimeToTzSpecificLocalTimeEx, TIME_ZONE_ID_INVALID,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_SWITCHEND, GWL_EXSTYLE,
    GWL_STYLE, GetClassNameW, GetCursorPos, GetForegroundWindow, GetLayeredWindowAttributes,
    GetMessageW, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, KillTimer, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG, OBJID_WINDOW,
    PostQuitMessage, RegisterWindowMessageW, ReplyMessage, SPI_SETDESKWALLPAPER, SetTimer,
    TranslateMessage, USER_TIMER_MAXIMUM, USER_TIMER_MINIMUM, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CLOSE, WM_ENDSESSION, WM_HOTKEY, WM_QUERYENDSESSION,
    WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WS_CAPTION, WS_EX_LAYERED, WS_MAXIMIZE,
};
use windows::core::{PCWSTR, PWSTR, s, w};

use super::render::{
    NewMonitor, RenderCommand, RenderEvent, RenderThread, SnowballCommand, Surprise, UiWindow,
};
use super::{
    DeferredUiEvents, ExitKind, ForegroundReading, ForegroundTracker, ForegroundUpdate, GameCache,
    LayoutAction, LocalTime, LoginOutcome, LoginSlot, LoginState, MonitorSpec, MotionCoverPause,
    MotionInputs, PauseDecision, PauseEventTracker, PauseInputs, ProcessEntry, ReportSession,
    SettingsStore, SnowConfig, StateInputs, StateUpdates, USER_TIMER_MAX, USER_TIMER_MIN,
    WALLPAPER_OPENING, WALLPAPER_RETRY_MS, advance_wallpaper_with, after_wallpaper_sync,
    align_wallpaper_ownership, apply_wallpaper_command_with, build_motion_state, build_panel_model,
    clamp_timer_ms, classify_foreground_game, copy_wallpaper_fields, covered_motion_monitors,
    effective_taskbars, evaluate_pause, fading, format_power_setup, format_screen_setup,
    format_snow_setup, is_framed_maximised, is_wallpaper_setting_change, merge_wallpaper_ownership,
    on_desktop, pair_wallpaper_ownership, plan_break_timer, plan_console_attach,
    plan_layout_change, plan_monitor_specs, recipe_scene_command, recovery_delay_ms,
    recovery_pause_decision, refusal_notice, resolve_home_exe_current, resolve_tray_make_screen,
    resolve_wallpaper_timer, restore_wallpaper_on_exit_with, sync_tracking_counters,
    sync_wallpaper_with, system_time_to_unix_ms, system_transition_rechecks_break, take_tray_sync,
    taskbar_wait, unix_ms_to_filetime_ticks, update_resolved_monitors, wallpaper_open_delay_ms,
    window_corner_radius,
};
use crate::ambient;
use crate::displays::ResolvedMonitors;
use crate::geometry::{DisplayLayout, WindowCandidate, is_candidate_ignored};
use crate::gpu::{Driver, DriverPreference, Gpu, recovery_driver_preference};
use crate::ipc::{self, IpcEvent, WinCommand};
use crate::objects::{self, DesktopStore, HitWindow, SnowballScope};
use crate::overlay::{Fade, OverlayWindow};
use crate::system::{Change, SystemState, Watcher, create_hidden_window, setting_section};
use crate::tracking::{self, SharedSnapshot, Tracker, handle_to_u32};
use crate::tray::Tray;
use crate::wallpaper::{self, ComApartment, Library, MonitorTarget, WallpaperTime, WinManager};
use crate::{Options, crash, displays, hide, instance, login, overlay, stats};

const _: () = {
    assert!(USER_TIMER_MINIMUM == USER_TIMER_MIN);
    assert!(USER_TIMER_MAXIMUM == USER_TIMER_MAX);
    assert!(WS_CAPTION.0 == super::WS_CAPTION);
    assert!(WS_EX_LAYERED.0 == crate::geometry::WS_EX_LAYERED);
    assert!(WS_MAXIMIZE.0 == crate::geometry::WS_MAXIMIZE);
    assert!(SPI_SETDESKWALLPAPER.0 as usize == super::SPI_SETDESKWALLPAPER_ACTION);
};

const CONTROL_CLASS_NAME: PCWSTR = w!("MistleAppControl");

const WM_APP_TRACKING_UPDATE: u32 = WM_APP + 1;
const WM_APP_DEVICE_LOST: u32 = WM_APP + 2;
const WM_APP_LOGIN_RESULT: u32 = WM_APP + 4;
const WM_APP_IPC: u32 = WM_APP + 5;
const WM_APP_WALLPAPER_CHECK: u32 = WM_APP + 6;
const WM_APP_TIME_CHANGE: u32 = WM_APP + 7;
const WM_APP_EXPLORER_RESTARTED: u32 = WM_APP + 8;
const WM_APP_RENDER_EVENT: u32 = WM_APP + 9;
const WM_APP_OBJECTS_CHANGED: u32 = WM_APP + 10;

const TIMER_SCREENS_REBUILD: usize = 1;
const TIMER_DEVICE_RECOVERY: usize = 2;
const TIMER_FULLSCREEN_POLL: usize = 3;
const TIMER_BREAK_EXPIRY: usize = 4;
const TIMER_WALLPAPER_CHANGE: usize = 5;
const TIMER_HESPER_POLL: usize = 6;
const TIMER_MOTION_COVER_PAUSE: usize = 7;
const TIMER_HIDE_FOLLOW: usize = 8;
const TIMER_HOME: usize = 9;
const TIMER_WALLPAPER_CHECK: usize = 10;
const TIMER_FADE_LOOK: usize = 11;

const SCREENS_REBUILD_DEBOUNCE_MS: u32 = 100;
/// The taskbar is back in its place well before this after it was told to stay.
const TASKBAR_RETURN: Duration = Duration::from_secs(1);
const FULLSCREEN_POLL_INTERVAL_MS: u32 = 250;
const FADE_LOOK_INTERVAL_MS: u32 = 50;
const HESPER_POLL_INTERVAL_MS: u32 = 1_000;
const HESPER_RETURN_INTERVAL_MS: u32 = 150;
const DEFERRED_DRAIN_LIMIT: usize = 16;

const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
const STD_ERROR_HANDLE: u32 = (-12i32) as u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
    fn GetStdHandle(n_std_handle: u32) -> HANDLE;
    fn SetStdHandle(n_std_handle: u32, h_handle: HANDLE) -> i32;
}

static DPI_INIT: Once = Once::new();
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    // Separate cells let synchronous Watcher/Tray callbacks re-enter `APP` without double-borrowing.
    static WATCHER: RefCell<Option<Watcher>> = const { RefCell::new(None) };
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    static TRACKING_PENDING: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static FOREGROUND_HOOK: RefCell<Option<EventHook>> = const { RefCell::new(None) };
    static TASKBAR_HOOK: RefCell<Option<EventHook>> = const { RefCell::new(None) };
    static DEFERRED: Cell<DeferredUiEvents> = const { Cell::new(DeferredUiEvents::new()) };
    static DRAINING_DEFERRED: Cell<bool> = const { Cell::new(false) };
}

fn with_tls<T, R>(
    key: &'static LocalKey<RefCell<Option<T>>>,
    f: impl FnOnce(&T) -> R,
) -> Option<R> {
    key.with(|cell| cell.try_borrow().ok()?.as_ref().map(f))
}

fn clear_tls<T>(key: &'static LocalKey<RefCell<Option<T>>>) {
    key.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            slot.take();
        }
    });
}

type EventProc = unsafe extern "system" fn(HWINEVENTHOOK, u32, HWND, i32, i32, u32, u32);

struct EventHook(Vec<HWINEVENTHOOK>);

impl EventHook {
    fn foreground() -> Option<Self> {
        let events = [
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_SWITCHEND,
            EVENT_SYSTEM_MINIMIZEEND,
        ];
        Self::install(&events, foreground_event_proc, 0, 0)
    }

    /// Follows the taskbar itself. Windows only reports a new work area once it has slid away.
    fn taskbar() -> Option<Self> {
        let mut process = 0;
        let thread =
            unsafe { GetWindowThreadProcessId(displays::taskbar(), Some(&raw mut process)) };
        let events = [EVENT_OBJECT_LOCATIONCHANGE];
        (thread != 0)
            .then(|| Self::install(&events, taskbar_event_proc, process, thread))
            .flatten()
    }

    fn install(events: &[u32], proc: EventProc, process: u32, thread: u32) -> Option<Self> {
        let mut hooks = Vec::with_capacity(events.len());
        for &event in events {
            let hook = unsafe {
                SetWinEventHook(
                    event,
                    event,
                    None,
                    Some(proc),
                    process,
                    thread,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if hook.0.is_null() {
                eprintln!("SetWinEventHook({event:#x}) failed");
            } else {
                hooks.push(hook);
            }
        }
        (!hooks.is_empty()).then_some(Self(hooks))
    }
}

impl Drop for EventHook {
    fn drop(&mut self) {
        for hook in self.0.drain(..) {
            if !hook.0.is_null() && !unsafe { UnhookWinEvent(hook) }.as_bool() {
                eprintln!("UnhookWinEvent({:?}) failed", hook.0);
            }
        }
    }
}

unsafe extern "system" fn foreground_event_proc(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    let restored = (event == EVENT_SYSTEM_MINIMIZEEND).then_some(hwnd);
    if restored.is_none() {
        refresh_foreground(event == EVENT_SYSTEM_SWITCHEND);
    }
    if hide::follow(TIMER_HIDE_FOLLOW, true, restored) {
        show_else();
    }
}

unsafe extern "system" fn taskbar_event_proc(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || hwnd != displays::taskbar() {
        return;
    }
    let hides = displays::taskbar_hides();
    match try_with_app(|app| app.layout.taskbars.iter().any(|t| t.auto_hide != hides)) {
        BorrowApp::Ran(true) => rebuild_screens(),
        BorrowApp::Ran(false) | BorrowApp::Absent => {}
        BorrowApp::Busy => defer(|d| d.rebuild_screens = true),
    }
}

struct AppWindow(HWND);

impl Drop for AppWindow {
    fn drop(&mut self) {
        if !self.0.is_invalid()
            && let Err(err) = unsafe { DestroyWindow(self.0) }
        {
            eprintln!("DestroyWindow on control window failed: {err}");
        }
    }
}

// One wake covers the whole inbox. The main loop may drain it before dispatching that wake.
static IPC_PENDING: AtomicBool = AtomicBool::new(false);

struct Home {
    listener: ipc::Listener,
    events: mpsc::Receiver<IpcEvent>,
    window: Arc<Mutex<Option<UiWindow>>>,
}

impl Home {
    fn listen(ui: UiWindow, initial_time: WallpaperTime) -> Option<Self> {
        let (sender, events) = mpsc::sync_channel(MAX_QUEUED);
        let window = Arc::new(Mutex::new(Some(ui)));
        let target = Arc::clone(&window);
        let listener = ipc::listen_ext(initial_time, move |_, event| {
            // A reader waiting for space must leave the window lock free for shutdown.
            if sender.send(event).is_err() {
                return;
            }
            let window = target.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(ui) = *window
                && !IPC_PENDING.swap(true, AcqRel)
                && !ui.try_post(WM_APP_IPC, 0)
            {
                IPC_PENDING.store(false, Release);
            }
        })
        .inspect_err(|err| eprintln!("Could not listen for Home: {err}"))
        .ok()?;
        Some(Self {
            listener,
            events,
            window,
        })
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Listener shutdown joins the accept thread, but a reader can still be posting.
        self.window.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

struct App {
    control_hwnd: HWND,
    own_pid: u32,
    store: SettingsStore,
    system: SystemState,
    layout: DisplayLayout,
    /// The layout from before Hide Everything Else, while it is on.
    layout_shown: Option<DisplayLayout>,
    /// Until when the taskbar may be on its way back to where `layout` already has it.
    taskbar_due: Option<Instant>,
    resolved_monitors: ResolvedMonitors,
    friendly_names: Vec<String>,
    monitor_rects: Vec<Rect>,
    monitor_keys: Vec<String>,
    overlays: Vec<OverlayWindow>,
    active_gates: Vec<Arc<AtomicBool>>,
    /// Replaced UI windows kept alive until the render thread finishes dropping their `Surface`s.
    retiring_overlays: Vec<(usize, Vec<OverlayWindow>)>,
    generation: usize,
    gpu_driver: Driver,
    recovering: bool,
    desktop: Arc<DesktopStore>,
    hit: Option<HitWindow>,
    render: RenderThread,
    render_events: mpsc::Receiver<RenderEvent>,
    current_event: Event,
    covered_visit: bool,
    hesper_poll_ms: Option<u32>,
    tracker: Tracker,
    tracking_base: (u64, u64),
    tracking_active: bool,
    fullscreen_poll_active: bool,
    panel_state: PanelState,
    pause_events: PauseEventTracker,
    last_sent_active: Option<(Vec<bool>, Vec<bool>)>,
    fades_until: Instant,
    tray_synced: Option<(Status, bool, Option<u64>)>,
    recovery_attempts: u32,
    gpu_recovery_attempts: u32,
    foreground: ForegroundTracker,
    game_cache: GameCache,
    wallpaper: Option<WinManager>,
    wallpaper_watch: Option<wallpaper::Watch>,
    wallpaper_library: Option<Library>,
    wallpaper_owned: Vec<(String, bool)>,
    wallpaper_in_flight: bool,
    wallpaper_opening: RetryBackoff,
    wallpaper_scenes: Vec<String>,
    ambient: Option<ambient::Controller>,
    last_motion: Option<ambient::MotionState>,
    motion_cover: MotionCoverPause,
    motion_cover_deadline: Option<Instant>,
    motion_cover_paused: Vec<bool>,
    login: LoginState,
    login_slot: Arc<LoginSlot>,
    reports: ReportSession,
    home: Option<Home>,
    home_retry: RetryBackoff,
    updates: StateUpdates,
}

impl App {
    /// Tries again later when it fails, or Home could not reach the agent until the next launch.
    fn listen_for_home(&mut self) {
        if !self.store.is_saving() {
            return;
        }
        let window = UiWindow::new(self.control_hwnd);
        self.home = Home::listen(window, self.store.wallpaper_time());
        let retry = &mut self.home_retry;
        let wait = self.home.is_none().then(|| retry.record_failure(0));
        self.set_timer(
            TIMER_HOME,
            wait.map(|ns| clamp_timer_ms(u128::from(ns / 1_000_000))),
        );
    }

    fn set_timer(&self, id: usize, ms: Option<u32>) {
        apply_timer(self.control_hwnd, id, ms);
    }

    fn silence_gates(&self) {
        for gate in &self.active_gates {
            gate.store(false, Release);
        }
    }

    fn current_config(&self) -> SnowConfig {
        self.store.snow_config(self.system)
    }

    fn status(&self) -> Status {
        self.panel_state
            .status(
                self.store.settings_error.is_some() || self.desktop.memory_error().is_some(),
                self.desktop.objects_error().is_some(),
            )
            .over(&self.store.settings)
    }

    fn event_available(&self) -> bool {
        !self.recovering && self.pause_events.active.iter().any(|&a| a)
    }

    fn sync_desktop_objects(&self) {
        let s = &self.store.settings;
        self.desktop
            .set_objects(s.tree(), s.tree_size(), s.object_layer(), s.snowman_style());
        self.desktop.set_tree_gifts(self.store.tree_gifts);
    }

    fn sync_top_insets(&self) {
        self.desktop.set_top_insets(
            self.resolved_monitors
                .monitors
                .iter()
                .map(|m| (m.key.clone(), m.monitor.local_area().menu_bar))
                .collect(),
        );
    }

    fn sync_hesper_timer(&mut self) {
        let want = self.store.is_saving()
            && (self.store.settings.hesper_auto() || self.covered_visit)
            && self.event_available();
        let interval = want.then_some(if self.covered_visit {
            HESPER_RETURN_INTERVAL_MS
        } else {
            HESPER_POLL_INTERVAL_MS
        });
        if interval != self.hesper_poll_ms {
            self.hesper_poll_ms = interval;
            self.set_timer(TIMER_HESPER_POLL, interval);
        }
    }

    fn enabled_screens(&self) -> Vec<(String, [f64; 2])> {
        self.resolved_monitors
            .monitors
            .iter()
            .filter(|m| !self.store.settings.screens_off.contains(&m.key))
            .map(|m| (m.key.clone(), m.monitor.size_points()))
            .collect()
    }

    fn enabled_for_overlays(&self) -> Vec<bool> {
        self.monitor_keys
            .iter()
            .map(|k| !self.store.settings.screens_off.iter().any(|off| off == k))
            .collect()
    }

    fn state_with_restored(
        &self,
        server: &Server,
        restored_snowballs: Option<Snowballs>,
    ) -> Option<State> {
        if !server.has_clients() {
            return None;
        }
        let keys: Vec<String> = self
            .resolved_monitors
            .monitors
            .iter()
            .map(|m| m.key.clone())
            .collect();
        let objects = self.desktop.snowballs(keys);
        let memory = self.desktop.memory();
        let memory_error = self.desktop.memory_error();
        let objects_error = self.desktop.objects_error();
        Some(
            StateInputs {
                store: &self.store,
                status: self.status(),
                event: self.current_event,
                event_available: self.event_available(),
                monitors: &self.resolved_monitors.monitors,
                friendly_names: &self.friendly_names,
                overlay_keys: &self.monitor_keys,
                active: &self.pause_events.active,
                snowballs: &objects.per_screen,
                total_snowballs: Some(objects.total),
                undo_snowballs: &objects.undo,
                snowman: objects.snowman,
                memory,
                memory_error: memory_error.as_deref(),
                objects_error: objects_error.as_deref(),
                restored_snowballs,
                wallpaper_scenes: &self.wallpaper_scenes,
                motion_available: self
                    .ambient
                    .as_ref()
                    .is_some_and(ambient::Controller::is_available),
                login: self.login.protocol_status(),
                power_saving: self.system.power.saving(),
                crash_report_ms: self.reports.unreviewed(),
            }
            .build(),
        )
    }

    fn state(&self, server: &Server) -> Option<State> {
        self.state_with_restored(server, None)
    }

    fn publish_with_restored(&mut self, restored: Option<Snowballs>) {
        let Some(home) = &self.home else { return };
        let time = self.store.wallpaper_time();
        home.listener.set_wallpaper_time(time);
        let server = home.listener.server();
        if let Some(state) = self.state_with_restored(server, restored) {
            if restored.is_some() {
                let mut cached = state.clone();
                cached.restored_snowballs = None;
                self.updates.changed(cached, time);
                server.broadcast(&Message::State(Box::new(state)));
            } else if let Some(update) = self.updates.changed(state, time) {
                server.broadcast(update);
            }
        }
    }

    fn publish_if_changed(&mut self) {
        self.publish_with_restored(None);
    }

    fn acknowledge(&mut self, server: &Server, client: Client, command: Command) {
        if let Some(home) = &self.home {
            home.listener
                .set_wallpaper_time(self.store.wallpaper_time());
        }
        if let Some(mut state) = self.state(server) {
            self.updates.snapshot(&state, self.store.wallpaper_time());
            state.applied = Some(command);
            server.send(client, &Message::State(Box::new(state)));
        }
    }

    fn take_tray_update(&mut self) -> Option<(Status, bool)> {
        let status = self.status();
        take_tray_sync(&mut self.tray_synced, status, &self.store.settings)
    }

    fn make_snowball_from_tray(&self, anchor: Option<(i32, i32)>) -> Result<(), String> {
        let (key, x) = resolve_tray_make_screen(
            &self.resolved_monitors.monitors,
            &self.store.settings.screens_off,
            &self.monitor_keys,
            &self.pause_events.active,
            self.recovering,
            anchor,
        )?;
        self.render.send(RenderCommand::SnowballAction {
            key,
            kind: SnowballCommand::Make { x },
            from: None,
        });
        Ok(())
    }

    fn wallpaper_targets(&self) -> Vec<MonitorTarget> {
        MonitorTarget::from_resolved(&self.resolved_monitors)
    }

    fn apply_wallpaper_ownership(&mut self, updates: &[(String, bool)]) {
        merge_wallpaper_ownership(
            &mut self.wallpaper_owned,
            &self.resolved_monitors.monitors,
            updates,
        );
    }

    fn update_motion_cover(&mut self) -> bool {
        if !self
            .ambient
            .as_ref()
            .is_some_and(ambient::Controller::is_available)
        {
            return false;
        }
        let motion_enabled = self.store.settings.wallpaper
            && self.store.settings.wallpaper_motion()
            && !self.system.reduce_motion;
        if !motion_enabled || !self.tracking_active || !self.tracker.has_fresh_snapshot() {
            self.motion_cover.reset();
            if self.motion_cover_deadline.take().is_some() {
                self.set_timer(TIMER_MOTION_COVER_PAUSE, None);
            }
            let changed = self.motion_cover_paused.iter().any(|&p| p);
            self.motion_cover_paused.clear();
            return changed;
        }
        let covered_now = match self.tracker.snapshot().lock() {
            Ok(snapshot) => covered_motion_monitors(
                &self.resolved_monitors.monitors,
                &self.monitor_keys,
                &self.pause_events.active,
                &self.wallpaper_owned,
                Some(&snapshot.windows),
            ),
            Err(_) => covered_motion_monitors(
                &self.resolved_monitors.monitors,
                &self.monitor_keys,
                &self.pause_events.active,
                &self.wallpaper_owned,
                None,
            ),
        };
        let eval = self.motion_cover.update(
            &self.resolved_monitors.monitors,
            &covered_now,
            Instant::now(),
        );
        if self.motion_cover_deadline != eval.next_deadline {
            self.motion_cover_deadline = eval.next_deadline;
            self.set_timer(TIMER_MOTION_COVER_PAUSE, eval.next_timer_ms);
        }
        let changed = self.motion_cover_paused != eval.paused;
        if changed {
            self.motion_cover_paused = eval.paused;
        }
        changed
    }

    fn sync_ambient(&mut self, force: bool) {
        if !self
            .ambient
            .as_ref()
            .is_some_and(ambient::Controller::is_available)
        {
            return;
        }
        self.update_motion_cover();
        self.push_ambient(force);
    }

    fn push_ambient(&mut self, force: bool) {
        let scene = self.store.settings.scene();
        let owned =
            align_wallpaper_ownership(&self.resolved_monitors.monitors, &self.wallpaper_owned);
        let variant_sizes: Vec<Option<[u32; 2]>> = self
            .resolved_monitors
            .monitors
            .iter()
            .map(|m| {
                let library = self.wallpaper_library.as_ref()?;
                let w = u32::try_from(m.monitor.frame.width()).ok()?;
                let h = u32::try_from(m.monitor.frame.height()).ok()?;
                library.variant_size(scene, w, h)
            })
            .collect();
        let next = build_motion_state(&MotionInputs {
            store: &self.store,
            system: self.system,
            monitors: &self.resolved_monitors.monitors,
            overlay_keys: &self.monitor_keys,
            active: &self.pause_events.active,
            owned_by_mistle: &owned,
            variant_sizes: &variant_sizes,
            covered: &self.motion_cover_paused,
        });
        let changed = self.last_motion.as_ref() != Some(&next);
        if changed || (force && ambient::has_eligible_target(&next)) {
            self.last_motion = Some(next.clone());
            if let Some(controller) = &mut self.ambient {
                controller.sync(next);
            }
        }
    }

    fn notify_explorer_restarted(&mut self) {
        if let Some(controller) = &mut self.ambient {
            controller.notify_explorer_restarted();
        }
    }

    fn finish_wallpaper_timer(&self, result: Result<Option<u32>, String>, what: &str) {
        if let Err(err) = &result {
            eprintln!("{what}: {err}");
        }
        let settings = &self.store.settings;
        let wanted = settings.wallpaper || !settings.wallpaper_before.0.is_empty();
        let ms = resolve_wallpaper_timer(&result, wanted);
        self.set_timer(TIMER_WALLPAPER_CHANGE, ms);
    }

    fn request_login(&mut self, change: Option<bool>) {
        let Some(seq) = self.login.begin(self.store.is_saving(), change) else {
            return;
        };
        let slot = Arc::clone(&self.login_slot);
        let ui_window = UiWindow::new(self.control_hwnd);
        login::run_async(change, move |result| {
            slot.deliver(
                LoginOutcome {
                    seq,
                    change,
                    result,
                },
                || ui_window.post(WM_APP_LOGIN_RESULT, 0),
            );
        });
    }

    fn on_login_result(&mut self) -> bool {
        let Some(outcome) = self.login_slot.take() else {
            return false;
        };
        if outcome.seq != self.login.next_seq {
            return true;
        }
        let client = self.login.client.take();
        let requested = outcome.change;
        if let Err(err) = self.login.finish(outcome) {
            eprintln!("{err}");
            if let (Some(home), Some(client)) = (&self.home, client) {
                home.listener
                    .server()
                    .send(client, &Message::Error { message: err });
            }
        } else if let (Some(home), Some(client), Some(false)) = (&self.home, client, requested) {
            self.acknowledge(
                &home.listener.server().clone(),
                client,
                Command::SetLaunchAtLogin { on: false },
            );
        } else if requested == Some(true)
            && self
                .login
                .protocol_status()
                .launch_at_login_requires_approval
                == Some(true)
        {
            eprintln!("Launch at login is disabled by the user in Windows Startup Apps settings.");
        }
        true
    }

    fn apply_command(
        &mut self,
        command: &Command,
        now: Clock,
        from: Option<Client>,
    ) -> Result<(), String> {
        command.check_screen(|key| self.resolved_monitors.monitors.iter().any(|m| m.key == key))?;
        match command {
            Command::DismissCrashReport { report_ms } => return self.reports.dismiss(*report_ms),
            Command::SetLaunchAtLogin { on } => {
                self.login.reserve_change(from)?;
                self.request_login(Some(*on));
                return Ok(());
            }
            Command::MakeSnowball { screen } => {
                let (key, x) = objects::snowball_screen_for_monitors(
                    &self.resolved_monitors.monitors,
                    screen.as_deref(),
                    &self.store.settings.screens_off,
                    read_cursor_pos(),
                )?;
                self.render.send(RenderCommand::SnowballAction {
                    key,
                    kind: SnowballCommand::Make { x },
                    from,
                });
                return Ok(());
            }
            Command::StackSnowballs { screen } => {
                let (key, _) = objects::snowball_screen_for_monitors(
                    &self.resolved_monitors.monitors,
                    screen.as_deref(),
                    &self.store.settings.screens_off,
                    read_cursor_pos(),
                )?;
                self.render.send(RenderCommand::SnowballAction {
                    key,
                    kind: SnowballCommand::Stack,
                    from,
                });
                return Ok(());
            }
            Command::SeparateSnowman { screen } => {
                let (key, _) = objects::snowball_screen_for_monitors(
                    &self.resolved_monitors.monitors,
                    screen.as_deref(),
                    &self.store.settings.screens_off,
                    read_cursor_pos(),
                )?;
                self.render.send(RenderCommand::SnowballAction {
                    key,
                    kind: SnowballCommand::Separate,
                    from,
                });
                return Ok(());
            }
            Command::RemoveSnowballs {
                all,
                screen,
                confirmed,
            } => {
                if *all {
                    if screen.is_some() {
                        return Err("Choose one display or all displays.".into());
                    }
                    return self.desktop.clear(SnowballScope::All, *confirmed);
                }
                let (key, _) = objects::snowball_screen_for_monitors(
                    &self.resolved_monitors.monitors,
                    screen.as_deref(),
                    &self.store.settings.screens_off,
                    read_cursor_pos(),
                )?;
                return self.desktop.clear(SnowballScope::Screen(&key), *confirmed);
            }
            Command::UndoRemoveSnowballs => {
                let restored = self.desktop.undo_on(&self.enabled_screens())?;
                self.publish_with_restored(Some(restored));
                return Ok(());
            }
            Command::ResetTreePositions => return self.desktop.reset_tree_positions(),
            Command::KeepMemory => return self.desktop.edit_memory(true),
            Command::ForgetMemory => return self.desktop.edit_memory(false),
            Command::RunSnowplow | Command::InviteHesper => {
                if !self.event_available() {
                    return Err("Wait for snow to resume on a display, then try again.".into());
                }
                let request = if matches!(command, Command::RunSnowplow) {
                    Event::Plow
                } else {
                    Event::Hesper
                };
                if self.current_event.admits(request)? {
                    self.render.send(RenderCommand::StartEvent {
                        request,
                        from,
                        surprise: None,
                    });
                }
                return Ok(());
            }
            Command::EndHesperVisit => {
                self.render.send(RenderCommand::EndVisit);
                return Ok(());
            }
            _ => {}
        }

        let before = self.store.settings.clone();
        let previous_config = self.current_config();
        let result = self.store.apply_command(command, now, from);
        if (result.is_ok() || self.store.settings != before) && command.invalidates_snowball_undo()
        {
            self.desktop.forget_removal();
        }
        self.sync_desktop_objects();
        let config = self.current_config();
        if previous_config.cozy_box
            && !config.cozy_box
            && self.desktop.hide_cozy_box()
            && let Some(hit) = self.hit.as_mut()
        {
            hit.cancel_hold();
        }
        if config != previous_config {
            self.render.send(RenderCommand::UpdateConfig(config));
            self.sync_ambient(false);
        }
        if self.store.settings != before {
            let hesper_auto = self.store.settings.hesper_auto();
            let effects_paused = self.store.settings.effects_paused();
            if self.store.settings.dock_support != before.dock_support {
                self.sync_taskbars();
            }
            if self.store.settings.effects_break != before.effects_break {
                self.set_timer(
                    TIMER_BREAK_EXPIRY,
                    plan_break_timer(self.store.settings.effects_break, now.unix_ms),
                );
            }
            if before.cat_name() != self.store.settings.cat_name()
                && let Some(hit) = self.hit.as_mut()
            {
                hit.set_cat_label(&self.store.settings.cat_label());
            }
            if before.cat_enabled() && !self.store.settings.cat_enabled() {
                if let Some(hit) = self.hit.as_mut() {
                    hit.cancel_cat(None);
                } else {
                    self.desktop.cancel_cat(None);
                }
                self.render.send(RenderCommand::RemoveCat);
            }
            if !self.recovering && before.screens_off != self.store.settings.screens_off {
                self.render
                    .send(RenderCommand::SetEnabled(self.enabled_for_overlays()));
            }
            if before.hesper_auto() != hesper_auto {
                self.desktop
                    .set_hesper_enabled(Duration::from_secs_f64(stats::since_start()), hesper_auto);
                self.sync_hesper_timer();
            }
            if before.effects_paused() && !effects_paused {
                self.refresh_foreground_local();
            }
            self.sync_pause_and_tracking();
        }
        result
    }

    fn sync_pause_and_tracking(&mut self) {
        let decision = self.evaluate_current_pause();
        self.apply_pause_decision(decision, true);
    }

    fn evaluate_current_pause(&self) -> PauseDecision {
        let s = &self.store.settings;
        if self.recovering {
            let all_off = !self.resolved_monitors.monitors.is_empty()
                && self
                    .resolved_monitors
                    .monitors
                    .iter()
                    .all(|m| s.screens_off.iter().any(|k| k == &m.key));
            return recovery_pause_decision(
                s.paused,
                s.effects_break.is_some(),
                self.foreground.game,
                all_off,
                self.system,
            );
        }
        evaluate_pause(&self.pause_inputs())
    }

    fn pause_inputs(&self) -> PauseInputs<'_> {
        pause_inputs(
            &self.store.settings,
            &self.foreground,
            self.system,
            &self.monitor_rects,
            &self.monitor_keys,
        )
    }

    /// Whether the display at `anchor` is free of full-screen apps, also one without an overlay.
    fn on_desktop(&self, now: &Desktop, anchor: Option<(i32, i32)>) -> bool {
        let inputs = PauseInputs {
            monitors: &now.displays,
            ..self.pause_inputs()
        };
        on_desktop(&inputs, &now.windows, anchor)
    }

    fn update_foreground(&mut self, reading: ForegroundReading) -> ForegroundUpdate {
        let own_pid = self.own_pid;
        let was_game = self.foreground.game;
        let cache = &mut self.game_cache;
        let update = self.foreground.update(reading, own_pid, |pid| {
            is_foreground_game(cache, pid, own_pid)
        });
        if self.foreground.game != was_game {
            stats::event(format!("game active: {}", self.foreground.game));
        }
        update
    }

    fn refresh_foreground_local(&mut self) {
        self.update_foreground(read_foreground_window(self.own_pid));
    }

    fn apply_pause_decision(&mut self, decision: PauseDecision, send_to_render: bool) {
        if decision.state != self.panel_state && decision.stops_snowfall() {
            self.render.send(RenderCommand::SnowfallStopped);
        }
        self.panel_state = decision.state;
        self.pause_events.update(
            &decision.active,
            decision.state,
            stats::since_start(),
            stats::COUNTERS.snapshot(),
            stats::event,
        );
        for (i, gate) in self.active_gates.iter().enumerate() {
            gate.store(decision.active.get(i).copied().unwrap_or(false), Release);
        }
        if let Some(hit) = self.hit.as_mut() {
            for (i, &active) in decision.active.iter().enumerate() {
                if !active && let Some(key) = self.monitor_keys.get(i) {
                    hit.stopped(key);
                }
            }
        }
        self.desktop.set_hesper_active(
            Duration::from_secs_f64(stats::since_start()),
            decision.active.iter().any(|&a| a),
        );
        self.sync_hesper_timer();
        let asks = decision.hangs_on_shell(self.system);
        with_tls(&WATCHER, |watcher| watcher.ask_shell(asks));
        if decision.tracking_active != self.tracking_active {
            self.tracking_active = decision.tracking_active;
            if decision.tracking_active {
                self.tracker.resume();
            } else {
                self.tracker.pause();
            }
        }
        if decision.poll_fullscreen != self.fullscreen_poll_active {
            self.fullscreen_poll_active = decision.poll_fullscreen;
            self.set_timer(
                TIMER_FULLSCREEN_POLL,
                decision
                    .poll_fullscreen
                    .then_some(FULLSCREEN_POLL_INTERVAL_MS),
            );
        }
        let next = (decision.active, fading(&self.pause_inputs()));
        if send_to_render && !self.recovering && self.last_sent_active.as_ref() != Some(&next) {
            self.last_sent_active = Some(next.clone());
            let (active, fades) = next;
            // A busy render thread can begin it later.
            self.fades_until = Instant::now() + Duration::from_nanos(2 * Fade::NS);
            let look = fades.contains(&true).then_some(FADE_LOOK_INTERVAL_MS);
            self.set_timer(TIMER_FADE_LOOK, look);
            self.render.send(RenderCommand::SetActive { active, fades });
        }
        self.sync_ambient(false);
    }

    fn check_break(&mut self, sync: bool) {
        let check = self.store.check_break(break_clock());
        self.set_timer(TIMER_BREAK_EXPIRY, check.timer_ms);
        if sync && check.ended {
            self.refresh_foreground_local();
            self.sync_pause_and_tracking();
        }
    }

    fn on_system_change(&mut self, change: Change) -> bool {
        let mut advance_wallpaper = false;
        match change {
            Change::State(next) if self.system != next => {
                let prev = std::mem::replace(&mut self.system, next);
                if prev.power != next.power {
                    stats::event(format_power_setup(next.power));
                }
                if prev.reduce_motion != next.reduce_motion {
                    stats::event(format!("reduce motion: {}", next.reduce_motion));
                }
                if system_transition_rechecks_break(prev, next) {
                    self.check_break(false);
                    self.refresh_foreground_local();
                    advance_wallpaper = true;
                }
                self.render
                    .send(RenderCommand::UpdateConfig(self.current_config()));
                self.sync_pause_and_tracking();
            }
            Change::State(_) => {}
            Change::ScreensChanged => {
                self.set_timer(TIMER_SCREENS_REBUILD, Some(SCREENS_REBUILD_DEBOUNCE_MS));
            }
        }
        advance_wallpaper
    }

    fn sync_taskbars(&self) {
        if self.recovering {
            return;
        }
        let dock_support = self.store.settings.dock_support;
        let specs = plan_monitor_specs(
            &self.resolved_monitors.monitors,
            &self.layout.taskbars,
            dock_support,
        );
        self.render
            .send(RenderCommand::UpdateTaskbars(effective_taskbars(
                &specs,
                &self.monitor_keys,
            )));
    }

    fn build_for_layout(&mut self, layout: &DisplayLayout) -> (Vec<MonitorSpec>, BuiltOverlays) {
        let previous = self.resolved_monitors.displays();
        self.resolved_monitors = self.store.remember_displays(&previous, &layout.monitors);
        let specs = plan_monitor_specs(
            &self.resolved_monitors.monitors,
            &layout.taskbars,
            self.store.settings.dock_support,
        );
        let built = build_overlays(&specs, &self.store.settings.screens_off);
        (specs, built)
    }

    /// Replaces UI-thread monitor/overlay state for both screen rebuilds and device-loss recovery.
    fn install_overlays(&mut self, layout: DisplayLayout, built: BuiltOverlays, gpu: Option<Gpu>) {
        self.refresh_foreground_local();
        if let Some(hit) = self.hit.as_mut() {
            for key in &self.monitor_keys {
                hit.stopped(key);
            }
        }
        self.layout = layout;
        self.monitor_rects = built.rects;
        self.monitor_keys = built.keys;
        self.pause_events
            .reset(self.monitor_rects.len(), stats::since_start());

        let decision = self.evaluate_current_pause();
        self.silence_gates();
        self.active_gates = built.active_gates;

        let old_windows = std::mem::replace(&mut self.overlays, built.windows);
        let active = decision.active.clone();
        self.last_sent_active = None;
        self.apply_pause_decision(decision, false);
        if let Some(gpu) = gpu {
            self.render
                .install_gpu(gpu, built.monitors, active, self.current_config());
        } else {
            self.generation = self.generation.wrapping_add(1);
            let claimed = self
                .render
                .replace_monitors(self.generation, built.monitors, active);
            if claimed && !old_windows.is_empty() {
                self.retiring_overlays.push((self.generation, old_windows));
            }
        }
    }

    fn apply_screen_layout(&mut self, next_layout: DisplayLayout, names: Vec<String>) -> bool {
        // A sleeping display is missing for a moment. Another `WM_DISPLAYCHANGE` follows it back.
        if self.recovering || next_layout.monitors.is_empty() {
            return false;
        }
        self.friendly_names = names;
        let action = plan_layout_change(&self.layout, &next_layout);
        if let Some(due) = self.taskbar_due {
            if let Some(wait) = taskbar_wait(action, due.saturating_duration_since(Instant::now()))
            {
                self.set_timer(TIMER_SCREENS_REBUILD, Some(wait));
                return false;
            }
            self.taskbar_due = None;
        }
        match action {
            LayoutAction::Noop => return false,
            LayoutAction::UpdateTaskbars => {
                if update_resolved_monitors(
                    &mut self.resolved_monitors.monitors,
                    &next_layout.monitors,
                ) {
                    self.sync_top_insets();
                    let dock_support = self.store.settings.dock_support;
                    let specs = plan_monitor_specs(
                        &self.resolved_monitors.monitors,
                        &next_layout.taskbars,
                        dock_support,
                    );
                    if specs.len() == self.overlays.len() {
                        self.layout = next_layout;
                        self.render
                            .send(RenderCommand::UpdateTaskbars(effective_taskbars(
                                &specs,
                                &self.monitor_keys,
                            )));
                        self.sync_ambient(false);
                        return false;
                    }
                }
            }
            LayoutAction::RebuildAll => {}
        }

        let (specs, built) = self.build_for_layout(&next_layout);
        self.sync_top_insets();
        stats::event(format!("screens replaced: {}", built.rects.len()));
        for spec in &specs {
            stats::setup(format_screen_setup(&spec.monitor, &spec.key));
        }
        self.install_overlays(next_layout, built, None);
        if self.tracking_active {
            self.tracker.refresh();
        }
        true
    }

    /// Lifts what stands on the taskbar as it starts back. Explorer is too busy sliding it to
    /// answer, and reports it only once it is there.
    fn expect_taskbar(&mut self) {
        let Some(shown) = self.layout_shown.take() else {
            return;
        };
        if plan_layout_change(&self.layout, &shown) == LayoutAction::UpdateTaskbars {
            self.apply_screen_layout(shown, self.friendly_names.clone());
            self.taskbar_due = Some(Instant::now() + TASKBAR_RETURN);
        }
    }

    fn recovery_preference(&self) -> DriverPreference {
        recovery_driver_preference(
            self.gpu_recovery_attempts,
            self.gpu_driver == Driver::Hardware,
        )
    }

    fn schedule_recovery(
        &mut self,
        context: &str,
        advance_attempt: bool,
        advance_gpu_attempt: bool,
    ) {
        if advance_attempt {
            self.recovery_attempts = self.recovery_attempts.saturating_add(1);
        }
        if advance_gpu_attempt {
            self.gpu_recovery_attempts = self.gpu_recovery_attempts.saturating_add(1);
        }
        let delay = recovery_delay_ms(self.recovery_attempts);
        eprintln!("{context}; retrying in {delay} ms.");
        self.set_timer(TIMER_DEVICE_RECOVERY, Some(delay));
    }

    fn on_device_lost(&mut self) {
        if self.recovering {
            return;
        }
        stats::event("Direct3D 11 device lost".into());
        self.recovering = true;
        self.recovery_attempts = 0;
        self.gpu_recovery_attempts = 0;
        self.last_sent_active = None;
        self.silence_gates();
        self.active_gates.clear();
        if let Some(hit) = self.hit.as_mut() {
            for key in &self.monitor_keys {
                hit.stopped(key);
            }
        }
        // Render thread dropped every `Surface` and `Gpu` before posting this message.
        self.overlays.clear();
        self.retiring_overlays.clear();
        self.monitor_rects.clear();
        self.monitor_keys.clear();
        self.pause_events.reset(0, stats::since_start());
        self.sync_pause_and_tracking();
        self.schedule_recovery("Direct3D 11 device lost", false, false);
    }

    fn finish_device_recovery(
        &mut self,
        gpu: Gpu,
        next_layout: DisplayLayout,
        names: Vec<String>,
    ) -> bool {
        if !self.recovering {
            return false;
        }
        self.friendly_names = names;
        let (_, built) = self.build_for_layout(&next_layout);
        self.sync_top_insets();
        self.gpu_driver = gpu.info().driver;
        stats::event(format!("Direct3D 11 recovered ({})", gpu.info()));
        self.recovery_attempts = 0;
        self.gpu_recovery_attempts = 0;
        self.recovering = false;
        self.install_overlays(next_layout, built, Some(gpu));
        true
    }

    fn shutdown(mut self, exit: ExitKind) {
        // Windows closes an app with sent messages, at sign-out and to uninstall or update it. Until
        // the sender has its answer, calls to the desktop fail and the render thread can't end.
        // After it, Windows may end the process at any moment.
        self.store.flush();
        self.desktop.flush();
        self.reports.finish();
        let _ = unsafe { ReplyMessage(LRESULT(0)) };
        drop(self.home.take());
        self.login_slot.close();
        for id in [
            TIMER_SCREENS_REBUILD,
            TIMER_DEVICE_RECOVERY,
            TIMER_FULLSCREEN_POLL,
            TIMER_BREAK_EXPIRY,
            TIMER_WALLPAPER_CHANGE,
            TIMER_WALLPAPER_CHECK,
            TIMER_FADE_LOOK,
            TIMER_HESPER_POLL,
            TIMER_MOTION_COVER_PAUSE,
            TIMER_HIDE_FOLLOW,
            TIMER_HOME,
        ] {
            self.set_timer(id, None);
        }
        self.hesper_poll_ms = None;
        self.silence_gates();
        drop(self.hit.take());
        self.render.stop();
        // The wallpaper comes before the slower waits: an uninstall ends the process within about
        // 0.3 s and deletes the settings that name the user's own picture.
        if let Some(ambient) = self.ambient.take() {
            ambient.shutdown();
        }
        // Explorer may have come up only after the last try to reach it.
        let owed = !self.wallpaper_in_flight && !self.store.settings.wallpaper_before.0.is_empty();
        let late = || (owed && exit.restores_wallpaper()).then(open_wallpaper_manager);
        // Release `IDesktopWallpaper` before `_com` drops, even when nothing is restored.
        if let Some(mut manager) = self.wallpaper.take().or_else(|| late().flatten()) {
            let targets = MonitorTarget::from_resolved(&self.resolved_monitors);
            if let Err(err) = self.store.run_wallpaper(|settings, persist| {
                restore_wallpaper_on_exit_with(exit, &mut manager, settings, &targets, persist)
            }) {
                eprintln!("Wallpaper restore on quit failed: {err}");
            }
        }
        // Stop render thread first so DirectComposition surfaces detach before `DestroyWindow`.
        let joined = self.render.shutdown();
        self.tracker.shutdown();
        self.desktop.shutdown();
        if joined {
            self.overlays.clear();
            self.retiring_overlays.clear();
        } else {
            // A detached renderer may still be binding these HWNDs. Leave them to UI thread exit.
            self.overlays
                .into_iter()
                .chain(
                    self.retiring_overlays
                        .into_iter()
                        .flat_map(|(_, windows)| windows),
                )
                .for_each(std::mem::forget);
        }
        self.store.flush();
    }
}

fn pause_inputs<'a>(
    settings: &'a Settings,
    foreground: &ForegroundTracker,
    system: SystemState,
    monitors: &'a [Rect],
    monitor_keys: &'a [String],
) -> PauseInputs<'a> {
    PauseInputs {
        user_paused: settings.paused,
        on_break: settings.effects_break.is_some(),
        game_active: foreground.game,
        system,
        foreground: foreground.rect,
        foreground_verified_non_fullscreen: foreground.verified_non_fullscreen,
        monitors,
        monitor_keys,
        screens_off: &settings.screens_off,
    }
}

enum BorrowApp<R> {
    Ran(R),
    Busy,
    Absent,
}

struct ResetBool(&'static LocalKey<Cell<bool>>);

impl Drop for ResetBool {
    fn drop(&mut self) {
        self.0.with(|cell| cell.set(false));
    }
}

fn defer(f: impl FnOnce(&mut DeferredUiEvents)) {
    DEFERRED.with(|cell| {
        let mut events = cell.get();
        f(&mut events);
        cell.set(events);
    });
}

fn is_wallpaper_busy() -> bool {
    APP.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(|app| app.wallpaper_in_flight))
            .unwrap_or(false)
    })
}

fn drain_deferred() {
    if DRAINING_DEFERRED.with(|cell| cell.replace(true)) {
        return;
    }
    let _reset = ResetBool(&DRAINING_DEFERRED);

    for _ in 0..DEFERRED_DRAIN_LIMIT {
        let wallpaper_busy = is_wallpaper_busy();
        let pending = DEFERRED.with(|cell| {
            let mut events = cell.get();
            let ready = events.take_ready(wallpaper_busy);
            cell.set(events);
            ready
        });
        if pending.is_empty() {
            break;
        }
        if let Some(exit) = pending.quit_requested {
            shutdown_app(true, exit);
            return;
        }
        if pending.flush_settings {
            let _ = try_with_app(|app| app.store.flush());
        }
        if pending.device_lost {
            let _ = try_with_app(App::on_device_lost);
        }
        if pending.sync_system
            && let Some(state) = with_tls(&WATCHER, Watcher::state)
        {
            on_watcher_change(Change::State(state));
        }
        if pending.screens_changed {
            on_watcher_change(Change::ScreensChanged);
        }
        if pending.time_changed {
            handle_time_change();
        } else if pending.check_break {
            let _ = try_with_app(|app| app.check_break(true));
        }
        if pending.login_result {
            drain_login();
        }
        if pending.rebuild_screens {
            rebuild_screens();
        }
        if pending.recover_device {
            recover_device();
        }
        if pending.tracking_update {
            handle_tracking_update(pending.fullscreen_poll);
        } else if pending.fullscreen_poll {
            refresh_foreground(true);
        }
        if pending.explorer_restarted {
            handle_explorer_restarted();
        }
        if pending.render_events {
            drain_render_events();
        }
        if pending.objects_changed && matches!(try_with_app(|_| ()), BorrowApp::Busy) {
            defer(|d| d.objects_changed = true);
        }
        if pending.motion_cover_check {
            let _ = try_with_app(|app| {
                app.motion_cover_deadline = None;
                app.set_timer(TIMER_MOTION_COVER_PAUSE, None);
                if app.update_motion_cover() {
                    app.push_ambient(false);
                }
            });
        }
        if pending.ipc {
            drain_ipc();
        }
        if pending.sync_wallpaper {
            sync_wallpaper();
        } else if pending.advance_wallpaper {
            advance_wallpaper_due();
        } else if pending.wallpaper_check {
            refresh_wallpaper_ownership();
        }
    }
}

/// Sync the tray and drain deferred events outside the borrow because Win32/COM calls can re-enter.
fn try_with_app<R>(f: impl FnOnce(&mut App) -> R) -> BorrowApp<R> {
    let outcome = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return BorrowApp::Absent;
        };
        let result = f(app);
        app.publish_if_changed();
        BorrowApp::Ran(result)
    });
    if matches!(outcome, BorrowApp::Ran(_)) {
        sync_tray_from_app();
        drain_deferred();
    }
    outcome
}

/// Whether the wallpaper control is open. Explorer may not answer yet when Mistle starts with
/// Windows.
fn open_wallpaper() -> bool {
    let missing = APP.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        let app = slot.as_mut()?;
        let missing = app.store.is_saving() && app.wallpaper.is_none() && !app.wallpaper_in_flight;
        app.wallpaper_in_flight |= missing;
        Some(missing)
    });
    if missing != Some(true) {
        return false;
    }
    let manager = open_wallpaper_manager();
    let opened = manager.is_some();
    let _ = try_with_app(|app| {
        app.wallpaper_in_flight = false;
        let next = if let Some(mut manager) = manager {
            manager.retry = Some(wallpaper::RETRY);
            app.wallpaper_scenes = manager.library().scenes().to_vec();
            app.wallpaper_library = Some(manager.library().clone());
            app.wallpaper = Some(manager);
            app.wallpaper_watch = watch_wallpaper(UiWindow::new(app.control_hwnd));
            Some(USER_TIMER_MIN)
        } else {
            wallpaper_open_delay_ms(&mut app.wallpaper_opening)
        };
        app.set_timer(TIMER_WALLPAPER_CHANGE, next);
    });
    opened
}

fn open_wallpaper_manager() -> Option<WinManager> {
    let Some(folder) = Library::default_folder() else {
        eprintln!("Wallpaper library folder unavailable.");
        return None;
    };
    match WinManager::open(Library::load(folder)) {
        Ok(manager) => Some(manager),
        Err(err) => {
            eprintln!("Desktop wallpaper unavailable: {err}");
            None
        }
    }
}

/// Settings and `IDesktopWallpaper` change the picture without a `WM_SETTINGCHANGE`.
fn watch_wallpaper(window: UiWindow) -> Option<wallpaper::Watch> {
    wallpaper::Watch::start(move || window.post(WM_APP_WALLPAPER_CHECK, 0))
        .inspect_err(|err| eprintln!("Cannot watch the desktop wallpaper: {err}"))
        .ok()
}

struct WallpaperJob {
    manager: WinManager,
    targets: Vec<MonitorTarget>,
    settings: Settings,
    wallpaper_time: WallpaperTime,
}

enum WallpaperCheckout {
    Ready(Box<WallpaperJob>),
    Busy,
    InFlight,
    Unavailable,
}

fn checkout_wallpaper_inner(require_enabled: bool) -> WallpaperCheckout {
    APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return WallpaperCheckout::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return WallpaperCheckout::Unavailable;
        };
        if app.wallpaper_in_flight {
            return WallpaperCheckout::InFlight;
        }
        if require_enabled && !app.store.settings.wallpaper {
            return WallpaperCheckout::Unavailable;
        }
        let Some(manager) = app.wallpaper.take() else {
            return WallpaperCheckout::Unavailable;
        };
        app.wallpaper_in_flight = true;
        WallpaperCheckout::Ready(Box::new(WallpaperJob {
            manager,
            targets: app.wallpaper_targets(),
            settings: app.store.settings.clone(),
            wallpaper_time: app.store.wallpaper_time(),
        }))
    })
}

fn checkout_wallpaper() -> WallpaperCheckout {
    match checkout_wallpaper_inner(false) {
        WallpaperCheckout::Unavailable if open_wallpaper() => checkout_wallpaper_inner(false),
        checkout => checkout,
    }
}

/// Where the moving light finds its picture, and whether Windows said so for every monitor.
fn query_job_ownership(job: &WallpaperJob) -> (Vec<(String, bool)>, bool) {
    let (owned, read) = if job.settings.wallpaper {
        job.manager.shows_scene(&job.targets, job.settings.scene())
    } else {
        (vec![false; job.targets.len()], true)
    };
    (pair_wallpaper_ownership(&job.targets, &owned), read)
}

fn persist_wallpaper_from_checkout(snapshot: &Settings) -> Result<(), String> {
    APP.with(|cell| {
        let mut slot = cell
            .try_borrow_mut()
            .map_err(|_| "UI state is busy.".to_owned())?;
        let app = slot
            .as_mut()
            .ok_or_else(|| "Mistle is shutting down.".to_owned())?;
        app.store.run_wallpaper(|live, persist| {
            persist(snapshot)?;
            copy_wallpaper_fields(live, snapshot);
            Ok(())
        })
    })
}

fn return_wallpaper(
    manager: WinManager,
    (updates, read): (Vec<(String, bool)>, bool),
    timer_result: Option<(Result<Option<u32>, String>, &str)>,
    ack: Option<(&Server, Client, Command)>,
) {
    // If `WM_ENDSESSION` tore down `APP` while the COM call ran, `manager` drops here before `_com`.
    let returned = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = slot.as_mut() else {
            return false;
        };
        app.wallpaper = Some(manager);
        app.wallpaper_in_flight = false;
        app.apply_wallpaper_ownership(&updates);
        if let Some((result, what)) = timer_result {
            app.finish_wallpaper_timer(result, what);
        }
        // Where Windows did not say what it shows, the light asks again. The next picture is not to
        // wait for that.
        app.set_timer(TIMER_WALLPAPER_CHECK, (!read).then_some(WALLPAPER_RETRY_MS));
        if let Some((server, client, command)) = ack {
            app.acknowledge(server, client, command);
        }
        // Force a wake when eligible so Win11 24H2 Progman Z-order is re-checked after wallpaper
        // updates and dusk/dawn transitions take effect immediately.
        app.sync_ambient(true);
        app.publish_if_changed();
        true
    });
    if returned {
        sync_tray_from_app();
        drain_deferred();
    }
}

fn sync_wallpaper() {
    let mut job = match checkout_wallpaper() {
        WallpaperCheckout::Ready(job) => job,
        WallpaperCheckout::Busy | WallpaperCheckout::InFlight => {
            defer(|d| d.sync_wallpaper = true);
            return;
        }
        WallpaperCheckout::Unavailable => return,
    };
    let result = sync_wallpaper_with(
        &mut job.manager,
        &mut job.settings,
        &job.targets,
        wallpaper::local_time_now(),
        job.wallpaper_time,
        persist_wallpaper_from_checkout,
    );
    let ownership = query_job_ownership(&job);
    let result = Some((result, "Wallpaper sync failed"));
    return_wallpaper(job.manager, ownership, result, None);
}

fn advance_wallpaper_due() {
    let mut job = match checkout_wallpaper_inner(false) {
        WallpaperCheckout::Ready(job) => job,
        WallpaperCheckout::Busy | WallpaperCheckout::InFlight => {
            defer(|d| d.advance_wallpaper = true);
            return;
        }
        WallpaperCheckout::Unavailable => return sync_wallpaper(),
    };
    let result = advance_wallpaper_with(
        &mut job.manager,
        &mut job.settings,
        &job.targets,
        wallpaper::local_time_now(),
        job.wallpaper_time,
        persist_wallpaper_from_checkout,
    );
    let ownership = query_job_ownership(&job);
    let result = Some((result, "Wallpaper scheduled update failed"));
    return_wallpaper(job.manager, ownership, result, None);
}

fn refresh_wallpaper_ownership() {
    let job = match checkout_wallpaper_inner(true) {
        WallpaperCheckout::Ready(job) => job,
        WallpaperCheckout::Busy | WallpaperCheckout::InFlight => {
            defer(|d| d.wallpaper_check = true);
            return;
        }
        WallpaperCheckout::Unavailable => return,
    };
    let ownership = query_job_ownership(&job);
    let over = (job.manager).colour_is_over(&job.targets, &job.settings.wallpaper_before);
    return_wallpaper(job.manager, ownership, None, None);
    // To be known before the monitors change and a joined one shows a picture as well.
    if over {
        sync_wallpaper();
    }
}

fn apply_wallpaper_command_external(
    command: &Command,
    ack: Option<(&Server, Client, Command)>,
) -> Result<(), String> {
    let mut job = match checkout_wallpaper() {
        WallpaperCheckout::Ready(job) => job,
        WallpaperCheckout::InFlight => {
            return Err("Wait for the wallpaper change to finish.".into());
        }
        WallpaperCheckout::Busy => return Err("UI state is busy.".into()),
        WallpaperCheckout::Unavailable => {
            return Err("Desktop wallpaper control is unavailable.".into());
        }
    };
    let result = apply_wallpaper_command_with(
        &mut job.manager,
        &mut job.settings,
        command,
        &job.targets,
        wallpaper::local_time_now(),
        job.wallpaper_time,
        persist_wallpaper_from_checkout,
    );
    let ownership = query_job_ownership(&job);
    match result {
        Ok(ms) => {
            return_wallpaper(job.manager, ownership, Some((Ok(ms), "")), ack);
            Ok(())
        }
        Err(err) => {
            // What the failed change left behind is still to be put right.
            let retry = after_wallpaper_sync(None, job.manager.retry).map(|ms| (Ok(Some(ms)), ""));
            return_wallpaper(job.manager, ownership, retry, None);
            Err(err)
        }
    }
}

fn apply_command_external(
    command: &Command,
    now: Clock,
    from: Option<Client>,
    ack_server: Option<&Server>,
) -> Result<(), String> {
    match command {
        Command::SetWallpaper { .. } | Command::SetWallpaperScene { .. } => {
            let ack = match (ack_server, from) {
                (Some(server), Some(client))
                    if matches!(command, Command::SetWallpaper { on: false }) =>
                {
                    Some((server, client, command.clone()))
                }
                _ => None,
            };
            return apply_wallpaper_command_external(command, ack);
        }
        Command::ApplyRecipe { code } => {
            // Change the wallpaper scene first so snow settings stay untouched if it fails.
            let scene_cmd =
                match try_with_app(|app| recipe_scene_command(&app.store.settings, code)) {
                    BorrowApp::Ran(result) => result?,
                    BorrowApp::Busy => return Err("UI state is busy.".into()),
                    BorrowApp::Absent => return Err("Mistle is shutting down.".into()),
                };
            if let Some(scene_cmd) = scene_cmd {
                apply_wallpaper_command_external(&scene_cmd, None)?;
            }
        }
        _ => {}
    }

    match try_with_app(|app| {
        let result = app.apply_command(command, now, from);
        if result.is_ok()
            && let (Some(server), Some(client)) = (ack_server, from)
            && matches!(
                command,
                Command::SetPaused { paused: true } | Command::ResetTreePositions
            )
        {
            app.acknowledge(server, client, command.clone());
        }
        result
    }) {
        BorrowApp::Ran(result) => result,
        BorrowApp::Busy => Err("UI state is busy.".into()),
        BorrowApp::Absent => Err("Mistle is shutting down.".into()),
    }
}

fn next_ipc_event() -> BorrowApp<Option<(Server, IpcEvent)>> {
    APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return BorrowApp::Absent;
        };
        let Some(home) = &app.home else {
            return BorrowApp::Ran(None);
        };
        match home.events.try_recv() {
            Ok(event) => BorrowApp::Ran(Some((home.listener.server().clone(), event))),
            Err(_) => BorrowApp::Ran(None),
        }
    })
}

fn handle_ipc_event(server: &Server, event: IpcEvent) {
    match event {
        IpcEvent::Core(ServerEvent::Joined(client))
        | IpcEvent::Core(ServerEvent::Said(client, Command::Refresh)) => {
            let _ = try_with_app(|app| {
                if app.login.client.is_none() {
                    app.request_login(None);
                }
                let time = app.store.wallpaper_time();
                if let Some(home) = &app.home {
                    home.listener.set_wallpaper_time(time);
                }
                if let Some(state) = app.state(server) {
                    app.updates.snapshot(&state, time);
                    server.send(client, &Message::State(Box::new(state)));
                }
            });
        }
        IpcEvent::Core(ServerEvent::Said(client, command)) => {
            if let Err(message) =
                apply_command_external(&command, break_clock(), Some(client), Some(server))
            {
                server.send(client, &Message::Error { message });
            }
        }
        IpcEvent::Core(ServerEvent::Left(client)) => {
            let _ = try_with_app(|app| {
                if app.store.end_preview(client) {
                    app.render
                        .send(RenderCommand::UpdateConfig(app.current_config()));
                    app.sync_ambient(false);
                }
            });
        }
        IpcEvent::Win(client, WinCommand::SetWallpaperTime(time)) => {
            let outcome = try_with_app(|app| match app.store.set_wallpaper_time(time) {
                Ok(changed) => {
                    if let Some(home) = &app.home {
                        home.listener.set_wallpaper_time(time);
                    }
                    app.sync_ambient(true);
                    Ok(changed && app.store.settings.wallpaper)
                }
                Err(message) => Err(message),
            });
            match outcome {
                BorrowApp::Ran(Ok(true)) => sync_wallpaper(),
                BorrowApp::Ran(Ok(false)) | BorrowApp::Absent => {}
                BorrowApp::Ran(Err(message)) => {
                    server.send(client, &Message::Error { message });
                }
                BorrowApp::Busy => {
                    server.send(
                        client,
                        &Message::Error {
                            message: "UI state is busy.".into(),
                        },
                    );
                }
            }
        }
    }
}

fn drain_ipc() {
    // Yield to the message loop even if readers keep filling the queue.
    for _ in 0..MAX_QUEUED {
        match next_ipc_event() {
            BorrowApp::Ran(Some((server, event))) => {
                if matches!(event, IpcEvent::Core(ServerEvent::Said(_, Command::Quit))) {
                    handle_action(Action::Quit);
                    return;
                }
                handle_ipc_event(&server, event);
            }
            BorrowApp::Ran(None) | BorrowApp::Absent => break,
            BorrowApp::Busy => {
                defer(|d| d.ipc = true);
                return;
            }
        }
    }
    drain_deferred();
}

fn drain_render_events() {
    let mut refusals = Vec::new();
    let outcome = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return BorrowApp::Absent;
        };
        let mut events = Vec::new();
        while let Ok(event) = app.render_events.try_recv() {
            events.push(event);
        }
        if events.is_empty() {
            return BorrowApp::Ran(false);
        }
        let mut changed = false;
        for event in events {
            match event {
                RenderEvent::SurfacesDropped(generation) => {
                    overlay::replacement::acknowledge(&mut app.retiring_overlays, generation);
                }
                RenderEvent::CatUnavailable => {
                    if let Some(hit) = app.hit.as_mut() {
                        hit.cancel_cat(None);
                    }
                    app.desktop.cancel_cat(None);
                    changed = true;
                }
                RenderEvent::Hover {
                    key,
                    monitor,
                    area,
                    active_gate,
                } => {
                    if let Some(hit) = app.hit.as_mut()
                        && (area.is_none() || active_gate.load(Acquire))
                    {
                        hit.hover(key, monitor, area);
                    }
                }
                RenderEvent::ObjectsChanged {
                    save_now,
                    formed_snowman,
                } => {
                    if save_now {
                        app.desktop.save_async();
                    }
                    if let Some(formed) = formed_snowman {
                        let local_minutes = LocalTime::resolve(
                            system_time_to_unix_ms(formed.at),
                            utc_ms_to_local_time,
                        )
                        .minutes_since_epoch()
                        .floor() as i64;
                        app.desktop.offer_memory(
                            local_minutes,
                            formed.balls,
                            formed.style,
                            formed.weather.presets.0,
                            formed.weather.wind.drift,
                        );
                    }
                    changed = true;
                }
                RenderEvent::SnowballActionFailed { from, reason } => match from {
                    Some(client) => {
                        if let Some(home) = &app.home {
                            home.listener.server().send(
                                client,
                                &Message::Error {
                                    message: reason.into(),
                                },
                            );
                        }
                    }
                    None => refusals.push((Action::Make, reason)),
                },
                RenderEvent::EventStatusChanged { event, covered } => {
                    app.current_event = event;
                    app.covered_visit = covered;
                    app.sync_hesper_timer();
                    changed = true;
                }
                RenderEvent::EventFailed {
                    from,
                    request,
                    reason,
                } => match from {
                    Some(client) => {
                        if let Some(home) = &app.home {
                            home.listener.server().send(
                                client,
                                &Message::Error {
                                    message: reason.into(),
                                },
                            );
                        }
                    }
                    None if request == Event::Hesper => refusals.push((Action::Invite, reason)),
                    None => refusals.push((Action::Plow, reason)),
                },
                RenderEvent::HesperStarted => {
                    app.desktop.hesper_started(
                        Duration::from_secs_f64(stats::since_start()),
                        local_calendar_now(),
                    );
                }
                RenderEvent::ToyPlayed { key } => {
                    app.desktop
                        .hesper_toy(Duration::from_secs_f64(stats::since_start()), &key);
                }
            }
        }
        if changed {
            app.publish_if_changed();
        }
        BorrowApp::Ran(changed)
    });
    match outcome {
        BorrowApp::Ran(changed) => {
            if changed {
                sync_tray_from_app();
            }
            drain_deferred();
        }
        BorrowApp::Busy => defer(|d| d.render_events = true),
        BorrowApp::Absent => {}
    }
    refused(&refusals);
}

fn poll_hesper_surprise() {
    let read_at = Instant::now();
    let idle = objects::system_idle_duration();
    let ran = APP.with(|cell| {
        let Ok(slot) = cell.try_borrow() else {
            return false;
        };
        let Some(app) = slot.as_ref() else {
            return false;
        };
        if app.covered_visit && idle.is_some_and(hesper_schedule::returned) {
            app.render.send(RenderCommand::NoticeReturn);
        }
        if app.store.is_saving()
            && app.store.settings.hesper_auto()
            && app.event_available()
            && app.current_event == Event::Idle
            && app.tracker.has_fresh_snapshot()
            && let Some(preferred) = app.desktop.poll_hesper_ready(
                Duration::from_secs_f64(stats::since_start()),
                local_calendar_now(),
                idle,
                Activity {
                    power_allows: app.system.power.allows_surprises(),
                    event_running: false,
                    window_held: false,
                    object_held: app.desktop.holding(),
                },
            )
        {
            app.render.send(RenderCommand::StartEvent {
                request: Event::Hesper,
                from: None,
                surprise: Some(Surprise { preferred, read_at }),
            });
        }
        true
    });
    if ran {
        drain_deferred();
    }
}

fn drain_login() {
    let outcome = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return BorrowApp::Absent;
        };
        if !app.on_login_result() {
            return BorrowApp::Ran(false);
        }
        app.publish_if_changed();
        BorrowApp::Ran(true)
    });
    match outcome {
        BorrowApp::Ran(true) => {
            sync_tray_from_app();
            drain_deferred();
        }
        BorrowApp::Busy => defer(|d| d.login_result = true),
        BorrowApp::Ran(false) | BorrowApp::Absent => {}
    }
}

pub(crate) fn on_watcher_change(change: Change) {
    match try_with_app(|app| app.on_system_change(change)) {
        BorrowApp::Ran(true) => advance_wallpaper_due(),
        BorrowApp::Ran(false) | BorrowApp::Absent => {}
        BorrowApp::Busy => defer(|d| match change {
            Change::State(_) => d.sync_system = true,
            Change::ScreensChanged => d.screens_changed = true,
        }),
    }
}

fn handle_time_change() {
    match try_with_app(|app| {
        app.check_break(true);
        app.tray_synced = None;
        app.sync_ambient(true);
    }) {
        BorrowApp::Ran(()) => advance_wallpaper_due(),
        BorrowApp::Busy => defer(|d| d.time_changed = true),
        BorrowApp::Absent => {}
    }
}

fn handle_explorer_restarted() {
    match try_with_app(|app| {
        app.notify_explorer_restarted();
        (app.store.path.clone(), app.wallpaper.is_some())
    }) {
        BorrowApp::Ran((settings, wallpaper_open)) => {
            TASKBAR_HOOK.set(EventHook::taskbar());
            if wallpaper_open {
                refresh_wallpaper_ownership();
            } else {
                sync_wallpaper();
            }
            // The new one shows the taskbar and the icons, and cannot bring the windows back.
            if hide::active() {
                show_else();
            } else if let Some(settings) = settings {
                hide::repair(&settings);
            }
        }
        BorrowApp::Busy => defer(|d| d.explorer_restarted = true),
        BorrowApp::Absent => {}
    }
}

fn handle_tracking_update(poll_notification: bool) {
    let synced = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        let Some(app) = slot.as_mut() else {
            return BorrowApp::Absent;
        };
        sync_tracking_counters(
            app.tracking_base,
            app.tracker.counters().snapshot(),
            &stats::COUNTERS,
        );
        if app.current_event == Event::Hesper {
            app.render.send(RenderCommand::CheckVisitPath);
        }
        if app.update_motion_cover() {
            app.push_ambient(false);
        }
        BorrowApp::Ran(())
    });
    match synced {
        BorrowApp::Ran(()) => refresh_foreground(poll_notification),
        BorrowApp::Busy => defer(|d| {
            d.tracking_update = true;
            d.fullscreen_poll |= poll_notification;
        }),
        BorrowApp::Absent => {}
    }
}

fn rebuild_screens() {
    match try_with_app(|app| {
        // What stands on the taskbar goes down with it, not behind it.
        let wait = hide::taskbar_leaving();
        app.set_timer(TIMER_SCREENS_REBUILD, wait);
        !app.recovering && wait.is_none()
    }) {
        BorrowApp::Ran(true) => {}
        BorrowApp::Ran(false) | BorrowApp::Absent => return,
        BorrowApp::Busy => {
            defer(|d| d.rebuild_screens = true);
            return;
        }
    }
    let (next_layout, names) = displays::query_with_names();
    match try_with_app(|app| app.apply_screen_layout(next_layout, names)) {
        BorrowApp::Ran(true) => sync_wallpaper(),
        BorrowApp::Ran(false) | BorrowApp::Absent => {}
        BorrowApp::Busy => defer(|d| d.rebuild_screens = true),
    }
}

fn recover_device() {
    let (recovering, preference) = match try_with_app(|app| {
        app.set_timer(TIMER_DEVICE_RECOVERY, None);
        (app.recovering, app.recovery_preference())
    }) {
        BorrowApp::Ran(state) => state,
        BorrowApp::Absent => return,
        BorrowApp::Busy => {
            defer(|d| d.recover_device = true);
            return;
        }
    };
    if !recovering {
        return;
    }
    let retry = |msg: &str, advance_gpu: bool| {
        let _ = try_with_app(|app| {
            if app.recovering {
                app.schedule_recovery(msg, true, advance_gpu);
            }
        });
    };
    let (next_layout, names) = displays::query_with_names();
    if next_layout.monitors.is_empty() {
        return retry("Direct3D 11 rebuild is waiting for a display", false);
    }
    let gpu = match Gpu::new_with_preference(preference) {
        Ok(gpu) => gpu,
        Err(err) => return retry(&format!("Direct3D 11 rebuild failed ({err})"), true),
    };
    match try_with_app(|app| app.finish_device_recovery(gpu, next_layout, names)) {
        BorrowApp::Ran(true) => sync_wallpaper(),
        BorrowApp::Ran(false) | BorrowApp::Absent => {}
        BorrowApp::Busy => defer(|d| d.recover_device = true),
    }
}

fn sync_tray_from_app() {
    if with_tls(&TRAY, |_| ()).is_none() {
        return;
    }
    if let Some((status, user_paused)) = APP.with(|cell| {
        cell.try_borrow_mut()
            .ok()?
            .as_mut()
            .and_then(App::take_tray_update)
    }) {
        with_tls(&TRAY, |tray| tray.set_status(status, user_paused));
    }
}

fn open_home(tour: bool) -> bool {
    let Some(home) = resolve_home_exe_current() else {
        return false;
    };
    let mut cmd = std::process::Command::new(&home);
    if tour {
        cmd.arg("--tour");
    }
    // Detach standard streams so launching Home from a CLI-invoked agent never keeps the parent
    // shell's stdout/stderr pipes open after the agent returns.
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match cmd.spawn() {
        Ok(_child) => true,
        Err(err) => {
            eprintln!("Could not open Home ({}): {err}", home.display());
            false
        }
    }
}

fn tour_once() {
    let due = matches!(
        try_with_app(|app| app.store.is_saving() && !app.store.settings.toured),
        BorrowApp::Ran(true)
    );
    if due && open_home(true) {
        let _ = try_with_app(|app| {
            app.store.settings.toured = true;
            if let Err(err) = app.store.save(|saved| saved.toured = true) {
                eprintln!("{err}");
            }
        });
    }
}

fn tray_anchor_or_cursor() -> Option<(i32, i32)> {
    with_tls(&TRAY, Tray::last_anchor)
        .flatten()
        .or_else(read_cursor_pos)
}

/// The displays and the apps' windows as they are. While the graphics card is away, the app can
/// still hold an older layout.
struct Desktop {
    displays: Vec<Rect>,
    windows: Vec<WindowCandidate>,
}

impl Desktop {
    fn now() -> Self {
        let windows = tracking::app_windows();
        Self {
            displays: (displays::monitors().iter())
                .map(|m| m.frame.into())
                .collect(),
            windows: windows.into_iter().map(|(_, app)| app).collect(),
        }
    }
}

fn build_panel() -> Panel {
    // `WM_TIMER` is low-priority in Win32; expire an overdue break before rendering the menu.
    let anchor = tray_anchor_or_cursor();
    let desktop = Desktop::now();
    let (settings, status, event, event_available, can_remove, can_undo_remove, can_hide_else) =
        match try_with_app(|app| {
            if app
                .store
                .settings
                .effects_break
                .is_some_and(|b| break_clock().unix_ms >= b.until_ms)
            {
                app.check_break(true);
            }
            let can_remove = objects::snowball_screen_for_monitors(
                &app.resolved_monitors.monitors,
                None,
                &[],
                anchor,
            )
            .is_ok_and(|(key, _)| app.desktop.removal_counts(&key).is_some())
                || app
                    .resolved_monitors
                    .monitors
                    .iter()
                    .any(|m| app.desktop.removal_counts(&m.key).is_some());
            let removed = app.desktop.undo_counts();
            let can_undo_remove =
                (app.enabled_screens().iter()).any(|(key, _)| removed.contains_key(key));
            (
                app.store.settings.clone(),
                app.status(),
                app.current_event,
                app.event_available(),
                can_remove,
                can_undo_remove,
                app.on_desktop(&desktop, anchor),
            )
        }) {
            BorrowApp::Ran(state) => state,
            BorrowApp::Busy | BorrowApp::Absent => (
                Settings::default(),
                PanelState::Starting.status(false, false),
                Event::Idle,
                false,
                false,
                false,
                false,
            ),
        };
    build_panel_model(
        &settings,
        status,
        event,
        event_available,
        can_remove,
        resolve_home_exe_current().is_some(),
        can_undo_remove,
        can_hide_else,
        hide::active(),
        |ms| LocalTime::resolve(ms, utc_ms_to_local_time).minutes_of_day(),
    )
}

fn handle_action(action: Action) {
    if action == Action::Quit {
        shutdown_app(true, ExitKind::UserQuit);
        return;
    }
    if action == Action::Settings {
        open_home(false);
        return;
    }
    if action == Action::HideElse {
        hide_else();
        return;
    }
    if action == Action::ShowElse {
        show_else();
        return;
    }
    if action == Action::Make {
        let anchor = tray_anchor_or_cursor();
        match try_with_app(|app| app.make_snowball_from_tray(anchor)) {
            BorrowApp::Ran(Ok(())) | BorrowApp::Absent => {}
            BorrowApp::Ran(Err(err)) => refused(&[(action, &err)]),
            BorrowApp::Busy => eprintln!("Skipping action {action:?}: UI state busy"),
        }
        return;
    }
    if action == Action::Remove {
        let anchor = tray_anchor_or_cursor();
        let target = match try_with_app(|app| {
            if let Ok((key, _)) = objects::snowball_screen_for_monitors(
                &app.resolved_monitors.monitors,
                None,
                &[],
                anchor,
            ) && let Some((here, _)) = app.desktop.removal_counts(&key)
            {
                return Some((Some(key), here, Arc::clone(&app.desktop)));
            }
            let total = app
                .resolved_monitors
                .monitors
                .iter()
                .find_map(|m| app.desktop.removal_counts(&m.key).map(|(_, all)| all))?;
            Some((None, total, Arc::clone(&app.desktop)))
        }) {
            BorrowApp::Ran(target) => target,
            BorrowApp::Busy => {
                eprintln!("Skipping action {action:?}: UI state busy");
                return;
            }
            BorrowApp::Absent => return,
        };
        if let Some((screen_key, counts, desktop)) = target {
            let all_displays = screen_key.is_none();
            if objects::confirm_remove_snowballs(counts, all_displays) {
                let scope = match screen_key.as_deref() {
                    Some(key) => SnowballScope::Screen(key),
                    None => SnowballScope::All,
                };
                if let Err(err) = desktop.clear(scope, Some(counts)) {
                    refused(&[(action, &err)]);
                }
                let _ = try_with_app(|_| ());
            }
        }
        return;
    }
    let command = match try_with_app(|app| action.command(&app.store.settings)) {
        BorrowApp::Ran(Some(command)) => command,
        BorrowApp::Ran(None) | BorrowApp::Absent => return,
        BorrowApp::Busy => {
            eprintln!("Skipping action {action:?}: UI state busy");
            return;
        }
    };
    if let Err(err) = apply_command_external(&command, break_clock(), None, None) {
        refused(&[(action, &err)]);
    }
}

/// Says why actions from the menu did nothing.
fn refused(refusals: &[(Action, &str)]) {
    for (action, reason) in refusals {
        eprintln!("Ignoring action {action:?}: {reason}");
    }
    if let Some((title, text)) = refusal_notice(refusals) {
        with_tls(&TRAY, |tray| tray.notify(title, &text));
    }
}

fn hide_else() {
    let anchor = tray_anchor_or_cursor();
    let desktop = Desktop::now();
    let BorrowApp::Ran(Some((control, settings))) = try_with_app(|app| {
        // A full-screen app can have come up while the menu was open.
        if hide::active() || !app.on_desktop(&desktop, anchor) {
            return None;
        }
        app.layout_shown = Some(app.layout.clone());
        app.taskbar_due = None;
        Some((app.control_hwnd, app.store.path.clone()?))
    }) else {
        return;
    };
    hide::start(control, &settings);
    if hide::active() {
        let back = if hide::hears_esc() {
            "Press Esc to show it again"
        } else {
            "Choose Show Everything from the Mistle icon to bring it back"
        };
        with_tls(&TRAY, |tray| tray.notify("Everything else is hidden", back));
        rebuild_screens();
    }
}

fn show_else() {
    if hide::active() {
        let _ = try_with_app(App::expect_taskbar);
    }
    hide::end();
    with_tls(&TRAY, |tray| tray.notify("", ""));
    rebuild_screens();
}

fn shutdown_app(post_quit: bool, exit: ExitKind) {
    let app = APP.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        let changing = slot.as_ref().is_some_and(|app| app.wallpaper_in_flight);
        // The user's picture can only come back once the call that is changing it is over.
        (!changing || !exit.restores_wallpaper()).then(|| slot.take())
    });
    let Some(app) = app else {
        if post_quit {
            defer(|d| d.record_quit(exit));
        }
        return;
    };
    let exit = DEFERRED
        .with(|cell| cell.get().quit_requested)
        .map_or(exit, |pending| pending.merge(exit));
    DEFERRED.with(|cell| cell.set(DeferredUiEvents::new()));
    hide::end();
    clear_tls(&FOREGROUND_HOOK);
    clear_tls(&TASKBAR_HOOK);
    clear_tls(&TRAY);
    clear_tls(&WATCHER);
    if let Some(app) = app {
        app.shutdown(exit);
    }
    clear_tls(&TRACKING_PENDING);
    if post_quit {
        unsafe { PostQuitMessage(0) };
    }
}

fn valid_std_handle(which: u32) -> Option<HANDLE> {
    let handle = unsafe { GetStdHandle(which) };
    if handle.0.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let valid = unsafe { GetFileType(handle) } != FILE_TYPE_UNKNOWN
        || unsafe { GetLastError() } == NO_ERROR;
    valid.then_some(handle)
}

/// Attaches to the parent console for `--measure` on `windows_subsystem = "windows"` release
/// builds, preserving already-redirected standard handles and doing nothing without a parent console.
pub fn attach_parent_console() {
    let prev_out = valid_std_handle(STD_OUTPUT_HANDLE);
    let prev_err = valid_std_handle(STD_ERROR_HANDLE);
    let plan = plan_console_attach(prev_out.is_some(), prev_err.is_some());
    if !plan.attach || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
        return;
    }
    for (restore, which, prev) in [
        (plan.restore_stdout, STD_OUTPUT_HANDLE, prev_out),
        (plan.restore_stderr, STD_ERROR_HANDLE, prev_err),
    ] {
        if restore && let Some(handle) = prev {
            unsafe { SetStdHandle(which, handle) };
        }
    }
}

/// Runs the Windows agent on the calling UI thread until it quits.
pub fn run(options: Options) {
    if let Err(err) = run_inner(options) {
        eprintln!("{err}");
        std::process::exit(1);
    }
}

fn run_inner(options: Options) -> Result<(), String> {
    stats::name_thread("main");
    stats::since_start();
    DPI_INIT.call_once(|| {
        let _ = overlay::enable_per_monitor_dpi();
    });

    // Skip single-instance lock in measurement mode so `--measure` runs beside an active agent.
    let _instance_guard = if options.path.is_some() {
        match instance::acquire() {
            Ok(instance::Lock::Owned(guard)) => Some(guard),
            Ok(instance::Lock::AlreadyRunning(existing)) => {
                eprintln!("Mistle is already running for user {}.", existing.user_sid);
                open_home(false);
                return Ok(());
            }
            Err(err) => return Err(format!("Could not acquire single-instance lock: {err}")),
        }
    } else {
        None
    };

    let reports = ReportSession(options.path.as_deref().and_then(crash::install));
    let _com = ComApartment::enter_sta()
        .inspect_err(|err| eprintln!("{err}"))
        .ok();
    if let Some(settings) = options.path.as_deref() {
        hide::repair(settings);
    }
    let gpu = Gpu::new().map_err(|err| format!("Cannot start Mistle: {err}"))?;
    let gpu_driver = gpu.info().driver;
    if TASKBAR_CREATED_MSG.load(Relaxed) == 0 {
        let msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if msg != 0 {
            TASKBAR_CREATED_MSG.store(msg, Relaxed);
        } else {
            eprintln!("RegisterWindowMessageW(TaskbarCreated) failed");
        }
    }
    let control_window = AppWindow(
        create_hidden_window(CONTROL_CLASS_NAME, Some(control_wnd_proc)).map_err(|err| {
            format!("Cannot start Mistle: CreateWindowExW for control window failed: {err}")
        })?,
    );
    let watcher = Watcher::new(on_watcher_change)
        .map_err(|err| format!("Cannot start Mistle: system watcher failed: {err}"))?;
    let control_hwnd = control_window.0;
    let ui_window = UiWindow::new(control_hwnd);
    let initial_system = watcher.state();

    let mut store = SettingsStore::open(options.settings, options.path);
    let startup_break = store.check_break(break_clock());
    let corner_radius = window_corner_radius(windows_build_number().unwrap_or(0));
    let (layout, friendly_names) = displays::query_with_names();
    let resolved_monitors = store.remember_displays(&[], &layout.monitors);
    let specs = plan_monitor_specs(
        &resolved_monitors.monitors,
        &layout.taskbars,
        store.settings.dock_support,
    );
    stats::setup(format_snow_setup(&store.settings));
    stats::setup(format!("gpu: {}", gpu.info()));
    stats::setup(format_power_setup(initial_system.power));
    for spec in &specs {
        stats::setup(format_screen_setup(&spec.monitor, &spec.key));
    }
    let built = build_overlays(&specs, &store.settings.screens_off);
    let saving = store.is_saving();
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let desktop = DesktopStore::open(
        store.path.clone(),
        store.settings.hesper_auto(),
        saving.then(local_calendar_now),
        seed,
        move || ui_window.post(WM_APP_OBJECTS_CHANGED, 0),
    );
    desktop.set_objects(
        store.settings.tree(),
        store.settings.tree_size(),
        store.settings.object_layer(),
        store.settings.snowman_style(),
    );
    desktop.set_tree_gifts(store.tree_gifts);
    desktop.set_top_insets(
        resolved_monitors
            .monitors
            .iter()
            .map(|m| (m.key.clone(), m.monitor.local_area().menu_bar))
            .collect(),
    );
    let hit = saving
        .then(|| {
            let desktop_for_toy = Arc::clone(&desktop);
            HitWindow::new(
                Arc::clone(&desktop),
                &store.settings.cat_label(),
                Box::new(move || ui_window.post(WM_APP_OBJECTS_CHANGED, 0)),
                Box::new(move |key| {
                    desktop_for_toy.hesper_toy(Duration::from_secs_f64(stats::since_start()), &key);
                }),
            )
            .inspect_err(|err| eprintln!("Could not create desktop hit window: {err}"))
            .ok()
        })
        .flatten();

    let own_pid = std::process::id();
    let mut foreground = ForegroundTracker::default();
    let mut game_cache = GameCache::default();
    foreground.update(read_foreground_window(own_pid), own_pid, |pid| {
        is_foreground_game(&mut game_cache, pid, own_pid)
    });
    let initial_config = store.snow_config(initial_system);
    let initial_decision = evaluate_pause(&pause_inputs(
        &store.settings,
        &foreground,
        initial_system,
        &built.rects,
        &built.keys,
    ));
    // Pre-initialize active gates from the initial pause decision so overlays are never
    // transiently gated off on the first render tick.
    for (i, gate) in built.active_gates.iter().enumerate() {
        gate.store(
            initial_decision.active.get(i).copied().unwrap_or(false),
            Release,
        );
    }

    let shared_snapshot = SharedSnapshot::default();
    let tracking_pending = Arc::new(AtomicBool::new(false));
    let notify_pending = Arc::clone(&tracking_pending);
    let on_tracking_update = move || {
        if !notify_pending.swap(true, AcqRel) && !ui_window.try_post(WM_APP_TRACKING_UPDATE, 0) {
            notify_pending.store(false, Release);
        }
    };
    let tracking_base = (
        stats::COUNTERS.full_polls.load(Relaxed),
        stats::COUNTERS.number_polls.load(Relaxed),
    );
    let tracker = if initial_decision.tracking_active {
        Tracker::start(Arc::clone(&shared_snapshot), on_tracking_update)
    } else {
        Tracker::start_paused(Arc::clone(&shared_snapshot), on_tracking_update)
    }
    .map_err(|err| format!("Cannot start Mistle: {err}"))?;
    let tracking_counters = Arc::clone(tracker.counters());
    sync_tracking_counters(
        tracking_base,
        tracking_counters.snapshot(),
        &stats::COUNTERS,
    );

    let (render, render_events) = RenderThread::spawn(
        gpu,
        built.monitors,
        initial_config,
        corner_radius,
        Arc::clone(&shared_snapshot),
        Arc::clone(&desktop),
        tracking_counters,
        tracking_base,
        ui_window,
        WM_APP_DEVICE_LOST,
        WM_APP_RENDER_EVENT,
    )
    .map_err(|err| format!("Cannot start Mistle: {err}"))?;

    TRACKING_PENDING.with(|cell| *cell.borrow_mut() = Some(tracking_pending));
    let mut pause_events = PauseEventTracker::default();
    pause_events.reset(built.rects.len(), stats::since_start());
    let ambient = saving.then(ambient::Controller::new);
    APP.with(|cell| {
        *cell.borrow_mut() = Some(App {
            control_hwnd,
            own_pid,
            store,
            system: initial_system,
            layout,
            resolved_monitors,
            friendly_names,
            layout_shown: None,
            taskbar_due: None,
            monitor_rects: built.rects,
            monitor_keys: built.keys,
            overlays: built.windows,
            active_gates: built.active_gates,
            retiring_overlays: Vec::new(),
            generation: 0,
            gpu_driver,
            recovering: false,
            desktop,
            hit,
            render,
            render_events,
            current_event: Event::Idle,
            covered_visit: false,
            hesper_poll_ms: None,
            tracker,
            tracking_base,
            tracking_active: initial_decision.tracking_active,
            fullscreen_poll_active: false,
            panel_state: initial_decision.state,
            pause_events,
            last_sent_active: None,
            fades_until: Instant::now(),
            tray_synced: None,
            recovery_attempts: 0,
            gpu_recovery_attempts: 0,
            foreground,
            game_cache,
            wallpaper: None,
            wallpaper_watch: None,
            wallpaper_library: None,
            wallpaper_owned: Vec::new(),
            wallpaper_in_flight: false,
            wallpaper_opening: WALLPAPER_OPENING,
            wallpaper_scenes: Vec::new(),
            ambient,
            last_motion: None,
            motion_cover: MotionCoverPause::default(),
            motion_cover_deadline: None,
            motion_cover_paused: Vec::new(),
            login: LoginState::default(),
            login_slot: Arc::new(LoginSlot::new()),
            reports,
            home: None,
            home_retry: RetryBackoff::REFUSED,
            updates: StateUpdates::default(),
        });
    });
    let _ = try_with_app(App::listen_for_home);

    WATCHER.with(|cell| *cell.borrow_mut() = Some(watcher));
    FOREGROUND_HOOK.set(EventHook::foreground());
    TASKBAR_HOOK.set(EventHook::taskbar());

    let wallpaper_open = open_wallpaper();
    // Poll notification state fresh after COM/shell startup and schedule a short follow-up poll
    // so transient MSIX/Start Menu dismissal settles cleanly.
    with_tls(&WATCHER, Watcher::poll_notification_and_schedule_followup);
    let live_system = with_tls(&WATCHER, Watcher::state);
    let _ = try_with_app(|app| {
        app.set_timer(TIMER_BREAK_EXPIRY, startup_break.timer_ms);
        if let Some(live_system) = live_system
            && app.system != live_system
        {
            app.system = live_system;
            app.render
                .send(RenderCommand::UpdateConfig(app.current_config()));
        }
        // Re-read foreground after installing `FOREGROUND_HOOK` so any switch during startup is
        // never missed.
        app.refresh_foreground_local();
        app.sync_pause_and_tracking();
        app.request_login(None);
    });
    if wallpaper_open {
        sync_wallpaper();
    }
    // Skip tray creation in `--measure` mode so it never collides with a running agent's GUID.
    if saving
        && let BorrowApp::Ran(Some((status, user_paused))) = try_with_app(App::take_tray_update)
    {
        match Tray::new(status, user_paused, build_panel, handle_action) {
            Ok(tray) => TRAY.with(|cell| *cell.borrow_mut() = Some(tray)),
            Err(err) => eprintln!("Could not create notification-area icon: {err}"),
        }
        sync_tray_from_app();
    }
    tour_once();

    loop {
        // Drain on every wake, even when a worker thread couldn't post its notification.
        drain_render_events();
        drain_ipc();
        drain_login();
        let mut msg = MSG::default();
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if status.0 <= 0 {
            if status.0 == -1 {
                eprintln!("GetMessageW failed: {:?}", unsafe { GetLastError() });
            }
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    shutdown_app(false, ExitKind::UserQuit);
    drop(control_window);
    Ok(())
}

struct BuiltOverlays {
    monitors: Vec<NewMonitor>,
    windows: Vec<OverlayWindow>,
    rects: Vec<Rect>,
    keys: Vec<String>,
    active_gates: Vec<Arc<AtomicBool>>,
}

fn build_overlays(specs: &[MonitorSpec], screens_off: &[String]) -> BuiltOverlays {
    let mut built = BuiltOverlays {
        monitors: Vec::with_capacity(specs.len()),
        windows: Vec::with_capacity(specs.len()),
        rects: Vec::with_capacity(specs.len()),
        keys: Vec::with_capacity(specs.len()),
        active_gates: Vec::with_capacity(specs.len()),
    };
    for (index, spec) in specs.iter().enumerate() {
        match OverlayWindow::new(spec.overlay_rect) {
            Ok(window) => {
                let active_gate = Arc::new(AtomicBool::new(false));
                let enabled = !screens_off.iter().any(|k| k == &spec.key);
                built.monitors.push(NewMonitor {
                    key: Arc::from(spec.key.as_str()),
                    monitor: spec.monitor,
                    taskbar: spec.taskbar,
                    window: UiWindow::new(window.hwnd()),
                    size: window.rect().size(),
                    active_gate: Arc::clone(&active_gate),
                    enabled,
                });
                built.windows.push(window);
                built.rects.push(spec.pixel_rect);
                built.keys.push(spec.key.clone());
                built.active_gates.push(active_gate);
            }
            Err(err) => {
                eprintln!(
                    "Could not create overlay for monitor {index} ({}, {:?}): {err}",
                    spec.key, spec.overlay_rect
                );
            }
        }
    }
    built
}

unsafe extern "system" fn control_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED_MSG.load(Relaxed);
    if taskbar_created != 0 && msg == taskbar_created {
        // Defer out of broadcast SendMessage so out-of-process IDesktopWallpaper COM calls never
        // fail with RPC_E_CANTCALLOUT_ININPUTSYNCCALL (0x8001010D).
        UiWindow::new(hwnd).post(WM_APP_EXPLORER_RESTARTED, 0);
        return LRESULT(0);
    }
    match msg {
        WM_CLOSE => handle_action(Action::Quit),
        WM_QUERYENDSESSION => {
            if matches!(try_with_app(|app| app.store.flush()), BorrowApp::Busy) {
                defer(|d| d.flush_settings = true);
            }
            return LRESULT(1);
        }
        WM_ENDSESSION if wparam.0 != 0 => shutdown_app(true, ExitKind::from_end_session(lparam.0)),
        WM_ENDSESSION => {}
        WM_TIMECHANGE => UiWindow::new(hwnd).post(WM_APP_TIME_CHANGE, 0),
        WM_SETTINGCHANGE => {
            let section = (wparam.0 == 0).then(|| setting_section(lparam)).flatten();
            if is_wallpaper_setting_change(wparam.0, section.as_deref()) {
                // Defer out of input-synchronous SendMessage so COM calls to Explorer succeed.
                UiWindow::new(hwnd).post(WM_APP_WALLPAPER_CHECK, 0);
            } else {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
        }
        WM_APP_TRACKING_UPDATE => {
            with_tls(&TRACKING_PENDING, |flag| flag.store(false, Release));
            handle_tracking_update(false);
        }
        WM_APP_DEVICE_LOST => {
            if matches!(try_with_app(App::on_device_lost), BorrowApp::Busy) {
                defer(|d| d.device_lost = true);
            }
        }
        WM_HOTKEY => show_else(),
        WM_APP_LOGIN_RESULT => drain_login(),
        WM_APP_IPC => {
            IPC_PENDING.swap(false, AcqRel);
            drain_ipc();
        }
        WM_APP_WALLPAPER_CHECK => refresh_wallpaper_ownership(),
        WM_APP_TIME_CHANGE => handle_time_change(),
        WM_APP_EXPLORER_RESTARTED => handle_explorer_restarted(),
        WM_APP_RENDER_EVENT => drain_render_events(),
        WM_APP_OBJECTS_CHANGED => {
            if matches!(try_with_app(|_| ()), BorrowApp::Busy) {
                defer(|d| d.objects_changed = true);
            }
        }
        WM_TIMER => match wparam.0 {
            TIMER_SCREENS_REBUILD => rebuild_screens(),
            TIMER_DEVICE_RECOVERY => recover_device(),
            TIMER_FULLSCREEN_POLL => refresh_foreground(true),
            TIMER_BREAK_EXPIRY => {
                if matches!(try_with_app(|app| app.check_break(true)), BorrowApp::Busy) {
                    defer(|d| d.check_break = true);
                }
            }
            TIMER_WALLPAPER_CHANGE => advance_wallpaper_due(),
            TIMER_WALLPAPER_CHECK => refresh_wallpaper_ownership(),
            TIMER_FADE_LOOK => look_during_fade(),
            TIMER_HESPER_POLL => poll_hesper_surprise(),
            TIMER_HOME => {
                let _ = try_with_app(App::listen_for_home);
            }
            TIMER_HIDE_FOLLOW => {
                apply_timer(hwnd, TIMER_HIDE_FOLLOW, None);
                if hide::follow(TIMER_HIDE_FOLLOW, false, None) {
                    show_else();
                }
            }
            TIMER_MOTION_COVER_PAUSE => {
                if matches!(
                    try_with_app(|app| {
                        app.motion_cover_deadline = None;
                        app.set_timer(TIMER_MOTION_COVER_PAUSE, None);
                        if app.update_motion_cover() {
                            app.push_ambient(false);
                        }
                    }),
                    BorrowApp::Busy
                ) {
                    defer(|d| d.motion_cover_check = true);
                }
            }
            _ => {}
        },
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

/// While the user's pause fades the snow out, an app can still fill the screen, and by then no
/// window event tells of that.
fn look_during_fade() {
    refresh_foreground(false);
    let _ = try_with_app(|app| {
        if app.fades_until <= Instant::now() {
            app.set_timer(TIMER_FADE_LOOK, None);
        }
    });
}

/// Refreshes foreground window rect and game state, notifying `Watcher` outside any `APP` borrow.
fn refresh_foreground(poll_notification: bool) {
    let reading = read_foreground_window(std::process::id());
    let (update, state_changed) = match APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return BorrowApp::Busy;
        };
        match slot.as_mut() {
            Some(app) => {
                let was_game = app.foreground.game;
                let was_verified = app.foreground.verified_non_fullscreen;
                let update = app.update_foreground(reading);
                let state_changed = app.foreground.game != was_game
                    || app.foreground.verified_non_fullscreen != was_verified;
                BorrowApp::Ran((update, state_changed))
            }
            None => BorrowApp::Absent,
        }
    }) {
        BorrowApp::Ran(result) => result,
        BorrowApp::Busy => {
            defer(|d| {
                if poll_notification {
                    d.fullscreen_poll = true;
                } else {
                    d.tracking_update = true;
                }
            });
            return;
        }
        BorrowApp::Absent => return,
    };
    if update.ignored_own_process {
        drain_deferred();
        return;
    }
    if !poll_notification && !update.window_changed && !update.rect_changed && !state_changed {
        drain_deferred();
        return;
    }
    if update.window_changed || update.rect_changed || poll_notification {
        with_tls(&WATCHER, |watcher| {
            if update.window_changed {
                watcher.on_foreground_changed();
            } else {
                watcher.poll_notification_now();
            }
        });
    }
    if matches!(try_with_app(App::sync_pause_and_tracking), BorrowApp::Busy) {
        defer(|d| {
            if poll_notification {
                d.fullscreen_poll = true;
            } else {
                d.tracking_update = true;
            }
        });
    }
}

pub(super) fn utc_ms_to_local_time(unix_ms: u64) -> Option<LocalTime> {
    let (low, high) = unix_ms_to_filetime_ticks(unix_ms)?;
    let ft = FILETIME {
        dwLowDateTime: low,
        dwHighDateTime: high,
    };
    let mut utc = SYSTEMTIME::default();
    if let Err(err) = unsafe { FileTimeToSystemTime(&ft, &mut utc) } {
        eprintln!("FileTimeToSystemTime({unix_ms}) failed: {err}");
        return None;
    }
    let mut local = SYSTEMTIME::default();
    let mut dtzi = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let ok = (unsafe { GetDynamicTimeZoneInformation(&mut dtzi) } != TIME_ZONE_ID_INVALID
        && unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&dtzi), &utc, &mut local) }.is_ok())
        || unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut local) }
            .inspect_err(|err| {
                eprintln!("SystemTimeToTzSpecificLocalTime({unix_ms}) failed: {err}")
            })
            .is_ok();
    ok.then_some(LocalTime {
        year: local.wYear,
        month: local.wMonth,
        day: local.wDay,
        hour: local.wHour,
        minute: local.wMinute,
        second: local.wSecond,
    })
}

fn break_clock() -> Clock {
    // `GetTickCount64` includes sleep and survives restarts, matching macOS's break clock.
    Clock::new(
        SystemTime::now(),
        Some(Duration::from_millis(unsafe { GetTickCount64() })),
    )
}

pub(super) fn local_calendar_now() -> Calendar {
    let unix_ms = system_time_to_unix_ms(SystemTime::now());
    let local = LocalTime::resolve(unix_ms, utc_ms_to_local_time);
    objects::local_calendar_from_ymd(local.year, local.month, local.day, unix_ms / 1_000)
}

fn read_cursor_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.ok().map(|()| (pt.x, pt.y))
}

fn apply_timer(hwnd: HWND, id: usize, ms: Option<u32>) {
    match ms {
        Some(ms) if unsafe { SetTimer(Some(hwnd), id, ms, None) } == 0 => {
            eprintln!("SetTimer(id={id}, {ms} ms) failed");
        }
        Some(_) => {}
        None => {
            let _ = unsafe { KillTimer(Some(hwnd), id) };
        }
    }
}

/// Reads the true Windows build number via `ntdll!RtlGetVersion`.
pub(crate) fn windows_build_number() -> Option<u32> {
    type RtlGetVersionFn = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;

    let ntdll = unsafe { GetModuleHandleW(w!("ntdll.dll")) }
        .inspect_err(|err| eprintln!("GetModuleHandleW(ntdll.dll) failed: {err}"))
        .ok()?;
    let rtl_get_version: RtlGetVersionFn =
        unsafe { std::mem::transmute(GetProcAddress(ntdll, s!("RtlGetVersion"))?) };
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let status = unsafe { rtl_get_version(&mut info) };
    (status == 0).then_some(info.dwBuildNumber).or_else(|| {
        eprintln!("RtlGetVersion failed with NTSTATUS 0x{:08X}", status as u32);
        None
    })
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

fn open_process_limited(pid: u32) -> Option<OwnedHandle> {
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(OwnedHandle)
}

fn query_process_image_path(pid: u32) -> Option<String> {
    let process = open_process_limited(pid)?;
    let mut cap = 512usize;
    while cap <= 32_768 {
        let mut wide = vec![0u16; cap];
        let mut len = wide.len() as u32;
        match unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(wide.as_mut_ptr()),
                &mut len,
            )
        } {
            Ok(()) => {
                return Some(String::from_utf16_lossy(
                    &wide[..(len as usize).min(wide.len())],
                ));
            }
            Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => cap *= 2,
            Err(_) => return None,
        }
    }
    None
}

fn query_process_created_ticks(pid: u32) -> Option<u64> {
    let process = open_process_limited(pid)?;
    let (mut creation, mut exit, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user) }
        .ok()
        .map(|()| (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime))
}

fn snapshot_processes() -> Vec<ProcessEntry> {
    let Ok(raw) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    let snapshot = OwnedHandle(raw);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut entries = Vec::with_capacity(128);
    if unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_err() {
        return entries;
    }
    loop {
        let nul = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        entries.push(ProcessEntry {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
            exe_name: String::from_utf16_lossy(&entry.szExeFile[..nul]),
        });
        if unsafe { Process32NextW(snapshot.0, &mut entry) }.is_err() {
            break;
        }
    }
    entries
}

fn is_foreground_game(cache: &mut GameCache, pid: u32, own_pid: u32) -> bool {
    cache.lookup_or_classify(pid, own_pid, query_process_created_ticks, |created| {
        classify_foreground_game(
            pid,
            own_pid,
            query_process_image_path,
            snapshot_processes,
            |p| {
                if p == pid {
                    created
                } else {
                    query_process_created_ticks(p)
                }
            },
        )
    })
}

fn dwm_attr<T: Default>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    unsafe { DwmGetWindowAttribute(hwnd, attr, (&raw mut value).cast(), size_of::<T>() as u32) }
        .ok()
        .map(|()| value)
}

fn read_layered_alpha(hwnd: HWND) -> Option<u8> {
    let mut alpha = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    let ok = unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) };
    (ok.is_ok() && (flags.0 & LWA_ALPHA.0) != 0).then_some(alpha)
}

fn read_foreground_window(own_pid: u32) -> ForegroundReading {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return ForegroundReading::default();
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if tid == 0 || pid == 0 {
        return ForegroundReading::default();
    }
    let mut reading = ForegroundReading {
        hwnd_id: handle_to_u32(hwnd.0 as usize),
        pid,
        iconic: false,
        rect: None,
        verified_non_fullscreen: false,
    };
    if pid == own_pid {
        return reading;
    }
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        reading.iconic = true;
        reading.verified_non_fullscreen = unsafe { IsWindow(Some(hwnd)) }.as_bool();
        return reading;
    }
    let (rect, verified_non_fullscreen) = read_foreground_rect(hwnd, pid, own_pid);
    reading.rect = rect;
    reading.verified_non_fullscreen = verified_non_fullscreen;
    reading
}

fn read_foreground_rect(hwnd: HWND, pid: u32, own_pid: u32) -> (Option<Rect>, bool) {
    unsafe { SetLastError(NO_ERROR) };
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if style == 0 && unsafe { GetLastError() } != NO_ERROR {
        return (None, false);
    }
    if is_framed_maximised(style) {
        return (None, true);
    }
    unsafe { SetLastError(NO_ERROR) };
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if ex_style == 0 && unsafe { GetLastError() } != NO_ERROR {
        return (None, false);
    }
    let mut class_buf = [0u16; 256];
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    if class_len <= 0 {
        return (None, false);
    }
    let class_len = (class_len as usize).min(class_buf.len());
    let class_name = String::from_utf16_lossy(&class_buf[..class_len]);
    if is_candidate_ignored(pid, own_pid, style, ex_style, &class_name) {
        return (None, true);
    }
    if dwm_attr::<u32>(hwnd, DWMWA_CLOAKED).is_some_and(|c| c != 0) {
        return (None, true);
    }
    if (ex_style & WS_EX_LAYERED.0) != 0 && read_layered_alpha(hwnd) == Some(0) {
        return (None, true);
    }
    // Prefer extended frame bounds so maximised windows stop above the taskbar.
    let Some(raw) = dwm_attr::<RECT>(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS).or_else(|| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|()| r)
    }) else {
        return (None, false);
    };
    let width = f64::from(raw.right.saturating_sub(raw.left));
    let height = f64::from(raw.bottom.saturating_sub(raw.top));
    if width > 0.0 && height > 0.0 {
        (
            Some(Rect::new(
                f64::from(raw.left),
                f64::from(raw.top),
                width,
                height,
            )),
            true,
        )
    } else {
        (None, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_smoke_build_number_com_and_foreground_queries_succeed() {
        let build = windows_build_number().expect("RtlGetVersion build number");
        assert!(build > 0);
        let _ = window_corner_radius(build);

        let _com = ComApartment::enter_sta()
            .inspect_err(|err| eprintln!("{err}"))
            .ok();
        let pid = std::process::id();
        let _ = read_foreground_window(pid);
        assert!(utc_ms_to_local_time(break_clock().unix_ms).is_some());
        assert!(query_process_image_path(pid).is_some());
        assert!(query_process_created_ticks(pid).is_some());
        assert!(snapshot_processes().iter().any(|entry| entry.pid == pid));
        let mut cache = GameCache::default();
        assert!(!is_foreground_game(&mut cache, pid, pid));
        let self_as_other = is_foreground_game(&mut cache, pid, 0);
        assert_eq!(is_foreground_game(&mut cache, pid, 0), self_as_other);
    }
}
