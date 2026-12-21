//! The click-through, always-on-top window per monitor and its DirectComposition swap chain.
//!
//! The UI thread owns each `OverlayWindow` through surface retirement. The render thread owns
//! the immediate context, all swap chains, and the entire DirectComposition visual tree.

pub mod check;
pub mod clock;
#[cfg(any(windows, test))]
pub(crate) mod replacement;
#[cfg(any(windows, test))]
pub(crate) mod shutdown;

#[cfg(windows)]
mod surface;
#[cfg(windows)]
mod window;

use crate::gpu::{DeviceLoss, classify_device_loss, device_loss_from_reason};

/// Triple-buffered flip-discard swap chain: one buffer on screen, one DWM may still be reading
/// across mismatched multi-monitor refresh rates or desktop capture, and one free to draw into.
pub const BUFFER_COUNT: u32 = 3;
/// Allow two frames in flight across the 3-buffer ring so triple buffering absorbs transient
/// DWM/GPU variance instead of dropping frames on minor vblank jitter.
pub const MAX_FRAME_LATENCY: u32 = 2;
/// Immediate flip submission (`Present(0, 0)`): DirectComposition composites strictly on vblank
/// without tearing, and [`Clock`] is phase-locked to DWM vblanks, eliminating FIFO sync-interval
/// queue stalls.
pub const SYNC_INTERVAL: u32 = 0;
/// Direct3D 11 maximum 2D texture dimension (`D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION`).
pub const MAX_SURFACE_DIMENSION: u32 = 16_384;

pub const HRESULT_STATUS_OCCLUDED: i32 = 0x087A_0001;
pub const HRESULT_WAS_STILL_DRAWING: i32 = 0x887A_000A_u32 as i32;
/// `D3DDDIERR_DEVICEREMOVED`, documented as a possible `IDXGISwapChain::Present` return.
pub const HRESULT_D3DDDI_DEVICE_REMOVED: i32 = 0x8876_0870_u32 as i32;

pub(crate) const WM_DPICHANGED_RAW: u32 = 0x02E0;
pub(crate) const WM_PAINT_RAW: u32 = 0x000F;
pub(crate) const WM_ERASEBKGND_RAW: u32 = 0x0014;
pub(crate) const WM_MOUSEACTIVATE_RAW: u32 = 0x0021;
pub(crate) const WM_NCHITTEST_RAW: u32 = 0x0084;
pub(crate) const HTTRANSPARENT_RAW: isize = -1;
pub(crate) const MA_NOACTIVATE_RAW: isize = 3;

/// Validated non-zero swap-chain dimensions in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceSize {
    pub width: u32,
    pub height: u32,
}

impl SurfaceSize {
    pub const fn new(width: u32, height: u32) -> Option<Self> {
        if width == 0
            || height == 0
            || width > MAX_SURFACE_DIMENSION
            || height > MAX_SURFACE_DIMENSION
        {
            return None;
        }
        Some(Self { width, height })
    }
}

/// A monitor's overlay rectangle in physical pixels.
///
/// Origins can be negative on secondary monitors placed left of or above the primary monitor;
/// dimensions are always positive and fit in Win32 `i32` coordinates and D3D11 texture limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Option<Self> {
        if SurfaceSize::new(width, height).is_none() {
            return None;
        }
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub const fn size(&self) -> SurfaceSize {
        SurfaceSize {
            width: self.width,
            height: self.height,
        }
    }

    pub const fn win32_size(&self) -> (i32, i32) {
        (self.width as i32, self.height as i32)
    }
}

/// Whether `ResizeBuffers` needs to run for a requested monitor size.
pub const fn needs_resize(current: SurfaceSize, requested: SurfaceSize) -> bool {
    current.width != requested.width || current.height != requested.height
}

/// Action the swap chain should take at the start of `begin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeginAction {
    /// The overlay is paused/hidden: take no back buffer and do not poll the waitable.
    SkipPaused,
    /// A previous frame consumed a latency-semaphore token and was dropped without presenting;
    /// reuse that token without polling the waitable again (which would deadlock at count 0).
    ReuseHeldToken,
    /// Wait on the DXGI frame-latency waitable object (with a short bounded timeout preemptible by
    /// the control wake event).
    PollWaitable,
}

/// Host-testable state machine tracking pause visibility and DXGI latency-semaphore tokens.
///
/// Every `WAIT_OBJECT_0` on the DXGI frame-latency waitable decrements its kernel semaphore by 1,
/// and only a completed `Present` increments it back. Keeping `token_held` ensures a cancelled
/// frame never orphans the token and deadlocks subsequent ticks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LatencyGate {
    hidden: bool,
    token_held: bool,
}

impl LatencyGate {
    pub const fn new() -> Self {
        Self {
            hidden: false,
            token_held: false,
        }
    }

    pub const fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub const fn is_token_held(&self) -> bool {
        self.token_held
    }

    pub const fn begin_action(&self) -> BeginAction {
        if self.hidden {
            BeginAction::SkipPaused
        } else if self.token_held {
            BeginAction::ReuseHeldToken
        } else {
            BeginAction::PollWaitable
        }
    }

    pub fn note_wait_acquired(&mut self) {
        self.token_held = true;
    }

    pub fn note_presented(&mut self) {
        self.token_held = false;
    }

    /// Marks the overlay hidden, returning `true` only when transitioning from visible to hidden.
    pub fn note_hide(&mut self) -> bool {
        if self.hidden {
            false
        } else {
            self.hidden = true;
            true
        }
    }

    /// Marks the overlay visible, returning `true` only when transitioning from hidden to visible.
    pub fn note_show(&mut self) -> bool {
        if self.hidden {
            self.hidden = false;
            true
        } else {
            false
        }
    }
}

/// Per-monitor frame checkpoint decision against its active state and shared pause gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateDecision {
    /// Monitor is already inactive on the render thread; skip without counting a paused tick.
    SkipInactive,
    /// Monitor was active on the render thread but its shared pause gate closed; cancel the frame
    /// without acquiring, submitting or presenting and increment `paused_ticks`.
    CancelPaused,
    /// Monitor is active and its shared pause gate is open; proceed with the next stage.
    Proceed,
}

/// Evaluates whether a monitor may proceed past a frame checkpoint (entry, before `begin`, before
/// GPU submission, or immediately before `Present`).
pub const fn evaluate_frame_gate(active: bool, gate_open: bool) -> GateDecision {
    if !active {
        GateDecision::SkipInactive
    } else if !gate_open {
        GateDecision::CancelPaused
    } else {
        GateDecision::Proceed
    }
}

/// Initial backoff after a transient non-device-loss `Scene::new` failure (1 s).
pub const SCENE_RETRY_INITIAL_NS: u64 = 1_000_000_000;
/// Maximum backoff for repeated `Scene::new` failures (30 s).
pub const SCENE_RETRY_MAX_NS: u64 = 30_000_000_000;

/// Exponential backoff schedule for retrying transient per-monitor `Scene::new` failures.
///
/// Timestamps are monotonic nanoseconds matching `Clock::now_ns`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryBackoff {
    initial_ns: u64,
    max_ns: u64,
    failures: u32,
    next_retry_ns: Option<u64>,
}

impl RetryBackoff {
    pub const fn new(initial_ns: u64, max_ns: u64) -> Self {
        Self {
            initial_ns,
            max_ns,
            failures: 0,
            next_retry_ns: None,
        }
    }

    pub const fn scene_default() -> Self {
        Self::new(SCENE_RETRY_INITIAL_NS, SCENE_RETRY_MAX_NS)
    }

    pub const fn failures(&self) -> u32 {
        self.failures
    }

    pub const fn next_retry_ns(&self) -> Option<u64> {
        self.next_retry_ns
    }

    /// Backoff delay (ns) for `failure_index` (`0` = first failure): `initial * 2^index`, capped
    /// at `max_ns`.
    pub const fn delay_for(&self, failure_index: u32) -> u64 {
        let shift = if failure_index < 63 {
            failure_index
        } else {
            63
        };
        let delay = self.initial_ns.saturating_mul(1u64 << shift);
        if delay > self.max_ns {
            self.max_ns
        } else {
            delay
        }
    }

    /// Whether an attempt is due at monotonic `now_ns` (always `true` before the first failure).
    pub const fn is_due(&self, now_ns: u64) -> bool {
        match self.next_retry_ns {
            None => true,
            Some(deadline) => now_ns >= deadline,
        }
    }

    /// Records a failed attempt at `now_ns`, schedules the next retry, and returns the delay (ns).
    pub fn record_failure(&mut self, now_ns: u64) -> u64 {
        let delay = self.delay_for(self.failures);
        self.failures = self.failures.saturating_add(1);
        self.next_retry_ns = Some(now_ns.saturating_add(delay));
        delay
    }

    /// Clears accumulated failures after a successful attempt.
    pub fn reset(&mut self) {
        self.failures = 0;
        self.next_retry_ns = None;
    }
}

impl Default for RetryBackoff {
    fn default() -> Self {
        Self::scene_default()
    }
}

/// Per-monitor readiness snapshot used by [`plan_render_wait`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorWaitState {
    pub active: bool,
    pub gate_open: bool,
    pub has_scene: bool,
    pub next_retry_ns: Option<u64>,
}

/// How the render thread should wait before its next iteration when a GPU is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderWait {
    /// Nothing needs rendering or polling: wait indefinitely on the wake event.
    SleepUntilCommand,
    /// At least one active monitor has a scene ready, or a surface check is pending: run the
    /// fixed-rate frame clock.
    FrameClock,
    /// No active monitor has a scene ready (and no surface check is pending), but at least one
    /// active monitor needs scene creation now (`wait_ns == 0`) or at a backoff deadline
    /// (`wait_ns > 0`).
    RetryScene { wait_ns: u64 },
}

/// Chooses how the render thread sleeps so monitors without a scene wake only at their retry
/// deadline instead of at the frame rate.
pub fn plan_render_wait(
    monitors: impl IntoIterator<Item = MonitorWaitState>,
    surface_check_pending: bool,
    now_ns: u64,
) -> RenderWait {
    let mut earliest_retry: Option<u64> = None;
    for mon in monitors {
        if evaluate_frame_gate(mon.active, mon.gate_open) != GateDecision::Proceed {
            continue;
        }
        if mon.has_scene {
            return RenderWait::FrameClock;
        }
        let deadline = mon.next_retry_ns.unwrap_or(now_ns);
        earliest_retry = Some(match earliest_retry {
            Some(prev) => prev.min(deadline),
            None => deadline,
        });
    }
    if surface_check_pending {
        return RenderWait::FrameClock;
    }
    match earliest_retry {
        Some(deadline) => RenderWait::RetryScene {
            wait_ns: deadline.saturating_sub(now_ns),
        },
        None => RenderWait::SleepUntilCommand,
    }
}

/// Converts a non-negative nanosecond wait into a finite Win32 `WaitForSingleObject` millisecond
/// timeout, rounding up so sub-millisecond remainders do not spin and clamping below `INFINITE`.
pub const fn wait_ns_to_timeout_ms(wait_ns: u64) -> u32 {
    let ms = wait_ns.div_ceil(1_000_000);
    if ms >= u32::MAX as u64 {
        u32::MAX - 1
    } else {
        ms as u32
    }
}

/// Bounded retry interval when `PostMessageW(WM_APP_DEVICE_LOST)` fails (500 ms).
pub const DEVICE_LOSS_REPOST_INTERVAL_NS: u64 = 500_000_000;

/// Render-thread delivery state for the device-loss recovery signal to the UI thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DeviceLossSignal {
    /// A GPU is installed; no device-loss recovery is pending.
    #[default]
    Healthy,
    /// The GPU was torn down, `PostMessageW` failed (e.g. `ERROR_NOT_ENOUGH_QUOTA`), and the
    /// next re-post attempt is due at `next_post_ns`.
    RetryPost { next_post_ns: u64 },
    /// `PostMessageW` accepted `WM_APP_DEVICE_LOST`; waiting for `InstallGpu`.
    AwaitingGpu,
}

impl DeviceLossSignal {
    /// Records a device-loss teardown and whether the initial `PostMessageW` succeeded.
    pub fn on_device_lost(&mut self, now_ns: u64, posted: bool) {
        *self = if posted {
            Self::AwaitingGpu
        } else {
            Self::RetryPost {
                next_post_ns: now_ns.saturating_add(DEVICE_LOSS_REPOST_INTERVAL_NS),
            }
        };
    }

    /// True when a failed `PostMessageW` is due to be retried at `now_ns`.
    pub const fn should_repost(&self, now_ns: u64) -> bool {
        matches!(*self, Self::RetryPost { next_post_ns } if now_ns >= next_post_ns)
    }

    /// Records the outcome of a re-post attempt at `now_ns`.
    pub fn on_repost_attempt(&mut self, now_ns: u64, posted: bool) {
        if !matches!(self, Self::RetryPost { .. }) {
            return;
        }
        self.on_device_lost(now_ns, posted);
    }

    /// Returns how long to sleep before the next re-post attempt, or `None` to wait for a command.
    pub const fn wait_ns(&self, now_ns: u64) -> Option<u64> {
        match *self {
            Self::RetryPost { next_post_ns } => Some(next_post_ns.saturating_sub(now_ns)),
            Self::Healthy | Self::AwaitingGpu => None,
        }
    }

    /// Clears device-loss state once the UI thread installs a replacement GPU.
    pub fn on_gpu_installed(&mut self) {
        *self = Self::Healthy;
    }
}

/// Non-error outcome of `Frame::present`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentStatus {
    /// Frame queued for DirectComposition presentation.
    Presented,
    /// Output is currently occluded (`DXGI_STATUS_OCCLUDED`).
    Occluded,
    /// Presentation queue was still busy (`DXGI_ERROR_WAS_STILL_DRAWING`).
    Busy,
}

/// Full classification of an `IDXGISwapChain::Present` HRESULT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentOutcome {
    Presented,
    Occluded,
    Busy,
    DeviceLost(DeviceLoss),
    Failed(i32),
}

impl PresentOutcome {
    /// Whether DXGI accepted a present that will replenish the frame-latency semaphore.
    pub const fn consumes_latency_token(&self) -> bool {
        matches!(self, Self::Presented | Self::Occluded)
    }
}

/// Classifies an HRESULT from an overlay DXGI/D3D11 call as device loss, including
/// `D3DDDIERR_DEVICEREMOVED` (`0x88760870`).
pub const fn classify_overlay_device_loss(hr: i32) -> Option<DeviceLoss> {
    if let Some(loss) = classify_device_loss(hr) {
        return Some(loss);
    }
    if hr == HRESULT_D3DDDI_DEVICE_REMOVED {
        return Some(DeviceLoss::Other(hr));
    }
    None
}

/// Resolves device loss for a failed overlay call using both its HRESULT and the device's
/// `GetDeviceRemovedReason` result. A failing device reason always wins.
pub const fn resolve_overlay_device_loss(
    call_hr: i32,
    device_reason: Option<DeviceLoss>,
) -> Option<DeviceLoss> {
    if let Some(loss) = device_reason {
        return Some(loss);
    }
    classify_overlay_device_loss(call_hr)
}

/// Classifies an `IDXGISwapChain::Present` HRESULT into a structured [`PresentOutcome`].
pub const fn classify_present_hresult(hr: i32) -> PresentOutcome {
    if hr == 0 {
        return PresentOutcome::Presented;
    }
    if hr == HRESULT_STATUS_OCCLUDED {
        return PresentOutcome::Occluded;
    }
    if hr == HRESULT_WAS_STILL_DRAWING {
        return PresentOutcome::Busy;
    }
    if let Some(loss) = classify_overlay_device_loss(hr) {
        return PresentOutcome::DeviceLost(loss);
    }
    if hr > 0 {
        PresentOutcome::Presented
    } else {
        PresentOutcome::Failed(hr)
    }
}

/// Classifies a `Present` HRESULT together with `ID3D11Device::GetDeviceRemovedReason`.
///
/// Any failed `Present` consults `reason_hr` so `D3DDDIERR_DEVICEREMOVED` or device loss masked
/// behind another error code still routes to recovery.
pub const fn classify_present_with_reason(hr: i32, reason_hr: i32) -> PresentOutcome {
    match classify_present_hresult(hr) {
        PresentOutcome::DeviceLost(_) | PresentOutcome::Failed(_) => {
            match resolve_overlay_device_loss(hr, device_loss_from_reason(reason_hr)) {
                Some(loss) => PresentOutcome::DeviceLost(loss),
                None => PresentOutcome::Failed(hr),
            }
        }
        other => other,
    }
}

/// What the overlay window procedure should return for a given Win32 message ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMessageAction {
    Return(isize),
    Paint,
    DpiChanged,
    Default,
}

/// Pure message dispatch for the overlay `wnd_proc`: always click-through, never activating, no
/// GDI background erase.
pub const fn handle_window_message(msg: u32) -> WindowMessageAction {
    match msg {
        WM_PAINT_RAW => WindowMessageAction::Paint,
        WM_DPICHANGED_RAW => WindowMessageAction::DpiChanged,
        WM_NCHITTEST_RAW => WindowMessageAction::Return(HTTRANSPARENT_RAW),
        WM_MOUSEACTIVATE_RAW => WindowMessageAction::Return(MA_NOACTIVATE_RAW),
        WM_ERASEBKGND_RAW => WindowMessageAction::Return(1),
        _ => WindowMessageAction::Default,
    }
}

#[cfg(any(windows, test))]
pub(crate) mod paint {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    pub(crate) struct PaintCheck {
        requested: Arc<AtomicBool>,
        due_ns: Option<u64>,
    }

    impl PaintCheck {
        pub fn notifier(&self, wake: impl Fn() + 'static) -> impl Fn() + 'static {
            let requested = Arc::clone(&self.requested);
            move || {
                if !requested.swap(true, Ordering::Relaxed) {
                    wake();
                }
            }
        }

        pub fn pending(&self) -> bool {
            self.due_ns.is_some()
        }

        pub fn poll<E: std::fmt::Display>(
            &mut self,
            now_ns: u64,
            check: impl FnOnce() -> Result<bool, E>,
        ) -> Result<(), String> {
            if !self.take_due(now_ns) {
                return Ok(());
            }
            match check() {
                Ok(true) => Ok(()),
                Ok(false) => Err("DirectComposition device invalid".into()),
                Err(err) => Err(format!("CheckDeviceState failed: {err}")),
            }
        }

        pub(super) fn take_due(&mut self, now_ns: u64) -> bool {
            // Collect paints from all targets for one 60 Hz frame without extending the deadline.
            if !self.requested.load(Ordering::Relaxed) {
                return false;
            }
            let due = self
                .due_ns
                .get_or_insert_with(|| now_ns.saturating_add(16_000_000));
            if now_ns < *due {
                return false;
            }
            // A paint during CheckDeviceState needs its own check.
            self.requested.store(false, Ordering::Relaxed);
            self.due_ns = None;
            true
        }
    }
}

#[cfg(windows)]
mod err {
    use std::fmt;

    use crate::gpu::DeviceLoss;

    /// Errors returned by overlay windowing, swap-chain, DirectComposition and clock operations.
    #[derive(Debug)]
    pub enum Error {
        InvalidConfig(&'static str),
        Window(windows::core::Error),
        Dxgi(windows::core::Error),
        DirectComposition(windows::core::Error),
        Clock(windows::core::Error),
        Waitable(u32),
        DeviceLost(DeviceLoss),
    }

    impl Error {
        pub const fn device_loss(&self) -> Option<DeviceLoss> {
            match self {
                Self::DeviceLost(loss) => Some(*loss),
                _ => None,
            }
        }
    }

    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::InvalidConfig(msg) => write!(f, "invalid overlay configuration: {msg}"),
                Self::Window(err) => write!(f, "overlay window error: {err}"),
                Self::Dxgi(err) => write!(f, "overlay DXGI error: {err}"),
                Self::DirectComposition(err) => write!(f, "overlay DirectComposition error: {err}"),
                Self::Clock(err) => write!(f, "frame clock error: {err}"),
                Self::Waitable(code) => write!(f, "frame latency wait failed (status {code})"),
                Self::DeviceLost(loss) => write!(f, "Direct3D 11 {loss}"),
            }
        }
    }

    impl std::error::Error for Error {}
}

#[cfg(windows)]
pub use check::SurfaceCheck;
pub use check::{
    MapOutcome, MapStatus, SurfaceCheckMachine, classify_map_hresult, classify_map_with_reason,
    premultiplied_check_bgra,
};
pub use clock::{Cadence, Tick};
#[cfg(windows)]
pub use clock::{Clock, WaitOutcome};
#[cfg(windows)]
pub use err::Error;
#[cfg(windows)]
pub use surface::{CompositionSwapChain, Frame, Overlay, Surface};
#[cfg(windows)]
pub(crate) use window::set_paint_handler;
#[cfg(windows)]
pub use window::{OverlayWindow, enable_per_monitor_dpi};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::{
        HRESULT_DEVICE_HUNG, HRESULT_DEVICE_REMOVED, HRESULT_DEVICE_RESET,
        HRESULT_DRIVER_INTERNAL_ERROR,
    };

    #[test]
    fn swap_chain_constants_enable_non_stalling_triple_buffering() {
        // Triple-buffered flip-discard with 2 frames of latency headroom and Present(0, 0) paced
        // by the DWM vblank-locked Clock.
        assert_eq!(BUFFER_COUNT, 3);
        assert_eq!(MAX_FRAME_LATENCY, 2);
        const { assert!(MAX_FRAME_LATENCY < BUFFER_COUNT) };
        assert_eq!(SYNC_INTERVAL, 0);
    }

    #[test]
    fn surface_size_and_pixel_rect_validate_dimensions_and_allow_negative_origins() {
        assert_eq!(SurfaceSize::new(0, 1080), None);
        assert_eq!(SurfaceSize::new(1920, 0), None);
        assert_eq!(SurfaceSize::new(MAX_SURFACE_DIMENSION + 1, 100), None);
        let size = SurfaceSize::new(3840, 2160).unwrap();
        assert!(!needs_resize(size, size));
        assert!(needs_resize(size, SurfaceSize::new(1920, 1080).unwrap()));

        // Secondary monitor to the left/above the primary monitor has negative coordinates.
        let rect = PixelRect::new(-1920, -240, 1920, 1080).unwrap();
        assert_eq!(rect.size(), SurfaceSize::new(1920, 1080).unwrap());
        assert_eq!(rect.win32_size(), (1920, 1080));
        assert_eq!(PixelRect::new(0, 0, 0, 1080), None);
    }

    #[test]
    fn latency_gate_reuses_token_on_cancel_and_blocks_all_work_while_hidden() {
        let mut gate = LatencyGate::new();
        assert_eq!(gate.begin_action(), BeginAction::PollWaitable);

        // Normal frame: poll -> acquire -> present -> poll again.
        gate.note_wait_acquired();
        assert!(gate.is_token_held());
        assert_eq!(gate.begin_action(), BeginAction::ReuseHeldToken);
        gate.note_presented();
        assert!(!gate.is_token_held());
        assert_eq!(gate.begin_action(), BeginAction::PollWaitable);

        // Cancelled frame (dropped without present) keeps the token across a hide/show cycle.
        gate.note_wait_acquired();
        assert!(gate.note_hide());
        assert!(!gate.note_hide()); // idempotent
        assert_eq!(gate.begin_action(), BeginAction::SkipPaused);
        assert!(gate.note_show());
        assert!(!gate.note_show()); // idempotent
        assert_eq!(gate.begin_action(), BeginAction::ReuseHeldToken);

        gate.note_presented();
        assert_eq!(gate.begin_action(), BeginAction::PollWaitable);
    }

    #[test]
    fn present_hresult_classification_handles_ok_occluded_busy_and_device_loss() {
        assert_eq!(classify_present_hresult(0), PresentOutcome::Presented);
        assert!(PresentOutcome::Presented.consumes_latency_token());

        assert_eq!(
            classify_present_hresult(HRESULT_STATUS_OCCLUDED),
            PresentOutcome::Occluded
        );
        assert!(PresentOutcome::Occluded.consumes_latency_token());

        assert_eq!(
            classify_present_hresult(HRESULT_WAS_STILL_DRAWING),
            PresentOutcome::Busy
        );
        assert!(!PresentOutcome::Busy.consumes_latency_token());

        assert_eq!(
            classify_present_hresult(HRESULT_DEVICE_REMOVED),
            PresentOutcome::DeviceLost(DeviceLoss::Removed)
        );
        assert_eq!(
            classify_present_hresult(HRESULT_DEVICE_RESET),
            PresentOutcome::DeviceLost(DeviceLoss::Reset)
        );
        assert_eq!(
            classify_present_hresult(HRESULT_DEVICE_HUNG),
            PresentOutcome::DeviceLost(DeviceLoss::Hung)
        );
        assert_eq!(
            classify_present_hresult(HRESULT_DRIVER_INTERNAL_ERROR),
            PresentOutcome::DeviceLost(DeviceLoss::DriverInternalError)
        );
        assert_eq!(
            classify_present_hresult(HRESULT_D3DDDI_DEVICE_REMOVED),
            PresentOutcome::DeviceLost(DeviceLoss::Other(HRESULT_D3DDDI_DEVICE_REMOVED))
        );

        let oom = 0x8007_000E_u32 as i32;
        assert_eq!(classify_present_hresult(oom), PresentOutcome::Failed(oom));
        assert!(!PresentOutcome::Failed(oom).consumes_latency_token());
    }

    #[test]
    fn present_hresult_with_reason_enriches_and_catches_masked_device_loss() {
        let e_fail = 0x8000_4005_u32 as i32;
        let oom = 0x8007_000E_u32 as i32;

        // `D3DDDIERR_DEVICEREMOVED` is device loss even if `GetDeviceRemovedReason` is `S_OK`,
        // and uses the specific DXGI reason when available.
        assert_eq!(
            classify_present_with_reason(HRESULT_D3DDDI_DEVICE_REMOVED, 0),
            PresentOutcome::DeviceLost(DeviceLoss::Other(HRESULT_D3DDDI_DEVICE_REMOVED))
        );
        assert_eq!(
            classify_present_with_reason(HRESULT_D3DDDI_DEVICE_REMOVED, HRESULT_DEVICE_HUNG),
            PresentOutcome::DeviceLost(DeviceLoss::Hung)
        );

        // Any failed `Present` upgrades to `DeviceLost` when the device reports removal.
        assert_eq!(
            classify_present_with_reason(e_fail, HRESULT_DEVICE_REMOVED),
            PresentOutcome::DeviceLost(DeviceLoss::Removed)
        );
        assert_eq!(
            classify_present_with_reason(oom, HRESULT_DEVICE_RESET),
            PresentOutcome::DeviceLost(DeviceLoss::Reset)
        );
        assert_eq!(
            classify_present_with_reason(oom, 0),
            PresentOutcome::Failed(oom)
        );

        // Non-error `Present` outcomes do not become device loss.
        assert_eq!(
            classify_present_with_reason(0, HRESULT_DEVICE_REMOVED),
            PresentOutcome::Presented
        );
        assert_eq!(
            classify_present_with_reason(HRESULT_STATUS_OCCLUDED, HRESULT_DEVICE_REMOVED),
            PresentOutcome::Occluded
        );
        assert_eq!(
            classify_present_with_reason(HRESULT_WAS_STILL_DRAWING, HRESULT_DEVICE_REMOVED),
            PresentOutcome::Busy
        );
    }

    #[test]
    fn frame_gate_cancels_paused_monitors_before_acquire_and_present() {
        assert_eq!(
            evaluate_frame_gate(false, false),
            GateDecision::SkipInactive
        );
        assert_eq!(evaluate_frame_gate(false, true), GateDecision::SkipInactive);
        assert_eq!(evaluate_frame_gate(true, false), GateDecision::CancelPaused);
        assert_eq!(evaluate_frame_gate(true, true), GateDecision::Proceed);

        // Simulate a monitor pausing between entry and `begin`: must not acquire or present.
        let counters = crate::stats::Counters::new();
        let run_frame = |active: bool,
                         gate_entry: bool,
                         gate_before_begin: bool,
                         gate_before_present: bool,
                         gate_after_present: bool|
         -> (bool, bool) {
            match evaluate_frame_gate(active, gate_entry) {
                GateDecision::SkipInactive => return (false, false),
                GateDecision::CancelPaused => {
                    counters
                        .paused_ticks
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return (false, false);
                }
                GateDecision::Proceed => {}
            }
            if evaluate_frame_gate(active, gate_before_begin) != GateDecision::Proceed {
                counters
                    .paused_ticks
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return (false, false);
            }
            let acquired = true;
            if evaluate_frame_gate(active, gate_before_present) != GateDecision::Proceed {
                counters
                    .paused_ticks
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return (acquired, false);
            }
            let presented = true;
            if evaluate_frame_gate(active, gate_after_present) != GateDecision::Proceed {
                counters
                    .paused_frames
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            (acquired, presented)
        };

        // Inactive monitor: no acquire, no present, no paused_ticks.
        assert_eq!(run_frame(false, false, false, false, false), (false, false));
        assert_eq!(counters.snapshot().paused_ticks, 0);

        // Pause arrives after entry, before `begin`: no acquire, no present, +1 paused_tick.
        assert_eq!(run_frame(true, true, false, false, false), (false, false));
        assert_eq!(counters.snapshot().paused_ticks, 1);
        assert_eq!(counters.snapshot().paused_frames, 0);

        // Pause arrives after `begin` / `before_present`, before `Present`: acquired, not
        // presented, +1 paused_tick, 0 paused_frames.
        assert_eq!(run_frame(true, true, true, false, false), (true, false));
        assert_eq!(counters.snapshot().paused_ticks, 2);
        assert_eq!(counters.snapshot().paused_frames, 0);

        // Pause arrives concurrently during `Present`: recorded in `paused_frames`.
        assert_eq!(run_frame(true, true, true, true, false), (true, true));
        assert_eq!(counters.snapshot().paused_ticks, 2);
        assert_eq!(counters.snapshot().paused_frames, 1);

        // Active throughout: acquired and presented with no pause counters bumped.
        assert_eq!(run_frame(true, true, true, true, true), (true, true));
        assert_eq!(counters.snapshot().paused_ticks, 2);
        assert_eq!(counters.snapshot().paused_frames, 1);
    }

    #[test]
    fn scene_retry_backoff_doubles_caps_resets_and_saturates() {
        let mut backoff = RetryBackoff::scene_default();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_retry_ns(), None);
        assert!(backoff.is_due(0));

        // 1 s, 2 s, 4 s, 8 s, 16 s, 30 s (capped), 30 s...
        let expected_secs = [1, 2, 4, 8, 16, 30, 30, 30];
        let mut now = 10_000_000_000_u64;
        for (i, &secs) in expected_secs.iter().enumerate() {
            let expected_ns = secs * 1_000_000_000;
            assert_eq!(backoff.delay_for(i as u32), expected_ns);
            assert_eq!(backoff.record_failure(now), expected_ns);
            assert_eq!(backoff.failures(), (i + 1) as u32);
            let deadline = now + expected_ns;
            assert_eq!(backoff.next_retry_ns(), Some(deadline));
            assert!(!backoff.is_due(deadline - 1));
            assert!(backoff.is_due(deadline));
            now = deadline;
        }

        // Huge failure count and near-u64::MAX timestamps never overflow.
        assert_eq!(backoff.delay_for(u32::MAX), SCENE_RETRY_MAX_NS);
        let mut near_max = RetryBackoff::scene_default();
        near_max.record_failure(u64::MAX - 5);
        assert_eq!(near_max.next_retry_ns(), Some(u64::MAX));
        assert!(near_max.is_due(u64::MAX));

        // Reset returns to immediate retry and 1 s initial delay.
        backoff.reset();
        assert_eq!(backoff.failures(), 0);
        assert_eq!(backoff.next_retry_ns(), None);
        assert!(backoff.is_due(0));
        assert_eq!(backoff.record_failure(500), SCENE_RETRY_INITIAL_NS);
    }

    #[test]
    fn render_wait_sleeps_until_scene_retry_deadline_instead_of_frame_rate() {
        let now = 5_000_000_000_u64;
        let idle = MonitorWaitState {
            active: false,
            gate_open: false,
            has_scene: false,
            next_retry_ns: None,
        };
        let paused_gate = MonitorWaitState {
            active: true,
            gate_open: false,
            has_scene: false,
            next_retry_ns: None,
        };
        let needs_initial = MonitorWaitState {
            active: true,
            gate_open: true,
            has_scene: false,
            next_retry_ns: None,
        };
        let retry_in_4s = MonitorWaitState {
            active: true,
            gate_open: true,
            has_scene: false,
            next_retry_ns: Some(now + 4_000_000_000),
        };
        let retry_in_1s = MonitorWaitState {
            active: true,
            gate_open: true,
            has_scene: false,
            next_retry_ns: Some(now + 1_000_000_000),
        };
        let retry_overdue = MonitorWaitState {
            active: true,
            gate_open: true,
            has_scene: false,
            next_retry_ns: Some(now - 10),
        };
        let ready = MonitorWaitState {
            active: true,
            gate_open: true,
            has_scene: true,
            next_retry_ns: None,
        };

        assert_eq!(
            plan_render_wait([idle], false, now),
            RenderWait::SleepUntilCommand
        );
        assert_eq!(
            plan_render_wait([paused_gate], false, now),
            RenderWait::SleepUntilCommand
        );
        assert_eq!(plan_render_wait([idle], true, now), RenderWait::FrameClock);
        assert_eq!(
            plan_render_wait([needs_initial], false, now),
            RenderWait::RetryScene { wait_ns: 0 }
        );
        assert_eq!(
            plan_render_wait([retry_in_4s, retry_in_1s], false, now),
            RenderWait::RetryScene {
                wait_ns: 1_000_000_000,
            }
        );
        assert_eq!(
            plan_render_wait([retry_overdue], false, now),
            RenderWait::RetryScene { wait_ns: 0 }
        );
        // Any active monitor with a scene keeps the frame clock running.
        assert_eq!(
            plan_render_wait([retry_in_4s, ready], false, now),
            RenderWait::FrameClock
        );
        // A pending surface check keeps polling even while scene creation is backed off.
        assert_eq!(
            plan_render_wait([retry_in_4s], true, now),
            RenderWait::FrameClock
        );

        assert_eq!(wait_ns_to_timeout_ms(0), 0);
        assert_eq!(wait_ns_to_timeout_ms(1), 1);
        assert_eq!(wait_ns_to_timeout_ms(1_000_000), 1);
        assert_eq!(wait_ns_to_timeout_ms(1_000_001), 2);
        assert_eq!(wait_ns_to_timeout_ms(SCENE_RETRY_MAX_NS), 30_000);
        assert_eq!(wait_ns_to_timeout_ms(u64::MAX), u32::MAX - 1);
    }

    #[test]
    fn device_loss_signal_retries_failed_posts_at_bounded_interval_until_delivered_or_installed() {
        let mut sig = DeviceLossSignal::default();
        assert_eq!(sig, DeviceLossSignal::Healthy);
        assert!(!sig.should_repost(0));
        assert_eq!(sig.wait_ns(0), None);

        // Initial post fails (e.g. ERROR_NOT_ENOUGH_QUOTA): schedule retry in 500 ms.
        let t0 = 1_000_000_000_u64;
        sig.on_device_lost(t0, false);
        assert_eq!(
            sig,
            DeviceLossSignal::RetryPost {
                next_post_ns: t0 + DEVICE_LOSS_REPOST_INTERVAL_NS,
            }
        );
        assert!(!sig.should_repost(t0 + DEVICE_LOSS_REPOST_INTERVAL_NS - 1));
        assert_eq!(sig.wait_ns(t0 + 200_000_000), Some(300_000_000));
        assert!(sig.should_repost(t0 + DEVICE_LOSS_REPOST_INTERVAL_NS));
        assert_eq!(sig.wait_ns(t0 + DEVICE_LOSS_REPOST_INTERVAL_NS), Some(0));

        // Second attempt still fails: pushes deadline out by another 500 ms.
        let t1 = t0 + DEVICE_LOSS_REPOST_INTERVAL_NS;
        sig.on_repost_attempt(t1, false);
        assert_eq!(
            sig,
            DeviceLossSignal::RetryPost {
                next_post_ns: t1 + DEVICE_LOSS_REPOST_INTERVAL_NS,
            }
        );

        // Third attempt succeeds: stop re-posting and wait for `InstallGpu`.
        let t2 = t1 + DEVICE_LOSS_REPOST_INTERVAL_NS;
        sig.on_repost_attempt(t2, true);
        assert_eq!(sig, DeviceLossSignal::AwaitingGpu);
        assert!(!sig.should_repost(t2 + 10_000_000_000));
        assert_eq!(sig.wait_ns(t2), None);

        // Installing a replacement GPU returns to `Healthy`.
        sig.on_gpu_installed();
        assert_eq!(sig, DeviceLossSignal::Healthy);

        // Installing a GPU directly while still in `RetryPost` also clears cleanly.
        sig.on_device_lost(u64::MAX - 10, false);
        assert_eq!(
            sig,
            DeviceLossSignal::RetryPost {
                next_post_ns: u64::MAX
            }
        );
        sig.on_gpu_installed();
        assert_eq!(sig, DeviceLossSignal::Healthy);
    }

    #[test]
    fn window_procedure_never_takes_hits_activation_or_gdi_erases() {
        assert_eq!(
            handle_window_message(WM_NCHITTEST_RAW),
            WindowMessageAction::Return(HTTRANSPARENT_RAW)
        );
        assert_eq!(
            handle_window_message(WM_MOUSEACTIVATE_RAW),
            WindowMessageAction::Return(MA_NOACTIVATE_RAW)
        );
        assert_eq!(
            handle_window_message(WM_ERASEBKGND_RAW),
            WindowMessageAction::Return(1)
        );
        assert_eq!(
            handle_window_message(0x02E0),
            WindowMessageAction::DpiChanged
        );
        assert_eq!(handle_window_message(0x000F), WindowMessageAction::Paint);
        assert_eq!(handle_window_message(0), WindowMessageAction::Default);
    }

    #[test]
    fn paused_paint_checks_recover_on_invalid_state_or_query_failure() {
        for result in [Ok(true), Ok(false), Err("query failed")] {
            let mut check = paint::PaintCheck::default();
            check.notifier(|| {})();
            assert!(check.poll::<&str>(0, || panic!("early check")).is_ok());
            assert_eq!(
                plan_render_wait([], check.pending(), 0),
                RenderWait::FrameClock
            );
            assert_eq!(
                check.poll(20_000_000, || result).is_err(),
                result != Ok(true)
            );
            assert_eq!(
                plan_render_wait([], check.pending(), 20_000_000),
                RenderWait::SleepUntilCommand
            );
        }
    }

    #[test]
    fn paint_burst_wakes_once_and_cannot_postpone_the_device_check() {
        use std::cell::Cell;
        use std::rc::Rc;

        let mut check = paint::PaintCheck::default();
        let wakes = Rc::new(Cell::new(0));
        let count = Rc::clone(&wakes);
        let paint = check.notifier(move || count.set(count.get() + 1));
        assert!(!check.take_due(0));
        assert!(!check.pending());
        paint();
        assert!(!check.take_due(1));
        assert!(check.pending());
        for ns in [2, 5_000_000, 16_000_000] {
            paint();
            assert!(!check.take_due(ns));
        }
        assert_eq!(wakes.get(), 1);
        assert!(check.take_due(16_000_001));
        assert!(!check.pending());
        assert!(!check.take_due(100_000_000));
        paint();
        assert_eq!(wakes.get(), 2);
        assert!(!check.take_due(100_000_001));
        assert!(check.take_due(120_000_000));
    }
}
