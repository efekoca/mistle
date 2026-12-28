//! Win32 message-loop thread and `SetWinEventHook` callbacks for live window tracking.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{GetCurrentThreadId, INFINITE};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_REORDER, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_SWITCHEND,
    EVENT_SYSTEM_SWITCHSTART, EnumWindows, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor,
    GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetLayeredWindowAttributes, GetWindow,
    GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, HWND_BOTTOM, IsHungAppWindow,
    IsIconic, IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, OBJID_WINDOW, PM_NOREMOVE, PM_REMOVE,
    PeekMessageW, PostMessageW, PostThreadMessageW, QS_ALLINPUT, SC_HOTKEY, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_SYSCOMMAND, WM_USER,
    WS_CHILD as WIN_WS_CHILD, WS_EX_APPWINDOW as WIN_WS_EX_APPWINDOW,
    WS_EX_LAYERED as WIN_WS_EX_LAYERED, WS_EX_NOACTIVATE as WIN_WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW as WIN_WS_EX_TOOLWINDOW, WS_EX_TOPMOST as WIN_WS_EX_TOPMOST,
    WS_EX_TRANSPARENT as WIN_WS_EX_TRANSPARENT, WS_MAXIMIZE as WIN_WS_MAXIMIZE,
};
use windows::core::BOOL;

use super::pending::PendingEvents;
use super::{
    HOOK_RANGES, SharedSnapshot, TrackingCounters, classify_win_event, handle_to_u32,
    is_object_event, qpc_elapsed_secs, wait_timeout_ms,
};
use crate::geometry::{
    Action, Coalescer, PixelRect, SnapshotState, WS_CHILD, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZE,
    WindowCandidate, WindowEvent, WindowEventKind, is_app_window, is_candidate_ignored, may_float,
};

// Compile-time proof that the host-built constant mirrors match Win32 headers.
const _: () = {
    assert!(super::EVENT_SYSTEM_FOREGROUND == EVENT_SYSTEM_FOREGROUND);
    assert!(super::EVENT_SYSTEM_MOVESIZESTART == EVENT_SYSTEM_MOVESIZESTART);
    assert!(super::EVENT_SYSTEM_MOVESIZEEND == EVENT_SYSTEM_MOVESIZEEND);
    assert!(super::EVENT_SYSTEM_SWITCHSTART == EVENT_SYSTEM_SWITCHSTART);
    assert!(super::EVENT_SYSTEM_SWITCHEND == EVENT_SYSTEM_SWITCHEND);
    assert!(super::EVENT_SYSTEM_MINIMIZESTART == EVENT_SYSTEM_MINIMIZESTART);
    assert!(super::EVENT_SYSTEM_MINIMIZEEND == EVENT_SYSTEM_MINIMIZEEND);
    assert!(super::EVENT_OBJECT_DESTROY == EVENT_OBJECT_DESTROY);
    assert!(super::EVENT_OBJECT_SHOW == EVENT_OBJECT_SHOW);
    assert!(super::EVENT_OBJECT_HIDE == EVENT_OBJECT_HIDE);
    assert!(super::EVENT_OBJECT_REORDER == EVENT_OBJECT_REORDER);
    assert!(super::EVENT_OBJECT_LOCATIONCHANGE == EVENT_OBJECT_LOCATIONCHANGE);
    assert!(super::EVENT_OBJECT_CLOAKED == EVENT_OBJECT_CLOAKED);
    assert!(super::EVENT_OBJECT_UNCLOAKED == EVENT_OBJECT_UNCLOAKED);
    assert!(WS_CHILD == WIN_WS_CHILD.0);
    assert!(WS_MAXIMIZE == WIN_WS_MAXIMIZE.0);
    assert!(WS_EX_TOPMOST == WIN_WS_EX_TOPMOST.0);
    assert!(WS_EX_TRANSPARENT == WIN_WS_EX_TRANSPARENT.0);
    assert!(WS_EX_TOOLWINDOW == WIN_WS_EX_TOOLWINDOW.0);
    assert!(WS_EX_APPWINDOW == WIN_WS_EX_APPWINDOW.0);
    assert!(WS_EX_LAYERED == WIN_WS_EX_LAYERED.0);
    assert!(WS_EX_NOACTIVATE == WIN_WS_EX_NOACTIVATE.0);
};

const WM_TRACKER_PAUSE: u32 = WM_USER + 1;
const WM_TRACKER_RESUME: u32 = WM_USER + 2;
const WM_TRACKER_REFRESH: u32 = WM_USER + 3;

type NotifyCallback = Arc<dyn Fn() + Send + Sync>;

struct QpcClock {
    origin: i64,
    freq: i64,
}

impl QpcClock {
    fn new() -> Self {
        let mut freq = 0i64;
        let mut origin = 0i64;
        // SAFETY: Output pointers are valid writable `i64` locals.
        unsafe {
            if let Err(err) = QueryPerformanceFrequency(&mut freq) {
                eprintln!("QueryPerformanceFrequency failed: {err}");
            }
            if let Err(err) = QueryPerformanceCounter(&mut origin) {
                eprintln!("QueryPerformanceCounter failed: {err}");
            }
        }
        Self { origin, freq }
    }

    fn now(&self) -> f64 {
        let mut count = 0i64;
        // SAFETY: `count` is a valid writable `i64` local.
        if let Err(err) = unsafe { QueryPerformanceCounter(&mut count) } {
            eprintln!("QueryPerformanceCounter failed: {err}");
            return 0.0;
        }
        qpc_elapsed_secs(self.origin, count, self.freq)
    }
}

struct LoopState {
    own_pid: u32,
    hooks: Vec<HWINEVENTHOOK>,
    coalescer: Coalescer,
    windows: SnapshotState,
    shared: SharedSnapshot,
    counters: Arc<TrackingCounters>,
    paused_flag: Arc<AtomicBool>,
    epoch: usize,
    published_epoch: Arc<AtomicUsize>,
    paused: bool,
    on_update: NotifyCallback,
}

thread_local! {
    static CLOCK: QpcClock = QpcClock::new();
    static PENDING: RefCell<Option<PendingEvents>> = const { RefCell::new(None) };
}

impl Drop for LoopState {
    fn drop(&mut self) {
        PENDING.set(None);
        remove_hooks(&mut self.hooks);
    }
}

/// Live top-level window tracker backed by a dedicated Win32 message-loop thread and
/// out-of-context WinEvent hooks.
pub struct Tracker {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
    snapshot: SharedSnapshot,
    counters: Arc<TrackingCounters>,
    paused: Arc<AtomicBool>,
    target_epoch: AtomicUsize,
    published_epoch: Arc<AtomicUsize>,
    stopping: Arc<AtomicBool>,
}

impl Tracker {
    /// Starts the tracker thread, installs WinEvent hooks and runs an initial full enumeration.
    pub fn start(
        snapshot: SharedSnapshot,
        on_update: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::spawn(snapshot, false, on_update)
    }

    /// Starts the tracker thread paused (no hooks installed) until `resume()` is called.
    pub fn start_paused(
        snapshot: SharedSnapshot,
        on_update: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::spawn(snapshot, true, on_update)
    }

    fn spawn(
        snapshot: SharedSnapshot,
        start_paused: bool,
        on_update: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let counters = Arc::new(TrackingCounters::default());
        let paused = Arc::new(AtomicBool::new(start_paused));
        let initial_epoch = usize::from(!start_paused);
        let target_epoch = AtomicUsize::new(initial_epoch);
        let published_epoch = Arc::new(AtomicUsize::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let shared = Arc::clone(&snapshot);
        let thread_counters = Arc::clone(&counters);
        let thread_paused = Arc::clone(&paused);
        let thread_published_epoch = Arc::clone(&published_epoch);
        let thread_stopping = Arc::clone(&stopping);
        let callback: NotifyCallback = Arc::new(on_update);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<u32>(1);

        let handle = thread::Builder::new()
            .name("mistle-tracking".to_owned())
            .spawn(move || {
                run_thread(
                    ready_tx,
                    shared,
                    thread_counters,
                    thread_paused,
                    thread_published_epoch,
                    thread_stopping,
                    start_paused,
                    callback,
                );
            })
            .map_err(|err| format!("failed to spawn window tracking thread: {err}"))?;

        let thread_id = match ready_rx.recv() {
            Ok(tid) => tid,
            Err(_) => {
                let _ = handle.join();
                return Err("window tracking thread exited before initializing".to_owned());
            }
        };

        Ok(Self {
            thread_id,
            thread: Some(handle),
            snapshot,
            counters,
            paused,
            target_epoch,
            published_epoch,
            stopping,
        })
    }

    pub fn snapshot(&self) -> &SharedSnapshot {
        &self.snapshot
    }

    pub fn counters(&self) -> &Arc<TrackingCounters> {
        &self.counters
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Acquire)
    }

    /// True when the tracker is active and its latest full pass in this session succeeded.
    pub fn has_fresh_snapshot(&self) -> bool {
        !self.paused.load(Acquire)
            && self.published_epoch.load(Acquire) == self.target_epoch.load(Acquire)
    }

    /// Unhooks all WinEvent hooks and puts the tracker thread to sleep while effects are off.
    pub fn pause(&self) {
        self.target_epoch.fetch_add(1, AcqRel);
        self.post(WM_TRACKER_PAUSE, 0);
    }

    /// Re-installs WinEvent hooks and runs an immediate full enumeration before delivering events.
    pub fn resume(&self) {
        let epoch = self.target_epoch.fetch_add(1, AcqRel).wrapping_add(1);
        self.post(WM_TRACKER_RESUME, epoch);
    }

    /// Requests an immediate full enumeration if the tracker is currently active.
    pub fn refresh(&self) {
        self.post(WM_TRACKER_REFRESH, 0);
    }

    /// Unhooks and joins the tracker thread cleanly.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn post(&self, msg: u32, wparam: usize) {
        // SAFETY: `self.thread_id` is a Win32 thread ID whose message queue was created before
        // `spawn` returned.
        if let Err(err) =
            unsafe { PostThreadMessageW(self.thread_id, msg, WPARAM(wparam), LPARAM(0)) }
        {
            eprintln!("PostThreadMessageW({msg}) failed: {err}");
        }
    }

    fn stop(&mut self) {
        let Some(handle) = self.thread.take() else {
            return;
        };
        self.stopping.store(true, Relaxed);
        // SAFETY: `WM_QUIT` terminates the tracker thread's message loop cleanly.
        if let Err(err) =
            unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }
        {
            eprintln!("PostThreadMessageW(WM_QUIT) failed: {err}");
        }
        if handle.join().is_err() {
            eprintln!("window tracking thread panicked during shutdown");
        }
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_thread(
    ready_tx: mpsc::SyncSender<u32>,
    shared: SharedSnapshot,
    counters: Arc<TrackingCounters>,
    paused_flag: Arc<AtomicBool>,
    published_epoch: Arc<AtomicUsize>,
    stopping: Arc<AtomicBool>,
    start_paused: bool,
    on_update: NotifyCallback,
) {
    // Force message-queue creation before reporting our thread ID so immediate `PostThreadMessageW`
    // calls from the spawning thread never fail with `ERROR_INVALID_THREAD_ID`.
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid writable `MSG` local.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    // SAFETY: `GetCurrentThreadId` has no preconditions.
    let thread_id = unsafe { GetCurrentThreadId() };

    let mut state = LoopState {
        own_pid: std::process::id(),
        hooks: Vec::with_capacity(HOOK_RANGES.len()),
        coalescer: Coalescer::new(),
        windows: SnapshotState::default(),
        shared,
        counters,
        paused_flag,
        epoch: 0,
        published_epoch,
        paused: true,
        on_update,
    };
    let mut batch = PendingEvents::new();
    if !start_paused {
        state.resume(1);
    }
    let _ = ready_tx.send(thread_id);

    loop {
        if stopping.load(Relaxed) {
            return;
        }
        // SAFETY: `msg` is a valid writable `MSG` local.
        let received = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool();
        if received {
            if msg.message == WM_QUIT || stopping.load(Relaxed) {
                return;
            }
            let handled =
                msg.hwnd.0.is_null() && state.handle_control_message(msg.message, msg.wParam);
            if !handled {
                // SAFETY: `msg` was just retrieved by `PeekMessageW`.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        // PeekMessage can run hooks even when it returns no posted message.
        let timeout_ms = state.process_events(&mut batch);
        if received || timeout_ms == 0 {
            continue;
        }

        // SAFETY: Wait for queue input or the next coalescing deadline.
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl LoopState {
    fn handle_control_message(&mut self, message: u32, wparam: WPARAM) -> bool {
        match message {
            WM_TRACKER_PAUSE => self.pause(),
            WM_TRACKER_RESUME => self.resume(wparam.0),
            WM_TRACKER_REFRESH => self.refresh(),
            _ => return false,
        }
        true
    }

    fn pause(&mut self) {
        if self.paused {
            return;
        }
        PENDING.set(None);
        remove_hooks(&mut self.hooks);
        self.coalescer.reset();
        self.windows.clear_trail();
        self.paused = true;
        self.paused_flag.store(true, Release);
    }

    fn resume(&mut self, epoch: usize) {
        self.epoch = epoch;
        if self.paused {
            self.paused = false;
            self.paused_flag.store(false, Release);
            // Capture changes during the initial enumeration.
            PENDING.set(Some(PendingEvents::new()));
            install_hooks(&mut self.hooks);
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        if self.paused {
            return;
        }
        let at = CLOCK.with(QpcClock::now);
        self.coalescer.note_full_enumeration(at);
        if enumerate_all(self, at) {
            (self.on_update)();
        }
    }

    fn process_events(&mut self, batch: &mut PendingEvents) -> u32 {
        if self.paused {
            return INFINITE;
        }
        // Release the thread-local borrow before any window queries can reenter the hook.
        PENDING.with_borrow_mut(|slot| {
            if let Some(pending) = slot {
                std::mem::swap(batch, pending);
            }
        });
        let count = batch.drain(&mut self.coalescer, |event, dragging| {
            should_track(&self.windows, event, dragging)
        });
        if count != 0 {
            self.counters.events.fetch_add(count, Relaxed);
        }

        let at = CLOCK.with(QpcClock::now);
        let updated = match self.coalescer.tick(at) {
            Action::None => false,
            Action::ReadWindow(id) => read_single_window(self, window_handle(id), at),
            Action::EnumerateAll => enumerate_all(self, at),
        };
        if updated {
            (self.on_update)();
        }
        if PENDING.with_borrow(|slot| slot.as_ref().is_some_and(|events| !events.is_empty())) {
            return 0;
        }
        wait_timeout_ms(
            self.coalescer.next_deadline(),
            CLOCK.with(QpcClock::now),
            INFINITE,
        )
    }
}

fn install_hooks(hooks: &mut Vec<HWINEVENTHOOK>) {
    if !hooks.is_empty() {
        return;
    }
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    for &(min, max) in &HOOK_RANGES {
        // SAFETY: `win_event_proc` matches `WINEVENTPROC`; with `WINEVENT_OUTOFCONTEXT`, module is
        // `None` and notifications dispatch on this thread's message loop.
        let hook = unsafe { SetWinEventHook(min, max, None, Some(win_event_proc), 0, 0, flags) };
        if hook.0.is_null() {
            eprintln!("SetWinEventHook({min:#x}..={max:#x}) failed");
        } else {
            hooks.push(hook);
        }
    }
}

fn remove_hooks(hooks: &mut Vec<HWINEVENTHOOK>) {
    for hook in hooks.drain(..) {
        // SAFETY: `hook` was installed on this same thread and has not yet been unhooked.
        if !unsafe { UnhookWinEvent(hook) }.as_bool() {
            eprintln!("UnhookWinEvent({:?}) failed", hook.0);
        }
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time_ms: u32,
) {
    let Some(kind) = classify_win_event(event) else {
        return;
    };

    if is_object_event(kind) && (id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32) {
        return;
    }

    PENDING.with_borrow_mut(|slot| {
        if let Some(pending) = slot {
            pending.push(WindowEvent {
                kind,
                window: handle_to_u32(hwnd.0 as usize),
                at: CLOCK.with(QpcClock::now),
            });
        }
    });
}

fn window_handle(id: u32) -> HWND {
    HWND(id as i32 as isize as *mut c_void)
}

fn should_track(windows: &SnapshotState, event: WindowEvent, dragging: Option<u32>) -> bool {
    use WindowEventKind::*;

    let hwnd = window_handle(event.window);
    let dragged = dragging == Some(event.window);
    match event.kind {
        // Child-control reorders carry the container HWND instead of the desktop.
        // SAFETY: `GetDesktopWindow` has no preconditions.
        Reordered => hwnd.0.is_null() || hwnd == unsafe { GetDesktopWindow() },
        // The rate-limited drag read checks style and visibility itself.
        LocationChanged if dragged => true,
        LocationChanged => {
            // SAFETY: `IsWindowVisible` tolerates stale handles.
            !hwnd.0.is_null()
                && is_top_level_window(hwnd)
                && unsafe { IsWindowVisible(hwnd) }.as_bool()
        }
        Shown | Uncloaked => !hwnd.0.is_null() && is_top_level_window(hwnd),
        Destroyed | Hidden | Cloaked => {
            // A known window may already have an invalid handle by the time we see its event.
            !hwnd.0.is_null()
                && (dragged
                    || windows.knows_window(event.window)
                    || (event.kind != Destroyed && is_top_level_window(hwnd)))
        }
        _ => true,
    }
}

fn is_top_level_window(hwnd: HWND) -> bool {
    // SAFETY: `GetWindowLongW` and `GetAncestor` tolerate stale handles and return 0/null.
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    if (style & WS_CHILD) != 0 {
        return false;
    }
    // `GA_ROOT` walks parent windows only (not `GW_OWNER`), so owned top-level dialogs still
    // return themselves while child controls return their enclosing top-level window.
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    root == hwnd
}

struct EnumContext<'a> {
    own_pid: u32,
    state: &'a SnapshotState,
    candidates: Vec<WindowCandidate>,
}

fn enumerate_all(state: &mut LoopState, at: f64) -> bool {
    state.counters.full_enumerations.fetch_add(1, Relaxed);
    let mut ctx = EnumContext {
        own_pid: state.own_pid,
        state: &state.windows,
        candidates: Vec::with_capacity(64),
    };
    // SAFETY: `ctx` lives for the synchronous duration of `EnumWindows`.
    if let Err(err) = unsafe { EnumWindows(Some(collect_window), LPARAM(&raw mut ctx as isize)) } {
        state.published_epoch.store(0, Release);
        state.coalescer.retry_enumeration(at);
        eprintln!("EnumWindows failed: {err}");
        return false;
    }
    let dragged = state.coalescer.dragging();
    state
        .windows
        .apply_full(&ctx.candidates, state.own_pid, at, dragged);
    if !publish_snapshot(&state.shared, state.windows.snapshot()) {
        return false;
    }
    state.published_epoch.store(state.epoch, Release);
    true
}

fn read_single_window(state: &mut LoopState, hwnd: HWND, at: f64) -> bool {
    state.counters.single_reads.fetch_add(1, Relaxed);
    let Some(candidate) = read_candidate(hwnd, state.own_pid, true) else {
        return false;
    };
    if !state.windows.apply_single(&candidate, state.own_pid, at) {
        return false;
    }
    publish_snapshot(&state.shared, state.windows.snapshot())
}

fn publish_snapshot(shared: &SharedSnapshot, snapshot: &crate::geometry::PixelSnapshot) -> bool {
    match shared.lock() {
        Ok(mut guard) => {
            guard.clone_from(snapshot);
            true
        }
        Err(_) => {
            eprintln!("window snapshot mutex poisoned");
            false
        }
    }
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` points to the `EnumContext` owned by `enumerate_all` for this call.
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumContext<'_>) };
    let id = handle_to_u32(hwnd.0 as usize);
    let known = ctx.state.knows_window(id);
    if let Some(candidate) = read_candidate(hwnd, ctx.own_pid, known) {
        ctx.candidates.push(candidate);
    }
    BOOL(1)
}

fn read_candidate(hwnd: HWND, own_pid: u32, known: bool) -> Option<WindowCandidate> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid writable `u32` local.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == own_pid {
        return None;
    }

    // SAFETY: `hwnd` was provided by `EnumWindows` or a WinEvent callback.
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    let iconic = unsafe { IsIconic(hwnd) }.as_bool();
    if !visible && !iconic && !known {
        return None;
    }

    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;

    let mut class_buf = [0u16; 256];
    // SAFETY: `class_buf` is a valid writable slice.
    let class_len = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let class_name = if class_len > 0 {
        let len = (class_len as usize).min(class_buf.len());
        String::from_utf16_lossy(&class_buf[..len])
    } else {
        String::new()
    };

    let may_float = may_float(pid, own_pid, style, ex_style, &class_name);
    if !may_float && is_candidate_ignored(pid, own_pid, style, ex_style, &class_name) {
        return None;
    }

    let cloaked = read_cloaked(hwnd);
    // SAFETY: `GetWindow` tolerates any `HWND`.
    let has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
        .map(|owner| !owner.0.is_null())
        .unwrap_or(false);
    let layered_alpha = if (ex_style & WS_EX_LAYERED) != 0 {
        read_layered_alpha(hwnd)
    } else {
        None
    };

    let (frame, extended) = if visible && !iconic && cloaked != Some(true) {
        read_window_frame(hwnd)?
    } else {
        (PixelRect::default(), false)
    };
    let work_area = if may_float {
        read_work_area(hwnd)?
    } else {
        PixelRect::default()
    };

    Some(WindowCandidate {
        id: handle_to_u32(hwnd.0 as usize),
        pid,
        frame,
        work_area,
        visible,
        iconic,
        cloaked: cloaked == Some(true),
        dwm_confirmed: extended && cloaked == Some(false),
        style,
        ex_style,
        has_owner,
        layered_alpha,
        class_name,
    })
}

fn shown_app(hwnd: HWND) -> Option<WindowCandidate> {
    let own_pid = std::process::id();
    read_candidate(hwnd, own_pid, false).filter(|c| is_app_window(c, own_pid))
}

/// Whether an app's window is in front, not the desktop, the taskbar or one of ours.
pub(crate) fn app_in_front() -> bool {
    // SAFETY: Takes nothing; `shown_app` tolerates a missing window.
    shown_app(unsafe { GetForegroundWindow() }).is_some()
}

/// The apps' windows on show, the front one first.
pub(crate) fn app_windows() -> Vec<(HWND, WindowCandidate)> {
    unsafe extern "system" fn look(hwnd: HWND, found: LPARAM) -> BOOL {
        if let Some(app) = shown_app(hwnd) {
            // SAFETY: `found` points to the local below for the synchronous duration of
            // `EnumWindows`.
            unsafe { &mut *(found.0 as *mut Vec<(HWND, WindowCandidate)>) }.push((hwnd, app));
        }
        TRUE
    }
    let mut found = Vec::new();
    // SAFETY: As above.
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut found as isize)) };
    found
}

/// Brings those of `windows` that are minimised back behind `front`, in the order they had, and
/// activates none of them.
pub(crate) fn return_behind(windows: &[HWND], front: Option<HWND>) {
    let away = |w: &&HWND| Some(**w) != front && unsafe { IsIconic(**w) }.as_bool();
    let windows: Vec<_> = windows.iter().filter(away).map(|w| w.0 as usize).collect();
    let front = front.map(|w| w.0 as usize);
    // Each has to be back before the next one, and its app may take its time.
    thread::spawn(move || {
        for window in windows.iter().map(|&w| HWND(w as *mut _)) {
            // SAFETY: All of these tolerate windows that are gone.
            unsafe {
                if IsHungAppWindow(window).as_bool() {
                    continue;
                }
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                // At the bottom, a window would no longer stay on top.
                if GetWindowLongW(window, GWL_EXSTYLE) as u32 & WIN_WS_EX_TOPMOST.0 == 0 {
                    let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                    let _ = SetWindowPos(window, Some(HWND_BOTTOM), 0, 0, 0, 0, still);
                }
            }
        }
        let Some(front) = front.map(|w| HWND(w as *mut _)) else {
            return;
        };
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(50));
            hand_back(front, &windows);
        }
    });
}

/// Gives the keyboard back to `front` when one of `others` has taken it from behind, as some do
/// once they are back. Only the app that has it may hand it on, so it is asked to.
fn hand_back(front: HWND, others: &[usize]) {
    // SAFETY: Takes nothing.
    let active = unsafe { GetForegroundWindow() };
    let first = |w: &HWND| *w == front || *w == active;
    if others.contains(&(active.0 as usize))
        && app_windows().into_iter().map(|(w, _)| w).find(first) == Some(front)
    {
        let (command, window) = (WPARAM(SC_HOTKEY as usize), LPARAM(front.0 as isize));
        // SAFETY: Tolerates windows that are gone.
        let _ = unsafe { PostMessageW(Some(active), WM_SYSCOMMAND, command, window) };
    }
}

fn read_cloaked(hwnd: HWND) -> Option<bool> {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is a valid writable `u32` matching `size_of::<u32>()`.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    ok.ok().map(|()| cloaked != 0)
}

fn read_layered_alpha(hwnd: HWND) -> Option<u8> {
    let mut alpha = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    // SAFETY: Output pointers are valid writable locals.
    let ok = unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) };
    (ok.is_ok() && (flags.0 & LWA_ALPHA.0) != 0).then_some(alpha)
}

fn read_window_frame(hwnd: HWND) -> Option<(PixelRect, bool)> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid writable `RECT` matching `size_of::<RECT>()`.
    let dwm = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if dwm.is_err() {
        // SAFETY: `rect` is a valid writable `RECT`.
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    }
    Some((
        PixelRect::new(rect.left, rect.top, rect.right, rect.bottom),
        dwm.is_ok(),
    ))
}

fn read_work_area(hwnd: HWND) -> Option<PixelRect> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid writable `MONITORINFO` with its size set, and `MonitorFromWindow`
    // tolerates any `HWND`.
    let ok =
        unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) };
    let work = info.rcWork;
    ok.as_bool()
        .then(|| PixelRect::new(work.left, work.top, work.right, work.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_starts_pauses_resumes_and_shuts_down_cleanly() {
        let snapshot = SharedSnapshot::default();
        let tracker = Tracker::start(Arc::clone(&snapshot), || {}).expect("start tracker");
        let listed = || tracker.counters().snapshot().full_enumerations;
        let soon = |done: &dyn Fn() -> bool| {
            (0..200).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                done()
            })
        };
        assert!(listed() >= 1);
        tracker.pause();
        assert!(soon(&|| tracker.is_paused()));
        let before = listed();
        tracker.resume();
        assert!(soon(&|| !tracker.is_paused() && listed() > before));
        let before = listed();
        tracker.refresh();
        assert!(soon(&|| listed() > before));
        tracker.shutdown();
    }
}
