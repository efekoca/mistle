//! Dedicated Direct3D 11 render thread for the Windows agent.
//!
//! Owns the single `Gpu` (and its immediate `ID3D11DeviceContext`), every monitor's `Surface`,
//! `Scene`, `Snow` and reusable local `Snapshot`, plus the cross-monitor pile `Ledger` and `Clock`.

use std::ffi::c_void;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use effects_core::cat::{CatTiming, IdleSample};
use effects_core::hesper_schedule;
use effects_core::ipc::server::Client;
use effects_core::objects::PlacementError;
use effects_core::panel::Event;
use effects_core::plow::Plow;
use effects_core::retry::RetryBackoff;
use effects_core::screens::Snapshot;
use effects_core::visit::{Arrival, Plan, Visit};
use effects_core::weather::Weather;
use effects_core::{ObjectLayer, Rect, SnowmanStyle, tr};
use effects_render::piles::Ledger;
use effects_render::{Params, Snow, cat, object_windows};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, LPARAM, POINT, WAIT_FAILED, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Buffer;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, INFINITE, SetEvent, SetThreadInformation, SetThreadPriority,
    THREAD_POWER_THROTTLING_CURRENT_VERSION, THREAD_POWER_THROTTLING_EXECUTION_SPEED,
    THREAD_POWER_THROTTLING_STATE, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
    ThreadPowerThrottling, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT, TranslateMessage, WM_QUIT,
};

use super::win::{local_calendar_now, utc_ms_to_local_time};
use super::{
    LocalTime, SnowConfig, WindState, apply_pointer, apply_snow_config, create_snow, defer_step,
    prepare_resume_step, sync_tracking_counters, system_time_to_unix_ms,
};
use crate::geometry::{Monitor, PixelSnapshot};
use crate::gpu::Gpu;
use crate::objects::{DesktopStore, HitArea, hover_due, system_idle_duration};
use crate::overlay::paint::PaintCheck;
use crate::overlay::replacement::PendingLayout;
use crate::overlay::shutdown::{Wake, wait_for_exit};
use crate::overlay::{
    self, Clock, DeviceLossSignal, Fade, GateDecision, MonitorWaitState, PresentStatus, RenderWait,
    SCENE_RETRY, SURFACE_RETRY, Surface, SurfaceCheck, SurfaceSize, Tick, WaitOutcome,
    evaluate_frame_gate, plan_render_wait, set_paint_handler, wait_ns_to_timeout_ms,
};
use crate::scene::{PileCopy, Scene, cat::KeptResident, plow};
use crate::stats::{COUNTERS, since_start};
use crate::tracking::{SharedSnapshot, TrackingCounters};

/// Non-owning handle. Window creation and destruction stay on the UI thread.
#[derive(Clone, Copy)]
pub(super) struct UiWindow(usize);

impl UiWindow {
    pub fn new(hwnd: HWND) -> Self {
        Self(hwnd.0 as usize)
    }

    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }

    pub fn post(self, msg: u32, wparam: usize) {
        let _ = self.try_post(msg, wparam);
    }

    pub fn try_post(self, msg: u32, wparam: usize) -> bool {
        let hwnd = self.hwnd();
        if hwnd.0.is_null() {
            return false;
        }
        // Post only integers so no borrowed data can outlive the sender.
        match unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wparam), LPARAM(0)) } {
            Ok(()) => true,
            Err(err) => {
                eprintln!("PostMessageW({msg:#x}) to control window failed: {err}");
                false
            }
        }
    }
}

pub(super) struct NewMonitor {
    pub key: Arc<str>,
    pub monitor: Monitor,
    pub taskbar: Option<Rect>,
    pub window: UiWindow,
    pub size: SurfaceSize,
    pub active_gate: Arc<AtomicBool>,
    pub enabled: bool,
}

type LayoutSlot = Arc<PendingLayout<NewMonitor>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SnowballCommand {
    Make { x: f64 },
    Stack,
    Separate,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FormedSnowman {
    pub at: SystemTime,
    pub balls: usize,
    pub style: SnowmanStyle,
    pub weather: Weather,
}

pub(super) enum RenderEvent {
    SurfacesDropped(usize),
    CatUnavailable,
    Hover {
        active_gate: Arc<AtomicBool>,
        key: Arc<str>,
        monitor: Monitor,
        area: Option<(HitArea, ObjectLayer)>,
    },
    ObjectsChanged {
        save_now: bool,
        formed_snowman: Option<FormedSnowman>,
    },
    SnowballActionFailed {
        from: Option<Client>,
        reason: &'static str,
    },
    EventStatusChanged {
        event: Event,
        covered: bool,
    },
    EventFailed {
        from: Option<Client>,
        request: Event,
        reason: &'static str,
    },
    HesperStarted,
    ToyPlayed {
        key: String,
    },
}

/// A visit nobody asked for, and when the user was seen to be away.
pub(super) struct Surprise {
    pub preferred: Option<String>,
    pub read_at: Instant,
}

/// As on the Mac: later than this the user may be back.
const SURPRISE_MAX_AGE: Duration = Duration::from_millis(500);
/// Whether the power allows them, ahead of the configuration that waits in the queue.
static SURPRISES: AtomicBool = AtomicBool::new(false);

pub(super) enum RenderCommand {
    UpdateConfig(SnowConfig),
    /// Where it `fades`, the snow falls on for a moment, since only the user stops it.
    SetActive {
        active: Vec<bool>,
        fades: Vec<bool>,
    },
    SnowfallStopped,
    SetEnabled(Vec<bool>),
    UpdateTaskbars(Vec<super::TaskbarLayout>),
    ReplaceMonitors(LayoutSlot),
    InstallGpu {
        gpu: Gpu,
        layout: LayoutSlot,
        config: SnowConfig,
    },
    StartEvent {
        request: Event,
        from: Option<Client>,
        surprise: Option<Surprise>,
    },
    EndVisit,
    CheckVisitPath,
    NoticeReturn,
    RemoveCat,
    SnowballAction {
        key: String,
        kind: SnowballCommand,
        from: Option<Client>,
    },
}

struct WakeEvent {
    event: HANDLE,
    stopping: AtomicBool,
}

// SAFETY: Win32 event kernel handles are thread-safe to signal, wait on, and close.
unsafe impl Send for WakeEvent {}
unsafe impl Sync for WakeEvent {}

impl WakeEvent {
    fn new() -> Result<Self, String> {
        // SAFETY: Auto-reset, initially unsignaled unnamed event.
        let handle = unsafe { CreateEventW(None, false, false, None) }
            .map_err(|err| format!("CreateEventW for render wake failed: {err}"))?;
        Ok(Self {
            event: handle,
            stopping: AtomicBool::new(false),
        })
    }

    fn stopping(&self) -> bool {
        self.stopping.load(Acquire)
    }

    fn signal(&self) {
        // SAFETY: `self.event` is a valid event handle owned by this `WakeEvent`.
        if let Err(err) = unsafe { SetEvent(self.event) } {
            eprintln!("SetEvent on render wake failed: {err}");
        }
    }

    fn wait_infinite(&self) {
        // SAFETY: `self.event` is a valid event handle owned by this `WakeEvent`.
        let status = unsafe { WaitForSingleObject(self.event, INFINITE) };
        if status != WAIT_OBJECT_0 {
            eprintln!(
                "WaitForSingleObject on render wake returned unexpected status {}",
                status.0
            );
        }
    }

    fn wait_timeout(&self, timeout_ms: u32) {
        // SAFETY: `self.event` is a valid event handle owned by this `WakeEvent`.
        let status = unsafe { WaitForSingleObject(self.event, timeout_ms) };
        if status != WAIT_OBJECT_0 && status != WAIT_TIMEOUT {
            eprintln!(
                "WaitForSingleObject on render wake ({timeout_ms} ms) returned unexpected status {}",
                status.0
            );
        }
    }
}

impl Drop for WakeEvent {
    fn drop(&mut self) {
        if !self.event.is_invalid() {
            // SAFETY: `self.event` is owned exclusively by this `WakeEvent` and closed once on drop.
            let _ = unsafe { CloseHandle(self.event) };
        }
    }
}

/// UI-thread handle to the background Direct3D 11 render thread.
pub(super) struct RenderThread {
    tx: mpsc::Sender<RenderCommand>,
    pending: LayoutSlot,
    wake: Arc<WakeEvent>,
    /// Shared flag set when the render thread drops its GPU after device loss and cleared on
    /// `InstallGpu`.
    device_lost: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RenderThread {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        gpu: Gpu,
        monitors: Vec<NewMonitor>,
        config: SnowConfig,
        window_corner_radius: f32,
        snapshot: SharedSnapshot,
        desktop: Arc<DesktopStore>,
        tracking_counters: Arc<TrackingCounters>,
        tracking_base: (u64, u64),
        ui_window: UiWindow,
        msg_device_lost: u32,
        msg_render_event: u32,
    ) -> Result<(Self, mpsc::Receiver<RenderEvent>), String> {
        SURPRISES.store(config.surprises, Release);
        let clock = Clock::new(config.fps).map_err(|err| format!("frame clock setup: {err}"))?;
        let wake = Arc::new(WakeEvent::new()?);
        let thread_wake = Arc::clone(&wake);
        let paint = PaintCheck::default();
        let paint_wake = Arc::clone(&wake);
        let on_paint = paint.notifier(move || paint_wake.signal());
        let device_lost = Arc::new(AtomicBool::new(false));
        let thread_device_lost = Arc::clone(&device_lost);
        let (tx, rx) = mpsc::channel::<RenderCommand>();
        let (event_tx, event_rx) = mpsc::channel::<RenderEvent>();
        // Initially paused until the UI supplies the first SetActive decision.
        let pending = Arc::new(PendingLayout::initial(monitors, Vec::new()));
        let initial = Arc::clone(&pending);

        let handle = thread::Builder::new()
            .name("mistle-render".to_owned())
            .spawn(move || {
                let mut state = RenderState::new(
                    gpu,
                    initial,
                    config,
                    window_corner_radius,
                    clock,
                    snapshot,
                    desktop,
                    tracking_counters,
                    tracking_base,
                    ui_window,
                    msg_device_lost,
                    msg_render_event,
                    rx,
                    event_tx,
                    thread_wake,
                    paint,
                    thread_device_lost,
                );
                state.run();
            })
            .map_err(|err| format!("failed to spawn render thread: {err}"))?;

        set_paint_handler(Some(Box::new(on_paint)));
        Ok((
            Self {
                tx,
                pending,
                wake,
                device_lost,
                thread: Some(handle),
            },
            event_rx,
        ))
    }

    /// Returns true if the old windows need a render-thread acknowledgement before destruction.
    pub fn replace_monitors(
        &self,
        generation: usize,
        monitors: Vec<NewMonitor>,
        active: Vec<bool>,
    ) -> bool {
        if !self.pending.submit(generation, monitors, active) {
            return false;
        }
        self.send(RenderCommand::ReplaceMonitors(Arc::clone(&self.pending)));
        true
    }

    pub fn install_gpu(
        &mut self,
        gpu: Gpu,
        monitors: Vec<NewMonitor>,
        active: Vec<bool>,
        config: SnowConfig,
    ) {
        // A late command for the lost device must never claim the new windows.
        self.pending = Arc::new(PendingLayout::initial(monitors, active));
        self.send(RenderCommand::InstallGpu {
            gpu,
            layout: Arc::clone(&self.pending),
            config,
        });
    }

    pub fn send(&self, cmd: RenderCommand) {
        if let RenderCommand::UpdateConfig(config) | RenderCommand::InstallGpu { config, .. } = &cmd
        {
            SURPRISES.store(config.surprises, Release);
        }
        // Keep layout-relative updates with the windows they describe.
        if let Some(layout) = self.pending.lock().as_mut() {
            match cmd {
                RenderCommand::SetActive { active, .. } => {
                    layout.active = active;
                    return;
                }
                RenderCommand::SetEnabled(enabled) => {
                    for (mon, on) in layout.monitors.iter_mut().zip(enabled) {
                        mon.enabled = on;
                    }
                    return;
                }
                RenderCommand::UpdateTaskbars(taskbars) => {
                    for (mon, taskbar) in layout.monitors.iter_mut().zip(taskbars) {
                        mon.monitor.work_area = taskbar.work_area;
                        mon.taskbar = taskbar.surface;
                    }
                    return;
                }
                _ => {}
            }
        }
        if self.tx.send(cmd).is_ok() {
            self.wake.signal();
        }
    }

    /// True while the render thread has released its GPU after device loss and awaits `InstallGpu`.
    #[allow(dead_code)]
    pub fn is_device_lost(&self) -> bool {
        self.device_lost.load(Acquire)
    }

    /// Asks the thread to end without waiting for it.
    pub fn stop(&self) {
        set_paint_handler(None);
        self.wake.stopping.store(true, Release);
        self.wake.signal();
    }

    pub fn shutdown(&mut self) -> bool {
        let Some(handle) = self.thread.take() else {
            return true;
        };
        self.stop();
        let start = Instant::now();
        let thread = HANDLE(handle.as_raw_handle());
        if !wait_for_exit(
            || start.elapsed(),
            |ms| pump_shutdown(thread, ms),
            |code| unsafe { PostQuitMessage(code) },
        ) {
            return false;
        }
        if handle.join().is_err() {
            eprintln!("render thread panicked during shutdown");
        }
        true
    }
}

fn pump_shutdown(thread: HANDLE, timeout_ms: u32) -> Wake {
    // The JoinHandle owns the thread handle for the entire wait.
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
            eprintln!("Render shutdown wait failed: {:?}", unsafe {
                GetLastError()
            });
            return Wake::Failed;
        }
        input if input.0 == WAIT_OBJECT_0.0 + 1 => {}
        other => {
            eprintln!("Unexpected render shutdown wait status: {other:?}");
            return Wake::Failed;
        }
    }

    // Peek dispatches sent messages. Remove at most one queued message per deadline check.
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

impl Drop for RenderThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Elevates `mistle-render` above normal priority and opts out of Windows 11 EcoQoS while
/// actively rendering, restoring normal power-managed scheduling whenever paused.
#[derive(Default)]
struct RenderThreadQos {
    elevated: bool,
}

impl RenderThreadQos {
    fn set_elevated(&mut self, elevated: bool) {
        if self.elevated == elevated {
            return;
        }
        self.elevated = elevated;
        // SAFETY: `GetCurrentThread` returns a pseudo-handle valid for the calling thread.
        let thread = unsafe { GetCurrentThread() };
        let priority = if elevated {
            THREAD_PRIORITY_ABOVE_NORMAL
        } else {
            THREAD_PRIORITY_NORMAL
        };
        let _ = unsafe { SetThreadPriority(thread, priority) };

        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: if elevated {
                THREAD_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
            StateMask: 0,
        };
        // SAFETY: `state` is a valid `THREAD_POWER_THROTTLING_STATE` matching `ThreadPowerThrottling`.
        let _ = unsafe {
            SetThreadInformation(
                thread,
                ThreadPowerThrottling,
                (&raw const state).cast::<c_void>(),
                size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
            )
        };
    }
}

struct MonitorRender {
    // A failed surface must not shift subsequent UI pause and taskbar updates.
    ui_index: usize,
    key: Arc<str>,
    enabled: bool,
    monitor: Monitor,
    taskbar: Option<Rect>,
    surface: Surface,
    show_retry: RetryBackoff,
    hide_retry: RetryBackoff,
    scene: Option<Scene>,
    scene_retry: RetryBackoff,
    snow: Snow,
    plow: Plow,
    visit: Visit,
    hover: Option<(HitArea, f64)>,
    previous_pointer: Option<[f64; 2]>,
    pace: crate::overlay::clock::MonitorPace,
    last_layer: ObjectLayer,
    applied_config: SnowConfig,
    applied_fps: f32,
    applied_weather: Weather,
    local: Snapshot,
    active: bool,
    /// Shared with the UI thread so pauses cut an in-progress frame short immediately.
    active_gate: Arc<AtomicBool>,
    /// When the overlay will have faded out.
    leaving: Option<u64>,
    /// Interrupted step awaiting GPU replay via `Ledger::retry` before the next `Snow::step`.
    pending_step: Option<Params>,
    /// QPC timestamp (ns) of the last presented frame on this monitor; cleared on pause or FPS
    /// change so resuming is not counted as a late commit interval.
    last_commit_ns: Option<u64>,
}

impl MonitorRender {
    fn running_event(&self) -> Option<Event> {
        if self.plow.running() {
            Some(Event::Plow)
        } else if self.visit.running() {
            Some(Event::Hesper)
        } else {
            None
        }
    }

    fn can_run(&self) -> bool {
        evaluate_frame_gate(self.active, self.active_gate.load(Acquire)) == GateDecision::Proceed
    }

    fn lingers(&self) -> bool {
        !self.active && !self.surface.is_hidden()
    }

    /// Takes the last frame of an inactive monitor down, or tries again when that failed. The
    /// error is the reason of a device loss.
    fn hide(&mut self, gpu: Option<&Gpu>, now_ns: u64) -> Result<(), String> {
        if !self.lingers() || !self.hide_retry.is_due(now_ns) {
            return Ok(());
        }
        let Err(err) = self.surface.hide() else {
            self.hide_retry.reset();
            return Ok(());
        };
        if let Some(reason) = surface_device_loss(&err, gpu) {
            return Err(reason);
        }
        eprintln!("Surface::hide failed on monitor {}: {err}", self.ui_index);
        self.hide_retry.record_failure(now_ns);
        Ok(())
    }

    /// Lets the overlay fade out while the snow falls on. False once it has, and when there is
    /// nothing to fade.
    fn fade_out(&mut self, now_ns: u64) -> bool {
        if let Some(until) = self.leaving {
            return now_ns < until;
        }
        if !self.active || self.scene.is_none() || self.surface.is_hidden() {
            return false;
        }
        if let Err(err) = self.surface.fade_out(now_ns) {
            eprintln!(
                "Surface::fade_out failed on monitor {}: {err}",
                self.ui_index
            );
            return false;
        }
        self.leaving = Some(now_ns + Fade::NS);
        true
    }

    fn wait_state(&self) -> MonitorWaitState {
        let lingers = self.lingers();
        let retry = if lingers {
            &self.hide_retry
        } else {
            &self.scene_retry
        };
        MonitorWaitState {
            active: self.active,
            gate_open: self.leaving.is_some() || self.active_gate.load(Acquire),
            has_scene: self.scene.is_some(),
            lingers,
            next_retry_ns: retry.next_retry_ns(),
        }
    }

    fn cancel_paused_tick(&mut self) {
        self.snow.hide_pointer();
        self.last_commit_ns = None;
        COUNTERS.paused_ticks.fetch_add(1, Relaxed);
    }
}

struct RenderState {
    gpu: Option<Gpu>,
    monitors: Vec<MonitorRender>,
    /// Monitors, by their place in the layout, whose surface was refused and is tried again.
    refused: Vec<(usize, NewMonitor)>,
    refused_retry: RetryBackoff,
    /// The monitors the last pause decision left on, and whether the others may fade out.
    active: Vec<bool>,
    fades: Vec<bool>,
    kept_cat: Option<KeptResident>,
    ledger: Ledger<ID3D11Buffer>,
    surface_check: SurfaceCheck,
    paint: PaintCheck,
    config: SnowConfig,
    wind: WindState,
    cat_hour: cat::HourCache,
    window_corner_radius: f32,
    clock: Clock,
    shared_snapshot: SharedSnapshot,
    desktop: Arc<DesktopStore>,
    tracking_counters: Arc<TrackingCounters>,
    tracking_base: (u64, u64),
    global_snapshot: PixelSnapshot,
    window_ids: Vec<u32>,
    ui_window: UiWindow,
    msg_device_lost: u32,
    msg_render_event: u32,
    rx: mpsc::Receiver<RenderCommand>,
    event_tx: mpsc::Sender<RenderEvent>,
    current_event: Event,
    covered_visit: bool,
    wake: Arc<WakeEvent>,
    qos: RenderThreadQos,
    device_lost: Arc<AtomicBool>,
    loss_signal: DeviceLossSignal,
}

impl RenderState {
    #[allow(clippy::too_many_arguments)]
    fn new(
        gpu: Gpu,
        initial: LayoutSlot,
        config: SnowConfig,
        window_corner_radius: f32,
        clock: Clock,
        shared_snapshot: SharedSnapshot,
        desktop: Arc<DesktopStore>,
        tracking_counters: Arc<TrackingCounters>,
        tracking_base: (u64, u64),
        ui_window: UiWindow,
        msg_device_lost: u32,
        msg_render_event: u32,
        rx: mpsc::Receiver<RenderCommand>,
        event_tx: mpsc::Sender<RenderEvent>,
        wake: Arc<WakeEvent>,
        paint: PaintCheck,
        device_lost: Arc<AtomicBool>,
    ) -> Self {
        let mut state = Self {
            gpu: Some(gpu),
            monitors: Vec::new(),
            refused: Vec::new(),
            refused_retry: RetryBackoff::REFUSED,
            active: Vec::new(),
            fades: Vec::new(),
            kept_cat: None,
            ledger: Ledger::default(),
            surface_check: SurfaceCheck::new(),
            paint,
            config,
            wind: WindState::new(),
            cat_hour: cat::HourCache::new(),
            window_corner_radius,
            clock,
            shared_snapshot,
            desktop,
            tracking_counters,
            tracking_base,
            global_snapshot: PixelSnapshot::default(),
            window_ids: Vec::with_capacity(64),
            ui_window,
            msg_device_lost,
            msg_render_event,
            rx,
            event_tx,
            current_event: Event::Idle,
            covered_visit: false,
            wake,
            qos: RenderThreadQos::default(),
            device_lost,
            loss_signal: DeviceLossSignal::Healthy,
        };
        state.build_monitors(initial);
        state
    }

    fn emit(&self, ev: RenderEvent) {
        emit_event(&self.event_tx, self.ui_window, self.msg_render_event, ev);
    }

    fn sync_event_status(&mut self) {
        let next_event = self
            .monitors
            .iter()
            .find_map(MonitorRender::running_event)
            .unwrap_or(Event::Idle);
        let covered = next_event == Event::Hesper
            && self
                .monitors
                .iter()
                .any(|m| m.visit.running() && m.visit.covered());
        if self.current_event == Event::Plow && next_event != Event::Plow {
            self.desktop.finish_plow();
        }
        if next_event != self.current_event || covered != self.covered_visit {
            self.current_event = next_event;
            self.covered_visit = covered;
            self.emit(RenderEvent::EventStatusChanged {
                event: next_event,
                covered,
            });
        }
    }

    fn remove_cat_from_all(&mut self) {
        self.kept_cat = None;
        for mon in &mut self.monitors {
            if let Some(scene) = mon.scene.as_mut() {
                scene.remove_cat();
            }
        }
    }

    fn run(&mut self) {
        loop {
            if self.drain_commands() {
                break;
            }
            let Some(gpu) = &self.gpu else {
                self.qos.set_elevated(false);
                let now_ns = self.clock.now_ns();
                if self.loss_signal.should_repost(now_ns) {
                    let posted = self.post_device_lost();
                    self.loss_signal
                        .on_repost_attempt(self.clock.now_ns(), posted);
                }
                match self.loss_signal.wait_ns(self.clock.now_ns()) {
                    Some(wait_ns) => self.wake.wait_timeout(wait_ns_to_timeout_ms(wait_ns)),
                    None => self.wake.wait_infinite(),
                }
                continue;
            };
            let now_ns = self.clock.now_ns();
            if let Err(reason) = self.paint.poll(now_ns, || {
                gpu.dcomp()
                    .with(|device| unsafe { device.CheckDeviceState() })
                    .map(|valid| valid.as_bool())
            }) {
                self.handle_device_loss(&reason);
                continue;
            }
            let hidden = self
                .monitors
                .iter_mut()
                .try_for_each(|mon| mon.hide(Some(gpu), now_ns));
            if let Err(reason) = hidden {
                self.handle_device_loss(&reason);
                continue;
            }
            if (self.monitors.iter()).any(|mon| mon.leaving.is_some_and(|until| until <= now_ns)) {
                self.apply_active();
                continue;
            }
            if !self.refused.is_empty() && self.refused_retry.is_due(now_ns) {
                self.add_refused();
                self.apply_active();
                continue;
            }
            let waiting = (!self.refused.is_empty()).then(|| MonitorWaitState {
                active: true,
                gate_open: true,
                has_scene: false,
                lingers: false,
                next_retry_ns: self.refused_retry.next_retry_ns(),
            });
            match plan_render_wait(
                self.monitors
                    .iter()
                    .map(MonitorRender::wait_state)
                    .chain(waiting),
                self.surface_check.is_pending() || self.paint.pending(),
                now_ns,
            ) {
                RenderWait::SleepUntilCommand => {
                    self.qos.set_elevated(false);
                    self.wake.wait_infinite();
                    continue;
                }
                RenderWait::Retry { wait_ns: 0 } => {
                    self.qos.set_elevated(false);
                    self.try_init_due_scenes(now_ns);
                    continue;
                }
                RenderWait::Retry { wait_ns } => {
                    self.qos.set_elevated(false);
                    self.wake.wait_timeout(wait_ns_to_timeout_ms(wait_ns));
                    continue;
                }
                RenderWait::FrameClock => {}
            }
            let was_active = self.any_active();
            self.qos.set_elevated(was_active);
            match self.clock.wait_next_or(self.wake.event) {
                WaitOutcome::Woken => continue,
                WaitOutcome::Tick(tick) => {
                    if self.drain_commands() {
                        break;
                    }
                    let Some(gpu) = self.gpu.as_ref() else {
                        continue;
                    };
                    if !self.any_active() {
                        self.qos.set_elevated(false);
                        if self.surface_check.is_pending()
                            && let Err(loss) = self.surface_check.poll_into_stats(gpu)
                        {
                            self.handle_device_loss(&loss.to_string());
                            continue;
                        }
                        if was_active {
                            COUNTERS.paused_ticks.fetch_add(1, Relaxed);
                        }
                        continue;
                    }
                    self.qos.set_elevated(true);
                    self.render_tick(tick);
                }
            }
        }
        self.qos.set_elevated(false);
        self.release_gpu_objects();
    }

    fn try_init_due_scenes(&mut self, now_ns: u64) {
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };
        let mut created = false;
        let mut device_lost: Option<String> = None;

        for (screen_index, mon) in self.monitors.iter_mut().enumerate() {
            if mon.scene.is_some() {
                continue;
            }
            match evaluate_frame_gate(mon.active, mon.active_gate.load(Acquire)) {
                GateDecision::SkipInactive => continue,
                GateDecision::CancelPaused => {
                    mon.cancel_paused_tick();
                    continue;
                }
                GateDecision::Proceed => {}
            }
            match ensure_scene(mon, screen_index, gpu, &self.clock, now_ns) {
                SceneInit::Ready => created = true,
                SceneInit::BackedOff => {}
                SceneInit::DeviceLost(reason) => {
                    device_lost = Some(reason);
                    break;
                }
            }
        }

        if let Some(reason) = device_lost {
            self.handle_device_loss(&reason);
        } else if created {
            self.clock.reset();
        }
    }

    fn any_active(&self) -> bool {
        self.monitors.iter().any(|m| m.active)
    }

    /// Drains all queued commands; returns `true` if shutdown was requested.
    fn drain_commands(&mut self) -> bool {
        while !self.wake.stopping()
            && let Ok(cmd) = self.rx.try_recv()
        {
            match cmd {
                RenderCommand::UpdateConfig(next) => {
                    if self.config.cat_enabled && !next.cat_enabled {
                        self.remove_cat_from_all();
                    } else if self.config.cozy_box && !next.cozy_box {
                        for mon in &mut self.monitors {
                            if let Some(scene) = &mut mon.scene {
                                scene.set_cozy_box(None, 1., false, false);
                            }
                        }
                    }
                    if self.clock.fps() != next.fps {
                        self.clock.set_fps(next.fps);
                        let effective_fps = self.clock.effective_fps();
                        for mon in &mut self.monitors {
                            mon.snow.set_fps(effective_fps);
                            mon.applied_fps = effective_fps;
                            mon.last_commit_ns = None;
                        }
                    }
                    self.config = next;
                }
                RenderCommand::SnowfallStopped => {
                    if let Some(kept) = &mut self.kept_cat {
                        kept.resident.cat.notify_snowfall_stopped();
                    }
                    for mon in &mut self.monitors {
                        if let Some(scene) = &mut mon.scene {
                            scene.notify_cat_snowfall_stopped();
                        }
                    }
                }
                RenderCommand::SetActive { active, fades } => {
                    self.active = active;
                    self.fades = fades;
                    self.apply_active();
                }
                RenderCommand::SetEnabled(enabled) => {
                    for (ui_index, item) in &mut self.refused {
                        item.enabled = enabled.get(*ui_index).copied().unwrap_or(false);
                    }
                    for mon in &mut self.monitors {
                        let is_enabled = enabled.get(mon.ui_index).copied().unwrap_or(false);
                        mon.enabled = is_enabled;
                        if !is_enabled && let Some(scene) = mon.scene.as_mut() {
                            scene.remove_cat();
                        }
                    }
                    self.discard_missing_cat();
                }
                RenderCommand::UpdateTaskbars(taskbars) => {
                    for (ui_index, item) in &mut self.refused {
                        let bar = taskbars.get(*ui_index).copied().unwrap_or_default();
                        item.monitor.work_area = bar.work_area;
                        item.taskbar = bar.surface;
                    }
                    for mon in &mut self.monitors {
                        let bar = taskbars.get(mon.ui_index).copied().unwrap_or_default();
                        mon.monitor.work_area = bar.work_area;
                        mon.taskbar = bar.surface;
                    }
                }
                RenderCommand::ReplaceMonitors(layout) => self.build_monitors(layout),
                RenderCommand::InstallGpu {
                    gpu,
                    layout,
                    config,
                } => {
                    self.release_gpu_objects();
                    if self.clock.fps() != config.fps {
                        self.clock.set_fps(config.fps);
                    }
                    self.config = config;
                    self.gpu = Some(gpu);
                    self.device_lost.store(false, Release);
                    self.loss_signal.on_gpu_installed();
                    self.build_monitors(layout);
                }
                RenderCommand::StartEvent {
                    request,
                    from,
                    surprise,
                } => self.handle_start_event(request, from, surprise.as_ref()),
                RenderCommand::EndVisit => {
                    for mon in &mut self.monitors {
                        if mon.visit.running() {
                            if mon.can_run() {
                                mon.visit.end();
                            } else {
                                cancel_monitor_events(mon);
                            }
                        }
                    }
                    self.sync_event_status();
                }
                RenderCommand::CheckVisitPath => {
                    if self.current_event == Event::Hesper {
                        if let Ok(guard) = self.shared_snapshot.lock() {
                            self.global_snapshot.clone_from(&guard);
                        }
                        for mon in &mut self.monitors {
                            if !mon.visit.guarded() {
                                continue;
                            }
                            self.global_snapshot.project(&mon.monitor, &mut mon.local);
                            let size = mon.snow.params().screen.map(f64::from);
                            let windows = &mon.local.windows;
                            if !mon.visit.clear_path(size, mon.taskbar, windows) {
                                if mon.can_run() {
                                    mon.visit.end();
                                } else {
                                    cancel_monitor_events(mon);
                                }
                            }
                        }
                        self.sync_event_status();
                    }
                }
                RenderCommand::NoticeReturn => {
                    for mon in &mut self.monitors {
                        if mon.visit.covered() {
                            mon.visit.end();
                        }
                    }
                }
                RenderCommand::RemoveCat => {
                    self.remove_cat_from_all();
                }
                RenderCommand::SnowballAction { key, kind, from } => {
                    self.handle_snowball_action(key, kind, from);
                }
            }
        }
        self.wake.stopping()
    }

    fn still_wanted(&self, surprise: Option<&Surprise>) -> bool {
        surprise.is_none_or(|offer| {
            offer.read_at.elapsed() <= SURPRISE_MAX_AGE
                && SURPRISES.load(Acquire)
                && system_idle_duration().is_some_and(|idle| !hesper_schedule::returned(idle))
                && !self.desktop.holding()
                && self.desktop.hesper_due(
                    Duration::from_secs_f64(since_start()),
                    local_calendar_now().day,
                )
        })
    }

    fn handle_start_event(
        &mut self,
        request: Event,
        from: Option<Client>,
        surprise: Option<&Surprise>,
    ) {
        if !self.still_wanted(surprise) {
            return;
        }
        match self.current_event.admits(request) {
            Ok(true) => {}
            Ok(false) => return,
            Err(reason) => {
                if surprise.is_none() {
                    self.emit(RenderEvent::EventFailed {
                        from,
                        request,
                        reason,
                    });
                }
                return;
            }
        }
        if request == Event::Idle {
            return;
        }
        // A request can arrive before the first frame. A display waiting for a scene
        // retry cannot advance a visit or a plow.
        self.try_init_due_scenes(self.clock.now_ns());
        if let Ok(guard) = self.shared_snapshot.lock() {
            self.global_snapshot.clone_from(&guard);
        }

        let mut eligible = false;
        let mut started = false;
        let mut best: Option<(usize, Plan)> = None;

        for (idx, mon) in self.monitors.iter_mut().enumerate() {
            if !mon.can_run() || mon.scene.is_none() {
                continue;
            }
            eligible = true;
            let screen_size = mon.snow.params().screen.map(f64::from);
            let desk_size = mon.monitor.size_points();
            match request {
                Event::Hesper => {
                    self.global_snapshot.project(&mon.monitor, &mut mon.local);
                    let arrival = surprise.map_or(Arrival::Invited, |offer| Arrival::Surprise {
                        preferred: offer.preferred.as_deref() == Some(mon.key.as_ref()),
                    });
                    let plan = self.desktop.desk(&mon.key, desk_size, |desk, _, layer, _| {
                        let plan = Plan::new(
                            desk_size,
                            mon.taskbar,
                            &mon.local.windows,
                            Some((desk, layer)),
                            arrival,
                        )?;
                        Some(
                            if let Some(cat) = mon.scene.as_ref().and_then(Scene::cat_place) {
                                plan.meet(cat, &mon.local.windows, mon.taskbar)
                            } else {
                                plan
                            },
                        )
                    });
                    if let Some(plan) = plan
                        && best
                            .as_ref()
                            .is_none_or(|(_, other)| plan.priority() > other.priority())
                    {
                        best = Some((idx, plan));
                    }
                }
                Event::Plow => {
                    mon.plow.start(screen_size, mon.taskbar);
                    started |= mon.plow.running();
                }
                Event::Idle => return,
            }
        }

        // Making a scene above can have taken a while.
        if let Some((best_idx, plan)) = best
            && self.monitors[best_idx].can_run()
            && self.still_wanted(surprise)
        {
            self.monitors[best_idx].visit = plan.start();
            self.emit(RenderEvent::HesperStarted);
            self.sync_event_status();
            return;
        }
        if started {
            self.sync_event_status();
            return;
        }
        if surprise.is_none() {
            let reason = if !eligible {
                tr("Wait for snow to resume on a display, then try again.")
            } else if request == Event::Hesper {
                tr(
                    "Hesper needs a little more space on the taskbar or along the bottom of the screen.",
                )
            } else {
                tr("The snowplow needs a wider stretch of snow.")
            };
            self.emit(RenderEvent::EventFailed {
                from,
                request,
                reason,
            });
        }
    }

    fn handle_snowball_action(&mut self, key: String, kind: SnowballCommand, from: Option<Client>) {
        let Some(idx) = self.monitors.iter().position(|m| m.key.as_ref() == key) else {
            self.emit(RenderEvent::SnowballActionFailed {
                from,
                reason: tr("Try again on a connected display."),
            });
            return;
        };
        if !self.monitors[idx].can_run() {
            self.emit(RenderEvent::SnowballActionFailed {
                from,
                reason: tr("Wait for snow to resume on this display, then try again."),
            });
            return;
        }
        if let Ok(guard) = self.shared_snapshot.lock() {
            self.global_snapshot.clone_from(&guard);
        }
        let weather = self.wind.weather(
            self.clock.now_ns() as f64 * 1e-9,
            &self.config,
            read_local_minutes,
        );
        let reduce_motion = self.config.reduce_motion;
        let save_now = !matches!(kind, SnowballCommand::Make { .. });

        let mon = &mut self.monitors[idx];
        self.global_snapshot.project(&mon.monitor, &mut mon.local);
        let result = self
            .desktop
            .desk(&key, mon.monitor.size_points(), |desk, _, layer, style| {
                desk.set_reduce_motion(reduce_motion);
                let obstacles = object_windows(layer, &mon.local.windows);
                match kind {
                    SnowballCommand::Make { x } => desk
                        .make_snowball(x, mon.taskbar, obstacles, reduce_motion)
                        .map_err(|error| match error {
                            PlacementError::Full => {
                                tr("This display has reached its snowball limit.")
                            }
                            PlacementError::NoRoom => {
                                tr("Make some space along the bottom of the screen and try again.")
                            }
                        }),
                    SnowballCommand::Stack => desk
                        .stack_snowballs(mon.taskbar, obstacles)
                        .map_err(|error| error.message()),
                    SnowballCommand::Separate => desk
                        .separate_snowman(mon.taskbar, obstacles)
                        .map_err(|error| error.message()),
                }?;
                if save_now {
                    desk.take_saved();
                }
                let formed_snowman = desk.take_new_snowman().map(|balls| FormedSnowman {
                    at: SystemTime::now(),
                    balls,
                    style,
                    weather,
                });
                Ok(formed_snowman)
            });
        match result {
            Ok(formed_snowman) => {
                self.emit(RenderEvent::ToyPlayed { key });
                self.emit(RenderEvent::ObjectsChanged {
                    save_now,
                    formed_snowman,
                });
            }
            Err(reason) => {
                self.emit(RenderEvent::SnowballActionFailed { from, reason });
            }
        }
    }

    fn retire_monitors(&mut self) {
        for mon in self.monitors.drain(..) {
            if let Some(resident) = mon.scene.and_then(|mut scene| scene.cat.take()) {
                self.kept_cat = Some(KeptResident {
                    key: mon.key,
                    width: mon.monitor.size_points()[0],
                    resident,
                });
            }
        }
    }

    fn build_monitors(&mut self, pending: LayoutSlot) {
        // Detach first so changes arriving during a slow Commit can still supersede this batch.
        for mon in &mut self.monitors {
            clear_monitor_hover(mon, &self.event_tx, self.ui_window, self.msg_render_event);
        }
        self.ledger = Ledger::default();
        self.retire_monitors();
        self.refused.clear();
        self.refused_retry.reset();
        self.sync_event_status();
        let Some(layout) = pending.lock().take() else {
            return;
        };
        if self.wake.stopping() {
            return;
        }
        if let Some(generation) = layout.generation {
            self.emit(RenderEvent::SurfacesDropped(generation));
        }
        self.active = layout.active;
        self.fades.clear();
        self.refused = layout.monitors.into_iter().enumerate().collect();
        self.add_refused();
        self.discard_missing_cat();
        self.apply_active();
    }

    /// Makes the surfaces that are still missing.
    fn add_refused(&mut self) {
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };
        let now_ns = self.clock.now_ns();
        let weather = self
            .wind
            .weather(now_ns as f64 * 1e-9, &self.config, read_local_minutes);

        for (ui_index, item) in std::mem::take(&mut self.refused) {
            if self.wake.stopping() {
                return;
            }
            let surface = match Surface::new(gpu, item.window.hwnd(), item.size) {
                Ok(surface) => surface,
                Err(err) => {
                    if let Some(reason) = surface_device_loss(&err, Some(gpu)) {
                        self.handle_device_loss(&reason);
                        return;
                    }
                    eprintln!("Could not create surface for monitor {ui_index}: {err}");
                    self.refused.push((ui_index, item));
                    continue;
                }
            };
            let mut snow = create_snow(
                &item.monitor,
                self.config,
                weather,
                self.window_corner_radius,
            );
            let effective_fps = self.clock.effective_fps();
            snow.set_fps(effective_fps);
            if let Some(dock) = item.taskbar {
                snow.set_dock(Some(dock));
            }
            // Defer `Scene::new` until the monitor is active and about to render so paused or
            // disabled displays neither upload atlases nor run `GenerateMips`.
            self.monitors.push(MonitorRender {
                ui_index,
                key: item.key,
                enabled: item.enabled,
                monitor: item.monitor,
                taskbar: item.taskbar,
                surface,
                show_retry: SURFACE_RETRY,
                hide_retry: SURFACE_RETRY,
                scene: None,
                scene_retry: SCENE_RETRY,
                snow,
                plow: Plow::with_scale(plow::SCALE),
                visit: Visit::default(),
                hover: None,
                previous_pointer: None,
                pace: Default::default(),
                last_layer: self.desktop.layer(),
                applied_config: self.config,
                applied_fps: effective_fps,
                applied_weather: weather,
                local: Snapshot::default(),
                active: false,
                active_gate: item.active_gate,
                leaving: None,
                pending_step: None,
                last_commit_ns: None,
            });
        }
        if self.refused.is_empty() {
            self.refused_retry.reset();
        } else {
            self.refused_retry.record_failure(now_ns);
        }
    }

    fn enabled_keys(&self) -> impl Iterator<Item = &Arc<str>> {
        let waiting = self.refused.iter().map(|(_, m)| (m.enabled, &m.key));
        let shown = self.monitors.iter().map(|m| (m.enabled, &m.key));
        shown
            .chain(waiting)
            .filter_map(|(enabled, key)| enabled.then_some(key))
    }

    /// While the graphics card is away there are no displays here, and hers may well come back.
    fn discard_missing_cat(&mut self) {
        if self.gpu.is_some()
            && let Some(kept) = &self.kept_cat
            && (!self.config.cat_enabled || !self.enabled_keys().any(|key| *key == kept.key))
        {
            self.kept_cat = None;
        }
    }

    fn apply_active(&mut self) {
        let was_any = self.any_active();
        let now_ns = self.clock.now_ns();
        let mut device_lost: Option<String> = None;

        for mon in &mut self.monitors {
            let should_render = self.active.get(mon.ui_index).copied().unwrap_or(false);
            let was_active = mon.active;
            let fades = self.fades.get(mon.ui_index).copied().unwrap_or(false);
            if !should_render && fades && mon.fade_out(now_ns) {
                clear_monitor_hover(mon, &self.event_tx, self.ui_window, self.msg_render_event);
                continue;
            }
            mon.leaving = None;
            mon.active = should_render;
            if !should_render {
                clear_monitor_hover(mon, &self.event_tx, self.ui_window, self.msg_render_event);
                cancel_monitor_events(mon);
                mon.snow.hide_pointer();
                mon.last_commit_ns = None;
                if let Some(scene) = mon.scene.as_mut() {
                    if was_active {
                        scene.notify_cat_snowfall_stopped();
                    }
                    if scene.has_cat() {
                        crate::purr::OUTPUT.stop();
                        self.desktop
                            .desk(&mon.key, mon.monitor.size_points(), |desk, _, _, _| {
                                scene.with_cat(|resident| {
                                    if let Some(cat) = resident {
                                        cat.freeze(desk);
                                    }
                                });
                            });
                    }
                    scene.poll_gpu_time();
                } else if let Some(kept) = self.kept_cat.as_mut().filter(|k| k.key == mon.key) {
                    if was_active {
                        kept.resident.cat.notify_snowfall_stopped();
                    }
                    self.desktop
                        .desk(&mon.key, mon.monitor.size_points(), |desk, _, _, _| {
                            kept.resident.cat.freeze(desk);
                        });
                }
            }
            if was_active {
                mon.hide_retry.reset();
            } else {
                mon.show_retry.reset();
            }
            if let Err(reason) = mon.hide(self.gpu.as_ref(), now_ns) {
                device_lost = Some(reason);
                break;
            }
        }

        if let Some(reason) = device_lost {
            self.handle_device_loss(&reason);
            return;
        }

        self.sync_event_status();

        if !was_any && self.any_active() {
            self.clock.reset();
        }
    }

    fn render_tick(&mut self, tick: Tick) {
        let Some(gpu) = self.gpu.as_ref() else {
            return;
        };

        sync_tracking_counters(
            self.tracking_base,
            self.tracking_counters.snapshot(),
            &COUNTERS,
        );

        if let Ok(guard) = self.shared_snapshot.lock() {
            self.global_snapshot.clone_from(&guard);
        }

        // A cat whose display still waits for its surface comes back there and nowhere else.
        let cat_waits = self.kept_cat.as_ref().is_some_and(|kept| {
            let mut missing = self.refused.iter().map(|(_, m)| m);
            missing.any(|m| m.enabled && m.key == kept.key)
        });
        let (cat_owner, idle_sample) = if self.config.cat_enabled && !cat_waits {
            let current_cat = self.monitors.iter().position(|m| {
                m.scene.as_ref().is_some_and(Scene::has_cat)
                    || self.kept_cat.as_ref().is_some_and(|kept| kept.key == m.key)
            });
            let owner = cat::display(
                current_cat,
                self.monitors.iter().map(|m| cat::Display {
                    floor: m.monitor.size_points()[1],
                    dock: m.taskbar,
                    enabled: m.enabled,
                }),
            );
            for (i, mon) in self.monitors.iter_mut().enumerate() {
                if owner != Some(i)
                    && let Some(scene) = mon.scene.as_mut()
                    && scene.has_cat()
                {
                    scene.remove_cat();
                }
            }
            let idle = system_idle_duration().map(|d| IdleSample {
                idle_ms: d.as_millis() as u64,
                stale: false,
            });
            (owner, idle)
        } else {
            for mon in &mut self.monitors {
                if let Some(scene) = mon.scene.as_mut()
                    && scene.has_cat()
                {
                    scene.remove_cat();
                }
            }
            (None, None)
        };

        let shared = self.monitors.len() > 1;
        let now_secs = tick.now_ns as f64 * 1e-9;
        let pointer_now = since_start();
        let weather = self
            .wind
            .weather(now_secs, &self.config, read_local_minutes);
        let effective_fps = self.clock.effective_fps();
        let boosted = self.clock.fps() > self.config.fps;
        let cursor_px = read_cursor_pos();
        let mut device_lost: Option<String> = None;
        let mut checked_surface = false;
        let mut event_dirty = false;

        for (screen_index, mon) in self.monitors.iter_mut().enumerate() {
            if self.wake.stopping() {
                break;
            }
            match frame_gate(mon.active, mon.leaving, &mon.active_gate) {
                GateDecision::SkipInactive => continue,
                GateDecision::CancelPaused => {
                    mon.cancel_paused_tick();
                    continue;
                }
                GateDecision::Proceed => {}
            }
            let Some(effective_fps) = mon.pace.frame(self.config.fps, boosted, effective_fps)
            else {
                continue;
            };
            mon.pace.following = false;
            let commit_fps = effective_fps.round().max(1.0) as u32;
            let config_fps_changed = mon.applied_config.fps != self.config.fps;
            apply_snow_config(
                &mut mon.snow,
                &mut mon.applied_config,
                &mut mon.applied_weather,
                self.config,
                weather,
            );
            if config_fps_changed || mon.applied_fps.to_bits() != effective_fps.to_bits() {
                mon.snow.set_fps(effective_fps);
                mon.applied_fps = effective_fps;
            }

            if mon.scene.is_none() {
                if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                    mon.cancel_paused_tick();
                    continue;
                }
                match ensure_scene(mon, screen_index, gpu, &self.clock, tick.now_ns) {
                    SceneInit::Ready => {}
                    SceneInit::BackedOff => continue,
                    SceneInit::DeviceLost(reason) => {
                        device_lost = Some(reason);
                        break;
                    }
                }
            }

            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                mon.cancel_paused_tick();
                continue;
            }
            if mon.leaving.is_none() {
                if !mon.show_retry.is_due(tick.now_ns) {
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                }
                if let Err(err) = mon.surface.show(tick.now_ns) {
                    if let Some(reason) = surface_device_loss(&err, Some(gpu)) {
                        device_lost = Some(reason);
                        break;
                    }
                    eprintln!("Surface::show failed on monitor {screen_index}: {err}");
                    mon.show_retry.record_failure(tick.now_ns);
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                }
                mon.show_retry.reset();
            }

            // Recheck right before acquiring a back buffer so a pause during config or visual
            // restoration never acquires or submits.
            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                mon.cancel_paused_tick();
                continue;
            }

            let frame = match mon.surface.begin_with_wake(gpu, self.wake.event) {
                Ok(Some(frame)) => frame,
                Ok(None) => {
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                }
                Err(err) => {
                    if let Some(loss) = err.device_loss() {
                        device_lost = Some(loss.to_string());
                        break;
                    }
                    eprintln!("Surface::begin failed on monitor {screen_index}: {err}");
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                }
            };
            let size = frame.size();

            // Finish any previously interrupted GPU step before advancing `Snow::step` again,
            // resolving cross-monitor pile copies by window ID through `Ledger::retry`.
            if let Some(pending) = mon.pending_step.take() {
                if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                    mon.pending_step = Some(pending);
                    drop(frame);
                    mon.cancel_paused_tick();
                    continue;
                }
                let retry_copies = if shared {
                    self.ledger.retry(screen_index, &mut mon.snow)
                } else {
                    Vec::new()
                };
                let step = prepare_resume_step(
                    &pending,
                    mon.snow.params(),
                    retry_copies.iter().map(|&(_, _, dst)| dst),
                );
                if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                    mon.pending_step = Some(pending);
                    drop(frame);
                    mon.cancel_paused_tick();
                    continue;
                }
                let resumed = mon.scene.as_mut().is_some_and(|scene| {
                    scene.set_heap_generation(mon.snow.heap_generation());
                    PileCopy::with_ledger(&retry_copies, |copies| scene.resume(&step, copies))
                });
                if !resumed {
                    mon.pending_step = Some(pending);
                    drop(frame);
                    if let Some(loss) = gpu.device_loss() {
                        device_lost = Some(loss.to_string());
                        break;
                    }
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                }
            }

            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                drop(frame);
                mon.cancel_paused_tick();
                continue;
            }

            if let Some((peaks, generation)) = mon.scene.as_mut().and_then(Scene::try_peaks) {
                mon.snow.apply_peaks(&peaks, generation);
            }

            self.global_snapshot.project(&mon.monitor, &mut mon.local);
            mon.snow.set_panels(&mon.local.panels);

            let incoming = if shared {
                self.window_ids.clear();
                self.window_ids
                    .extend(mon.local.windows.iter().map(|w| w.id));
                self.ledger
                    .before(screen_index, &mut mon.snow, &self.window_ids)
            } else {
                Vec::new()
            };

            for &id in &mon.local.minimised {
                mon.snow.spill(id);
            }
            let dock = mon.snow.dock_towards(mon.taskbar);
            if mon.snow.dock() != dock {
                mon.snow.set_dock(dock);
            }
            let pausing = mon.leaving.is_some()
                || frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed;
            apply_pointer(&mut mon.snow, pointer_now, cursor_px, &mon.monitor, pausing);

            let screen_size = mon.snow.params().screen.map(f64::from);
            let desk_size = mon.monitor.size_points();
            let dt = f64::from(mon.snow.params().dt);
            let reduce = self.config.reduce_motion;
            let scale = self.config.power_scale;
            let automatic = self.config.snowplow_auto && scale >= 1.0 && !pausing;

            {
                let Some(scene) = mon.scene.as_mut() else {
                    drop(frame);
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                    continue;
                };

                if self.current_event == Event::Hesper {
                    // Only the chosen display walks. Hold the automatic plow clock on every
                    // display until the visit has finished.
                    mon.plow.hold(automatic, reduce);
                    if let Some((cx, cy)) = cursor_px {
                        mon.visit.watch(mon.monitor.pixel_point_to_local(cx, cy));
                    }
                    if !mon.visit.running() {
                        scene.transition(&mon.snow, None);
                    } else if !advance_visit(scene, &mut mon.snow, &mut mon.visit, dock, reduce) {
                        event_dirty = true;
                    }
                } else {
                    let was_running = mon.plow.running();
                    // Without falling snow the next automatic run waits where it was.
                    let pass = if was_running || mon.snow.falling() > 0 {
                        mon.plow.step(dt, screen_size, dock, automatic, reduce)
                    } else {
                        mon.plow.hold(automatic, reduce);
                        None
                    };
                    if was_running != pass.is_some() {
                        event_dirty = true;
                    }
                    apply_plow(scene, &mut mon.snow, pass);
                }

                if self.kept_cat.is_some() && !scene.has_cat() {
                    scene.cat = KeptResident::take_for(&mut self.kept_cat, &mon.key, desk_size[0]);
                }
                if self.config.cat_enabled
                    && cat_owner == Some(screen_index)
                    && !pausing
                    && !scene.load_cat(self.config.cat_coat, || {
                        cat::Cat::sized(
                            now_secs.to_bits(),
                            &mon.snow,
                            CatTiming::default(),
                            self.config.cat_size,
                        )
                        .arriving(&mon.snow)
                    })
                {
                    self.config.cat_enabled = false;
                    scene.remove_cat();
                    emit_event(
                        &self.event_tx,
                        self.ui_window,
                        self.msg_render_event,
                        RenderEvent::CatUnavailable,
                    );
                }

                let cat_enabled = self.config.cat_enabled;
                let (tree, base, tree_scale, changed_event) =
                    self.desktop
                        .desk(&mon.key, desk_size, |desk, tree, layer, style| {
                            desk.set_cozy_box(
                                self.config.cozy_box
                                    && cat_enabled
                                    && cat_owner == Some(screen_index)
                                    && scene.has_cat(),
                            );
                            mon.snow.set_snowman_style(style);
                            let scooped = scene.try_scooped();
                            let changed = scene.with_cat(|resident| {
                                let play = resident.and_then(|resident_cat| {
                                    if !cat_enabled || pausing {
                                        resident_cat.freeze(desk);
                                        return None;
                                    }
                                    let hour = self.cat_hour.hour(now_secs, || {
                                        crate::wallpaper::local_time_now().hour()
                                    });
                                    resident_cat.set_local_hour(hour);
                                    resident_cat.set_purr(self.config.cat_purr);
                                    resident_cat.set_size(self.config.cat_size);
                                    resident_cat.limit_window_perches(
                                        mon.monitor.perch_area(),
                                        &self.global_snapshot.no_perch,
                                    );
                                    Some(cat::Play {
                                        cat: resident_cat,
                                        idle: idle_sample,
                                        visit: &mon.visit,
                                        plow: &mon.plow,
                                    })
                                });
                                mon.snow.step_objects_with_cat(
                                    desk,
                                    layer,
                                    &mon.local.windows,
                                    pointer_now,
                                    scooped,
                                    play,
                                )
                            });
                            let changed_event = changed.then(|| {
                                let formed_snowman =
                                    desk.take_new_snowman().map(|balls| FormedSnowman {
                                        at: SystemTime::now(),
                                        balls,
                                        style,
                                        weather,
                                    });
                                RenderEvent::ObjectsChanged {
                                    save_now: true,
                                    formed_snowman,
                                }
                            });
                            let inside = scene.cat_in_box();
                            let front = desk.cozy_box_front(layer, inside);
                            scene.set_cozy_box(
                                desk.cozy_box_base(),
                                desk.cat_size(),
                                inside,
                                front,
                            );
                            scene.set_snowmen(desk.snowman_heads(), style);
                            (tree, desk.tree_base(), desk.tree_scale(), changed_event)
                        });
                if let Some(ev) = changed_event {
                    emit_event(&self.event_tx, self.ui_window, self.msg_render_event, ev);
                }
                scene.set_tree(
                    tree,
                    &self.config.tree_gifts,
                    base,
                    tree_scale,
                    now_secs,
                    reduce,
                );
            }

            mon.snow.track(mon.local.trail.make_contiguous());
            mon.snow.step(&mon.local.windows, &mon.local.held);
            if let Some(scene) = &mut mon.scene {
                scene.set_shatter(mon.snow.shatter_frame());
                scene.set_heap_generation(mon.snow.heap_generation());
                scene.sync_cat_window(&mon.snow);
            }

            let raw_copies = if shared && !incoming.is_empty() {
                Ledger::copies(&incoming, &mon.snow)
            } else {
                Vec::new()
            };

            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                mon.pending_step = Some(defer_step(
                    mon.snow.params(),
                    raw_copies.iter().map(|&(_, _, dst)| dst),
                ));
                drop(frame);
                mon.cancel_paused_tick();
                continue;
            }

            let Some(scene) = mon.scene.as_mut() else {
                drop(frame);
                COUNTERS.skipped.fetch_add(1, Relaxed);
                continue;
            };
            let rendered = PileCopy::with_ledger(&raw_copies, |copies| {
                scene.render(
                    frame.rtv(),
                    size.width,
                    size.height,
                    mon.snow.params(),
                    copies,
                )
            });

            if !rendered {
                mon.pending_step = Some(defer_step(
                    mon.snow.params(),
                    raw_copies.iter().map(|&(_, _, dst)| dst),
                ));
                drop(frame);
                if let Some(loss) = gpu.device_loss() {
                    device_lost = Some(loss.to_string());
                    break;
                }
                COUNTERS.skipped.fetch_add(1, Relaxed);
                continue;
            }

            if shared {
                self.ledger
                    .after(screen_index, &mon.snow, scene.piles(), now_secs);
            }

            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                self.desktop
                    .desk(&mon.key, desk_size, |desk, _, _, _| desk.set_cat(None));
                drop(frame);
                mon.cancel_paused_tick();
                continue;
            }

            if let Err(loss) = self.surface_check.before_present(gpu, frame.back_buffer()) {
                drop(frame);
                device_lost = Some(loss.to_string());
                break;
            }
            checked_surface = true;

            // Recheck right before `Present` so a pause arriving during surface measurement drops
            // the frame without presenting.
            if frame_gate(mon.active, mon.leaving, &mon.active_gate) != GateDecision::Proceed {
                drop(frame);
                mon.cancel_paused_tick();
                continue;
            }

            match frame.present() {
                Ok(status @ (PresentStatus::Presented | PresentStatus::Occluded)) => {
                    // Only what has reached the screen can be clicked.
                    if status == PresentStatus::Presented {
                        let cat_enabled = self.config.cat_enabled;
                        let local_pointer = cursor_px.filter(|_| !pausing).and_then(|(cx, cy)| {
                            mon.monitor
                                .frame
                                .contains_point(cx, cy)
                                .then(|| mon.monitor.pixel_point_to_local(cx, cy))
                        });
                        let (under, layer) =
                            self.desktop.desk(&mon.key, desk_size, |desk, _, layer, _| {
                                let cat_target = (cat_enabled && !pausing).then(|| {
                                    scene.cat_hit_target(
                                        &mon.snow,
                                        &mon.local.windows,
                                        &mon.visit,
                                        &mon.plow,
                                    )
                                });
                                desk.set_cat(cat_target.flatten());
                                desk.set_unseen(scene.unseen());
                                mon.pace.following = !pausing && desk.following_hand();
                                let previous =
                                    std::mem::replace(&mut mon.previous_pointer, local_pointer);
                                let hit = |p| {
                                    mon.snow.desktop_hover(
                                        desk,
                                        p,
                                        &mon.local.windows,
                                        mon.taskbar,
                                        layer,
                                    )
                                };
                                let under = local_pointer.and_then(|at| {
                                    desk.prepare_hit(at, previous, mon.taskbar, hit)
                                });
                                (under, layer)
                            });
                        let layer_changed = mon.last_layer != layer;
                        mon.last_layer = layer;
                        if (layer_changed && under.is_some())
                            || hover_due(mon.hover, under, pointer_now, self.desktop.hidden_at())
                        {
                            mon.hover = under.map(|area| (area, pointer_now));
                            emit_event(
                                &self.event_tx,
                                self.ui_window,
                                self.msg_render_event,
                                RenderEvent::Hover {
                                    active_gate: Arc::clone(&mon.active_gate),
                                    key: Arc::clone(&mon.key),
                                    monitor: mon.monitor,
                                    area: under.map(|area| (area, layer)),
                                },
                            );
                        }
                    }
                    if cat_owner == Some(screen_index) {
                        if status == PresentStatus::Presented
                            && mon.active_gate.load(Acquire)
                            && !scene.unseen().cat
                            && let Some(resident) = &scene.cat
                        {
                            crate::purr::OUTPUT.update::<crate::purr::Windows>(resident.cat.purr());
                        } else {
                            crate::purr::OUTPUT.stop();
                        }
                    }
                    if frame_gate(mon.active, mon.leaving, &mon.active_gate)
                        != GateDecision::Proceed
                    {
                        COUNTERS.paused_frames.fetch_add(1, Relaxed);
                    }
                    COUNTERS.record_commit(
                        &mut mon.last_commit_ns,
                        self.clock.now_ns(),
                        commit_fps,
                    );
                }
                Ok(PresentStatus::Busy) => {
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                }
                Err(err) => {
                    if let Some(loss) = err.device_loss() {
                        device_lost = Some(loss.to_string());
                        break;
                    }
                    eprintln!("Frame::present failed on monitor {screen_index}: {err}");
                    COUNTERS.skipped.fetch_add(1, Relaxed);
                }
            }
        }

        let fast =
            self.config.surprises && self.monitors.iter().any(|m| m.active && m.pace.following);
        let fps = if fast {
            self.config.fps.max(self.clock.refresh_rate())
        } else {
            self.config.fps
        };
        if self.clock.fps() != fps {
            self.clock.set_fps(fps);
        }
        if let Some(reason) = device_lost {
            self.handle_device_loss(&reason);
        } else if !checked_surface
            && self.surface_check.is_pending()
            && let Err(loss) = self.surface_check.poll_into_stats(gpu)
        {
            self.handle_device_loss(&loss.to_string());
        } else if event_dirty {
            self.sync_event_status();
        }
    }

    fn post_device_lost(&self) -> bool {
        !self.wake.stopping() && self.ui_window.try_post(self.msg_device_lost, 0)
    }

    fn handle_device_loss(&mut self, reason: &str) {
        if self.gpu.is_none() && self.monitors.is_empty() {
            if matches!(self.loss_signal, DeviceLossSignal::RetryPost { .. }) {
                let posted = self.post_device_lost();
                self.loss_signal
                    .on_repost_attempt(self.clock.now_ns(), posted);
            }
            return;
        }
        eprintln!("Direct3D 11 device lost ({reason}); tearing down GPU resources.");
        self.release_gpu_objects();
        self.device_lost.store(true, Release);
        let posted = self.post_device_lost();
        self.loss_signal.on_device_lost(self.clock.now_ns(), posted);
    }

    /// Releases GPU resources in strict reverse dependency order: staging surface check -> height
    /// buffer refs -> scenes & DirectComposition surfaces -> D3D11 device/context/factory/DComp.
    fn release_gpu_objects(&mut self) {
        for mon in &mut self.monitors {
            clear_monitor_hover(mon, &self.event_tx, self.ui_window, self.msg_render_event);
        }
        self.surface_check.clear();
        self.ledger = Ledger::default();
        self.retire_monitors();
        self.refused.clear();
        self.gpu = None;
        self.sync_event_status();
    }
}

/// A monitor that fades out draws on although the UI thread has closed its gate.
fn frame_gate(active: bool, leaving: Option<u64>, gate: &AtomicBool) -> GateDecision {
    evaluate_frame_gate(active, leaving.is_some() || gate.load(Acquire))
}

fn emit_event(
    event_tx: &mpsc::Sender<RenderEvent>,
    ui_window: UiWindow,
    msg_render_event: u32,
    ev: RenderEvent,
) {
    if event_tx.send(ev).is_ok() {
        ui_window.post(msg_render_event, 0);
    }
}

fn clear_monitor_hover(
    mon: &mut MonitorRender,
    event_tx: &mpsc::Sender<RenderEvent>,
    ui_window: UiWindow,
    msg_render_event: u32,
) {
    mon.previous_pointer = None;
    mon.pace = Default::default();
    if mon.hover.take().is_some() {
        emit_event(
            event_tx,
            ui_window,
            msg_render_event,
            RenderEvent::Hover {
                active_gate: Arc::clone(&mon.active_gate),
                key: Arc::clone(&mon.key),
                monitor: mon.monitor,
                area: None,
            },
        );
    }
}

/// Always clear both paths on the first frame without a vehicle.
fn apply_plow(scene: &mut Scene, snow: &mut Snow, pass: Option<effects_core::plow::Frame>) {
    scene.transition(snow, pass.and_then(|f| f.stage));
    scene.set_plow(pass.map(|f| f.pose));
    snow.set_plow_frame(pass.as_ref());
}

fn advance_visit(
    scene: &mut Scene,
    snow: &mut Snow,
    visit: &mut Visit,
    dock: Option<Rect>,
    reduced: bool,
) -> bool {
    let p = snow.params();
    let frame = visit.step(p.dt.into(), p.screen.map(f64::from), dock, reduced);
    snow.set_visit(frame.as_ref());
    scene.transition(snow, visit.stage());
    if let Some(frame) = frame {
        scene.set_visitor(Some(frame.pose), frame.anchor, frame.clip);
        scene.set_visitor_opacity(visit.opacity(&frame));
    } else {
        scene.set_visitor(None, [0.; 2], [0.; 2]);
    }
    visit.running()
}

fn cancel_monitor_events(mon: &mut MonitorRender) {
    mon.plow.cancel();
    mon.visit.cancel();
    if let Some(scene) = mon.scene.as_mut() {
        apply_plow(scene, &mut mon.snow, None);
        scene.clear_transition();
        scene.set_visitor(None, [0.; 2], [0.; 2]);
    } else {
        mon.snow.set_plow_frame(None);
    }
    mon.snow.set_visit(None);
}

/// Checks for DXGI/D3D11 device loss, and on DirectComposition errors also checks
/// `CheckDeviceState` so a `dwm.exe` crash/restart without a GPU TDR still triggers recovery.
fn surface_device_loss(err: &overlay::Error, gpu: Option<&Gpu>) -> Option<String> {
    if let Some(loss) = err.device_loss().or_else(|| gpu.and_then(Gpu::device_loss)) {
        return Some(loss.to_string());
    }
    if matches!(err, overlay::Error::DirectComposition(_))
        && let Some(gpu) = gpu
    {
        match gpu
            .dcomp()
            .with(|d| unsafe { d.CheckDeviceState() })
            .map(|valid| valid.as_bool())
        {
            Ok(true) => {}
            Ok(false) => return Some(format!("DirectComposition device invalid ({err})")),
            Err(check_err) => {
                return Some(format!(
                    "DirectComposition CheckDeviceState failed: {check_err} (after {err})"
                ));
            }
        }
    }
    None
}

enum SceneInit {
    Ready,
    BackedOff,
    DeviceLost(String),
}

fn ensure_scene(
    mon: &mut MonitorRender,
    screen_index: usize,
    gpu: &Gpu,
    clock: &Clock,
    now_ns: u64,
) -> SceneInit {
    if mon.scene.is_some() {
        return SceneInit::Ready;
    }
    if !mon.scene_retry.is_due(now_ns) {
        return SceneInit::BackedOff;
    }
    match Scene::new(gpu.device(), gpu.context()) {
        Ok(scene) => {
            mon.scene = Some(scene);
            mon.scene_retry.reset();
            SceneInit::Ready
        }
        Err(err) => {
            if let Some(loss) = gpu.device_loss() {
                return SceneInit::DeviceLost(loss.to_string());
            }
            // Anchor the backoff after `Scene::new` returns so a slow failure cannot immediately
            // spin into another attempt.
            let delay_ns = mon.scene_retry.record_failure(clock.now_ns());
            eprintln!(
                "Could not create D3D11 snow scene for monitor {screen_index}: {err} (retrying in {:.1} s)",
                delay_ns as f64 * 1e-9
            );
            COUNTERS.skipped.fetch_add(1, Relaxed);
            SceneInit::BackedOff
        }
    }
}

fn read_local_minutes() -> f64 {
    LocalTime::resolve(
        system_time_to_unix_ms(SystemTime::now()),
        utc_ms_to_local_time,
    )
    .minutes_since_epoch()
}

fn read_cursor_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    // SAFETY: `pt` is a valid writable `POINT` local; `GetCursorPos` returns virtual-screen
    // physical pixels under PerMonitorV2 without blocking on the UI thread or allocating.
    unsafe { GetCursorPos(&mut pt) }.ok().map(|()| (pt.x, pt.y))
}
