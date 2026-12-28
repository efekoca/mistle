//! Animated desktop wallpaper host subsystem: pure host-testable clock, crop, surface sizing,
//! Explorer desktop-topology classification and policy rules, plus the isolated Windows desktop
//! host thread (`ambient::win`).

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod win;

use effects_core::MotionLevel;
use effects_core::wallpaper::motion::motion_uniforms;
pub use effects_core::wallpaper::motion::{MotionClock, due, frame_period};
use effects_core::wallpaper::skein::Strip;
use effects_core::wallpaper::{Light, MotionScene};
use effects_core::weather::Chosen;

use crate::geometry::PixelRect;
use crate::gpu::{DriverPreference, HARDWARE_RECOVERY_ATTEMPTS, recovery_driver_preference};
use crate::scene::aurora;
use crate::wallpaper::WallpaperTime;

#[cfg(windows)]
pub use win::Controller;

/// Longest surface dimension (in pixels) for the soft wallpaper-motion overlay, matching macOS.
pub const MAX_SURFACE_SIDE: u32 = 1152;

/// Win32 `WS_EX_NOREDIRECTIONBITMAP` extended style bit (`0x0020_0000`).
pub const WS_EX_NOREDIRECTIONBITMAP: u32 = 0x0020_0000;

/// Environment variable disabling desktop wallpaper motion for Store / debugging fallback.
pub const DISABLE_ENV_VAR: &str = "MISTLE_NO_DESKTOP_MOTION";

/// Initial and maximum GPU recovery back-off intervals (ns) for the wallpaper-motion device.
pub(crate) const GPU_RETRY_INITIAL_NS: u64 = 1_000_000_000;
pub(crate) const GPU_RETRY_MAX_NS: u64 = 30_000_000_000;
/// How long a new device has to draw before the failures of the one before it are forgotten.
#[cfg(windows)]
pub(crate) const GPU_STEADY_NS: u64 = 10_000_000_000;

/// The driver for the light's next device after `failures` in a row. A graphics card whose device
/// comes up and still never shows a picture must not keep the software driver from its turn.
pub(crate) const fn motion_driver_preference(
    failures: u32,
    was_hardware: bool,
) -> DriverPreference {
    let past = failures.saturating_sub(HARDWARE_RECOVERY_ATTEMPTS);
    if was_hardware && past % 2 == 1 {
        DriverPreference::WarpOnly
    } else {
        recovery_driver_preference(failures, was_hardware)
    }
}

/// Milliseconds until the next frame is due (`0` if due immediately, at least `1` when waiting).
pub fn next_frame_wait_ms(last: Option<f64>, now: f64, power_saving: bool) -> u32 {
    if due(last, now, power_saving) {
        return 0;
    }
    let Some(prev) = last else {
        return 0;
    };
    wait_ms(prev + frame_period(power_saving) - now)
}

/// Whole milliseconds that cover the `remaining` seconds, at least one.
pub fn wait_ms(remaining: f64) -> u32 {
    let ms = (remaining * 1000.0).ceil();
    if !ms.is_finite() || ms <= 1.0 {
        1
    } else if ms >= (u32::MAX - 1) as f64 {
        u32::MAX - 1
    } else {
        ms as u32
    }
}

/// Visible rectangle in the wallpaper artwork (origin top-left) matching `IDesktopWallpaper`
/// `DWPOS_FILL` center-crop, mirroring `platform-mac/src/ambient.rs::params`.
pub fn artwork_params(screen_size: [u32; 2], variant_size: [u32; 2]) -> [f32; 6] {
    if screen_size[0] == 0 || screen_size[1] == 0 || variant_size[0] == 0 || variant_size[1] == 0 {
        return [0.0; 6];
    }
    let (w, h) = (variant_size[0] as f32, variant_size[1] as f32);
    let (sw, sh) = (screen_size[0] as f32, screen_size[1] as f32);
    let scale = (w / sw).min(h / sh);
    let (x, y) = (sw * scale, sh * scale);
    [(w - x) * 0.5, (h - y) * 0.5, x, y, w, h]
}

/// Builds the 16-float `Aurora` shader constant buffer matching `scene::aurora::UNIFORM_FLOATS`.
pub fn build_uniforms(
    artwork: [f32; 6],
    scene: MotionScene,
    light: Light,
    now: f64,
    clock: &MotionClock,
) -> [f32; aurora::UNIFORM_FLOATS] {
    motion_uniforms(artwork, scene, light, now, clock, false)
}

/// Offscreen composition swap-chain dimensions (capped at `1152` px longest side) and exact scale
/// transform factors to stretch onto a monitor's native physical pixel size via DirectComposition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CappedSurface {
    pub buffer_width: u32,
    pub buffer_height: u32,
    pub scale_x: f32,
    pub scale_y: f32,
}

/// Computes capped composition swap-chain dimensions (`<= 1152` px longest side) and stretch scale.
pub fn capped_surface_size(width: u32, height: u32) -> Option<CappedSurface> {
    if width == 0 || height == 0 {
        return None;
    }
    let max_side = width.max(height);
    let (buffer_width, buffer_height) = if max_side <= MAX_SURFACE_SIDE {
        (width, height)
    } else {
        let ratio = f64::from(MAX_SURFACE_SIDE) / f64::from(max_side);
        let bw = if width >= height {
            MAX_SURFACE_SIDE
        } else {
            ((f64::from(width) * ratio).ceil() as u32).clamp(1, MAX_SURFACE_SIDE)
        };
        let bh = if height >= width {
            MAX_SURFACE_SIDE
        } else {
            ((f64::from(height) * ratio).ceil() as u32).clamp(1, MAX_SURFACE_SIDE)
        };
        (bw, bh)
    };
    Some(CappedSurface {
        buffer_width,
        buffer_height,
        scale_x: width as f32 / buffer_width as f32,
        scale_y: height as f32 / buffer_height as f32,
    })
}

/// Recomputes DirectComposition scale factors so `surface`'s capped swap-chain buffer fills a
/// child window whose client area measures `client_width x client_height` in its own DPI
/// coordinate space.
pub fn surface_for_client_size(
    surface: CappedSurface,
    client_width: i32,
    client_height: i32,
) -> CappedSurface {
    let width = client_width.max(1) as f32;
    let height = client_height.max(1) as f32;
    CappedSurface {
        buffer_width: surface.buffer_width,
        buffer_height: surface.buffer_height,
        scale_x: width / surface.buffer_width as f32,
        scale_y: height / surface.buffer_height as f32,
    }
}

/// The size of a monitor as the geese are drawn, in pixels: its own, up to a 4K screen's width.
pub fn flock_pixels(screen_size: [u32; 2]) -> [f32; 2] {
    let scale = (3840.0 / screen_size[0].max(1) as f32).min(1.0);
    screen_size.map(|side| side as f32 * scale)
}

/// The buffer for one `strip` of a monitor of `screen` pixels, on the window that `window` fills.
pub fn flock_surface(window: CappedSurface, screen: [f32; 2], strip: Strip) -> CappedSurface {
    CappedSurface {
        buffer_width: screen[0].ceil() as u32,
        buffer_height: strip.height as u32,
        scale_x: window.buffer_width as f32 * window.scale_x / screen[0],
        scale_y: window.buffer_height as f32 * window.scale_y / screen[1],
    }
}

/// Reconciles converted logical corners of a physical monitor rectangle into the desktop parent's
/// logical screen coordinate space.
///
/// Prefers `logical_exclusive_br` when available and consistent with the per-monitor scale implied
/// by the strictly-interior `logical_center` point `(left + width / 2, top + height / 2)`. Falls
/// back to extrapolating from `(logical_top_left, logical_center)` when the exclusive bottom-right
/// corner failed to convert (outside the virtual screen) or fell onto an adjacent monitor with a
/// different DPI.
pub fn resolve_logical_rect(
    physical: PixelRect,
    logical_top_left: (i32, i32),
    logical_center: (i32, i32),
    logical_exclusive_br: Option<(i32, i32)>,
) -> Option<PixelRect> {
    let phys_w = physical.width();
    let phys_h = physical.height();
    if phys_w <= 0 || phys_h <= 0 {
        return None;
    }

    let half_w = phys_w / 2;
    let half_h = phys_h / 2;
    let est_w = if half_w > 0 {
        let span = i64::from(logical_center.0) - i64::from(logical_top_left.0);
        ((span as f64) * f64::from(phys_w) / f64::from(half_w)).round() as i64
    } else {
        1
    };
    let est_h = if half_h > 0 {
        let span = i64::from(logical_center.1) - i64::from(logical_top_left.1);
        ((span as f64) * f64::from(phys_h) / f64::from(half_h)).round() as i64
    } else {
        1
    };

    if let Some((ex_r, ex_b)) = logical_exclusive_br {
        let ex_w = i64::from(ex_r) - i64::from(logical_top_left.0);
        let ex_h = i64::from(ex_b) - i64::from(logical_top_left.1);
        if ex_w > 0 && ex_h > 0 && (ex_w - est_w).abs() <= 2 && (ex_h - est_h).abs() <= 2 {
            let out = PixelRect::new(logical_top_left.0, logical_top_left.1, ex_r, ex_b);
            if !out.is_empty() {
                return Some(out);
            }
        }
    }

    if est_w <= 0 || est_h <= 0 {
        return None;
    }
    let right = i32::try_from(i64::from(logical_top_left.0).checked_add(est_w)?).ok()?;
    let bottom = i32::try_from(i64::from(logical_top_left.1).checked_add(est_h)?).ok()?;
    let out = PixelRect::new(logical_top_left.0, logical_top_left.1, right, bottom);
    (!out.is_empty()).then_some(out)
}

/// Wait policy used by `ambient-ui` when no monitor surface is currently active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IdleWait {
    /// Motion is disabled, reduced-motion is active, or no eligible monitor target exists.
    #[default]
    Disabled,
    /// Waiting for the active blocking topology or GPU retry deadline (monotonic nanoseconds).
    Retry(u64),
}

/// Computes the idle `MsgWaitForMultipleObjectsEx` timeout (milliseconds) when no monitor surface
/// is active.
///
/// Returns `None` to wait indefinitely (`INFINITE`) or `Some(ms >= 1)` for the active blocking
/// retry deadline.
pub fn plan_idle_wait_ms(idle_wait: IdleWait, now_ns: u64) -> Option<u32> {
    match idle_wait {
        IdleWait::Disabled => None,
        IdleWait::Retry(deadline_ns) => {
            let wait_ns = deadline_ns.saturating_sub(now_ns);
            Some(crate::overlay::wait_ns_to_timeout_ms(wait_ns).max(1))
        }
    }
}

/// Computes the `MsgWaitForMultipleObjectsEx` timeout (milliseconds) for `ambient-ui`.
///
/// When at least one monitor surface is active (`active_frame_waits_ms` is non-empty), returns
/// the soonest frame wait clamped to at least `8 ms` while a swap chain is busy or `1 ms`
/// otherwise. When no monitor surface is active, delegates to [`plan_idle_wait_ms`].
pub fn plan_wait_ms(
    active_frame_waits_ms: impl IntoIterator<Item = u32>,
    frame_busy: bool,
    idle_wait: IdleWait,
    now_ns: u64,
) -> Option<u32> {
    if let Some(wait) = active_frame_waits_ms.into_iter().min() {
        let min_wait = if frame_busy { 8 } else { 1 };
        return Some(wait.max(min_wait));
    }
    plan_idle_wait_ms(idle_wait, now_ns)
}

/// Returns `true` when any attached ambient child HWND under Windows 11 24H2 `Progman` has
/// drifted out of the Z-order band strictly behind `def_view` and above every child `WorkerW`.
///
/// Returns `false` when `ambient_hwnds` is empty or `def_view` is absent from `progman_children`
/// (missing `def_view` is handled by topology invalidation).
pub fn raised_progman_z_order_drifted(
    progman_children: &[ChildWindow],
    def_view: usize,
    ambient_hwnds: &[usize],
) -> bool {
    if ambient_hwnds.is_empty() {
        return false;
    }
    let Some(def_idx) = progman_children.iter().position(|c| c.hwnd == def_view) else {
        return false;
    };
    let first_worker_after_def = progman_children[def_idx + 1..]
        .iter()
        .position(|c| c.hwnd != 0 && c.class_name.eq_ignore_ascii_case("WorkerW"))
        .map(|offset| def_idx + 1 + offset);

    for &ambient in ambient_hwnds {
        let Some(idx) = progman_children.iter().position(|c| c.hwnd == ambient) else {
            continue;
        };
        if idx <= def_idx {
            return true;
        }
        if let Some(worker_idx) = first_worker_after_def
            && idx > worker_idx
        {
            return true;
        }
    }
    false
}

/// A direct child window discovered under a top-level Explorer shell window, in top-to-bottom
/// Z-order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildWindow {
    pub hwnd: usize,
    pub class_name: String,
    pub ex_style: u32,
}

/// A top-level desktop shell window (`Progman`, `WorkerW`, etc.) with its direct children in
/// top-to-bottom Z-order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TopLevelWindow {
    pub hwnd: usize,
    pub class_name: String,
    pub ex_style: u32,
    pub children: Vec<ChildWindow>,
}

/// Pure snapshot of discovered Explorer desktop windows fed into [`classify_topology`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellWindowSnapshot {
    pub progman: Option<TopLevelWindow>,
    pub top_level: Vec<TopLevelWindow>,
}

/// Classified Windows desktop host topology for behind-icons attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellTopology {
    /// Windows 11 24H2 (build 26100+) raised desktop: attach as a child of `progman`, strictly
    /// behind `def_view` and above `child_worker_w` (when present).
    Win11RaisedProgman {
        progman: usize,
        def_view: usize,
        child_worker_w: Option<usize>,
    },
    /// Windows 10 22H2 and Windows 11 21H2–23H2: attach as a child of the top-level `worker_w`
    /// immediately following the `SHELLDLL_DefView`-hosting top-level `WorkerW`.
    LegacyWorkerW {
        def_view_host: usize,
        def_view: usize,
        worker_w: usize,
    },
    /// Unrecognized Explorer or custom-shell topology: do not attach; stay on static wallpaper.
    Unsupported,
}

impl ShellTopology {
    pub const fn parent_hwnd(self) -> Option<usize> {
        match self {
            Self::Win11RaisedProgman { progman, .. } => Some(progman),
            Self::LegacyWorkerW { worker_w, .. } => Some(worker_w),
            Self::Unsupported => None,
        }
    }

    pub const fn insert_after_hwnd(self) -> Option<usize> {
        match self {
            Self::Win11RaisedProgman { def_view, .. } => Some(def_view),
            Self::LegacyWorkerW { .. } | Self::Unsupported => None,
        }
    }

    pub const fn needs_worker_refresh_on_detach(self) -> bool {
        matches!(self, Self::LegacyWorkerW { .. })
    }
}

fn find_progman(snapshot: &ShellWindowSnapshot) -> Option<&TopLevelWindow> {
    snapshot
        .progman
        .as_ref()
        .filter(|w| w.hwnd != 0 && w.class_name.eq_ignore_ascii_case("Progman"))
        .or_else(|| {
            snapshot
                .top_level
                .iter()
                .find(|w| w.hwnd != 0 && w.class_name.eq_ignore_ascii_case("Progman"))
        })
}

/// Classifies discovered Explorer windows into Win11 24H2 raised `Progman`, legacy Win10/Win11
/// `WorkerW`, or `Unsupported`.
pub fn classify_topology(snapshot: &ShellWindowSnapshot) -> ShellTopology {
    if let Some(progman) = find_progman(snapshot)
        && let Some(def_idx) = progman
            .children
            .iter()
            .position(|c| c.hwnd != 0 && c.class_name.eq_ignore_ascii_case("SHELLDLL_DefView"))
    {
        let def_view = progman.children[def_idx].hwnd;
        let has_noredirection = (progman.ex_style & WS_EX_NOREDIRECTIONBITMAP) != 0;
        let child_worker_w = progman.children[def_idx + 1..]
            .iter()
            .find(|c| c.hwnd != 0 && c.class_name.eq_ignore_ascii_case("WorkerW"))
            .map(|c| c.hwnd);
        let worker_above_def_view = progman.children[..def_idx]
            .iter()
            .any(|c| c.hwnd != 0 && c.class_name.eq_ignore_ascii_case("WorkerW"));

        if child_worker_w.is_some() || (has_noredirection && !worker_above_def_view) {
            return ShellTopology::Win11RaisedProgman {
                progman: progman.hwnd,
                def_view,
                child_worker_w,
            };
        }
    }

    for (idx, win) in snapshot.top_level.iter().enumerate() {
        if win.hwnd == 0 || !win.class_name.eq_ignore_ascii_case("WorkerW") {
            continue;
        }
        let Some(def_view) = win
            .children
            .iter()
            .find(|c| c.hwnd != 0 && c.class_name.eq_ignore_ascii_case("SHELLDLL_DefView"))
            .map(|c| c.hwnd)
        else {
            continue;
        };
        if let Some(worker) = snapshot.top_level[idx + 1..].iter().find(|next| {
            next.hwnd != 0
                && next.hwnd != win.hwnd
                && next.class_name.eq_ignore_ascii_case("WorkerW")
                && !next
                    .children
                    .iter()
                    .any(|c| c.class_name.eq_ignore_ascii_case("SHELLDLL_DefView"))
        }) {
            return ShellTopology::LegacyWorkerW {
                def_view_host: win.hwnd,
                def_view,
                worker_w: worker.hwnd,
            };
        }
    }

    ShellTopology::Unsupported
}

/// Filters available wallpaper scene IDs down to those with supported shader motion (for
/// `State.wallpaper_motion_scenes`).
pub fn motion_scenes(available: &[String]) -> Vec<String> {
    available
        .iter()
        .filter(|id| MotionScene::from_id(id).is_some())
        .cloned()
        .collect()
}

/// Pure parser for the `MISTLE_NO_DESKTOP_MOTION` kill-switch value.
pub fn is_disable_env_value(value: Option<&str>) -> bool {
    value.is_some_and(|raw| {
        let trimmed = raw.trim();
        trimmed == "1"
            || trimmed.eq_ignore_ascii_case("true")
            || trimmed.eq_ignore_ascii_case("yes")
    })
}

/// True when `MISTLE_NO_DESKTOP_MOTION` is set to `"1"`, `"true"`, or `"yes"` (case-insensitive).
pub fn disabled_by_env() -> bool {
    is_disable_env_value(std::env::var(DISABLE_ENV_VAR).ok().as_deref())
}

/// Per-monitor wallpaper motion target supplied by the main agent thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorMotionTarget {
    pub key: String,
    pub pixel_rect: PixelRect,
    pub variant_size: Option<[u32; 2]>,
    pub active: bool,
}

/// Desired wallpaper-motion state synchronized from the main agent thread into `Controller`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MotionState {
    pub enabled: bool,
    pub scene: String,
    pub level: MotionLevel,
    pub details: bool,
    pub weather: Chosen,
    pub power_saving: bool,
    pub reduce_motion: bool,
    pub wallpaper_time: WallpaperTime,
    pub targets: Vec<MonitorMotionTarget>,
}

/// Validated per-monitor draw parameters computed by [`plan_monitor_motion`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannedMotion {
    pub scene: MotionScene,
    pub light: Light,
    pub pixel_rect: PixelRect,
    pub screen_size: [u32; 2],
    pub variant_size: [u32; 2],
    pub artwork: [f32; 6],
    pub surface: CappedSurface,
}

/// Determines whether `target` should render wallpaper motion at `minutes_of_day` (`0..1440`) and
/// computes its artwork crop and capped surface dimensions.
pub fn plan_monitor_motion(
    state: &MotionState,
    target: &MonitorMotionTarget,
    minutes_of_day: u16,
) -> Option<PlannedMotion> {
    if !state.enabled || state.reduce_motion || !target.active || target.pixel_rect.is_empty() {
        return None;
    }
    let screen_w = u32::try_from(target.pixel_rect.width()).ok()?;
    let screen_h = u32::try_from(target.pixel_rect.height()).ok()?;
    let variant_size = target.variant_size?;
    if variant_size[0] == 0 || variant_size[1] == 0 {
        return None;
    }
    let scene = MotionScene::from_id(&state.scene)?;
    let effective_minutes = state.wallpaper_time.effective_motion_minute(minutes_of_day);
    let surface = capped_surface_size(screen_w, screen_h)?;
    let artwork = artwork_params([screen_w, screen_h], variant_size);
    Some(PlannedMotion {
        scene,
        light: Light::at(effective_minutes),
        pixel_rect: target.pixel_rect,
        screen_size: [screen_w, screen_h],
        variant_size,
        artwork,
        surface,
    })
}

/// True when `state` could render motion on at least one monitor.
///
/// Used by the Windows host thread to sleep `INFINITE` with zero window/GPU allocation whenever
/// wallpaper motion is disabled, paused on every monitor, or configured for an unknown scene.
pub fn has_eligible_target(state: &MotionState) -> bool {
    if !state.enabled || state.reduce_motion || MotionScene::from_id(&state.scene).is_none() {
        return false;
    }
    state.targets.iter().any(|t| {
        t.active && !t.pixel_rect.is_empty() && t.variant_size.is_some_and(|[w, h]| w > 0 && h > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::WINDS;
    use effects_core::wallpaper::motion::lighthouse_flash;

    fn child(hwnd: usize, class_name: &str) -> ChildWindow {
        ChildWindow {
            hwnd,
            class_name: class_name.to_owned(),
            ex_style: 0,
        }
    }

    fn top(
        hwnd: usize,
        class_name: &str,
        ex_style: u32,
        children: Vec<ChildWindow>,
    ) -> TopLevelWindow {
        TopLevelWindow {
            hwnd,
            class_name: class_name.to_owned(),
            ex_style,
            children,
        }
    }

    #[test]
    fn the_geese_fill_their_strip_of_the_window_up_to_a_4k_screen() {
        for (screen, client, pixels) in [
            ([2560, 1600], [2560, 1600], [2560.0, 1600.0]),
            ([3840, 2160], [1920, 1080], [3840.0, 2160.0]),
            ([5120, 2880], [5120, 2880], [3840.0, 2160.0]),
        ] {
            assert_eq!(flock_pixels(screen), pixels);
            let capped = capped_surface_size(screen[0], screen[1]).unwrap();
            let window = surface_for_client_size(capped, client[0], client[1]);
            let strip = Strip {
                top: 100.0,
                height: 420.0,
                crop: [0.0; 4],
            };
            let layer = flock_surface(window, pixels, strip);
            assert_eq!(
                [layer.buffer_width, layer.buffer_height],
                [pixels[0] as u32, 420]
            );
            let ratio = client[0] as f32 / pixels[0];
            for scale in [layer.scale_x, layer.scale_y] {
                assert!((scale - ratio).abs() < 1e-4, "{scale} for {ratio}");
            }
        }
    }

    #[test]
    fn clock_details_fade_only_extra_light_and_preserve_phase() {
        let off = MotionClock::sample(None, 0.0, MotionLevel::Natural, 1, false);
        let partial = MotionClock::sample(Some(off), 0.175, MotionLevel::Natural, 1, true);
        assert_eq!(partial.detail_mix, 0.5);
        let back = MotionClock::sample(Some(partial), 0.35, MotionLevel::Natural, 1, false);
        assert_eq!(back.detail_mix, 0.0);
        let full = MotionClock::sample(Some(back), 1.0, MotionLevel::Natural, 1, true);
        assert_eq!(full.detail_mix, 1.0);
        assert!(
            (full.seconds - MotionClock::sample(None, 1.0, MotionLevel::Natural, 1, false).seconds)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn clock_all_three_speeds_are_independent_of_frame_rate() {
        for (level, period) in [
            (MotionLevel::Gentle, 20),
            (MotionLevel::Natural, 14),
            (MotionLevel::Vivid, 10),
        ] {
            for fps in [7, 10, 15] {
                let start = 140_002.0;
                let initial = MotionClock::sample(None, start, level, 1, false);
                let mut clock = initial;
                for n in 1..=period * fps {
                    clock = MotionClock::sample(
                        Some(clock),
                        start + f64::from(n) / f64::from(fps),
                        level,
                        1,
                        false,
                    );
                    if n == period * fps / 2 {
                        assert!((clock.seconds - initial.seconds - 10.0).abs() < 0.0001);
                    }
                }
                assert!((clock.seconds - initial.seconds).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn clock_level_switch_preserves_phase_and_eases_amount() {
        let mut clock = MotionClock::sample(None, 19.98, MotionLevel::Gentle, 1, false);
        for (level, expected_amount) in [
            (MotionLevel::Vivid, 2.0),
            (MotionLevel::Gentle, 0.0),
            (MotionLevel::Natural, 1.0),
            (MotionLevel::Vivid, 2.0),
        ] {
            let previous = clock;
            clock = MotionClock::sample(Some(clock), clock.last, level, 1, false);
            assert_eq!(previous.seconds, clock.seconds);
            assert_eq!(previous.amount, clock.amount);
            for _ in 0..30 {
                let next =
                    MotionClock::sample(Some(clock), clock.last + 1.0 / 15.0, level, 1, false);
                let delta = (next.seconds - clock.seconds).rem_euclid(20.0);
                assert!((0.066..0.134).contains(&delta));
                assert!((next.amount - clock.amount).abs() < 0.57);
                clock = next;
            }
            assert!((clock.amount - expected_amount).abs() < 0.001);
        }
    }

    #[test]
    fn clock_wind_drift_eases_and_clamps_out_of_range_index() {
        let calm = MotionClock::sample(None, 1.0, MotionLevel::Natural, 0, false);
        let blizzard = WINDS.len() - 1;
        let same = MotionClock::sample(Some(calm), 1.0, MotionLevel::Natural, blizzard, false);
        assert_eq!(same.drift, 0.0);
        let turning = MotionClock::sample(Some(same), 1.8, MotionLevel::Natural, blizzard, false);
        assert!((turning.drift - 0.63212).abs() < 0.001);
        let steady = MotionClock::sample(Some(turning), 9.0, MotionLevel::Natural, blizzard, false);
        assert!((steady.drift - 1.0).abs() < 0.001);
        assert!(
            (steady.seconds
                - MotionClock::sample(None, 9.0, MotionLevel::Natural, 0, false).seconds)
                .abs()
                < 1e-6
        );
        // Out-of-range wind index clamps cleanly to 1.0 rather than exceeding shader range.
        let clamped = MotionClock::sample(None, 0.0, MotionLevel::Natural, 99, false);
        assert_eq!(clamped.drift, 1.0);
    }

    #[test]
    fn frame_cadence_paces_15_fps_and_halves_in_power_saving() {
        for fps in [15, 20, 30, 60] {
            for saving in [false, true] {
                let mut last = None;
                let mut count = 0;
                for i in 0..2 * fps {
                    let now = f64::from(i) / f64::from(fps);
                    if due(last, now, saving) {
                        count += 1;
                        last = Some(now);
                    }
                }
                assert_eq!(
                    count,
                    match (fps, saving) {
                        (20, false) => 20,
                        (20, true) => 14,
                        (_, true) => 15,
                        (_, false) => 30,
                    }
                );
            }
        }
        assert_eq!(next_frame_wait_ms(None, 10.0, false), 0);
        assert_eq!(next_frame_wait_ms(Some(10.0), 10.0, false), 67);
        assert_eq!(next_frame_wait_ms(Some(10.0), 10.0, true), 134);
        assert_eq!(next_frame_wait_ms(Some(10.0), 10.066, false), 0);
        assert_eq!(next_frame_wait_ms(Some(10.0), 10.065, false), 2);
    }

    #[test]
    fn artwork_fill_crop_matches_dwpos_fill_across_aspect_ratios() {
        // Check exact point projection across 16:10, 16:9, 21:9, 32:9 ultrawide 5120x1440, and portrait.
        for (sw, sh, w, h, x, y) in [
            (1512u32, 982u32, 3840u32, 2400u32, 1012.0, 1173.0),
            (1920, 1080, 3840, 2160, 1012.0, 1029.0),
            (3440, 1440, 5120, 2160, 1504.0, 1029.0),
            (5120, 1440, 5120, 2160, 2560.0, 1080.0),
            (1080, 1920, 3840, 2160, 1920.0, 1080.0),
            (1920, 800, 5120, 2160, 1504.0, 1029.0),
        ] {
            let [left, top, width, height, full_w, full_h] = artwork_params([sw, sh], [w, h]);
            assert_eq!(full_w, w as f32);
            assert_eq!(full_h, h as f32);

            let fill = (f64::from(sw) / f64::from(w)).max(f64::from(sh) / f64::from(h));
            let expected_x = f64::from(sw) * 0.5 + (x - f64::from(w) * 0.5) * fill;
            let expected_y = f64::from(sh) * 0.5 + (y - f64::from(h) * 0.5) * fill;
            assert!(
                ((x - f64::from(left)) * f64::from(sw) / f64::from(width) - expected_x).abs()
                    < 0.001,
                "x mismatch for {sw}x{sh} <- {w}x{h}"
            );
            assert!(
                ((y - f64::from(top)) * f64::from(sh) / f64::from(height) - expected_y).abs()
                    < 0.001,
                "y mismatch for {sw}x{sh} <- {w}x{h}"
            );
        }

        // Ultrawide 5120x1440 on 5120x2160 crops vertically by 360 px top and bottom.
        let wide = artwork_params([5120, 1440], [5120, 2160]);
        assert_eq!(wide, [0.0, 360.0, 5120.0, 1440.0, 5120.0, 2160.0]);

        // Portrait 1080x1920 on 3840x2160 crops horizontally to center 1215 px slice.
        let portrait = artwork_params([1080, 1920], [3840, 2160]);
        assert_eq!(portrait, [1312.5, 0.0, 1215.0, 2160.0, 3840.0, 2160.0]);

        // Zero inputs degrade safely without NaN/Inf.
        assert_eq!(artwork_params([0, 1080], [3840, 2160]), [0.0; 6]);
        assert_eq!(artwork_params([1920, 1080], [3840, 0]), [0.0; 6]);
    }

    #[test]
    fn build_uniforms_packs_exact_aurora_slots() {
        let artwork = artwork_params([3840, 2160], [3840, 2160]);
        let dusk = Light::at(1080);
        let clock = MotionClock::sample(None, 9.25, MotionLevel::Vivid, 2, true);
        let u = build_uniforms(artwork, MotionScene::LanternBridge, dusk, 9.25, &clock);
        assert_eq!(u[..6], artwork);
        assert!((u[6] - lighthouse_flash(9.25, false)).abs() < 1e-6);
        assert_eq!(u[7], 0.75);
        assert_eq!(u[8], 2.0);
        assert!((u[9] - clock.seconds as f32).abs() < 1e-6);
        assert_eq!(u[10], 3.0);
        assert!((u[11] - (2.0 / 3.0)).abs() < 1e-6);
        assert_eq!(u[12..], [dusk.daylight, dusk.stars, clock.lap as f32, 0.0]);
    }

    #[test]
    fn capped_surface_size_enforces_1152_cap_and_exact_scale_factors() {
        assert_eq!(capped_surface_size(0, 1080), None);
        assert_eq!(capped_surface_size(1920, 0), None);

        // Smaller than cap: 1:1 native buffer with identity scale.
        let small = capped_surface_size(1024, 768).unwrap();
        assert_eq!(small.buffer_width, 1024);
        assert_eq!(small.buffer_height, 768);
        assert_eq!(small.scale_x, 1.0);
        assert_eq!(small.scale_y, 1.0);

        // Standard 16:9 (1080p, 1440p, 4K), 21:9, 32:9, and portrait.
        for (w, h, bw, bh) in [
            (1920, 1080, 1152, 648),
            (2560, 1440, 1152, 648),
            (3840, 2160, 1152, 648),
            (3440, 1440, 1152, 483),
            (5120, 1440, 1152, 324),
            (1080, 1920, 648, 1152),
            (10_000, 1, 1152, 1),
        ] {
            let s = capped_surface_size(w, h).unwrap();
            assert_eq!((s.buffer_width, s.buffer_height), (bw, bh), "{w}x{h}");
            assert!(s.buffer_width >= 1 && s.buffer_width <= MAX_SURFACE_SIDE);
            assert!(s.buffer_height >= 1 && s.buffer_height <= MAX_SURFACE_SIDE);
            assert!((s.buffer_width as f32 * s.scale_x - w as f32).abs() < 0.01);
            assert!((s.buffer_height as f32 * s.scale_y - h as f32).abs() < 0.01);
        }
    }

    #[test]
    fn topology_classifier_handles_win11_24h2_win10_legacy_and_unsupported_shells() {
        // 1. Windows 11 24H2 raised Progman with WS_EX_NOREDIRECTIONBITMAP + SHELLDLL_DefView + child WorkerW.
        let win11 = ShellWindowSnapshot {
            progman: Some(top(
                0x100,
                "Progman",
                WS_EX_NOREDIRECTIONBITMAP,
                vec![child(0x101, "SHELLDLL_DefView"), child(0x102, "WorkerW")],
            )),
            top_level: vec![],
        };
        assert_eq!(
            classify_topology(&win11),
            ShellTopology::Win11RaisedProgman {
                progman: 0x100,
                def_view: 0x101,
                child_worker_w: Some(0x102),
            }
        );
        assert_eq!(classify_topology(&win11).parent_hwnd(), Some(0x100));
        assert_eq!(classify_topology(&win11).insert_after_hwnd(), Some(0x101));
        assert!(!classify_topology(&win11).needs_worker_refresh_on_detach());

        // 2. Win11 24H2 detected by Progman directly owning SHELLDLL_DefView + sibling child WorkerW
        //    even without WS_EX_NOREDIRECTIONBITMAP.
        let win11_no_flag = ShellWindowSnapshot {
            progman: Some(top(
                0x200,
                "Progman",
                0,
                vec![child(0x201, "SHELLDLL_DefView"), child(0x202, "WorkerW")],
            )),
            top_level: vec![],
        };
        assert_eq!(
            classify_topology(&win11_no_flag),
            ShellTopology::Win11RaisedProgman {
                progman: 0x200,
                def_view: 0x201,
                child_worker_w: Some(0x202),
            }
        );

        // 3. Win11 24H2 raised Progman with WS_EX_NOREDIRECTIONBITMAP and SHELLDLL_DefView only.
        let win11_no_child_worker = ShellWindowSnapshot {
            progman: Some(top(
                0x250,
                "Progman",
                WS_EX_NOREDIRECTIONBITMAP,
                vec![child(0x251, "SHELLDLL_DefView")],
            )),
            top_level: vec![],
        };
        assert_eq!(
            classify_topology(&win11_no_child_worker),
            ShellTopology::Win11RaisedProgman {
                progman: 0x250,
                def_view: 0x251,
                child_worker_w: None,
            }
        );

        // 4. Windows 10 22H2 / Windows 11 21H2-23H2 LegacyWorkerW.
        let win10 = ShellWindowSnapshot {
            progman: Some(top(0x300, "Progman", 0, vec![])),
            top_level: vec![
                top(0x301, "WorkerW", 0, vec![]), // unrelated WorkerW above icons
                top(0x302, "WorkerW", 0, vec![child(0x303, "SHELLDLL_DefView")]),
                top(0x304, "WorkerW", 0, vec![]), // wallpaper canvas WorkerW
                top(0x300, "Progman", 0, vec![]),
            ],
        };
        assert_eq!(
            classify_topology(&win10),
            ShellTopology::LegacyWorkerW {
                def_view_host: 0x302,
                def_view: 0x303,
                worker_w: 0x304,
            }
        );
        assert_eq!(classify_topology(&win10).parent_hwnd(), Some(0x304));
        assert_eq!(classify_topology(&win10).insert_after_hwnd(), None);
        assert!(classify_topology(&win10).needs_worker_refresh_on_detach());

        // 5. Win10 before 0x052C took effect (Progman owns SHELLDLL_DefView, no flag, no child WorkerW).
        let unsplit = ShellWindowSnapshot {
            progman: Some(top(
                0x400,
                "Progman",
                0,
                vec![child(0x401, "SHELLDLL_DefView")],
            )),
            top_level: vec![top(
                0x400,
                "Progman",
                0,
                vec![child(0x401, "SHELLDLL_DefView")],
            )],
        };
        assert_eq!(classify_topology(&unsplit), ShellTopology::Unsupported);

        // 6. Legacy WorkerW with SHELLDLL_DefView but missing the following wallpaper WorkerW.
        let missing_canvas = ShellWindowSnapshot {
            progman: Some(top(0x500, "Progman", 0, vec![])),
            top_level: vec![
                top(0x501, "WorkerW", 0, vec![child(0x502, "SHELLDLL_DefView")]),
                top(0x500, "Progman", 0, vec![]),
            ],
        };
        assert_eq!(
            classify_topology(&missing_canvas),
            ShellTopology::Unsupported
        );

        // 7. Custom shell owning SHELLDLL_DefView or empty/headless desktop.
        let custom_shell = ShellWindowSnapshot {
            progman: None,
            top_level: vec![
                top(
                    0x601,
                    "CustomDesktopHost",
                    0,
                    vec![child(0x602, "SHELLDLL_DefView")],
                ),
                top(0x603, "WorkerW", 0, vec![]),
            ],
        };
        assert_eq!(classify_topology(&custom_shell), ShellTopology::Unsupported);
        assert_eq!(
            classify_topology(&ShellWindowSnapshot::default()),
            ShellTopology::Unsupported
        );

        // 8. Inverted child Z-order under Progman (WorkerW above SHELLDLL_DefView) is rejected.
        let inverted = ShellWindowSnapshot {
            progman: Some(top(
                0x700,
                "Progman",
                WS_EX_NOREDIRECTIONBITMAP,
                vec![child(0x701, "WorkerW"), child(0x702, "SHELLDLL_DefView")],
            )),
            top_level: vec![],
        };
        assert_eq!(classify_topology(&inverted), ShellTopology::Unsupported);
    }

    #[test]
    fn policy_gating_env_kill_switch_and_motion_scenes_work() {
        let available = vec![
            "alpine-village".to_owned(),
            "custom-static".to_owned(),
            "aurora-fjord".to_owned(),
            "pine-valley".to_owned(),
            "lantern-bridge".to_owned(),
        ];
        assert_eq!(
            motion_scenes(&available),
            vec![
                "alpine-village",
                "aurora-fjord",
                "pine-valley",
                "lantern-bridge"
            ]
        );

        for disabled in [
            Some("1"),
            Some("true"),
            Some("TRUE"),
            Some("Yes"),
            Some(" yes "),
        ] {
            assert!(is_disable_env_value(disabled), "{disabled:?}");
        }
        for enabled in [
            None,
            Some(""),
            Some("0"),
            Some("false"),
            Some("no"),
            Some("2"),
        ] {
            assert!(!is_disable_env_value(enabled), "{enabled:?}");
        }

        let target = MonitorMotionTarget {
            key: "mon-1".to_owned(),
            pixel_rect: PixelRect::from_xywh(0, 0, 2560, 1440),
            variant_size: Some([3840, 2160]),
            active: true,
        };
        let mut state = MotionState {
            enabled: true,
            scene: "aurora-fjord".to_owned(),
            level: MotionLevel::Natural,
            details: true,
            weather: Chosen::DEFAULT,
            power_saving: false,
            reduce_motion: false,
            wallpaper_time: WallpaperTime::Auto,
            targets: vec![target.clone()],
        };

        assert!(has_eligible_target(&state));

        // Night (00:00) -> strength 1.0, capped to 1152x648.
        let night = plan_monitor_motion(&state, &target, 0).expect("night plan");
        assert_eq!(night.scene, MotionScene::AuroraFjord);
        assert_eq!(night.light, Light::at(0));
        assert_eq!(night.surface.buffer_width, 1152);
        assert_eq!(night.surface.buffer_height, 648);

        // Dawn (07:00 = 420) and midday (13:00 = 780) keep moving with their lamps out.
        for minute in [420, 780] {
            let bright = plan_monitor_motion(&state, &target, minute).expect("daytime plan");
            assert_eq!(bright.light.lamps, 0.0);
            assert_eq!(bright.surface, night.surface);
        }

        // Dusk (18:00 = 1080) lights the lamps at 0.75.
        let dusk = plan_monitor_motion(&state, &target, 1080).expect("dusk plan");
        assert_eq!(dusk.light.lamps, 0.75);

        state.scene = "alpine-village".to_owned();
        assert_eq!(
            plan_monitor_motion(&state, &target, 1080).unwrap().scene,
            MotionScene::AlpineVillage
        );

        // Gating checks: disabled, reduce_motion, unknown scene, inactive monitor, missing variant, empty rect.
        let mut disabled_state = state.clone();
        disabled_state.enabled = false;
        assert_eq!(plan_monitor_motion(&disabled_state, &target, 0), None);
        assert!(!has_eligible_target(&disabled_state));

        let mut reduced_state = state.clone();
        reduced_state.reduce_motion = true;
        assert_eq!(plan_monitor_motion(&reduced_state, &target, 0), None);
        assert!(!has_eligible_target(&reduced_state));

        let mut unknown_scene = state.clone();
        unknown_scene.scene = "static-only".to_owned();
        assert_eq!(plan_monitor_motion(&unknown_scene, &target, 0), None);
        assert!(!has_eligible_target(&unknown_scene));

        let mut inactive = target.clone();
        inactive.active = false;
        assert_eq!(plan_monitor_motion(&state, &inactive, 0), None);

        let mut no_variant = target.clone();
        no_variant.variant_size = None;
        assert_eq!(plan_monitor_motion(&state, &no_variant, 0), None);

        let mut zero_variant = target.clone();
        zero_variant.variant_size = Some([3840, 0]);
        assert_eq!(plan_monitor_motion(&state, &zero_variant, 0), None);

        let mut empty_rect = target.clone();
        empty_rect.pixel_rect = PixelRect::from_xywh(0, 0, 0, 1080);
        assert_eq!(plan_monitor_motion(&state, &empty_rect, 0), None);
    }

    #[test]
    fn wait_planner_returns_infinite_active_retry_and_frame_cadence_without_spinning() {
        // Disabled / ineligible -> INFINITE (`None`).
        assert_eq!(plan_idle_wait_ms(IdleWait::Disabled, 10_000_000_000), None);
        assert_eq!(
            plan_wait_ms([], false, IdleWait::Disabled, 10_000_000_000),
            None
        );

        // Active blocking retry deadline waits for the remaining backoff (rounded up, >= 1 ms).
        let now = 5_000_000_000;
        assert_eq!(
            plan_idle_wait_ms(IdleWait::Retry(now + 2_000_000_000), now),
            Some(2_000)
        );
        assert_eq!(plan_idle_wait_ms(IdleWait::Retry(now + 1), now), Some(1));
        // If the active retry deadline just elapsed between step() and next_wait_ms(), wake in 1 ms.
        assert_eq!(
            plan_idle_wait_ms(IdleWait::Retry(now - 500_000_000), now),
            Some(1)
        );

        // Active monitor surfaces pace by the soonest monitor frame wait, ignoring idle_wait.
        assert_eq!(
            plan_wait_ms([67, 15, 42], false, IdleWait::Disabled, now),
            Some(15)
        );
        assert_eq!(
            plan_wait_ms([0, 30], false, IdleWait::Retry(now + 5_000_000_000), now),
            Some(1)
        );
        assert_eq!(plan_wait_ms([0, 3], true, IdleWait::Disabled, now), Some(8));
        assert_eq!(plan_wait_ms([20], true, IdleWait::Disabled, now), Some(20));
    }

    #[test]
    fn mixed_dpi_logical_rect_and_surface_scale_handle_adjacent_monitors_and_virtualization() {
        // 4K 200% monitor viewed by a DPI-unaware (100%) parent: exclusive corner succeeds cleanly.
        let phys_4k = PixelRect::new(0, 0, 3840, 2160);
        let logical_4k =
            resolve_logical_rect(phys_4k, (0, 0), (960, 540), Some((1920, 1080))).unwrap();
        assert_eq!(logical_4k, PixelRect::new(0, 0, 1920, 1080));

        // Same monitor when exclusive bottom-right failed (1 px outside virtual screen).
        let logical_4k_fallback = resolve_logical_rect(phys_4k, (0, 0), (960, 540), None).unwrap();
        assert_eq!(logical_4k_fallback, PixelRect::new(0, 0, 1920, 1080));

        // Secondary 1080p @ 100% left of primary 4K @ 200% under a SYSTEM_AWARE (200%) parent:
        // physical center (-960, 540) converts to (-1920, 1080), while exclusive corner (0, 1080)
        // lands inside primary and converts to (0, 1080) instead of (0, 2160); resolver rejects it
        // and extrapolates exact logical bounds (-3840, 0, 0, 2160).
        let phys_left = PixelRect::new(-1920, 0, 0, 1080);
        let logical_left =
            resolve_logical_rect(phys_left, (-3840, 0), (-1920, 1080), Some((0, 1080))).unwrap();
        assert_eq!(logical_left, PixelRect::new(-3840, 0, 0, 2160));

        // Empty physical rect returns None.
        assert_eq!(
            resolve_logical_rect(PixelRect::new(0, 0, 0, 1080), (0, 0), (0, 0), None),
            None
        );

        // Surface scale matches the child window's logical client size rather than raw physical px.
        let capped = capped_surface_size(3840, 2160).unwrap();
        let logical_surface =
            surface_for_client_size(capped, logical_4k.width(), logical_4k.height());
        assert_eq!(logical_surface.buffer_width, 1152);
        assert_eq!(logical_surface.buffer_height, 648);
        assert!(
            (logical_surface.buffer_width as f32 * logical_surface.scale_x - 1920.0).abs() < 0.01
        );
        assert!(
            (logical_surface.buffer_height as f32 * logical_surface.scale_y - 1080.0).abs() < 0.01
        );
    }

    #[test]
    fn raised_progman_z_order_drift_detects_worker_reordering_and_icon_occlusion() {
        let def = 0x101;
        let worker = 0x102;
        let worker2 = 0x103;
        let amb1 = 0x201;
        let amb2 = 0x202;

        // Correctly layered: SHELLDLL_DefView -> ambient children -> WorkerW.
        let healthy = vec![
            child(def, "SHELLDLL_DefView"),
            child(amb1, "MistleAmbientBackdrop"),
            child(amb2, "MistleAmbientBackdrop"),
            child(worker, "WorkerW"),
        ];
        assert!(!raised_progman_z_order_drifted(
            &healthy,
            def,
            &[amb1, amb2]
        ));
        assert!(!raised_progman_z_order_drifted(&healthy, def, &[]));

        // Healthy when no child WorkerW exists yet.
        let no_worker = vec![
            child(def, "SHELLDLL_DefView"),
            child(amb1, "MistleAmbientBackdrop"),
        ];
        assert!(!raised_progman_z_order_drifted(&no_worker, def, &[amb1]));

        // Drifted: Explorer reordered or spawned a child WorkerW between def_view and ambient.
        let buried = vec![
            child(def, "SHELLDLL_DefView"),
            child(worker, "WorkerW"),
            child(amb1, "MistleAmbientBackdrop"),
        ];
        assert!(raised_progman_z_order_drifted(&buried, def, &[amb1]));

        // Drifted: one monitor above WorkerW, another buried behind a spawned WorkerW.
        let partial_buried = vec![
            child(def, "SHELLDLL_DefView"),
            child(amb1, "MistleAmbientBackdrop"),
            child(worker2, "WorkerW"),
            child(amb2, "MistleAmbientBackdrop"),
            child(worker, "WorkerW"),
        ];
        assert!(raised_progman_z_order_drifted(
            &partial_buried,
            def,
            &[amb1, amb2]
        ));

        // Drifted: ambient child somehow moved above SHELLDLL_DefView (covering desktop icons).
        let above_icons = vec![
            child(amb1, "MistleAmbientBackdrop"),
            child(def, "SHELLDLL_DefView"),
            child(worker, "WorkerW"),
        ];
        assert!(raised_progman_z_order_drifted(&above_icons, def, &[amb1]));

        // Missing def_view returns false so topology invalidation handles it cleanly.
        let missing_def = vec![
            child(worker, "WorkerW"),
            child(amb1, "MistleAmbientBackdrop"),
        ];
        assert!(!raised_progman_z_order_drifted(&missing_def, def, &[amb1]));
    }

    #[test]
    fn wallpaper_time_overrides_the_light_of_the_motion() {
        let target = MonitorMotionTarget {
            key: "mon-1".to_owned(),
            pixel_rect: PixelRect::from_xywh(0, 0, 2560, 1440),
            variant_size: Some([3840, 2160]),
            active: true,
        };

        // Always Day keeps the lamps out even at 23:00 (1380).
        let day_state = MotionState {
            enabled: true,
            scene: "aurora-fjord".to_owned(),
            level: MotionLevel::Natural,
            details: true,
            weather: Chosen::DEFAULT,
            power_saving: false,
            reduce_motion: false,
            wallpaper_time: WallpaperTime::Day,
            targets: vec![target.clone()],
        };
        assert!(has_eligible_target(&day_state));
        let day = plan_monitor_motion(&day_state, &target, 23 * 60).expect("day motion plan");
        assert_eq!(day.light, Light::at(12 * 60));

        // Always Night runs full strength (1.0) even at 12:00 (720) across all 4 scenes.
        for (scene_id, expected_scene) in [
            ("aurora-fjord", MotionScene::AuroraFjord),
            ("alpine-village", MotionScene::AlpineVillage),
            ("pine-valley", MotionScene::PineValley),
            ("lantern-bridge", MotionScene::LanternBridge),
        ] {
            let night_state = MotionState {
                scene: scene_id.to_owned(),
                wallpaper_time: WallpaperTime::Night,
                ..day_state.clone()
            };
            assert!(has_eligible_target(&night_state), "{scene_id}");
            let planned =
                plan_monitor_motion(&night_state, &target, 12 * 60).expect("night motion plan");
            assert_eq!(planned.scene, expected_scene, "{scene_id}");
            assert_eq!(planned.light, Light::at(0), "{scene_id}");
        }
    }

    #[test]
    fn gpu_retry_backoff_holds_hardware_only_for_about_15_seconds_before_warp() {
        use effects_core::retry::RetryBackoff;

        let mut backoff = RetryBackoff::new(GPU_RETRY_INITIAL_NS, GPU_RETRY_MAX_NS);
        // Simulate `handle_device_loss` recording the initial failure, then failed rebuild attempts.
        let mut elapsed_ns = 0u64;
        elapsed_ns += backoff.record_failure(elapsed_ns);
        while motion_driver_preference(backoff.failures(), true) == DriverPreference::HardwareOnly {
            elapsed_ns += backoff.record_failure(elapsed_ns);
        }
        assert_eq!(
            motion_driver_preference(backoff.failures(), true),
            DriverPreference::HardwareThenWarp
        );
        assert_eq!(elapsed_ns, 15_000_000_000);
        assert_eq!(
            motion_driver_preference(1, false),
            DriverPreference::HardwareThenWarp
        );
    }

    #[test]
    fn a_card_that_comes_up_and_shows_nothing_gives_the_software_driver_a_turn() {
        // Whether the card's driver, which always makes a device, is the one that is asked first.
        let mut was_hardware = false;
        let drivers: Vec<_> = (0..10)
            .map(|failures| {
                let preference = motion_driver_preference(failures, was_hardware);
                was_hardware = preference != DriverPreference::WarpOnly;
                if was_hardware { 'h' } else { 'w' }
            })
            .collect();
        assert_eq!(drivers.iter().collect::<String>(), "hhhhhwhwhw");
    }
}
