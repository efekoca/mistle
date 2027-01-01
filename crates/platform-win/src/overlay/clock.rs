//! DWM vblank phase-locked frame clock for the render thread.
//!
//! Uses a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, falling back to
//! a normal waitable timer on older Windows builds) rather than `DCompositionWaitForCompositorClock`
//! or `DwmFlush`, so the render thread only wakes at the target cadence instead of at 144–240 Hz
//! and never raises the global system timer interrupt rate (unlike `timeBeginPeriod`).
//!
//! When DWM composition timing (`DwmGetCompositionTimingInfo`) is available, deadlines are
//! phase-locked to `qpcVBlank + safe_phase` (~1 ms after vertical blank, clear of DWM's compose
//! latch cutoff) and paced by an integer divisor of the display refresh rate during live rendering
//! so every frame holds for an identical number of refreshes with zero pulldown judder. Under
//! `--measure` (`stats::measuring()`), exact requested FPS cadence is preserved while remaining
//! phase-locked to DWM vblanks. When DWM timing is unavailable or out of range (e.g., RDP,
//! headless, or WARP sessions), the clock falls back cleanly to a drift-free QPC [`Cadence`].

use effects_core::DEFAULT_FPS;

const NS_PER_SEC: u128 = 1_000_000_000;

/// Minimum plausible DWM display refresh rate (Hz) accepted for vblank phase-locking.
pub const MIN_REFRESH_HZ: f64 = 24.0;
/// Maximum plausible DWM display refresh rate (Hz) accepted for vblank phase-locking.
pub const MAX_REFRESH_HZ: f64 = 1000.0;
/// Interval between periodic `DwmGetCompositionTimingInfo` refreshes (1 s).
pub const DWM_REFRESH_INTERVAL_NS: u64 = 1_000_000_000;

/// Normalizes a requested frame rate, substituting [`DEFAULT_FPS`] if `fps` is zero.
pub const fn normalize_fps(fps: u32) -> u32 {
    if fps == 0 { DEFAULT_FPS } else { fps }
}

/// Exact nanosecond offset of `tick` from the rate epoch's origin without cumulative rounding drift.
pub const fn tick_offset_ns(tick: u64, fps: u32) -> u64 {
    let fps = normalize_fps(fps) as u128;
    let ns = (tick as u128 * NS_PER_SEC) / fps;
    if ns > u64::MAX as u128 {
        u64::MAX
    } else {
        ns as u64
    }
}

/// Converts a positive relative wait in nanoseconds into a negative 100-nanosecond due time for
/// `SetWaitableTimer`, rounding up so sub-100ns remainders do not wake early and spin.
pub const fn wait_due_time_100ns(wait_ns: u64) -> i64 {
    if wait_ns == 0 {
        return 0;
    }
    let ticks = wait_ns.saturating_add(99) / 100;
    let clamped = if ticks > i64::MAX as u64 {
        i64::MAX
    } else {
        ticks as i64
    };
    -clamped
}

/// Converts a `QueryPerformanceCounter` reading at frequency `freq` Hz into monotonic nanoseconds.
pub const fn qpc_to_ns(ticks: i64, freq: i64) -> u64 {
    if ticks <= 0 || freq <= 0 {
        return 0;
    }
    let ns = (ticks as u128).saturating_mul(NS_PER_SEC) / (freq as u128);
    if ns > u64::MAX as u128 {
        u64::MAX
    } else {
        ns as u64
    }
}

/// Converts a non-negative QPC tick delta into nanoseconds, rounding up so sub-nanosecond
/// truncation never wakes a timer slightly ahead of its target QPC.
pub const fn qpc_delta_to_ns_ceil(delta_ticks: u64, freq: i64) -> u64 {
    if delta_ticks == 0 || freq <= 0 {
        return 0;
    }
    let num = (delta_ticks as u128).saturating_mul(NS_PER_SEC);
    let ns = num.div_ceil(freq as u128);
    if ns > u64::MAX as u128 {
        u64::MAX
    } else {
        ns as u64
    }
}

/// Validated DWM compositor refresh timing in QPC ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DwmTiming {
    /// QPC timestamp of a known DWM vertical blank (`DWM_TIMING_INFO::qpcVBlank`).
    pub qpc_vblank: u64,
    /// QPC ticks per display refresh (`DWM_TIMING_INFO::qpcRefreshPeriod`).
    pub qpc_refresh_period: u64,
    /// QPC frequency in Hz (`QueryPerformanceFrequency`).
    pub qpc_freq: u64,
}

impl DwmTiming {
    /// Validates raw DWM timing fields against [`MIN_REFRESH_HZ`]..=[`MAX_REFRESH_HZ`].
    pub fn new(qpc_vblank: u64, qpc_refresh_period: u64, qpc_freq: i64) -> Option<Self> {
        if qpc_freq <= 0 || qpc_refresh_period == 0 || qpc_vblank == 0 {
            return None;
        }
        let freq = qpc_freq as u64;
        let refresh_hz = freq as f64 / qpc_refresh_period as f64;
        if !refresh_hz.is_finite() || !(MIN_REFRESH_HZ..=MAX_REFRESH_HZ).contains(&refresh_hz) {
            return None;
        }
        Some(Self {
            qpc_vblank,
            qpc_refresh_period,
            qpc_freq: freq,
        })
    }

    /// Display refresh rate in Hz derived from `qpc_freq / qpc_refresh_period`.
    pub fn refresh_hz(self) -> f64 {
        self.qpc_freq as f64 / self.qpc_refresh_period as f64
    }
}

/// Integer-divisor cadence matched to a display's refresh rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RefreshMatch {
    /// Whole display refreshes held per rendered frame (`>= 1`).
    pub divisor: u64,
    /// Actual frame rate (`refresh_hz / divisor`) used to pace simulation `dt`.
    pub effective_fps: f64,
}

/// Matches `requested_fps` to an integer divisor of `refresh_hz` so every rendered frame holds for
/// an identical number of display refreshes with zero pulldown judder.
pub fn match_refresh_divisor(requested_fps: u32, refresh_hz: f64) -> RefreshMatch {
    let requested = f64::from(normalize_fps(requested_fps));
    if !refresh_hz.is_finite() || refresh_hz <= 0.0 {
        return RefreshMatch {
            divisor: 1,
            effective_fps: requested,
        };
    }
    let divisor = (refresh_hz / requested).round().max(1.0) as u64;
    RefreshMatch {
        divisor,
        effective_fps: refresh_hz / divisor as f64,
    }
}

/// Safe post-vblank wake offset in QPC ticks: `min(1 ms, qpc_refresh_period / 4)`.
///
/// Waking ~1 ms after vblank keeps submission clear of DWM's pre-vblank composition latch cutoff
/// while leaving almost the entire refresh interval available for CPU + GPU work.
pub const fn safe_phase_qpc(qpc_refresh_period: u64, qpc_freq: u64) -> u64 {
    let one_ms = qpc_freq / 1000;
    let quarter_period = qpc_refresh_period / 4;
    let phase = if one_ms < quarter_period {
        one_ms
    } else {
        quarter_period
    };
    if phase == 0 && qpc_refresh_period > 0 {
        1
    } else {
        phase
    }
}

/// Smallest integer vblank index `k` whose post-vblank target `qpc_vblank + k * period + safe_phase`
/// is strictly greater than `qpc`.
pub const fn next_vblank_index_after(qpc: u64, timing: DwmTiming, safe_phase: u64) -> i128 {
    let p = timing.qpc_refresh_period as i128;
    let anchor = timing.qpc_vblank as i128 + safe_phase as i128;
    (qpc as i128 - anchor).div_euclid(p) + 1
}

/// Nearest integer vblank index `k` whose post-vblank target `qpc_vblank + k * period + safe_phase`
/// is closest to `qpc`.
pub const fn nearest_vblank_index(qpc: u64, timing: DwmTiming, safe_phase: u64) -> i128 {
    let p = timing.qpc_refresh_period as i128;
    let anchor = timing.qpc_vblank as i128 + safe_phase as i128;
    (qpc as i128 - anchor + p / 2).div_euclid(p)
}

/// Post-vblank target QPC timestamp for vblank index `k`.
pub fn vblank_target_qpc(k: i128, timing: DwmTiming, safe_phase: u64) -> u64 {
    let target =
        timing.qpc_vblank as i128 + k * (timing.qpc_refresh_period as i128) + safe_phase as i128;
    target.clamp(0, i128::from(u64::MAX)) as u64
}

/// Cadence pacing strategy when DWM vblank timing is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhaseLockMode {
    /// Advance strictly by an integer divisor of the display refresh rate (`0` pulldown).
    IntegerDivisor,
    /// Preserve exact long-term `requested_fps` (for `--measure` runs) while snapping each target
    /// to the nearest post-vblank safe phase.
    ExactFps,
}

/// Pure DWM vblank-locked frame scheduler in QPC ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VBlankCadence {
    timing: DwmTiming,
    requested_fps: u32,
    mode: PhaseLockMode,
    divisor: u64,
    effective_fps: f64,
    safe_phase_qpc: u64,
    next_target_qpc: u64,
    exact_origin_qpc: u64,
    exact_tick: u64,
}

impl VBlankCadence {
    /// Starts a vblank-locked schedule at `now_qpc` using `timing`.
    pub fn new(now_qpc: u64, requested_fps: u32, timing: DwmTiming, mode: PhaseLockMode) -> Self {
        let requested_fps = normalize_fps(requested_fps);
        let matched = match_refresh_divisor(requested_fps, timing.refresh_hz());
        let effective_fps = match mode {
            PhaseLockMode::IntegerDivisor => matched.effective_fps,
            PhaseLockMode::ExactFps => f64::from(requested_fps),
        };
        let safe_phase = safe_phase_qpc(timing.qpc_refresh_period, timing.qpc_freq);
        let k_origin = next_vblank_index_after(now_qpc, timing, safe_phase) - 1;
        let exact_origin_qpc = vblank_target_qpc(k_origin, timing, safe_phase);

        let mut cadence = Self {
            timing,
            requested_fps,
            mode,
            divisor: matched.divisor,
            effective_fps,
            safe_phase_qpc: safe_phase,
            next_target_qpc: 0,
            exact_origin_qpc,
            exact_tick: 1,
        };
        cadence.next_target_qpc = match mode {
            PhaseLockMode::IntegerDivisor => {
                let first_k = next_vblank_index_after(now_qpc, timing, safe_phase);
                vblank_target_qpc(first_k, timing, safe_phase)
            }
            PhaseLockMode::ExactFps => {
                let snapped = cadence.exact_target_for_tick(1);
                if snapped > now_qpc {
                    snapped
                } else {
                    let first_k = next_vblank_index_after(now_qpc, timing, safe_phase);
                    vblank_target_qpc(first_k, timing, safe_phase)
                }
            }
        };
        cadence
    }

    pub const fn mode(&self) -> PhaseLockMode {
        self.mode
    }

    pub const fn divisor(&self) -> u64 {
        self.divisor
    }

    pub const fn effective_fps(&self) -> f64 {
        self.effective_fps
    }

    pub const fn safe_phase_qpc(&self) -> u64 {
        self.safe_phase_qpc
    }

    pub const fn next_target_qpc(&self) -> u64 {
        self.next_target_qpc
    }

    /// QPC ticks remaining until [`Self::next_target_qpc`], or `0` if already due.
    pub const fn wait_qpc(&self, now_qpc: u64) -> u64 {
        self.next_target_qpc.saturating_sub(now_qpc)
    }

    /// Updates DWM vblank timing (e.g., on the 1-second refresh) while keeping the pending target
    /// aligned to the refreshed vblank grid without disrupting cadence phase.
    pub fn update_timing(&mut self, timing: DwmTiming) {
        self.timing = timing;
        let matched = match_refresh_divisor(self.requested_fps, timing.refresh_hz());
        self.divisor = matched.divisor;
        self.effective_fps = match self.mode {
            PhaseLockMode::IntegerDivisor => matched.effective_fps,
            PhaseLockMode::ExactFps => f64::from(self.requested_fps),
        };
        self.safe_phase_qpc = safe_phase_qpc(timing.qpc_refresh_period, timing.qpc_freq);
        let k = nearest_vblank_index(self.next_target_qpc, timing, self.safe_phase_qpc);
        self.next_target_qpc = vblank_target_qpc(k, timing, self.safe_phase_qpc);
    }

    /// Advances past the tick that fired at `now_qpc`, returning how many missed ticks were
    /// skipped. The resulting target is always strictly greater than both the previous target and
    /// `now_qpc`, so falling behind snaps cleanly to the next valid future vblank + safe phase
    /// without spinning or bursting.
    pub fn advance(&mut self, now_qpc: u64) -> u64 {
        match self.mode {
            PhaseLockMode::IntegerDivisor => self.advance_divisor(now_qpc),
            PhaseLockMode::ExactFps => self.advance_exact(now_qpc),
        }
    }

    fn advance_divisor(&mut self, now_qpc: u64) -> u64 {
        let prev_target = self.next_target_qpc;
        let k_prev = nearest_vblank_index(prev_target, self.timing, self.safe_phase_qpc);
        let k_nominal = k_prev + i128::from(self.divisor);
        let min_k = next_vblank_index_after(now_qpc, self.timing, self.safe_phase_qpc);
        let (k_next, skipped) = if k_nominal >= min_k {
            (k_nominal, 0)
        } else {
            let behind = (min_k - k_nominal) as u64;
            (min_k, behind.div_ceil(self.divisor))
        };
        let mut next = vblank_target_qpc(k_next, self.timing, self.safe_phase_qpc);
        if next <= prev_target || next <= now_qpc {
            let floor = prev_target.max(now_qpc);
            let k_safe = next_vblank_index_after(floor, self.timing, self.safe_phase_qpc);
            next = vblank_target_qpc(k_safe, self.timing, self.safe_phase_qpc);
        }
        self.next_target_qpc = next;
        skipped
    }

    fn advance_exact(&mut self, now_qpc: u64) -> u64 {
        let prev_target = self.next_target_qpc;
        let baseline = self.exact_tick.saturating_add(1);
        let elapsed = now_qpc.saturating_sub(self.exact_origin_qpc);
        let due_tick = ((u128::from(elapsed) * u128::from(self.requested_fps))
            / u128::from(self.timing.qpc_freq))
        .min(u128::from(u64::MAX)) as u64;
        let mut next_tick = due_tick.saturating_add(1).max(baseline);
        let mut next = self.exact_target_for_tick(next_tick);
        while next_tick < u64::MAX && next < u64::MAX && (next <= prev_target || next <= now_qpc) {
            next_tick = next_tick.saturating_add(1);
            next = self.exact_target_for_tick(next_tick);
        }
        let skipped = next_tick.saturating_sub(baseline);
        self.exact_tick = next_tick;
        self.next_target_qpc = next;
        skipped
    }

    fn exact_target_for_tick(&self, tick: u64) -> u64 {
        let offset = (u128::from(tick).saturating_mul(u128::from(self.timing.qpc_freq)))
            / u128::from(self.requested_fps);
        let ideal = u128::from(self.exact_origin_qpc)
            .saturating_add(offset)
            .min(u128::from(u64::MAX)) as u64;
        let k = nearest_vblank_index(ideal, self.timing, self.safe_phase_qpc);
        vblank_target_qpc(k, self.timing, self.safe_phase_qpc)
    }
}

/// Result of one frame tick from [`Clock`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    /// Monotonic timestamp (nanoseconds) when the tick woke.
    pub now_ns: u64,
    /// Number of missed ticks skipped to catch up after a late wake (zero when on time).
    pub skipped: u64,
}

/// Drift-free fixed-cadence deadline schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cadence {
    origin_ns: u64,
    fps: u32,
    next_tick: u64,
}

impl Cadence {
    /// Starts a cadence anchored at `start_ns` running at `fps` (defaulting to [`DEFAULT_FPS`] if
    /// `fps == 0`). The first deadline is one period after `start_ns`.
    pub const fn new(start_ns: u64, fps: u32) -> Self {
        Self {
            origin_ns: start_ns,
            fps: normalize_fps(fps),
            next_tick: 1,
        }
    }

    pub const fn fps(&self) -> u32 {
        self.fps
    }

    /// Monotonic timestamp (nanoseconds) of the next scheduled tick.
    pub const fn next_deadline(&self) -> u64 {
        self.deadline_at(self.next_tick)
    }

    /// Nanoseconds remaining until [`Self::next_deadline`], or `0` if already due.
    pub const fn wait_ns(&self, now_ns: u64) -> u64 {
        self.next_deadline().saturating_sub(now_ns)
    }

    /// Advances past the tick that fired at `now_ns`, returning how many missed ticks were skipped.
    ///
    /// If the wake was late by multiple periods, skips straight to the first phase-aligned deadline
    /// strictly after `now_ns` instead of bursting catch-up frames.
    pub fn advance(&mut self, now_ns: u64) -> u64 {
        let baseline = self.next_tick.saturating_add(1);
        let elapsed = now_ns.saturating_sub(self.origin_ns);
        let due_tick =
            ((elapsed as u128 * self.fps as u128) / NS_PER_SEC).min(u64::MAX as u128) as u64;
        let mut next = due_tick.saturating_add(1).max(baseline);
        // Floor division in `tick_offset_ns` can land `deadline_at(due_tick + 1) == now_ns` for
        // non-divisor rates (15, 30, 60 fps); step once past `now_ns`.
        while next < u64::MAX && self.deadline_at(next) <= now_ns {
            let bumped = next.saturating_add(1);
            if self.deadline_at(bumped) == self.deadline_at(next) {
                break;
            }
            next = bumped;
        }
        let skipped = next.saturating_sub(baseline);
        self.next_tick = next;
        skipped
    }

    /// Changes the target frame rate from `now_ns` onward. Keeping the same rate preserves phase.
    pub fn set_fps(&mut self, now_ns: u64, fps: u32) {
        let fps = normalize_fps(fps);
        if fps == self.fps {
            return;
        }
        self.origin_ns = now_ns;
        self.fps = fps;
        self.next_tick = 1;
    }

    /// Re-anchors the cadence at `now_ns` (for example after resuming from a long pause or sleep).
    pub fn reset(&mut self, now_ns: u64) {
        self.origin_ns = now_ns;
        self.next_tick = 1;
    }

    const fn deadline_at(&self, tick: u64) -> u64 {
        self.origin_ns
            .saturating_add(tick_offset_ns(tick, self.fps))
    }
}

/// A faster shared clock must not speed up the snow on neighbouring displays.
#[derive(Default)]
pub struct MonitorPace {
    pub following: bool,
    skipped: u64,
}

impl MonitorPace {
    pub fn frame(&mut self, requested: u32, boosted: bool, effective: f32) -> Option<f32> {
        if !boosted || self.following {
            self.skipped = 0;
            return Some(effective);
        }
        let base = match_refresh_divisor(requested, effective.into());
        self.skipped += 1;
        if self.skipped < base.divisor {
            return None;
        }
        self.skipped = 0;
        Some(base.effective_fps as f32)
    }
}

#[cfg(windows)]
mod sys {
    use std::time::Duration;

    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, WAIT_OBJECT_0};
    use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::Threading::{
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
        TIMER_ALL_ACCESS, WaitForMultipleObjects, WaitForSingleObject,
    };

    use super::{
        Cadence, DWM_REFRESH_INTERVAL_NS, DwmTiming, PhaseLockMode, Tick, VBlankCadence,
        normalize_fps, qpc_delta_to_ns_ceil, qpc_to_ns, wait_due_time_100ns,
    };
    use crate::overlay::Error;

    /// Result of waiting on [`Clock::wait_next_or`].
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum WaitOutcome {
        /// The frame timer elapsed.
        Tick(Tick),
        /// The caller-supplied wake handle was signalled before the next frame deadline.
        Woken,
    }

    struct OwnedTimer(HANDLE);

    // SAFETY: Win32 waitable timer kernel handles can be used and closed from any thread.
    unsafe impl Send for OwnedTimer {}

    impl Drop for OwnedTimer {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                let _ = unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// Waitable-timer frame clock for the render thread with DWM vblank phase-locking.
    pub struct Clock {
        timer: OwnedTimer,
        high_resolution: bool,
        freq: i64,
        cadence: Cadence,
        vblank: Option<VBlankCadence>,
        last_dwm_refresh_ns: u64,
    }

    impl Clock {
        /// Creates a frame clock running at `fps`, preferring a high-resolution waitable timer and
        /// falling back to a standard waitable timer if the OS does not support the flag.
        pub fn new(fps: u32) -> Result<Self, Error> {
            let mut freq = 0_i64;
            unsafe { QueryPerformanceFrequency(&mut freq) }.map_err(|err| {
                eprintln!("QueryPerformanceFrequency failed: {err}");
                Error::Clock(err)
            })?;
            if freq <= 0 {
                return Err(Error::InvalidConfig(
                    "QueryPerformanceFrequency returned non-positive frequency",
                ));
            }
            let (timer, high_resolution) = match unsafe {
                CreateWaitableTimerExW(
                    None,
                    None,
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
            } {
                Ok(handle) => (OwnedTimer(handle), true),
                Err(hi_err) => {
                    eprintln!(
                        "High-resolution waitable timer unavailable ({hi_err}); falling back to standard waitable timer."
                    );
                    let handle =
                        unsafe { CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0) }
                            .map_err(|err| {
                                eprintln!("CreateWaitableTimerExW fallback failed: {err}");
                                Error::Clock(err)
                            })?;
                    (OwnedTimer(handle), false)
                }
            };
            let start_qpc = read_qpc();
            let start_ns = qpc_to_ns(start_qpc as i64, freq);
            let cadence = Cadence::new(start_ns, fps);
            let mode = current_phase_lock_mode();
            let vblank = query_dwm_timing(freq)
                .map(|timing| VBlankCadence::new(start_qpc, cadence.fps(), timing, mode));
            Ok(Self {
                timer,
                high_resolution,
                freq,
                cadence,
                vblank,
                last_dwm_refresh_ns: start_ns,
            })
        }

        pub fn refresh_rate(&self) -> u32 {
            self.vblank
                .map_or(60, |vb| vb.timing.refresh_hz().round() as u32)
        }

        pub fn high_resolution(&self) -> bool {
            self.high_resolution
        }

        pub fn fps(&self) -> u32 {
            self.cadence.fps()
        }

        /// Effective frame rate actually paced by this clock (an integer divisor of the display
        /// refresh rate when DWM timing is locked outside `--measure`, otherwise [`Self::fps`]).
        pub fn effective_fps(&self) -> f32 {
            match self.vblank {
                Some(vb) => vb.effective_fps() as f32,
                None => self.cadence.fps() as f32,
            }
        }

        pub fn set_fps(&mut self, fps: u32) {
            let now_qpc = read_qpc();
            let now_ns = qpc_to_ns(now_qpc as i64, self.freq);
            let changed = normalize_fps(fps) != self.cadence.fps();
            self.cadence.set_fps(now_ns, fps);
            self.refresh_dwm(now_qpc, now_ns, changed);
        }

        pub fn reset(&mut self) {
            let now_qpc = read_qpc();
            let now_ns = qpc_to_ns(now_qpc as i64, self.freq);
            self.cadence.reset(now_ns);
            self.refresh_dwm(now_qpc, now_ns, true);
        }

        pub fn now_ns(&self) -> u64 {
            read_qpc_ns(self.freq)
        }

        fn maybe_refresh_dwm(&mut self, now_qpc: u64, now_ns: u64) {
            let mode = current_phase_lock_mode();
            let mode_changed = self.vblank.is_some_and(|vb| vb.mode() != mode);
            if mode_changed
                || now_ns.saturating_sub(self.last_dwm_refresh_ns) >= DWM_REFRESH_INTERVAL_NS
            {
                self.refresh_dwm(now_qpc, now_ns, mode_changed);
            }
        }

        fn refresh_dwm(&mut self, now_qpc: u64, now_ns: u64, reanchor: bool) {
            self.last_dwm_refresh_ns = now_ns;
            let mode = current_phase_lock_mode();
            match (query_dwm_timing(self.freq), self.vblank.as_mut()) {
                (Some(timing), Some(vb)) if !reanchor && vb.mode() == mode => {
                    vb.update_timing(timing);
                }
                (Some(timing), _) => {
                    self.vblank = Some(VBlankCadence::new(
                        now_qpc,
                        self.cadence.fps(),
                        timing,
                        mode,
                    ));
                }
                (None, Some(_)) => {
                    self.vblank = None;
                    self.cadence.reset(now_ns);
                }
                (None, None) => {}
            }
        }

        fn wait_ns_for(&self, now_qpc: u64, now_ns: u64) -> u64 {
            match self.vblank {
                Some(vb) => qpc_delta_to_ns_ceil(vb.wait_qpc(now_qpc), self.freq),
                None => self.cadence.wait_ns(now_ns),
            }
        }

        fn advance_at(&mut self, woke_qpc: u64, woke_ns: u64) -> u64 {
            match self.vblank.as_mut() {
                Some(vb) => vb.advance(woke_qpc),
                None => self.cadence.advance(woke_ns),
            }
        }

        /// Sleeps until the next frame deadline and advances the cadence.
        pub fn wait_next(&mut self) -> Tick {
            let now_qpc = read_qpc();
            let now_ns = qpc_to_ns(now_qpc as i64, self.freq);
            self.maybe_refresh_dwm(now_qpc, now_ns);
            let wait = self.wait_ns_for(now_qpc, now_ns);
            if wait > 0 {
                let due = wait_due_time_100ns(wait);
                if let Err(err) =
                    unsafe { SetWaitableTimer(self.timer.0, &due, 0, None, None, false) }
                {
                    eprintln!("SetWaitableTimer failed ({err}); falling back to thread sleep.");
                    std::thread::sleep(Duration::from_nanos(wait));
                } else {
                    let result = unsafe { WaitForSingleObject(self.timer.0, INFINITE) };
                    if result != WAIT_OBJECT_0 {
                        eprintln!(
                            "WaitForSingleObject on frame timer returned unexpected status {}",
                            result.0
                        );
                    }
                }
            }
            let woke_qpc = read_qpc();
            let woke_ns = qpc_to_ns(woke_qpc as i64, self.freq);
            let skipped = self.advance_at(woke_qpc, woke_ns);
            Tick {
                now_ns: woke_ns,
                skipped,
            }
        }

        /// Sleeps until either `wake` is signalled or the next frame deadline arrives.
        ///
        /// `wake` is checked first so control notifications (pause, rate change, quit) preempt
        /// frame ticks cleanly.
        pub fn wait_next_or(&mut self, wake: HANDLE) -> WaitOutcome {
            let now_qpc = read_qpc();
            let now_ns = qpc_to_ns(now_qpc as i64, self.freq);
            self.maybe_refresh_dwm(now_qpc, now_ns);
            let wait = self.wait_ns_for(now_qpc, now_ns);
            if wait == 0 {
                if unsafe { WaitForSingleObject(wake, 0) } == WAIT_OBJECT_0 {
                    return WaitOutcome::Woken;
                }
                let skipped = self.advance_at(now_qpc, now_ns);
                return WaitOutcome::Tick(Tick { now_ns, skipped });
            }
            let due = wait_due_time_100ns(wait);
            if let Err(err) = unsafe { SetWaitableTimer(self.timer.0, &due, 0, None, None, false) }
            {
                eprintln!("SetWaitableTimer failed ({err}); waiting on wake handle with timeout.");
                let ms = u32::try_from(wait.div_ceil(1_000_000)).unwrap_or(u32::MAX - 1);
                if unsafe { WaitForSingleObject(wake, ms) } == WAIT_OBJECT_0 {
                    return WaitOutcome::Woken;
                }
            } else {
                let handles = [wake, self.timer.0];
                let result = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
                if result == WAIT_OBJECT_0 {
                    return WaitOutcome::Woken;
                }
                if result.0 != WAIT_OBJECT_0.0 + 1 {
                    eprintln!(
                        "WaitForMultipleObjects on frame timer returned unexpected status {}",
                        result.0
                    );
                }
            }
            let woke_qpc = read_qpc();
            let woke_ns = qpc_to_ns(woke_qpc as i64, self.freq);
            let skipped = self.advance_at(woke_qpc, woke_ns);
            WaitOutcome::Tick(Tick {
                now_ns: woke_ns,
                skipped,
            })
        }
    }

    fn current_phase_lock_mode() -> PhaseLockMode {
        if crate::stats::measuring() {
            PhaseLockMode::ExactFps
        } else {
            PhaseLockMode::IntegerDivisor
        }
    }

    fn query_dwm_timing(freq: i64) -> Option<DwmTiming> {
        let mut info = DWM_TIMING_INFO {
            cbSize: size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        // SAFETY: Passing `HWND::default()` (NULL) queries the desktop compositor's primary
        // composition timing since Windows 8.1; `cbSize` matches `size_of::<DWM_TIMING_INFO>()`.
        unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.ok()?;
        let qpc_vblank = info.qpcVBlank;
        let qpc_refresh_period = info.qpcRefreshPeriod;
        DwmTiming::new(qpc_vblank, qpc_refresh_period, freq)
    }

    fn read_qpc() -> u64 {
        let mut ticks = 0_i64;
        if let Err(err) = unsafe { QueryPerformanceCounter(&mut ticks) } {
            eprintln!("QueryPerformanceCounter failed: {err}");
            return 0;
        }
        ticks.max(0) as u64
    }

    fn read_qpc_ns(freq: i64) -> u64 {
        qpc_to_ns(read_qpc() as i64, freq)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn waitable_timer_clock_ticks_at_requested_rate() {
            fn assert_send<T: Send>() {}
            assert_send::<Clock>();

            let mut clock = Clock::new(60).expect("Clock::new(60)");
            assert_eq!(clock.fps(), 60);
            assert!(clock.effective_fps() > 0.0 && clock.effective_fps().is_finite());
            let t1 = clock.wait_next();
            let t2 = clock.wait_next();
            assert!(t2.now_ns >= t1.now_ns);
        }
    }
}

#[cfg(windows)]
pub use sys::{Clock, WaitOutcome};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_holds_exact_phase_without_drift_across_all_supported_rates() {
        for fps in effects_core::FRAME_RATES {
            let start = 1_234_567_890_u64;
            let mut cadence = Cadence::new(start, fps);
            assert_eq!(cadence.fps(), fps);

            // Step cleanly through one full second of ticks.
            for _ in 0..fps {
                let due = cadence.next_deadline();
                assert_eq!(cadence.wait_ns(due), 0);
                assert_eq!(cadence.advance(due), 0);
            }
            // After `fps` ticks, the next deadline is tick `fps + 1`, i.e., exactly 1 second + 1 period.
            let one_sec_plus_one = start + 1_000_000_000 + tick_offset_ns(1, fps);
            assert_eq!(cadence.next_deadline(), one_sec_plus_one);

            // Over 24 hours at 60 fps, integer rational arithmetic has zero drift.
            let day_ticks = u64::from(fps) * 86_400;
            assert_eq!(tick_offset_ns(day_ticks, fps), 86_400_000_000_000);
        }
    }

    #[test]
    fn late_wake_skips_missed_ticks_instead_of_bursting() {
        let mut cadence = Cadence::new(0, 30);
        // Deadlines at 30 fps: 33_333_333, 66_666_666, 100_000_000, 133_333_333, 166_666_666...
        assert_eq!(cadence.next_deadline(), 33_333_333);

        // Wake 150 ms after start: ticks 1 (33ms), 2 (66ms), 3 (100ms) were missed; tick 4
        // (133ms) is running now, so 3 ticks were skipped and next deadline is tick 5 (166.6ms).
        assert_eq!(cadence.advance(150_000_000), 3);
        assert_eq!(cadence.next_deadline(), 166_666_666);
        assert_eq!(cadence.wait_ns(150_000_000), 16_666_666);

        // Next wake on time skips nothing.
        assert_eq!(cadence.advance(166_666_666), 0);
        assert_eq!(cadence.next_deadline(), 200_000_000);
    }

    #[test]
    fn exact_boundary_and_slightly_early_wakes_advance_without_double_ticking() {
        let mut cadence = Cadence::new(0, 60);
        // First deadline is 16_666_666 ns. Waking 50 us early still advances once to tick 2.
        assert_eq!(cadence.advance(16_616_666), 0);
        assert_eq!(cadence.next_deadline(), 33_333_333);

        // Waking exactly on tick 3 (50_000_000 ns) skips tick 2 (1 skipped) and schedules tick 4.
        assert_eq!(cadence.advance(50_000_000), 1);
        assert_eq!(cadence.next_deadline(), 66_666_666);

        // Waking exactly on tick 4 (66_666_666 ns) skips 0 and schedules tick 5.
        assert_eq!(cadence.advance(66_666_666), 0);
        assert_eq!(cadence.next_deadline(), 83_333_333);
    }

    #[test]
    fn changing_rate_reanchors_cleanly_and_same_rate_preserves_phase() {
        let mut cadence = Cadence::new(1_000_000_000, 30);
        assert_eq!(cadence.advance(1_033_333_333), 0);
        let kept = cadence.next_deadline();
        cadence.set_fps(1_040_000_000, 30);
        assert_eq!(cadence.next_deadline(), kept);

        // Switching to 60 fps anchors one 60-fps period from now with no backlog burst.
        cadence.set_fps(1_040_000_000, 60);
        assert_eq!(cadence.fps(), 60);
        assert_eq!(cadence.next_deadline(), 1_040_000_000 + 16_666_666);

        // Zero fps falls back to DEFAULT_FPS instead of dividing by zero.
        cadence.set_fps(2_000_000_000, 0);
        assert_eq!(cadence.fps(), DEFAULT_FPS);
        assert_eq!(
            cadence.next_deadline(),
            2_000_000_000 + tick_offset_ns(1, DEFAULT_FPS)
        );

        cadence.reset(5_000_000_000);
        assert_eq!(
            cadence.next_deadline(),
            5_000_000_000 + tick_offset_ns(1, DEFAULT_FPS)
        );
    }

    #[test]
    fn wait_due_time_converts_to_negative_100ns_ticks_rounding_up() {
        assert_eq!(wait_due_time_100ns(0), 0);
        assert_eq!(wait_due_time_100ns(1), -1);
        assert_eq!(wait_due_time_100ns(99), -1);
        assert_eq!(wait_due_time_100ns(100), -1);
        assert_eq!(wait_due_time_100ns(101), -2);
        assert_eq!(wait_due_time_100ns(16_666_666), -166_667);
        assert_eq!(wait_due_time_100ns(u64::MAX), -((u64::MAX / 100) as i64));
    }

    #[test]
    fn qpc_conversion_handles_standard_frequencies_and_invalid_inputs() {
        assert_eq!(qpc_to_ns(0, 10_000_000), 0);
        assert_eq!(qpc_to_ns(-5, 10_000_000), 0);
        assert_eq!(qpc_to_ns(100, 0), 0);
        assert_eq!(qpc_to_ns(100, -1), 0);
        assert_eq!(qpc_to_ns(10_000_000, 10_000_000), 1_000_000_000);
        assert_eq!(qpc_to_ns(24_000_000, 24_000_000), 1_000_000_000);
        // 10 years of uptime at 10 MHz does not overflow.
        let ten_years_ticks = 10_000_000_i64 * 86_400 * 365 * 10;
        assert_eq!(
            qpc_to_ns(ten_years_ticks, 10_000_000),
            1_000_000_000_u64 * 86_400 * 365 * 10
        );
        assert_eq!(qpc_delta_to_ns_ceil(0, 10_000_000), 0);
        assert_eq!(qpc_delta_to_ns_ceil(1, 10_000_000), 100);
        assert_eq!(qpc_delta_to_ns_ceil(1, 3_000_000), 334);
    }

    #[test]
    fn dwm_timing_validation_rejects_invalid_and_out_of_range_refresh_rates() {
        let freq = 10_000_000_i64;
        assert_eq!(DwmTiming::new(0, 166_667, freq), None);
        assert_eq!(DwmTiming::new(1_000_000, 0, freq), None);
        assert_eq!(DwmTiming::new(1_000_000, 166_667, 0), None);
        assert_eq!(DwmTiming::new(1_000_000, 166_667, -1), None);
        // < 24 Hz (20 Hz -> period 500_000) rejected.
        assert_eq!(DwmTiming::new(1_000_000, 500_000, freq), None);
        // > 1000 Hz (2000 Hz -> period 5_000) rejected.
        assert_eq!(DwmTiming::new(1_000_000, 5_000, freq), None);
        // Boundary rates 24 Hz and 1000 Hz accepted.
        assert!(DwmTiming::new(1_000_000, 416_666, freq).is_some());
        assert!(DwmTiming::new(1_000_000, 10_000, freq).is_some());
    }

    #[test]
    fn integer_divisor_matches_common_and_fractional_monitor_refresh_rates() {
        // 164.59 Hz: 30 FPS -> divisor 5 (32.918 Hz), 60 FPS -> divisor 3 (54.863 Hz).
        let m165_30 = match_refresh_divisor(30, 164.59);
        assert_eq!(m165_30.divisor, 5);
        assert!((m165_30.effective_fps - 32.918).abs() < 1e-3);

        let m165_60 = match_refresh_divisor(60, 164.59);
        assert_eq!(m165_60.divisor, 3);
        assert!((m165_60.effective_fps - 54.863_333).abs() < 1e-3);

        // 144 Hz: 30 FPS -> divisor 5 (28.8 Hz), 60 FPS -> divisor 2 (72.0 Hz).
        let m144_30 = match_refresh_divisor(30, 144.0);
        assert_eq!(m144_30.divisor, 5);
        assert!((m144_30.effective_fps - 28.8).abs() < 1e-6);

        let m144_60 = match_refresh_divisor(60, 144.0);
        assert_eq!(m144_60.divisor, 2);
        assert!((m144_60.effective_fps - 72.0).abs() < 1e-6);

        // 120 Hz: exact 30.0 / 60.0 Hz.
        let m120_30 = match_refresh_divisor(30, 120.0);
        assert_eq!(m120_30.divisor, 4);
        assert!((m120_30.effective_fps - 30.0).abs() < 1e-6);

        let m120_60 = match_refresh_divisor(60, 120.0);
        assert_eq!(m120_60.divisor, 2);
        assert!((m120_60.effective_fps - 60.0).abs() < 1e-6);

        // 60 Hz: exact 30.0 / 60.0 Hz.
        let m60_30 = match_refresh_divisor(30, 60.0);
        assert_eq!(m60_30.divisor, 2);
        assert!((m60_30.effective_fps - 30.0).abs() < 1e-6);

        let m60_60 = match_refresh_divisor(60, 60.0);
        assert_eq!(m60_60.divisor, 1);
        assert!((m60_60.effective_fps - 60.0).abs() < 1e-6);

        // 59.94 Hz: exact 29.97 / 59.94 Hz.
        let m59_30 = match_refresh_divisor(30, 59.94);
        assert_eq!(m59_30.divisor, 2);
        assert!((m59_30.effective_fps - 29.97).abs() < 1e-6);

        let m59_60 = match_refresh_divisor(60, 59.94);
        assert_eq!(m59_60.divisor, 1);
        assert!((m59_60.effective_fps - 59.94).abs() < 1e-6);

        // Display slower than requested rate clamps divisor to 1.
        let m50_60 = match_refresh_divisor(60, 50.0);
        assert_eq!(m50_60.divisor, 1);
        assert!((m50_60.effective_fps - 50.0).abs() < 1e-6);
    }

    #[test]
    fn vblank_cadence_phase_locks_advances_monotonically_and_recovers_from_stall() {
        let freq = 10_000_000_i64;
        // 164.59 Hz -> qpc_refresh_period = 60_757 ticks (~6.0757 ms).
        let period = 60_757_u64;
        let vblank0 = 50_000_000_u64;
        let timing = DwmTiming::new(vblank0, period, freq).expect("valid 164.59 Hz timing");
        let phase = safe_phase_qpc(period, freq as u64);
        // min(1 ms = 10_000, period/4 = 15_189) == 10_000 ticks (1.0 ms after vblank).
        assert_eq!(phase, 10_000);
        // Ultra-high refresh rate (360 Hz -> period 27_778) caps phase at period/4 (6_944).
        assert_eq!(safe_phase_qpc(27_778, freq as u64), 6_944);

        // Works even when `qpc_vblank` reported by DWM is slightly in the future of `now_qpc`.
        let now0 = vblank0 - 20_000;
        let mut sched = VBlankCadence::new(now0, 60, timing, PhaseLockMode::IntegerDivisor);
        assert_eq!(sched.divisor(), 3);
        assert!((sched.effective_fps() - 54.863_3).abs() < 1e-2);
        let first = sched.next_target_qpc();
        assert!(first > now0);
        assert_eq!(
            (first as i128 - vblank0 as i128 - phase as i128).rem_euclid(period as i128),
            0
        );

        // Steady-state ticks advance strictly by `divisor = 3` refreshes, even with small wake
        // jitter (+/- 200 us).
        let mut prev = first;
        for step in 0..10 {
            let jitter: i64 = if step % 2 == 0 { 1_500 } else { -500 };
            let woke = (prev as i64 + jitter) as u64;
            assert_eq!(sched.advance(woke), 0);
            let next = sched.next_target_qpc();
            assert_eq!(next - prev, 3 * period);
            prev = next;
        }

        // Periodic 1-second DWM timing refresh with tiny crystal drift stays aligned without jump.
        let refreshed =
            DwmTiming::new(vblank0 + 165 * period + 12, period, freq).expect("refreshed timing");
        sched.update_timing(refreshed);
        assert!((sched.next_target_qpc() as i64 - prev as i64).abs() <= 12);
        prev = sched.next_target_qpc();

        // Falling behind by 50 ms (~8.2 refreshes) snaps cleanly to the next valid future
        // vblank + safe_phase without spinning or bursting.
        let stalled_woke = prev + 500_000;
        let skipped = sched.advance(stalled_woke);
        assert!(skipped >= 2);
        let recovered = sched.next_target_qpc();
        assert!(recovered > stalled_woke);
        assert!(recovered - stalled_woke <= period);
        assert_eq!(
            (recovered as i128 - refreshed.qpc_vblank as i128 - phase as i128)
                .rem_euclid(period as i128),
            0
        );
        // Subsequent tick resumes exact 3-refresh spacing.
        assert_eq!(sched.advance(recovered + 1_000), 0);
        assert_eq!(sched.next_target_qpc() - recovered, 3 * period);
    }

    #[test]
    fn exact_fps_mode_preserves_requested_rate_while_phase_locking_to_vblanks() {
        let freq = 10_000_000_i64;
        for (refresh_hz, period) in [
            (164.59_f64, 60_757_u64),
            (144.0, 69_444),
            (120.0, 83_333),
            (60.0, 166_667),
            (59.94, 166_833),
        ] {
            let vblank0 = 100_000_000_u64;
            let timing = DwmTiming::new(vblank0, period, freq).expect("valid timing");
            assert!((timing.refresh_hz() - refresh_hz).abs() < 0.05);
            let phase = safe_phase_qpc(period, freq as u64);

            let mut sched =
                VBlankCadence::new(vblank0 + 5_000, 30, timing, PhaseLockMode::ExactFps);
            assert!((sched.effective_fps() - 30.0).abs() < 1e-6);

            let start = sched.next_target_qpc();
            let mut prev = start;
            for _ in 0..30 {
                assert_eq!(
                    (prev as i128 - vblank0 as i128 - phase as i128).rem_euclid(period as i128),
                    0
                );
                assert_eq!(sched.advance(prev + 500), 0);
                let next = sched.next_target_qpc();
                assert!(next > prev);
                prev = next;
            }
            // 30 frames at exact 30 FPS land within half a display refresh of 1.000 second.
            let elapsed_ticks = prev - start;
            assert!(
                (elapsed_ticks as i64 - freq).abs() <= period as i64,
                "refresh {refresh_hz} Hz: 30 ticks took {elapsed_ticks} QPC ticks"
            );
        }
    }
    #[test]
    fn a_drag_only_accelerates_its_own_monitor() {
        let mut pace = MonitorPace::default();
        assert_eq!(pace.frame(30, false, 30.), Some(30.));
        let idle: Vec<_> = (0..120)
            .filter_map(|_| pace.frame(30, true, 120.))
            .collect();
        assert_eq!(idle, vec![30.; 30]);
        pace.following = true;
        for _ in 0..120 {
            assert_eq!(pace.frame(30, true, 120.), Some(120.));
        }
        pace.following = false;
        assert_eq!(pace.frame(30, true, 120.), None);
        assert_eq!(pace.frame(60, false, 60.), Some(60.));
    }
}
