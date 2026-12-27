//! Windows agent orchestration: pure decisions tested on every host, with thin Win32 and
//! Direct3D 11 submodules compiled under `cfg(windows)`.

#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod render;
#[cfg(windows)]
mod win;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use effects_core::crash::Reports;
use effects_core::effects_break::{Clock, EffectsBreak, MAX_MINUTES};
use effects_core::ipc::server::Client;
use effects_core::ipc::{self, Command, DockSupport, Message, State};
use effects_core::panel::{Action, Context, Event, Panel, State as PanelState, Status};
use effects_core::power::PowerState;
use effects_core::recipe::Recipe;
use effects_core::retry::RetryBackoff;
use effects_core::screens::{Display, DisplayKeys};
use effects_core::tree::TreeGifts;
use effects_core::wallpaper::Previous;
use effects_core::wallpaper::change::DIFFERENT;
use effects_core::wallpaper::schedule::{NextChange, TimeOfDay};
use effects_core::weather::{Automatic, Chosen, RestingWind, Weather};
use effects_core::{
    CatCoat, DEFAULT_WIND, DENSITIES, FRAME_RATES, FlakeMode, FlakeSize, Rect, Settings, WINDS,
};
use effects_render::{Params, SLOTS, Snow};

use crate::ambient;
use crate::displays::{self, KeyedMonitor, ResolvedMonitors};
use crate::geometry::{DisplayLayout, Monitor, Taskbar, WindowCandidate, taskbar_surface};
use crate::login::{Login, ProtocolStatus};
use crate::objects;
use crate::overlay;
use crate::scene::tree;
use crate::stats::{self, since_start};
use crate::system::{self, SystemState};
use crate::tracking::TrackingStats;
use crate::wallpaper::{self, MonitorTarget, RestoreOutcome, WallpaperTime};

#[cfg(windows)]
pub use win::{attach_parent_console, run};
#[cfg(windows)]
pub(crate) use win::{on_watcher_change, windows_build_number};

/// First Windows 11 release build (`22000`, 21H2), where DWM rounds top-level window corners by
/// 8 logical points (DIPs). Windows 10 and the Windows taskbar on both OS versions are square.
const WIN11_BUILD: u32 = 22_000;
const WIN11_WINDOW_CORNER_RADIUS_PT: f32 = 8.0;
const USER_TIMER_MIN: u32 = 10;
const USER_TIMER_MAX: u32 = 0x7FFF_FFFF;
const WALLPAPER_RETRY_MS: u32 = wallpaper::RETRY.as_millis() as u32;
const WS_CAPTION: u32 = 0x00C0_0000;
const SPI_SETDESKWALLPAPER_ACTION: usize = 0x0014;
const WIND_REFRESH_SECS: f64 = 30.0;
const UNIX_EPOCH_FILETIME_TICKS: u64 = 116_444_736_000_000_000;

fn sync_tracking_counters(base: (u64, u64), current: TrackingStats, target: &stats::Counters) {
    target
        .full_polls
        .store(base.0.saturating_add(current.full_enumerations), Relaxed);
    target
        .number_polls
        .store(base.1.saturating_add(current.single_reads), Relaxed);
}

fn format_snow_setup(settings: &Settings) -> String {
    let (name, density) = DENSITIES[settings.density()];
    format!(
        "snow: {name} ({} flakes) · wind {} · {} fps · taskbar support {}",
        density.flakes,
        WINDS[settings.wind()].0,
        settings.fps(),
        if settings.dock_support {
            "exact"
        } else {
            "off"
        }
    )
}

fn format_screen_setup(monitor: &Monitor, key: &str) -> String {
    let [w, h] = monitor.size_points();
    format!(
        "screen {key} {w:.0}x{h:.0} pt ({}x{} px) @{}x",
        monitor.frame.width(),
        monitor.frame.height(),
        monitor.scale,
    )
}

fn format_power_setup(state: PowerState) -> String {
    format!(
        "power: battery {} · low power {} · thermal {:?} · flake scale {}",
        state.on_battery,
        state.low_power,
        state.thermal,
        state.flake_scale(),
    )
}

#[derive(Clone, Debug, Default)]
struct PauseEventTracker {
    active: Vec<bool>,
    paused_at: Vec<f64>,
}

impl PauseEventTracker {
    fn reset(&mut self, count: usize, now_secs: f64) {
        self.active.clear();
        self.active.resize(count, false);
        self.paused_at.clear();
        self.paused_at.resize(count, now_secs);
    }

    fn update(
        &mut self,
        next_active: &[bool],
        state: PanelState,
        now_secs: f64,
        counters: stats::CounterSnapshot,
        mut emit: impl FnMut(String),
    ) {
        if self.active.len() != next_active.len() {
            self.reset(next_active.len(), now_secs);
        }
        for (i, &is_active) in next_active.iter().enumerate() {
            if self.active[i] == is_active {
                continue;
            }
            self.active[i] = is_active;
            if is_active {
                let elapsed = (now_secs - self.paused_at[i]).max(0.0);
                emit(format!(
                    "screen {i} resumed after {elapsed:.2} s · frames {} · whole run: ticks while paused {}, frames while paused {}",
                    counters.frames, counters.paused_ticks, counters.paused_frames,
                ));
            } else {
                self.paused_at[i] = now_secs;
                emit(format!(
                    "screen {i} stopped ({}) · frames {}",
                    state.title(),
                    counters.frames,
                ));
            }
        }
    }
}

const fn window_corner_radius(build: u32) -> f32 {
    if build >= WIN11_BUILD {
        WIN11_WINDOW_CORNER_RADIUS_PT
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct SnowConfig {
    weather: Chosen,
    wind_resting: bool,
    held_share: f32,
    fps: u32,
    clean_windows: bool,
    window_snow: u8,
    flake_mode: FlakeMode,
    flake_size: FlakeSize,
    reduce_motion: bool,
    power_scale: f32,
    snowplow_auto: bool,
    cat_enabled: bool,
    cozy_box: bool,
    cat_purr: bool,
    cat_coat: CatCoat,
    surprises: bool,
    pub tree_gifts: TreeGifts,
}

// Keep Steady reads the render thread's eased share, including any power or motion hold.
static RESTING_SHARE: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

#[derive(Debug)]
struct WindState {
    resting: RestingWind,
    share: f32,
    next_due: Option<f64>,
}

impl WindState {
    const fn new() -> Self {
        Self {
            resting: RestingWind::new(),
            share: 1.0,
            next_due: None,
        }
    }

    fn share(
        &mut self,
        now_secs: f64,
        config: &SnowConfig,
        local_minutes: impl FnOnce() -> f64,
    ) -> f32 {
        if !config.wind_resting {
            return config.held_share;
        }
        if self.next_due.is_none_or(|due| now_secs >= due) {
            self.next_due = Some(now_secs + WIND_REFRESH_SECS);
            let held = config.reduce_motion || config.power_scale < 1.0;
            self.share = self.resting.update(now_secs, local_minutes(), held) as f32;
            RESTING_SHARE.store(self.share.to_bits(), Relaxed);
        }
        self.share
    }

    fn weather(
        &mut self,
        now_secs: f64,
        config: &SnowConfig,
        local_minutes: impl FnOnce() -> f64,
    ) -> Weather {
        let share = self.share(now_secs, config, local_minutes);
        config.weather.at(since_start(), share)
    }
}

fn create_snow(
    monitor: &Monitor,
    config: SnowConfig,
    weather: Weather,
    window_radius: f32,
) -> Snow {
    let [width, height] = monitor.size_points();
    let mut snow = Snow::new(
        width as f32,
        height as f32,
        weather.density,
        config.fps as f32,
    );
    snow.set_window_corner_radius(window_radius);
    // `Snow::new` defaults to a rounded Dock; Windows taskbars are square.
    snow.set_dock_glass([0.0; 3], 0.0);
    snow.set_wind(weather.wind);
    snow.set_flakes(config.flake_mode, config.flake_size);
    snow.set_clean_windows(config.clean_windows);
    snow.set_window_snow(config.window_snow);
    snow.set_reduce_motion(config.reduce_motion);
    snow.set_power_scale(config.power_scale);
    snow
}

fn pointer_for_monitor(
    cursor_px: Option<(i32, i32)>,
    monitor: &Monitor,
    hidden: bool,
) -> Option<[f64; 2]> {
    if hidden {
        return None;
    }
    let (x, y) = cursor_px?;
    monitor
        .frame
        .contains_point(x, y)
        .then(|| monitor.pixel_point_to_local(x, y))
}

fn apply_pointer(
    snow: &mut Snow,
    seen: f64,
    cursor_px: Option<(i32, i32)>,
    monitor: &Monitor,
    hidden: bool,
) {
    if let Some(at) = pointer_for_monitor(cursor_px, monitor, hidden) {
        snow.set_pointer(seen, at);
    } else {
        snow.hide_pointer();
    }
}

fn defer_step(params: &Params, copy_dst_slots: impl IntoIterator<Item = usize>) -> Params {
    let mut step = *params;
    // Don't replay a cancelled event; keep `track_mask` so existing marks still age.
    step.plow_slot = SLOTS as u32;
    step.tire_slot = SLOTS as u32;
    step.foot_load = 0.0;
    step.paw_prints = [[0.0; 4]; 4];
    // Another display can reuse a source slot before we resume.
    for slot in copy_dst_slots {
        if slot < SLOTS {
            step.clear_mask |= 1 << slot;
        }
    }
    step
}

fn prepare_resume_step(
    pending: &Params,
    live: &Params,
    retry_dst_slots: impl IntoIterator<Item = usize>,
) -> Params {
    let mut step = Params {
        count: live.count,
        supply: live.supply,
        front_share: live.front_share,
        wind: live.wind,
        drift: live.drift,
        veil: live.veil,
        heap: live.heap,
        ..*pending
    };
    for slot in retry_dst_slots {
        if slot < SLOTS {
            step.clear_mask &= !(1 << slot);
        }
    }
    step
}

fn apply_snow_config(
    snow: &mut Snow,
    applied: &mut SnowConfig,
    applied_weather: &mut Weather,
    target: SnowConfig,
    weather: Weather,
) {
    if *applied_weather != weather {
        snow.follow(&weather);
        *applied_weather = weather;
    }
    if applied.fps != target.fps {
        snow.set_fps(target.fps as f32);
    }
    if applied.clean_windows != target.clean_windows {
        snow.set_clean_windows(target.clean_windows);
    }
    if applied.window_snow != target.window_snow {
        snow.set_window_snow(target.window_snow);
    }
    if applied.flake_mode != target.flake_mode || applied.flake_size != target.flake_size {
        snow.set_flakes(target.flake_mode, target.flake_size);
    }
    if applied.reduce_motion != target.reduce_motion {
        snow.set_reduce_motion(target.reduce_motion);
    }
    if applied.power_scale.to_bits() != target.power_scale.to_bits() {
        snow.ease_power_scale(target.power_scale);
    }
    *applied = target;
}

#[derive(Clone, Debug, PartialEq)]
struct PauseInputs<'a> {
    user_paused: bool,
    on_break: bool,
    game_active: bool,
    system: SystemState,
    foreground: Option<Rect>,
    foreground_verified_non_fullscreen: bool,
    monitors: &'a [Rect],
    monitor_keys: &'a [String],
    screens_off: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PauseDecision {
    active: Vec<bool>,
    tracking_active: bool,
    poll_fullscreen: bool,
    state: PanelState,
}

impl PauseDecision {
    fn stops_snowfall(&self) -> bool {
        matches!(
            self.state,
            PanelState::Paused
                | PanelState::Break
                | PanelState::Game
                | PanelState::Thermal
                | PanelState::Off
        )
    }

    /// Whether what the shell says about the app in front or an absent user could change this.
    fn hangs_on_shell(&self, system: SystemState) -> bool {
        !self.stops_snowfall() || system.notification.is_user_away()
    }

    fn paused(count: usize, state: PanelState, poll_fullscreen: bool) -> Self {
        Self {
            active: vec![false; count],
            tracking_active: false,
            poll_fullscreen,
            state,
        }
    }
}

fn is_system_idle(system: SystemState) -> bool {
    system.session_locked
        || !system.session_active
        || system.display.is_off()
        || system.system_sleeping
        || system.notification.is_user_away()
}

fn global_non_fullscreen_state(
    user_paused: bool,
    on_break: bool,
    game_active: bool,
    system: SystemState,
) -> Option<PanelState> {
    if user_paused {
        Some(PanelState::Paused)
    } else if on_break {
        Some(PanelState::Break)
    } else if game_active {
        Some(PanelState::Game)
    } else if system.power.pause_for_thermal() {
        Some(PanelState::Thermal)
    } else if is_system_idle(system) {
        Some(PanelState::Paused)
    } else {
        None
    }
}

fn recovery_pause_decision(
    user_paused: bool,
    on_break: bool,
    game_active: bool,
    all_screens_off: bool,
    system: SystemState,
) -> PauseDecision {
    let state = if all_screens_off {
        PanelState::Off
    } else {
        global_non_fullscreen_state(user_paused, on_break, game_active, system)
            .unwrap_or(PanelState::Starting)
    };
    PauseDecision::paused(0, state, false)
}

/// The displays a full-screen app or a presentation has.
fn full_screen(inputs: &PauseInputs<'_>) -> Vec<bool> {
    let covered = system::covered_monitors(inputs.foreground, inputs.monitors);
    let shell = inputs.system.notification;
    let every = shell.is_presentation()
        || !covered.contains(&true)
            && (shell.is_d3d_fullscreen()
                || shell.is_busy() && !inputs.foreground_verified_non_fullscreen);
    if every {
        vec![true; covered.len()]
    } else {
        covered
    }
}

/// Whether the display at `anchor`, or any if it is on none, is free of full-screen apps. `shown`
/// are the apps' windows, the front one first: with the menu open the taskbar is the foreground.
fn on_desktop(
    inputs: &PauseInputs<'_>,
    shown: &[WindowCandidate],
    anchor: Option<(i32, i32)>,
) -> bool {
    let full = full_screen(inputs);
    let free = |i: usize| {
        let display = inputs.monitors[i];
        // Smaller windows can lie in front of a full-screen app as well as of a maximised one.
        let filled = shown.iter().find_map(|w| {
            let frame = Rect::from(w.frame);
            let center = [frame.x + frame.width / 2.0, frame.y + frame.height / 2.0];
            if is_framed_maximised(w.style) {
                display.contains(center).then_some(false)
            } else {
                system::foreground_covers_monitor(frame, display).then_some(true)
            }
        });
        !full[i] && filled != Some(true)
    };
    let at = anchor.and_then(|(x, y)| {
        let at = [f64::from(x), f64::from(y)];
        inputs.monitors.iter().position(|m| m.contains(at))
    });
    match at {
        Some(display) => free(display),
        None => (0..full.len()).any(free),
    }
}

fn evaluate_pause(inputs: &PauseInputs<'_>) -> PauseDecision {
    let count = inputs.monitors.len();
    if count == 0 {
        return PauseDecision::paused(0, PanelState::Off, false);
    }
    let off: Vec<bool> = (0..count)
        .map(|i| {
            inputs
                .monitor_keys
                .get(i)
                .is_some_and(|key| inputs.screens_off.iter().any(|k| k == key))
        })
        .collect();
    if off.iter().all(|&is_off| is_off) {
        return PauseDecision::paused(count, PanelState::Off, false);
    }
    if let Some(state) = global_non_fullscreen_state(
        inputs.user_paused,
        inputs.on_break,
        inputs.game_active,
        inputs.system,
    ) {
        let poll = state == PanelState::Game
            && !is_system_idle(inputs.system)
            && !inputs.system.power.pause_for_thermal();
        return PauseDecision::paused(count, state, poll);
    }
    let full = full_screen(inputs);
    let poll_fullscreen = full.iter().zip(&off).any(|(&full, &off)| full && !off);
    let active: Vec<bool> = full
        .into_iter()
        .zip(off)
        .map(|(full, off)| !full && !off)
        .collect();
    let any_active = active.iter().any(|&a| a);
    let state = if !any_active {
        PanelState::FullScreen
    } else if inputs.system.power.saving() {
        PanelState::PowerSaver
    } else {
        PanelState::Snowing
    };
    PauseDecision {
        active,
        tracking_active: any_active,
        poll_fullscreen,
        state,
    }
}

/// Where only the user's own pause stops the snow. Anything else needs the screen at once.
fn fading(inputs: &PauseInputs<'_>) -> Vec<bool> {
    let without_it = PauseInputs {
        user_paused: false,
        ..inputs.clone()
    };
    let falls = evaluate_pause(&without_it).active;
    falls
        .iter()
        .map(|&falls| falls && inputs.user_paused)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProcessEntry {
    pid: u32,
    parent_pid: u32,
    exe_name: String,
}

fn classify_foreground_game(
    pid: u32,
    own_pid: u32,
    image_path: impl FnOnce(u32) -> Option<String>,
    snapshot: impl FnOnce() -> Vec<ProcessEntry>,
    mut created_ticks: impl FnMut(u32) -> Option<u64>,
) -> bool {
    if pid == 0 || pid == own_pid {
        return false;
    }
    let path = image_path(pid);
    if let Some(path) = path.as_deref() {
        if effects_core::power::is_game(None, Some(path), None, false) {
            return true;
        }
        // Excluded Steam launchers and helpers cannot become games even if spawned by Steam.
        if !effects_core::power::is_game(None, Some(path), None, true) {
            return false;
        }
    }

    let entries = snapshot();
    let effective_path = path.as_deref().or_else(|| {
        entries
            .iter()
            .find(|entry| entry.pid == pid)
            .map(|entry| entry.exe_name.as_str())
    });
    if let Some(name) = effective_path
        && !effects_core::power::is_game(None, Some(name), None, true)
    {
        return false;
    }

    let mut chain = Vec::with_capacity(5);
    let mut current = pid;
    for _ in 0..4 {
        let Some(entry) = entries.iter().find(|entry| entry.pid == current) else {
            break;
        };
        let parent = entry.parent_pid;
        if parent == 0 || parent == current || chain.contains(&parent) {
            break;
        }
        chain.push(current);
        let Some(parent_entry) = entries.iter().find(|entry| entry.pid == parent) else {
            break;
        };
        if effects_core::power::is_steam_launcher_process(&parent_entry.exe_name) {
            chain.push(parent);
            // Windows does not reparent children when a parent exits; reject reused parent PIDs.
            let valid = chain.windows(2).all(|pair| {
                match (created_ticks(pair[1]), created_ticks(pair[0])) {
                    (Some(parent_t), Some(child_t)) => parent_t <= child_t,
                    _ => true,
                }
            });
            return valid && effects_core::power::is_game(None, effective_path, None, true);
        }
        current = parent;
    }
    false
}

const GAME_CACHE_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GameCacheEntry {
    created_ticks: u64,
    is_game: bool,
    last_used: u64,
}

/// Bounded LRU cache of foreground game classifications keyed by `(pid, process creation time)`
/// so Alt-Tabbing between ordinary apps avoids repeated `CreateToolhelp32Snapshot` scans.
#[derive(Clone, Debug, Default)]
struct GameCache {
    entries: HashMap<u32, GameCacheEntry>,
    clock: u64,
}

impl GameCache {
    fn lookup_or_classify(
        &mut self,
        pid: u32,
        own_pid: u32,
        created_ticks: impl FnOnce(u32) -> Option<u64>,
        classify: impl FnOnce(Option<u64>) -> bool,
    ) -> bool {
        if pid == 0 || pid == own_pid {
            return false;
        }
        let Some(created) = created_ticks(pid) else {
            return classify(None);
        };
        if let Some(entry) = self.entries.get_mut(&pid)
            && entry.created_ticks == created
        {
            self.clock = self.clock.wrapping_add(1);
            entry.last_used = self.clock;
            return entry.is_game;
        }
        let is_game = classify(Some(created));
        if self.entries.len() >= GAME_CACHE_MAX && !self.entries.contains_key(&pid) {
            let victim = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(&key, _)| key);
            if let Some(victim) = victim {
                self.entries.remove(&victim);
            }
        }
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(
            pid,
            GameCacheEntry {
                created_ticks: created,
                is_game,
                last_used: self.clock,
            },
        );
        is_game
    }
}

/// True for a normal framed maximized window (`WS_MAXIMIZE` with both `WS_CAPTION` bits set).
/// Excludes maximized windows on taskbar-less monitors from borderless full-screen detection while
/// still catching captionless F11/borderless full-screen windows.
const fn is_framed_maximised(style: u32) -> bool {
    (style & crate::geometry::WS_MAXIMIZE) != 0 && (style & WS_CAPTION) == WS_CAPTION
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ForegroundReading {
    hwnd_id: u32,
    pid: u32,
    iconic: bool,
    rect: Option<Rect>,
    /// True when a real non-null foreground `HWND` (excluding own PID) was positively inspected as
    /// an excluded shell/desktop window, a hidden/minimized/cloaked/alpha-0 window, a framed
    /// maximized window, or a normal visible window with a readable rect.
    verified_non_fullscreen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ForegroundUpdate {
    window_changed: bool,
    rect_changed: bool,
    ignored_own_process: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct ForegroundTracker {
    last_hwnd_id: u32,
    last_pid: u32,
    last_iconic: bool,
    rect: Option<Rect>,
    verified_non_fullscreen: bool,
    game: bool,
}

impl ForegroundTracker {
    fn update(
        &mut self,
        reading: ForegroundReading,
        own_pid: u32,
        is_game: impl FnOnce(u32) -> bool,
    ) -> ForegroundUpdate {
        if reading.pid != 0 && reading.pid == own_pid {
            return ForegroundUpdate {
                window_changed: false,
                rect_changed: false,
                ignored_own_process: true,
            };
        }
        let window_changed = self.last_hwnd_id != reading.hwnd_id;
        let process_changed = window_changed || self.last_pid != reading.pid;
        let rect_changed = self.rect != reading.rect;
        self.rect = reading.rect;
        self.verified_non_fullscreen = reading.verified_non_fullscreen;
        if reading.hwnd_id == 0 || reading.pid == 0 || reading.iconic {
            self.game = false;
        } else if process_changed || self.last_iconic {
            self.game = is_game(reading.pid);
        }
        self.last_hwnd_id = reading.hwnd_id;
        self.last_pid = reading.pid;
        self.last_iconic = reading.iconic;
        ForegroundUpdate {
            window_changed,
            rect_changed,
            ignored_own_process: false,
        }
    }
}

fn resolve_home_exe(exe_dir: &Path, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let packaged = exe_dir.join("Helpers").join("Home.exe");
    if exists(&packaged) {
        return Some(packaged);
    }
    let dev = exe_dir.join("home-win.exe");
    if exists(&dev) {
        return Some(dev);
    }
    None
}

fn resolve_home_exe_current() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    resolve_home_exe(dir, Path::is_file)
}

#[allow(clippy::too_many_arguments)]
fn build_panel_model(
    settings: &Settings,
    status: Status,
    event: Event,
    event_available: bool,
    can_remove: bool,
    has_home: bool,
    can_undo_remove: bool,
    can_hide_else: bool,
    else_hidden: bool,
    local_minutes: impl FnOnce(u64) -> u64,
) -> Panel {
    let context = Context {
        status,
        event,
        event_available,
        can_remove,
        has_home,
        can_undo_remove,
        can_hide_else,
        else_hidden,
    };
    Panel::new(settings, context, local_minutes)
}

/// What Windows shows of a notice's text, in UTF-16.
const NOTICE_LEN: usize = 255;

/// The title and text for actions that were refused together. One notice after another would only
/// show the last. A line that Windows would cut off is left out.
fn refusal_notice(refusals: &[(Action, &str)]) -> Option<(&'static str, String)> {
    let mut lines: Vec<(&str, &str)> = Vec::new();
    for (action, reason) in refusals {
        let line = action.refusal().map(|title| (title, *reason));
        lines.extend(line.filter(|line| !lines.contains(line)));
    }
    let (title, reason) = *lines.first()?;
    let mut text = reason.to_owned();
    for (other, why) in &lines[1..] {
        let line = if *other == title {
            format!("\n{why}")
        } else {
            format!("\n{other}: {why}")
        };
        if text.encode_utf16().chain(line.encode_utf16()).count() <= NOTICE_LEN {
            text.push_str(&line);
        }
    }
    Some((title, text))
}

fn take_tray_sync(
    synced: &mut Option<(Status, bool, Option<u64>)>,
    status: Status,
    settings: &Settings,
) -> Option<(Status, bool)> {
    let next = (
        status,
        settings.effects_paused(),
        settings.effects_break.map(|b| b.until_ms),
    );
    (*synced != Some(next)).then(|| {
        *synced = Some(next);
        (next.0, next.1)
    })
}

fn resolve_tray_make_screen(
    monitors: &[KeyedMonitor],
    screens_off: &[String],
    overlay_keys: &[String],
    active: &[bool],
    recovering: bool,
    anchor_px: Option<(i32, i32)>,
) -> Result<(String, f64), &'static str> {
    if recovering {
        return Err("Wait for snow to resume on a display, then try again.");
    }
    let is_active_enabled = |key: &str| {
        !screens_off.iter().any(|k| k == key)
            && overlay_keys
                .iter()
                .position(|k| k == key)
                .is_some_and(|i| active.get(i) == Some(&true))
    };
    let primary = objects::snowball_screen_for_monitors(monitors, None, screens_off, anchor_px);
    if let Ok((key, x)) = &primary
        && is_active_enabled(key)
    {
        return Ok((key.clone(), *x));
    }
    if let Some(fallback) = monitors.iter().find(|m| is_active_enabled(&m.key)) {
        let x = match anchor_px {
            Some((cx, cy)) if fallback.monitor.frame.contains_point(cx, cy) => {
                fallback.monitor.pixel_point_to_local(cx, cy)[0]
            }
            _ => fallback.monitor.size_points()[0] / 2.0,
        };
        return Ok((fallback.key.clone(), x));
    }
    match primary {
        Ok(_) => Err("Wait for snow to resume on a display, then try again."),
        Err(err) => Err(err),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LocalTime {
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
}

impl LocalTime {
    fn from_unix_ms_utc(unix_ms: u64) -> Self {
        let secs = unix_ms / 1_000;
        let rem = (secs % 86_400) as u32;
        let (year, month, day) = civil_from_days((secs / 86_400) as i64);
        Self {
            year: year.clamp(0, i64::from(u16::MAX)) as u16,
            month: month as u16,
            day: day as u16,
            hour: (rem / 3_600) as u16,
            minute: ((rem % 3_600) / 60) as u16,
            second: (rem % 60) as u16,
        }
    }

    fn resolve(unix_ms: u64, to_local: impl FnOnce(u64) -> Option<Self>) -> Self {
        to_local(unix_ms).unwrap_or_else(|| Self::from_unix_ms_utc(unix_ms))
    }

    fn minutes_since_epoch(self) -> f64 {
        let days = days_from_civil(
            i64::from(self.year),
            u32::from(self.month),
            u32::from(self.day),
        );
        days as f64 * 1440.0
            + f64::from(self.hour) * 60.0
            + f64::from(self.minute)
            + f64::from(self.second) / 60.0
    }

    const fn minutes_of_day(self) -> u64 {
        (self.hour as u64 % 24) * 60 + (self.minute as u64 % 60)
    }
}

fn unix_ms_to_filetime_ticks(unix_ms: u64) -> Option<(u32, u32)> {
    let ticks = unix_ms
        .checked_mul(10_000)?
        .checked_add(UNIX_EPOCH_FILETIME_TICKS)?;
    i64::try_from(ticks).ok()?;
    Some((ticks as u32, (ticks >> 32) as u32))
}

fn system_time_to_unix_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let month = month.clamp(1, 12);
    let day = day.clamp(1, 31);
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = u64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(month <= 2), month as u32, day as u32)
}

#[derive(Clone, Debug, PartialEq)]
struct MonitorSpec {
    monitor: Monitor,
    key: String,
    overlay_rect: overlay::PixelRect,
    pixel_rect: Rect,
    taskbar: Option<Rect>,
}

fn plan_monitor_specs(
    monitors: &[KeyedMonitor],
    taskbars: &[Taskbar],
    dock_support: bool,
) -> Vec<MonitorSpec> {
    monitors
        .iter()
        .filter_map(|keyed| {
            let m = &keyed.monitor;
            let w = u32::try_from(m.frame.width()).ok()?;
            let h = u32::try_from(m.frame.height()).ok()?;
            let overlay_rect = overlay::PixelRect::new(m.frame.left, m.frame.top, w, h)?;
            let taskbar = dock_support
                .then(|| {
                    let bar = taskbars.iter().find(|t| t.monitor == m.handle);
                    taskbar_surface(m, bar)
                })
                .flatten();
            Some(MonitorSpec {
                monitor: *m,
                key: keyed.key.clone(),
                overlay_rect,
                pixel_rect: m.frame.into(),
                taskbar,
            })
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TaskbarLayout {
    work_area: crate::geometry::PixelRect,
    surface: Option<Rect>,
}

fn effective_taskbars(specs: &[MonitorSpec], overlay_keys: &[String]) -> Vec<TaskbarLayout> {
    overlay_keys
        .iter()
        .map(|key| {
            specs
                .iter()
                .find(|spec| &spec.key == key)
                .map(|spec| TaskbarLayout {
                    work_area: spec.monitor.work_area,
                    surface: spec.taskbar,
                })
                .unwrap_or_default()
        })
        .collect()
}

fn update_resolved_monitors(resolved: &mut [KeyedMonitor], monitors: &[Monitor]) -> bool {
    if resolved.len() != monitors.len()
        || !resolved
            .iter()
            .zip(monitors)
            .all(|(keyed, monitor)| keyed.monitor.handle == monitor.handle)
    {
        return false;
    }
    for (keyed, &monitor) in resolved.iter_mut().zip(monitors) {
        keyed.monitor = monitor;
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LayoutAction {
    Noop,
    UpdateTaskbars,
    RebuildAll,
}

fn plan_layout_change(before: &DisplayLayout, after: &DisplayLayout) -> LayoutAction {
    if before == after {
        return LayoutAction::Noop;
    }
    let same_monitors = before.monitors.len() == after.monitors.len()
        && before.monitors.iter().zip(&after.monitors).all(|(a, b)| {
            a.handle == b.handle
                && a.frame == b.frame
                && a.scale.to_bits() == b.scale.to_bits()
                && a.dpi_confirmed == b.dpi_confirmed
                && a.display == b.display
        });
    if !same_monitors {
        LayoutAction::RebuildAll
    } else if before.monitors == after.monitors
        && before.taskbar_surfaces() == after.taskbar_surfaces()
    {
        LayoutAction::Noop
    } else {
        LayoutAction::UpdateTaskbars
    }
}

/// How long to wait before believing a reading that has the taskbar elsewhere, while it may still be
/// on its way back for `left`.
fn taskbar_wait(action: LayoutAction, left: Duration) -> Option<u32> {
    (action == LayoutAction::UpdateTaskbars && !left.is_zero())
        .then(|| clamp_timer_ms(left.as_millis()))
}

fn clamp_timer_ms(ms: u128) -> u32 {
    ms.clamp(USER_TIMER_MIN as u128, USER_TIMER_MAX as u128) as u32
}

fn plan_break_timer(effects_break: Option<EffectsBreak>, now_unix_ms: u64) -> Option<u32> {
    effects_break.map(|b| clamp_timer_ms(u128::from(b.until_ms.saturating_sub(now_unix_ms))))
}

fn plan_wallpaper_timer(next: Option<NextChange>) -> Option<u32> {
    next.map(|c| clamp_timer_ms(c.after.as_millis()))
}

fn after_wallpaper_sync(next: Option<NextChange>, retry: Option<Duration>) -> Option<u32> {
    plan_wallpaper_timer(next)
        .into_iter()
        .chain(retry.map(|wait| clamp_timer_ms(wait.as_millis())))
        .min()
}

/// From 2 s up to a minute between the tries to open the wallpaper control.
const WALLPAPER_OPENING: RetryBackoff = RetryBackoff::new(2_000_000_000, 60_000_000_000);
const WALLPAPER_OPEN_TRIES: u32 = 8;

/// The wait before the next try. After three minutes only a command or a new Explorer asks.
fn wallpaper_open_delay_ms(opening: &mut RetryBackoff) -> Option<u32> {
    let delay = opening.record_failure(0) / 1_000_000;
    (opening.failures() < WALLPAPER_OPEN_TRIES).then(|| clamp_timer_ms(delay.into()))
}

/// `wanted` while ours is on, or a picture is still to come back.
fn resolve_wallpaper_timer(result: &Result<Option<u32>, String>, wanted: bool) -> Option<u32> {
    match result {
        Ok(due) => *due,
        Err(_) => wanted.then_some(WALLPAPER_RETRY_MS),
    }
}

fn recipe_scene_command(settings: &Settings, code: &str) -> Result<Option<Command>, String> {
    let scene = Recipe::decode(code)?.scene;
    Ok((settings.scene() != scene).then_some(Command::SetWallpaperScene { scene }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BreakCheck {
    changed: bool,
    ended: bool,
    timer_ms: Option<u32>,
}

fn check_break_at(settings: &mut Settings, now: Clock) -> BreakCheck {
    let previous = settings.effects_break;
    if previous.is_some() {
        settings.check_break(now);
    }
    BreakCheck {
        changed: settings.effects_break != previous,
        ended: previous.is_some() && settings.effects_break.is_none(),
        timer_ms: plan_break_timer(settings.effects_break, now.unix_ms),
    }
}

const fn system_transition_rechecks_break(before: SystemState, after: SystemState) -> bool {
    (before.system_sleeping && !after.system_sleeping)
        || (before.session_locked && !after.session_locked)
}

fn persist_wallpaper_before(
    settings: &mut Settings,
    prev: &Previous,
    wallpaper: Option<bool>,
    persist: &mut impl FnMut(&Settings) -> Result<(), String>,
) -> Result<(), String> {
    let mut snapshot = settings.clone();
    if let Some(on) = wallpaper {
        snapshot.wallpaper = on;
    }
    snapshot.wallpaper_before.clone_from(prev);
    persist(&snapshot)?;
    if let Some(on) = wallpaper {
        settings.wallpaper = on;
    }
    settings.wallpaper_before.clone_from(prev);
    Ok(())
}

/// While a monitor's EDID cannot be read, the monitor goes by the serial 0. The picture recorded
/// then follows it to its own key, or nothing would bring it back. Two such twins are told apart by
/// their connections.
fn follow_serials(before: &mut Previous, keys: &DisplayKeys, monitors: &[KeyedMonitor]) -> bool {
    let recorded = before.keys();
    let mut moved = false;
    for (key, _) in &mut before.0 {
        let mut parts = key.splitn(4, '-');
        let (Some(vendor), Some(model), Some("0")) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let model = format!("{vendor}-{model}-");
        let unit = match parts.next().map(|twin| twin.strip_prefix('u')) {
            None => keys.primary(key),
            Some(twin) => match twin.map(|unit| u32::from_str_radix(unit, 16)) {
                Some(Ok(unit)) => Some(unit),
                _ => continue,
            },
        };
        let mut same = monitors.iter().filter(|m| {
            m.key.starts_with(&model) && unit.is_none_or(|unit| m.monitor.display.unit == unit)
        });
        // A twin that has no serial either is another monitor, and so is one with its own picture.
        if let (Some(only), None) = (same.next(), same.next())
            && !only.key.starts_with(key.as_str())
            && !recorded.contains(&only.key)
        {
            key.clone_from(&only.key);
            moved = true;
        }
    }
    moved
}

fn commit_wallpaper(
    settings: &mut Settings,
    next: Settings,
    persist: &mut impl FnMut(&Settings) -> Result<(), String>,
) -> Result<(), String> {
    if next != *settings {
        persist(&next)?;
        *settings = next;
    }
    Ok(())
}

fn sync_wallpaper_with<B: wallpaper::Backend>(
    manager: &mut wallpaper::Manager<B>,
    settings: &mut Settings,
    targets: &[MonitorTarget],
    now: TimeOfDay,
    mode: WallpaperTime,
    mut persist: impl FnMut(&Settings) -> Result<(), String>,
) -> Result<Option<u32>, String> {
    if targets.is_empty() {
        return Ok(None);
    }
    if settings.wallpaper {
        let scene = settings.scene().to_owned();
        let mut previous = settings.wallpaper_before.clone();
        let result =
            manager.apply_for_mode(&scene, targets, now, mode, false, &mut previous, |prev| {
                persist_wallpaper_before(settings, prev, None, &mut persist)
            });
        if result.is_err() {
            manager.retry.get_or_insert(wallpaper::RETRY);
        }
        return result.map(|next| after_wallpaper_sync(next, manager.retry));
    }
    let back = restore_wallpaper_on_quit_with(manager, settings, targets, persist);
    manager.retry = (back.as_ref()).map_or(Some(wallpaper::RETRY), RestoreOutcome::retry);
    back.map(|_| after_wallpaper_sync(None, manager.retry))
}

fn advance_wallpaper_with<B: wallpaper::Backend>(
    manager: &mut wallpaper::Manager<B>,
    settings: &mut Settings,
    targets: &[MonitorTarget],
    now: TimeOfDay,
    mode: WallpaperTime,
    persist: impl FnMut(&Settings) -> Result<(), String>,
) -> Result<Option<u32>, String> {
    // A sync that failed, or never ran, may still need to capture or bring back originals.
    if manager.retry.is_some() {
        return sync_wallpaper_with(manager, settings, targets, now, mode, persist);
    }
    if !settings.wallpaper || targets.is_empty() {
        return Ok(None);
    }
    let next_due = manager.advance_due_for_mode(
        settings.scene(),
        targets,
        now,
        mode,
        &settings.wallpaper_before,
    )?;
    Ok(plan_wallpaper_timer(next_due))
}

/// Why the Windows agent is shutting down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExitKind {
    /// Only Mistle closes (tray Quit, IPC `Command::Quit`, `WM_CLOSE`, an uninstall or update):
    /// restore the user's wallpaper.
    UserQuit,
    /// Windows logoff, shutdown, or reboot (`WM_ENDSESSION`): leave Mistle's wallpaper active so
    /// the next boot does not flash the previous wallpaper, and avoid blocking logoff on COM.
    SessionEnding,
}

impl ExitKind {
    /// Reads `WM_ENDSESSION`'s `lParam`, which Windows also sends to close one app for its installer.
    const fn from_end_session(lparam: isize) -> Self {
        const CLOSE_APP: u32 = 0x1;
        const LOGOFF: u32 = 0x8000_0000;
        match lparam as u32 & (CLOSE_APP | LOGOFF) {
            CLOSE_APP => Self::UserQuit,
            _ => Self::SessionEnding,
        }
    }

    const fn restores_wallpaper(self) -> bool {
        matches!(self, Self::UserQuit)
    }

    /// Combines concurrent exit requests so an OS session ending always wins over an explicit quit.
    const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::SessionEnding, _) | (_, Self::SessionEnding) => Self::SessionEnding,
            (Self::UserQuit, Self::UserQuit) => Self::UserQuit,
        }
    }
}

fn restore_wallpaper_on_quit_with<B: wallpaper::Backend>(
    manager: &mut wallpaper::Manager<B>,
    settings: &mut Settings,
    targets: &[MonitorTarget],
    mut persist: impl FnMut(&Settings) -> Result<(), String>,
) -> Result<RestoreOutcome, String> {
    let mut previous = settings.wallpaper_before.clone();
    let records = previous.clone();
    let returns = settings.wallpaper;
    manager.restore(targets, &mut previous, |left| {
        let mut left = left.clone();
        // An older record alone would make the restored picture look chosen by hand at the next
        // launch, so its own record stays too.
        if returns {
            let keys = left.keys();
            left.0.clone_from(&records.0);
            left.0.retain(|(key, _)| keys.contains(key));
        }
        persist_wallpaper_before(settings, &left, None, &mut persist)
    })
}

fn restore_wallpaper_on_exit_with<B: wallpaper::Backend>(
    exit: ExitKind,
    manager: &mut wallpaper::Manager<B>,
    settings: &mut Settings,
    targets: &[MonitorTarget],
    mut persist: impl FnMut(&Settings) -> Result<(), String>,
) -> Result<(), String> {
    if !exit.restores_wallpaper() {
        return Ok(());
    }
    let outcome = restore_wallpaper_on_quit_with(manager, settings, targets, &mut persist)?;
    // The solid colour waits until the last picture is up, and no later try is left for it.
    if outcome.settling.is_some() {
        manager.backend().settle();
        restore_wallpaper_on_quit_with(manager, settings, targets, persist)?;
    }
    Ok(())
}

const NO_ORIGINAL: &str = "Mistle can’t reopen your current wallpaper. Choose a picture saved on this PC in Windows Settings, then return here.";
const NOT_RESTORED: &str =
    "Mistle can’t bring back your previous wallpaper. Choose a picture in Windows Settings.";

#[allow(clippy::too_many_arguments)]
fn apply_wallpaper_command_with<B: wallpaper::Backend>(
    manager: &mut wallpaper::Manager<B>,
    settings: &mut Settings,
    command: &Command,
    targets: &[MonitorTarget],
    now: TimeOfDay,
    mode: WallpaperTime,
    mut persist: impl FnMut(&Settings) -> Result<(), String>,
) -> Result<Option<u32>, String> {
    let mut next = settings.clone();
    next.apply(command)?;
    if (next.wallpaper || matches!(command, Command::SetWallpaperScene { .. }))
        && !manager
            .library()
            .scenes()
            .iter()
            .any(|id| id == next.scene())
    {
        return Err("The selected scene is missing from this build.".into());
    }
    if matches!(command, Command::SetWallpaperScene { .. }) && !next.wallpaper {
        commit_wallpaper(settings, next, &mut persist)?;
        return Ok(after_wallpaper_sync(None, manager.retry));
    }
    if next.wallpaper {
        // With every picture chosen by hand, a new scene would change nothing on screen.
        if settings.wallpaper
            && !targets.is_empty()
            && (targets.iter()).all(|t| settings.wallpaper_before.get(&t.key).is_some())
            && !manager.active_ownership(targets).contains(&true)
        {
            return Err(DIFFERENT.into());
        }
        if !settings.wallpaper && !manager.can_bring_back(targets)? {
            return Err(NO_ORIGINAL.into());
        }
        let scene = next.scene().to_owned();
        let mut previous = settings.wallpaper_before.clone();
        let next_due = manager.apply_with_commit(
            &scene,
            targets,
            now,
            mode,
            !settings.wallpaper,
            &mut previous,
            |prev, commit| {
                if !commit {
                    return persist_wallpaper_before(settings, prev, None, &mut persist);
                }
                next.wallpaper_before.clone_from(prev);
                commit_wallpaper(settings, next.clone(), &mut persist)
            },
        )?;
        return Ok(after_wallpaper_sync(next_due, manager.retry));
    }
    let mut previous = settings.wallpaper_before.clone();
    let outcome = manager.restore(targets, &mut previous, |prev| {
        persist_wallpaper_before(settings, prev, Some(false), &mut persist)
    })?;
    next.wallpaper_before = previous;
    commit_wallpaper(settings, next, &mut persist)?;
    manager.retry = outcome.retry();
    if !outcome.missing_originals.is_empty() || !outcome.failed_keys.is_empty() {
        return Err(NOT_RESTORED.into());
    }
    Ok(after_wallpaper_sync(None, manager.retry))
}

fn command_persists(command: &Command) -> bool {
    !matches!(
        command,
        Command::Preview { .. }
            | Command::EndPreview
            | Command::PreviewRecipe { .. }
            | Command::CheckForUpdates
            | Command::SetAutomaticChecks { .. }
            | Command::SetLaunchAtLogin { .. }
            | Command::ResetTreePositions
            | Command::Refresh
            | Command::Quit
            | Command::RunSnowplow
            | Command::InviteHesper
            | Command::EndHesperVisit
            | Command::MakeSnowball { .. }
            | Command::StackSnowballs { .. }
            | Command::SeparateSnowman { .. }
            | Command::RemoveSnowballs { .. }
            | Command::KeepMemory
            | Command::ForgetMemory
            | Command::UndoRemoveSnowballs
            | Command::DismissCrashReport { .. }
    )
}

fn copy_wallpaper_fields(dst: &mut Settings, src: &Settings) {
    dst.wallpaper = src.wallpaper;
    dst.wallpaper_scene.clone_from(&src.wallpaper_scene);
    dst.wallpaper_before.clone_from(&src.wallpaper_before);
}

struct ReportSession(Option<Reports>);

impl ReportSession {
    fn unreviewed(&self) -> Option<u64> {
        self.0.as_ref().and_then(Reports::unreviewed)
    }

    fn dismiss(&mut self, report_ms: u64) -> Result<(), String> {
        if let Some(reports) = &mut self.0 {
            reports
                .dismiss(report_ms)
                .map_err(|err| format!("Couldn’t dismiss the report. {err}"))?;
        }
        Ok(())
    }

    fn finish(&mut self) {
        if let Some(reports) = self.0.take()
            && let Err(err) = reports.finish()
        {
            eprintln!("Could not finish crash reporting: {err}");
        }
    }
}

impl Drop for ReportSession {
    fn drop(&mut self) {
        // Early startup errors are clean exits too. Leave the marker on panic.
        if !std::thread::panicking() {
            self.finish();
        }
    }
}

struct Preview {
    client: Client,
    density: Option<usize>,
    wind: PreviewWind,
    recipe: Option<ipc::RecipeTrial>,
}

#[derive(Clone, Copy, PartialEq)]
enum PreviewWind {
    Keep,
    Rest,
    Preset(usize),
}

impl Preview {
    fn presets(client: Client, density: Option<&str>, wind: Option<&str>) -> Self {
        Self {
            client,
            density: density.and_then(|d| DENSITIES.iter().position(|p| p.0 == d)),
            wind: wind
                .and_then(|w| WINDS.iter().position(|p| p.0 == w))
                .map_or(PreviewWind::Keep, PreviewWind::Preset),
            recipe: None,
        }
    }

    fn recipe(client: Client, recipe: Recipe) -> Self {
        let mut preview = Self::presets(client, Some(&recipe.density), Some(&recipe.wind));
        if recipe.wind_resting {
            preview.wind = PreviewWind::Rest;
        }
        preview.recipe = Some(ipc::RecipeTrial {
            code: recipe.code(),
            recipe,
        });
        preview
    }
}

/// Live and saved settings, mirroring `platform-mac/src/control.rs` so command-line overrides
/// never leak into `settings.json`.
struct SettingsStore {
    settings: Settings,
    wallpaper_time: WallpaperTime,
    tree_gifts: TreeGifts,
    preview: Option<Preview>,
    /// The automatic weather since it was turned on.
    automatic: Option<Automatic>,
    path: Option<PathBuf>,
    saved: Result<Settings, String>,
    settings_error: Option<String>,
}

impl SettingsStore {
    fn open(settings: Settings, path: Option<PathBuf>) -> Self {
        let wallpaper_time = path
            .as_deref()
            .map(|p| wallpaper::load_wallpaper_time(&wallpaper::wallpaper_time_path(p)))
            .unwrap_or_default();
        let tree_gifts = path
            .as_deref()
            .map(|p| tree::load_tree_gifts(p.parent().unwrap_or_else(|| Path::new(""))))
            .unwrap_or_default();
        // Never write a fallback over a file recovered while this session was running.
        let saved = path
            .as_deref()
            .map_or_else(
                || {
                    Ok(Settings {
                        dock_support: true,
                        ..Settings::default()
                    })
                },
                |path| Settings::recover_with_dock_default(path, true),
            )
            .map_err(|e| {
                format!(
                    "Couldn't read your settings. Check the file and restart Mistle to save changes. {e}"
                )
            });
        let settings_error = saved.as_ref().err().cloned();
        Self {
            automatic: Automatic::follow(None, settings.automatic_weather, since_start()),
            settings,
            wallpaper_time,
            tree_gifts,
            preview: None,
            path,
            saved,
            settings_error,
        }
    }

    fn wallpaper_time(&self) -> WallpaperTime {
        self.wallpaper_time
    }

    fn set_wallpaper_time(&mut self, mode: WallpaperTime) -> Result<bool, String> {
        if self.wallpaper_time == mode {
            return Ok(false);
        }
        if let Some(path) = &self.path {
            wallpaper::save_wallpaper_time(&wallpaper::wallpaper_time_path(path), mode)?;
        }
        self.wallpaper_time = mode;
        Ok(true)
    }

    fn set_tree_gifts(&mut self, gifts: TreeGifts) -> Result<(), String> {
        if self.tree_gifts == gifts {
            return Ok(());
        }
        if let Some(path) = &self.path {
            let dir = path.parent().unwrap_or_else(|| Path::new(""));
            tree::save_tree_gifts(dir, &gifts)
                .map_err(|e| format!("Couldn't save tree gifts. {e}"))?;
        }
        self.tree_gifts = gifts;
        Ok(())
    }

    fn is_saving(&self) -> bool {
        self.path.is_some()
    }

    fn preview_wind(&self) -> PreviewWind {
        self.preview.as_ref().map_or(PreviewWind::Keep, |p| p.wind)
    }

    fn wind_resting(&self) -> bool {
        self.is_saving()
            && match self.preview_wind() {
                PreviewWind::Keep => self.settings.wind.is_none(),
                PreviewWind::Rest => true,
                PreviewWind::Preset(_) => false,
            }
    }

    fn held_share(&self) -> f32 {
        match self.preview_wind() {
            PreviewWind::Keep => self.settings.held_share().unwrap_or(1.0),
            _ => 1.0,
        }
    }

    fn shown_share(&self) -> f32 {
        if self.wind_resting() {
            f32::from_bits(RESTING_SHARE.load(Relaxed))
        } else {
            self.held_share()
        }
    }

    fn shown_wind(&self) -> usize {
        match self.preview_wind() {
            PreviewWind::Keep => self.settings.wind(),
            PreviewWind::Rest => DEFAULT_WIND,
            PreviewWind::Preset(wind) => wind,
        }
    }

    /// A preview shows its own weather, as choosing it would.
    fn shown_weather(&self) -> Chosen {
        let density = self.preview.as_ref().and_then(|p| p.density);
        Chosen {
            density: density.unwrap_or_else(|| self.settings.density()),
            wind: self.shown_wind(),
            snowfall: density.is_some() || self.settings.snowfall(),
            automatic: self.automatic.filter(|_| self.preview.is_none()),
            preview: self.preview.is_some(),
        }
    }

    fn snow_config(&self, system: SystemState) -> SnowConfig {
        self.snow_config_with_cat(system, crate::scene::cat::available())
    }

    fn snow_config_with_cat(&self, system: SystemState, cat_available: bool) -> SnowConfig {
        let settings = &self.settings;
        let cat_enabled = self.is_saving() && settings.cat_enabled() && cat_available;
        SnowConfig {
            weather: self.shown_weather(),
            wind_resting: self.wind_resting(),
            held_share: self.held_share(),
            fps: settings.fps(),
            clean_windows: settings.keep_windows_clean,
            window_snow: settings.window_snow(),
            flake_mode: settings.flake_mode(),
            flake_size: settings.flake_size(),
            reduce_motion: system.reduce_motion,
            power_scale: system.power.flake_scale(),
            snowplow_auto: self.is_saving() && settings.snowplow_auto.unwrap_or(false),
            cat_enabled,
            cozy_box: cat_enabled && settings.cozy_box(),
            cat_purr: cat_enabled && settings.cat_purr(),
            cat_coat: settings.cat_coat(),
            surprises: self.is_saving() && system.power.allows_surprises(),
            tree_gifts: self.tree_gifts,
        }
    }

    fn save(&mut self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let saved = self.saved.as_mut().map_err(|e| e.clone())?;
        edit(saved);
        let result = saved.save(path).map_err(|e| {
            eprintln!("saving settings to {}: {e}", path.display());
            format!("Couldn't save your settings. Changes may be lost when Mistle quits. {e}")
        });
        self.settings_error = result.as_ref().err().cloned();
        result
    }

    fn flush(&mut self) {
        if self.settings_error.is_some() && self.saved.is_ok() {
            let _ = self.save(|_| {});
        }
    }

    fn end_preview(&mut self, client: Client) -> bool {
        self.preview.take_if(|p| p.client == client).is_some()
    }

    fn apply_command(
        &mut self,
        command: &Command,
        now: Clock,
        from: Option<Client>,
    ) -> Result<(), String> {
        // Keep the companion file readable by older Windows agents.
        if let Command::SetTreeGifts { gifts } = command {
            return self.set_tree_gifts(*gifts);
        }
        let command = match command {
            Command::HoldWind { share: None } => &Command::HoldWind {
                share: Some(self.shown_share()),
            },
            _ => command,
        };
        let resting_trial = self.preview_wind() == PreviewWind::Rest;
        self.settings.apply_shown(command, now, resting_trial)?;
        self.automatic = Automatic::follow(
            self.automatic,
            self.settings.automatic_weather,
            since_start(),
        );
        match command {
            Command::Preview { density, wind } => {
                self.preview = from
                    .map(|client| Preview::presets(client, density.as_deref(), wind.as_deref()));
            }
            Command::PreviewRecipe { code } => {
                let recipe = Recipe::decode(code)?;
                self.preview = from.map(|client| Preview::recipe(client, recipe));
            }
            Command::EndPreview => {
                if let Some(client) = from {
                    self.end_preview(client);
                }
            }
            Command::SetDensity { .. }
            | Command::SetWind { .. }
            | Command::RestWind
            | Command::HoldWind { .. }
            | Command::SetSnowfall { .. }
            | Command::SetAutomaticWeather { .. }
            | Command::ApplyRecipe { .. }
            | Command::ResetEffects => self.preview = None,
            _ => {}
        }
        if command_persists(command) {
            self.save(|saved| {
                let _ = saved.apply_shown(command, now, resting_trial);
            })?;
        }
        Ok(())
    }

    fn check_break(&mut self, now: Clock) -> BreakCheck {
        let check = check_break_at(&mut self.settings, now);
        if check.changed {
            let effects_break = self.settings.effects_break;
            let _ = self.save(|saved| saved.effects_break = effects_break);
        }
        check
    }

    fn remember_displays(
        &mut self,
        previous_displays: &[Display],
        monitors: &[Monitor],
    ) -> ResolvedMonitors {
        let resolved = displays::resolve_monitor_keys(
            &self.settings.display_keys,
            previous_displays,
            monitors,
        );
        if resolved.changed {
            let keys = resolved.display_keys.clone();
            self.settings.display_keys = keys.clone();
            if let Err(err) = self.save(|saved| saved.display_keys = keys) {
                eprintln!("{err}");
            }
        }
        let settings = &mut self.settings;
        if follow_serials(
            &mut settings.wallpaper_before,
            &settings.display_keys,
            &resolved.monitors,
        ) {
            let before = self.settings.wallpaper_before.clone();
            if let Err(err) = self.save(|saved| saved.wallpaper_before = before) {
                eprintln!("{err}");
            }
        }
        resolved
    }

    fn run_wallpaper<T>(
        &mut self,
        f: impl FnOnce(
            &mut Settings,
            &mut dyn FnMut(&Settings) -> Result<(), String>,
        ) -> Result<T, String>,
    ) -> Result<T, String> {
        let path = self.path.as_deref();
        let saved = &mut self.saved;
        let settings_error = &mut self.settings_error;
        let mut persist = |snapshot: &Settings| {
            let path = path.ok_or("Wallpaper settings are unavailable.")?;
            let mut disk = saved.clone()?;
            copy_wallpaper_fields(&mut disk, snapshot);
            disk.save(path)
                .map_err(|e| format!("Couldn't save wallpaper settings. {e}"))?;
            *saved = Ok(disk);
            *settings_error = None;
            Ok(())
        };
        f(&mut self.settings, &mut persist)
    }
}

struct StateInputs<'a> {
    store: &'a SettingsStore,
    status: Status,
    event: Event,
    event_available: bool,
    monitors: &'a [KeyedMonitor],
    friendly_names: &'a [String],
    overlay_keys: &'a [String],
    active: &'a [bool],
    snowballs: &'a [(String, ipc::Snowballs)],
    total_snowballs: Option<ipc::Snowballs>,
    undo_snowballs: &'a BTreeMap<String, ipc::Snowballs>,
    snowman: Option<Vec<f32>>,
    memory: Option<ipc::Memory>,
    memory_error: Option<&'a str>,
    objects_error: Option<&'a str>,
    restored_snowballs: Option<ipc::Snowballs>,
    wallpaper_scenes: &'a [String],
    motion_available: bool,
    login: ProtocolStatus,
    power_saving: bool,
    crash_report_ms: Option<u64>,
}

impl StateInputs<'_> {
    fn paused_reason(&self, key: &str) -> Option<&'static str> {
        match self.status.state {
            PanelState::Paused if self.store.settings.paused => {
                Some("Effects are paused on every display.")
            }
            PanelState::Paused => Some("Paused."),
            PanelState::Break => Some("Paused for a break."),
            PanelState::Game => Some("Paused while a game is active."),
            PanelState::Thermal => Some("Paused while this PC cools down."),
            PanelState::Snowing | PanelState::PowerSaver | PanelState::FullScreen => {
                // A failed overlay leaves a gap in the list of connected displays.
                let index = self.overlay_keys.iter().position(|k| k == key)?;
                (self.active.get(index) == Some(&false))
                    .then_some("Paused while an app is in full screen.")
            }
            _ => None,
        }
    }

    fn build(&self) -> State {
        self.build_with_cat(crate::scene::cat::available())
    }

    fn build_with_cat(&self, cat_available: bool) -> State {
        let s = &self.store.settings;
        let wallpaper_available = !self.wallpaper_scenes.is_empty();
        let settings_error = match (self.store.settings_error.as_deref(), self.memory_error) {
            (Some(settings), Some(memory)) => Some(format!("{settings}\n{memory}")),
            (Some(settings), None) => Some(settings.to_owned()),
            (None, Some(memory)) => Some(memory.to_owned()),
            (None, None) => None,
        };
        let snowballs = self.total_snowballs.unwrap_or_else(|| ipc::Snowballs {
            loose: self.snowballs.iter().map(|(_, counts)| counts.loose).sum(),
            snowmen: self
                .snowballs
                .iter()
                .map(|(_, counts)| counts.snowmen)
                .sum(),
        });
        let undo_snowballs = (!self.undo_snowballs.is_empty()).then(|| ipc::Snowballs {
            loose: self
                .undo_snowballs
                .values()
                .map(|counts| counts.loose)
                .sum(),
            snowmen: self
                .undo_snowballs
                .values()
                .map(|counts| counts.snowmen)
                .sum(),
        });
        State {
            version: ipc::VERSION,
            densities: ipc::names(&DENSITIES),
            winds: ipc::names(&WINDS),
            frame_rates: FRAME_RATES.to_vec(),
            density: DENSITIES[s.density()].0.into(),
            wind: WINDS[s.wind()].0.into(),
            flake_mode: Some(s.flake_mode()),
            flake_size: Some(s.flake_size()),
            snowfall: Some(s.snowfall()),
            automatic_weather: Some(s.automatic_weather),
            fps: s.fps(),
            paused: s.effects_paused(),
            break_max_minutes: Some(MAX_MINUTES),
            break_until_ms: s.effects_break.map(|b| b.until_ms),
            paused_manually: s.effects_break.map(|_| s.paused),
            status: self.status.line(),
            settings_error,
            dock_support: if s.dock_support {
                DockSupport::Exact
            } else {
                DockSupport::Off
            },
            keep_windows_clean: s.keep_windows_clean,
            window_snow: Some(s.window_snow()),
            tree: Some(s.tree()),
            tree_gifts: Some(self.store.tree_gifts),
            tree_size: Some(s.tree_size()),
            object_layer: Some(s.object_layer()),
            snowman_style: Some(s.snowman_style()),
            snowplow_auto: Some(s.snowplow_auto.unwrap_or(false)),
            snowplow_running: Some(self.event == Event::Plow),
            snowplow_available: Some(self.event_available && self.event != Event::Hesper),
            cat_enabled: cat_available.then(|| s.cat_enabled()),
            cozy_box: cat_available.then(|| s.cozy_box()),
            cat_purr: cat_available.then(|| s.cat_purr()),
            cat_coat: cat_available.then(|| s.cat_coat()),
            cat_name: cat_available.then(|| s.cat_name().to_owned()),
            cat_default_name: cat_available.then(|| effects_core::cat::DEFAULT_CAT_NAME.to_owned()),
            cat_name_limit: cat_available.then_some(effects_core::cat::CAT_NAME_LIMIT),
            hesper_auto: Some(s.hesper_auto()),
            hesper_running: Some(self.event == Event::Hesper),
            hesper_available: Some(self.event_available && self.event != Event::Plow),
            screens: self
                .monitors
                .iter()
                .enumerate()
                .map(|(i, monitor)| {
                    let key = &monitor.key;
                    let on = !s.screens_off.contains(key);
                    let counts = self
                        .snowballs
                        .iter()
                        .find(|(k, _)| k == key)
                        .map_or_else(ipc::Snowballs::default, |&(_, counts)| counts);
                    ipc::Screen {
                        key: key.clone(),
                        name: displays::screen_name(self.monitors, self.friendly_names, i),
                        on,
                        paused_reason: on
                            .then(|| self.paused_reason(key))
                            .flatten()
                            .map(str::to_owned),
                        snowballs: Some(counts),
                        undo_snowballs: self.undo_snowballs.get(key).copied(),
                    }
                })
                .collect(),
            previewing: self.store.preview.is_some(),
            recipe: Some(Recipe::of(s).code()),
            recipe_trial: self.store.preview.as_ref().and_then(|p| p.recipe.clone()),
            wallpaper: s.wallpaper,
            wallpaper_available,
            wallpaper_scenes: self.wallpaper_scenes.to_vec(),
            wallpaper_scene: wallpaper_available.then(|| s.scene().to_owned()),
            wallpaper_blocker: None,
            wallpaper_changing: None,
            wallpaper_motion: Some(s.wallpaper_motion()),
            wallpaper_motion_level: Some(s.wallpaper_motion_level()),
            wallpaper_motion_details: Some(s.wallpaper_motion_details()),
            wallpaper_motion_scenes: Some(if self.motion_available {
                ambient::motion_scenes(self.wallpaper_scenes)
            } else {
                Vec::new()
            }),
            launch_at_login: self.login.launch_at_login,
            updates: None,
            launch_at_login_available: self.login.launch_at_login_available,
            launch_at_login_requires_approval: self.login.launch_at_login_requires_approval,
            power_saving: self.power_saving,
            wind_resting: Some(self.store.wind_resting()),
            wind_held: Some(s.held_share().is_some()),
            snowballs: Some(snowballs),
            snowman: self.snowman.clone(),
            memory: self.memory.clone(),
            objects_error: self.objects_error.map(str::to_owned),
            undo_snowballs,
            restored_snowballs: self.restored_snowballs,
            crash_report_ms: self.crash_report_ms,
            wallpaper_restore_keys: Some({
                let mut keys = s.wallpaper_before.keys();
                keys.retain(|key| key != wallpaper::COLOUR);
                keys
            }),
            applied: None,
        }
    }
}

#[derive(Default)]
struct StateUpdates {
    last: Option<(Message, WallpaperTime)>,
    diverged: bool,
}

impl StateUpdates {
    fn matches(&self, state: &State, time: WallpaperTime) -> bool {
        matches!(
            &self.last,
            Some((Message::State(last), last_time))
                if last.as_ref() == state && *last_time == time
        )
    }

    /// If a private reply differs, even a return to the last public state needs a broadcast.
    fn snapshot(&mut self, state: &State, time: WallpaperTime) {
        if self.last.is_none() {
            self.last = Some((Message::State(Box::new(state.clone())), time));
        } else {
            self.diverged |= !self.matches(state, time);
        }
    }

    fn changed(&mut self, state: State, time: WallpaperTime) -> Option<&Message> {
        if !std::mem::take(&mut self.diverged) && self.matches(&state, time) {
            return None;
        }
        Some(&self.last.insert((Message::State(Box::new(state)), time)).0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LoginOutcome {
    seq: u64,
    change: Option<bool>,
    result: Result<Option<Login>, String>,
}

struct LoginSlot {
    inner: Mutex<(bool, Option<LoginOutcome>)>,
}

impl LoginSlot {
    const fn new() -> Self {
        Self {
            inner: Mutex::new((true, None)),
        }
    }

    /// Runs `notify` while holding the lock so `close()` before `DestroyWindow` cannot race a post.
    fn deliver(&self, outcome: LoginOutcome, notify: impl FnOnce()) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !inner.0 || inner.1.as_ref().is_some_and(|prev| prev.seq > outcome.seq) {
            return false;
        }
        inner.1 = Some(outcome);
        notify();
        true
    }

    fn take(&self) -> Option<LoginOutcome> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .take()
    }

    fn close(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.0 = false;
        inner.1 = None;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LoginState {
    client: Option<Client>,
    ipc: ProtocolStatus,
    next_seq: u64,
    applied_seq: u64,
}

impl Default for LoginState {
    fn default() -> Self {
        Self {
            client: None,
            ipc: ProtocolStatus::from_login(None),
            next_seq: 0,
            applied_seq: 0,
        }
    }
}

impl LoginState {
    fn protocol_status(&self) -> ProtocolStatus {
        self.ipc
    }

    fn reserve_change(&mut self, from: Option<Client>) -> Result<(), String> {
        // Ignoring an old reply cannot undo a change Windows has already begun.
        if self.client.is_some() {
            return Err("UI state is busy.".into());
        }
        self.client = from;
        Ok(())
    }

    fn begin(&mut self, saving: bool, change: Option<bool>) -> Option<u64> {
        if !saving || change.is_none() && self.next_seq != self.applied_seq {
            return None;
        }
        self.next_seq = self.next_seq.wrapping_add(1).max(1);
        Some(self.next_seq)
    }

    fn finish(&mut self, outcome: LoginOutcome) -> Result<bool, String> {
        if outcome.seq < self.next_seq || outcome.seq <= self.applied_seq {
            return Ok(false);
        }
        self.applied_seq = outcome.seq;
        match outcome.result {
            Ok(next) => {
                let next_ipc = ProtocolStatus::from_login(next);
                let changed = self.ipc != next_ipc;
                self.ipc = next_ipc;
                Ok(changed)
            }
            Err(err) => {
                let op = if outcome.change.is_some() {
                    "update"
                } else {
                    "query"
                };
                Err(format!("Launch at login {op} failed: {err}"))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConsolePlan {
    attach: bool,
    restore_stdout: bool,
    restore_stderr: bool,
}

const fn plan_console_attach(stdout_valid: bool, stderr_valid: bool) -> ConsolePlan {
    let attach = !(stdout_valid && stderr_valid);
    ConsolePlan {
        attach,
        restore_stdout: attach && stdout_valid,
        restore_stderr: attach && stderr_valid,
    }
}

const fn recovery_delay_ms(attempt: u32) -> u32 {
    match attempt {
        0 => 500,
        1 => 1_000,
        2 => 2_000,
        _ => 5_000,
    }
}

/// True when a `WM_SETTINGCHANGE` broadcast may have changed the desktop wallpaper: either classic
/// `SPI_SETDESKWALLPAPER`, or a modern Windows 11 Settings / Spotlight / Slideshow update carrying
/// `wparam == 0` and `"Control Panel\\Desktop"` (case-insensitive).
fn is_wallpaper_setting_change(wparam: usize, section: Option<&str>) -> bool {
    wparam == SPI_SETDESKWALLPAPER_ACTION
        || (wparam == 0
            && section.is_some_and(|s| s.eq_ignore_ascii_case("Control Panel\\Desktop")))
}

fn pair_wallpaper_ownership(targets: &[MonitorTarget], owned: &[bool]) -> Vec<(String, bool)> {
    targets
        .iter()
        .enumerate()
        .map(|(i, target)| (target.key.clone(), owned.get(i).copied().unwrap_or(false)))
        .collect()
}

fn merge_wallpaper_ownership(
    current: &mut Vec<(String, bool)>,
    monitors: &[KeyedMonitor],
    updates: &[(String, bool)],
) {
    for (key, owned) in updates {
        if let Some(entry) = current.iter_mut().find(|(k, _)| k == key) {
            entry.1 = *owned;
        } else {
            current.push((key.clone(), *owned));
        }
    }
    current.retain(|(key, _)| monitors.iter().any(|m| m.key == *key));
}

fn align_wallpaper_ownership(monitors: &[KeyedMonitor], known: &[(String, bool)]) -> Vec<bool> {
    monitors
        .iter()
        .map(|m| {
            known
                .iter()
                .find(|(k, _)| k == &m.key)
                .is_some_and(|&(_, owned)| owned)
        })
        .collect()
}

/// How long an opaque window must continuously cover a monitor's work area before pausing its
/// wallpaper motion, avoiding teardown/rebuild churn when switching windows.
const MOTION_COVER_PAUSE_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
struct MotionCoverEval {
    paused: Vec<bool>,
    next_deadline: Option<Instant>,
    next_timer_ms: Option<u32>,
}

/// Tracks per-monitor work-area coverage so wallpaper motion pauses only after a monitor stays
/// covered for [`MOTION_COVER_PAUSE_DELAY`] and restarts at once when uncovered.
#[derive(Clone, Debug, Default)]
struct MotionCoverPause {
    covered_since: Vec<(String, Instant)>,
}

impl MotionCoverPause {
    fn reset(&mut self) {
        self.covered_since.clear();
    }

    fn update(
        &mut self,
        monitors: &[KeyedMonitor],
        covered_now: &[bool],
        now: Instant,
    ) -> MotionCoverEval {
        self.covered_since
            .retain(|(key, _)| monitors.iter().any(|m| m.key == *key));

        let mut paused = Vec::with_capacity(monitors.len());
        let mut next_deadline: Option<Instant> = None;

        for (i, keyed) in monitors.iter().enumerate() {
            let covered = covered_now.get(i).copied().unwrap_or(false);
            if !covered {
                self.covered_since.retain(|(k, _)| k != &keyed.key);
                paused.push(false);
                continue;
            }
            let since = match self.covered_since.iter().find(|(k, _)| k == &keyed.key) {
                Some(&(_, since)) => since,
                None => {
                    self.covered_since.push((keyed.key.clone(), now));
                    now
                }
            };
            let elapsed = now.saturating_duration_since(since);
            if elapsed >= MOTION_COVER_PAUSE_DELAY {
                paused.push(true);
            } else {
                paused.push(false);
                let deadline = since + MOTION_COVER_PAUSE_DELAY;
                next_deadline = Some(match next_deadline {
                    Some(existing) if existing <= deadline => existing,
                    _ => deadline,
                });
            }
        }

        let next_timer_ms = next_deadline.map(|deadline| {
            let remaining = deadline.saturating_duration_since(now);
            let ms = remaining.as_millis().min(u128::from(USER_TIMER_MAX)) as u32;
            let rounded_up = if remaining.subsec_nanos() % 1_000_000 != 0 {
                ms.saturating_add(1)
            } else {
                ms
            };
            rounded_up.clamp(USER_TIMER_MIN, USER_TIMER_MAX)
        });

        MotionCoverEval {
            paused,
            next_deadline,
            next_timer_ms,
        }
    }
}

/// Evaluates which monitors currently have an eligible wallpaper-motion target whose work area is
/// covered by one opaque window. When `windows` is `None` (tracker paused or snapshot stale),
/// returns all `false` so wallpaper motion stays on the safe side and keeps rendering.
fn covered_motion_monitors(
    monitors: &[KeyedMonitor],
    overlay_keys: &[String],
    active: &[bool],
    owned_by_mistle: &[(String, bool)],
    windows: Option<&[crate::geometry::PixelWindow]>,
) -> Vec<bool> {
    let Some(windows) = windows else {
        return vec![false; monitors.len()];
    };
    monitors
        .iter()
        .map(|keyed| {
            let overlay_active = overlay_keys
                .iter()
                .position(|k| k == &keyed.key)
                .and_then(|idx| active.get(idx).copied())
                .unwrap_or(false);
            let owned = owned_by_mistle
                .iter()
                .find(|(k, _)| k == &keyed.key)
                .is_some_and(|&(_, owned)| owned);
            overlay_active
                && owned
                && crate::geometry::work_area_covered(keyed.monitor.work_area, windows)
        })
        .collect()
}

struct MotionInputs<'a> {
    store: &'a SettingsStore,
    system: SystemState,
    monitors: &'a [KeyedMonitor],
    overlay_keys: &'a [String],
    active: &'a [bool],
    owned_by_mistle: &'a [bool],
    variant_sizes: &'a [Option<[u32; 2]>],
    covered: &'a [bool],
}

fn build_motion_state(inputs: &MotionInputs<'_>) -> ambient::MotionState {
    let settings = &inputs.store.settings;
    let enabled = settings.wallpaper && settings.wallpaper_motion() && !inputs.system.reduce_motion;
    let targets = inputs
        .monitors
        .iter()
        .enumerate()
        .map(|(i, keyed)| {
            let overlay_active = inputs
                .overlay_keys
                .iter()
                .position(|k| k == &keyed.key)
                .and_then(|idx| inputs.active.get(idx).copied())
                .unwrap_or(false);
            let owned = inputs.owned_by_mistle.get(i).copied().unwrap_or(false);
            let covered = inputs.covered.get(i).copied().unwrap_or(false);
            let variant_size = inputs
                .variant_sizes
                .get(i)
                .copied()
                .flatten()
                .filter(|&[w, h]| w > 0 && h > 0);
            ambient::MonitorMotionTarget {
                key: keyed.key.clone(),
                pixel_rect: keyed.monitor.frame,
                variant_size,
                active: enabled && overlay_active && owned && variant_size.is_some() && !covered,
            }
        })
        .collect();
    ambient::MotionState {
        enabled,
        scene: settings.scene().to_owned(),
        level: settings.wallpaper_motion_level(),
        details: settings.wallpaper_motion_details(),
        weather: inputs.store.shown_weather(),
        power_saving: inputs.system.power.flake_scale() < 1.0,
        reduce_motion: inputs.system.reduce_motion,
        wallpaper_time: inputs.store.wallpaper_time(),
        targets,
    }
}

/// Re-entrant UI-thread notifications recorded while `APP` is borrowed (or while a COM wallpaper
/// call is in flight) and drained as soon as the borrow or call finishes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeferredUiEvents {
    sync_system: bool,
    screens_changed: bool,
    time_changed: bool,
    quit_requested: Option<ExitKind>,
    flush_settings: bool,
    device_lost: bool,
    tracking_update: bool,
    fullscreen_poll: bool,
    login_result: bool,
    ipc: bool,
    rebuild_screens: bool,
    recover_device: bool,
    check_break: bool,
    sync_wallpaper: bool,
    advance_wallpaper: bool,
    wallpaper_check: bool,
    explorer_restarted: bool,
    render_events: bool,
    objects_changed: bool,
    motion_cover_check: bool,
}

impl DeferredUiEvents {
    const fn new() -> Self {
        Self {
            sync_system: false,
            screens_changed: false,
            time_changed: false,
            quit_requested: None,
            flush_settings: false,
            device_lost: false,
            tracking_update: false,
            fullscreen_poll: false,
            login_result: false,
            ipc: false,
            rebuild_screens: false,
            recover_device: false,
            check_break: false,
            sync_wallpaper: false,
            advance_wallpaper: false,
            wallpaper_check: false,
            explorer_restarted: false,
            render_events: false,
            objects_changed: false,
            motion_cover_check: false,
        }
    }

    const fn is_empty(&self) -> bool {
        !self.sync_system
            && !self.screens_changed
            && !self.time_changed
            && self.quit_requested.is_none()
            && !self.flush_settings
            && !self.device_lost
            && !self.tracking_update
            && !self.fullscreen_poll
            && !self.login_result
            && !self.ipc
            && !self.rebuild_screens
            && !self.recover_device
            && !self.check_break
            && !self.sync_wallpaper
            && !self.advance_wallpaper
            && !self.wallpaper_check
            && !self.explorer_restarted
            && !self.render_events
            && !self.objects_changed
            && !self.motion_cover_check
    }

    fn record_quit(&mut self, exit: ExitKind) {
        self.quit_requested = Some(match self.quit_requested {
            Some(existing) => existing.merge(exit),
            None => exit,
        });
    }

    /// Takes events ready to run now; leaves wallpaper work, and a quit that restores the wallpaper,
    /// queued while a COM call is in flight.
    fn take_ready(&mut self, wallpaper_busy: bool) -> Self {
        let mut ready = *self;
        if wallpaper_busy {
            let restores = |exit: &ExitKind| exit.restores_wallpaper();
            ready.sync_wallpaper = false;
            ready.advance_wallpaper = false;
            ready.wallpaper_check = false;
            ready.quit_requested = self.quit_requested.filter(|exit| !restores(exit));
            *self = Self {
                sync_wallpaper: self.sync_wallpaper,
                advance_wallpaper: self.advance_wallpaper,
                wallpaper_check: self.wallpaper_check,
                quit_requested: self.quit_requested.filter(restores),
                ..Self::new()
            };
        } else {
            *self = Self::new();
        }
        ready
    }
}

#[cfg(test)]
mod tests {
    use effects_core::power::{PowerState, Thermal};
    use effects_core::screens::Display;
    use effects_core::weather;

    use super::*;
    use crate::geometry::{PixelRect, TaskbarEdge, scale_from_dpi};
    use crate::system::{DisplayPower, NotificationState};

    #[test]
    fn report_session_dismisses_only_the_shown_report_and_cleans_up_on_return() {
        let dir = std::env::temp_dir().join(format!("mistle-win-reports-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mistle-42.txt"), "test").unwrap();
        let system = effects_core::crash::System {
            version: "test".into(),
            build: "test".into(),
            os: "Windows".into(),
            home: String::new(),
            user: String::new(),
        };
        let start = || {
            ReportSession(Reports::start(Some(dir.clone()), system.clone(), UNIX_EPOCH).unwrap())
        };
        let mut session = start();
        session.dismiss(41).unwrap();
        assert_eq!(session.unreviewed(), Some(42));
        std::fs::create_dir(dir.join("reviewed")).unwrap();
        assert!(session.dismiss(42).unwrap_err().contains("dismiss"));
        assert_eq!(session.unreviewed(), Some(42));
        std::fs::remove_dir(dir.join("reviewed")).unwrap();
        session.dismiss(42).unwrap();
        assert_eq!(session.unreviewed(), None);
        drop(session);
        assert!(!dir.join("running").exists());
        assert_eq!(start().unreviewed(), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ActionOutcome {
        Changed,
        Quit,
        Ignored,
    }

    fn apply_action(settings: &mut Settings, action: Action, now: Clock) -> ActionOutcome {
        if action == Action::Quit {
            return ActionOutcome::Quit;
        }
        let Some(command) = action.command(settings) else {
            return ActionOutcome::Ignored;
        };
        let before = settings.clone();
        match settings.apply_at(&command, now) {
            Ok(()) if *settings != before => ActionOutcome::Changed,
            Ok(()) | Err(_) => ActionOutcome::Ignored,
        }
    }

    fn persist_wallpaper_test(store: &mut SettingsStore, next: &Settings) -> Result<(), String> {
        store.run_wallpaper(|settings, persist| {
            persist(next)?;
            copy_wallpaper_fields(settings, next);
            Ok(())
        })
    }

    fn sample_monitor(handle: u64, frame: PixelRect, work_area: PixelRect, dpi: u32) -> Monitor {
        Monitor {
            handle,
            frame,
            work_area,
            scale: scale_from_dpi(dpi),
            dpi_confirmed: true,
            primary: frame.left == 0 && frame.top == 0,
            display: Display {
                vendor: 0x10ac,
                model: 0x1234,
                serial: 0,
                unit: handle as u32,
                id: handle as u32,
            },
        }
    }

    static EMPTY_UNDO: BTreeMap<String, ipc::Snowballs> = BTreeMap::new();

    fn state_inputs(store: &SettingsStore) -> StateInputs<'_> {
        StateInputs {
            store,
            status: PanelState::Snowing.status(store.settings_error.is_some(), false),
            event: Event::Idle,
            event_available: false,
            monitors: &[],
            friendly_names: &[],
            overlay_keys: &[],
            active: &[],
            snowballs: &[],
            total_snowballs: None,
            undo_snowballs: &EMPTY_UNDO,
            snowman: None,
            memory: None,
            memory_error: None,
            objects_error: None,
            restored_snowballs: None,
            wallpaper_scenes: &[],
            motion_available: true,
            login: LoginState::default().protocol_status(),
            power_saving: false,
            crash_report_ms: None,
        }
    }

    #[test]
    fn previews_restore_weather_and_stay_out_of_saves() {
        let dir = std::env::temp_dir().join(format!("mistle-win-preview-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut saved = Settings::default();
        saved.set_density(1);
        saved.save(&path).unwrap();
        let mut store = SettingsStore::open(saved.clone(), Some(path.clone()));
        let system = SystemState::default();
        let initial = store.snow_config(system);
        let now = Clock::new(UNIX_EPOCH, None);
        let preview = Command::Preview {
            density: Some("Heavy".into()),
            wind: Some("Calm".into()),
        };
        store.apply_command(&preview, now, Some(1)).unwrap();
        let shown = store.snow_config(system);
        assert_eq!((shown.weather.density, shown.weather.wind), (3, 0));
        assert!(!shown.wind_resting);
        let state = state_inputs(&store).build();
        assert!(state.previewing && state.recipe_trial.is_none());
        assert_eq!(state.density, "Light");
        assert_eq!(state.wind, "Breeze");
        assert_eq!(state.wind_resting, Some(false));
        assert_eq!(store.settings, saved);
        assert_eq!(store.saved.as_ref().unwrap(), &saved);
        assert_eq!(Settings::try_load(&path).unwrap(), saved);

        store
            .apply_command(&Command::SetFps { fps: 60 }, now, Some(2))
            .unwrap();
        saved.set_fps(60);
        assert_eq!(store.snow_config(system), SnowConfig { fps: 60, ..shown });
        assert_eq!(Settings::try_load(&path).unwrap(), saved);
        store
            .apply_command(&Command::EndPreview, now, Some(1))
            .unwrap();
        assert_eq!(store.snow_config(system), SnowConfig { fps: 60, ..initial });
        assert!(!state_inputs(&store).build().previewing);

        // Re-selecting the saved density must still dismiss a recipe trial.
        let mut recipe = Recipe::of(&saved);
        recipe.density = "Very heavy".into();
        let trial = Command::PreviewRecipe {
            code: recipe.code(),
        };
        store.apply_command(&trial, now, Some(1)).unwrap();
        assert_eq!(store.snow_config(system).weather.density, 4);
        assert_eq!(Settings::try_load(&path).unwrap(), saved);
        store
            .apply_command(
                &Command::SetDensity {
                    name: "Light".into(),
                },
                now,
                Some(2),
            )
            .unwrap();
        assert_eq!(store.snow_config(system), SnowConfig { fps: 60, ..initial });
        let state = state_inputs(&store).build();
        assert!(!state.previewing && state.recipe_trial.is_none());
        assert_eq!(Settings::try_load(&path).unwrap(), saved);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_current_owner_ends_a_preview_by_command_or_disconnect() {
        let mut store = SettingsStore::open(Settings::default(), None);
        store.settings.set_wind(2);
        store.settings.wind_share = Some(0.4);
        let now = Clock::new(UNIX_EPOCH, None);
        let system = SystemState::default();
        let initial = store.snow_config(system);
        let preview = Command::Preview {
            density: Some("Heavy".into()),
            wind: None,
        };
        store.apply_command(&preview, now, Some(1)).unwrap();
        assert_eq!(
            store.snow_config(system),
            SnowConfig {
                weather: Chosen {
                    density: 3,
                    preview: true,
                    ..initial.weather
                },
                ..initial
            }
        );

        let mut recipe = Recipe::of(&Settings::default());
        recipe.density = "Very heavy".into();
        recipe.flake_mode = FlakeMode::Rich;
        let code = recipe.code();
        let trial = Command::PreviewRecipe {
            code: code.to_lowercase(),
        };
        store.apply_command(&trial, now, Some(2)).unwrap();
        assert!(!store.snow_config(system).wind_resting);
        store.path = Some("settings.json".into());
        store
            .apply_command(&Command::EndPreview, now, Some(1))
            .unwrap();
        assert!(!store.end_preview(1));
        let shown = store.snow_config(system);
        assert_eq!(
            (shown.weather.density, shown.weather.wind),
            (4, DEFAULT_WIND)
        );
        assert!(shown.wind_resting);
        assert_eq!(shown.held_share, 1.0);
        assert_eq!(shown.flake_mode, initial.flake_mode);
        let state = state_inputs(&store).build();
        assert!(state.previewing);
        assert_eq!(state.wind_resting, Some(true));
        assert_eq!(state.wind_held, Some(true));
        assert_eq!(state.recipe, Some(Recipe::of(&store.settings).code()));
        assert_eq!(state.recipe_trial, Some(ipc::RecipeTrial { code, recipe }));

        assert!(store.end_preview(2));
        assert_eq!(
            store.snow_config(system),
            SnowConfig {
                surprises: true,
                cat_enabled: crate::scene::cat::available(),
                ..initial
            }
        );
        let state = state_inputs(&store).build();
        assert!(!state.previewing && state.recipe_trial.is_none());
        assert_eq!(state.wind_resting, Some(false));
    }

    #[test]
    fn keeping_a_resting_recipe_holds_the_breeze_on_screen() {
        let mut store = SettingsStore::open(Settings::default(), None);
        store.path = Some("settings.json".into());
        store.settings.set_wind(3);
        let now = Clock::new(UNIX_EPOCH, None);
        let trial = Command::PreviewRecipe {
            code: Recipe::of(&Settings::default()).code(),
        };
        store.apply_command(&trial, now, Some(1)).unwrap();
        assert!(store.wind_resting());
        let shown = store.shown_wind();
        store.path = None;
        let hold = Command::HoldWind { share: Some(0.4) };
        store.apply_command(&hold, now, Some(1)).unwrap();
        assert_eq!(store.settings.wind(), shown);
        assert_eq!(store.settings.held_share(), Some(0.4));
    }

    #[test]
    fn only_valid_weather_choices_cancel_a_preview() {
        let now = Clock::new(UNIX_EPOCH, None);
        let mut store = SettingsStore::open(Settings::default(), None);
        let preview = Command::Preview {
            density: None,
            wind: Some("Blizzard".into()),
        };
        store.apply_command(&preview, now, None).unwrap();
        assert!(store.preview.is_none());
        store.settings.set_wind(2);
        store.settings.wind_share = Some(0.4);
        store.apply_command(&preview, now, Some(1)).unwrap();
        for invalid in [
            Command::PreviewRecipe {
                code: "invalid".into(),
            },
            Command::SetWind {
                name: "invalid".into(),
            },
        ] {
            assert!(store.apply_command(&invalid, now, Some(2)).is_err());
            assert_eq!(store.snow_config(SystemState::default()).weather.wind, 3);
        }
        store
            .apply_command(&Command::HoldWind { share: None }, now, None)
            .unwrap();
        assert!(store.preview.is_none());
        assert_eq!(store.settings.wind(), 2);
        assert_eq!(store.settings.held_share(), Some(1.0));

        let code = Recipe::of(&store.settings).code();
        for choice in [
            Command::SetDensity {
                name: "Light".into(),
            },
            Command::SetWind {
                name: "Windy".into(),
            },
            Command::RestWind,
            Command::ResetEffects,
            Command::ApplyRecipe { code },
        ] {
            store.apply_command(&preview, now, Some(1)).unwrap();
            store.apply_command(&choice, now, None).unwrap();
            assert!(store.preview.is_none(), "{choice:?}");
        }
    }

    #[test]
    fn home_state_reports_live_choices_break_login_errors_and_restore_keys() {
        let mut store = SettingsStore::open(Settings::default(), None);
        store.path = Some("settings.json".into());
        store.settings_error = Some("Save failed".into());
        let s = &mut store.settings;
        s.set_density(3);
        s.set_fps(20);
        s.dock_support = true;
        s.keep_windows_clean = true;
        s.window_snow = Some(65);
        s.effects_break = Some(EffectsBreak::start(10, Clock::new(UNIX_EPOCH, None)).unwrap());
        s.wallpaper = true;
        s.wallpaper_scene = Some("pine-valley".into());
        s.wallpaper_before.remember("screen", "private.jpg", false);
        s.wallpaper_before.push(wallpaper::COLOUR, "");
        let state = StateInputs {
            status: PanelState::Break.status(true, false),
            wallpaper_scenes: &["pine-valley".into()],
            login: ProtocolStatus::from_login(Some(Login {
                enabled: false,
                requires_approval: true,
            })),
            power_saving: true,
            crash_report_ms: Some(42),
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(state.version, ipc::VERSION);
        assert_eq!(state.densities, ipc::names(&DENSITIES));
        assert_eq!(state.winds, ipc::names(&WINDS));
        assert_eq!(state.frame_rates, FRAME_RATES);
        assert_eq!(state.density, DENSITIES[3].0);
        assert_eq!(state.fps, 20);
        assert_eq!(state.wind_resting, Some(true));
        assert_eq!(state.wind_held, Some(false));
        assert!(state.paused && state.power_saving && state.keep_windows_clean);
        assert_eq!(state.dock_support, DockSupport::Exact);
        assert_eq!(state.window_snow, Some(65));
        assert_eq!(state.break_max_minutes, Some(MAX_MINUTES));
        assert_eq!(state.break_until_ms, Some(600_000));
        assert_eq!(state.paused_manually, Some(false));
        assert_eq!(state.status, "Paused for a break. Settings not saved");
        assert_eq!(state.settings_error.as_deref(), Some("Save failed"));
        assert!(!state.launch_at_login && state.launch_at_login_available);
        assert_eq!(state.launch_at_login_requires_approval, Some(true));
        assert_eq!(state.crash_report_ms, Some(42));
        assert!(state.wallpaper && state.wallpaper_available);
        assert_eq!(state.wallpaper_scenes, ["pine-valley"]);
        assert_eq!(state.wallpaper_scene.as_deref(), Some("pine-valley"));
        assert_eq!(state.wallpaper_restore_keys, Some(vec!["screen".into()]));
        assert_eq!(state.recipe, Some(Recipe::of(&store.settings).code()));
        assert!(
            !Message::State(Box::new(state))
                .line()
                .contains("private.jpg")
        );
    }

    #[test]
    fn home_state_matches_pause_reasons_by_display_key_and_skips_disabled_screens() {
        let mut store = SettingsStore::open(Settings::default(), None);
        store.settings.screens_off.push("off".into());
        let frame = PixelRect::new(0, 0, 1920, 1080);
        let monitors = ["missing", "covered", "off", "active"].map(|key| KeyedMonitor {
            monitor: sample_monitor(1, frame, frame, 96),
            key: key.into(),
        });
        let mut inputs = StateInputs {
            monitors: &monitors,
            friendly_names: &["TV".into(), "".into(), "Studio".into(), "Studio".into()],
            overlay_keys: &["covered".into(), "off".into(), "active".into()],
            active: &[false, false, true],
            ..state_inputs(&store)
        };
        let screens = inputs.build().screens;
        assert_eq!(screens.len(), 4);
        assert_eq!(screens[0].name, "TV");
        assert_eq!(screens[0].paused_reason, None);
        assert_eq!(screens[1].key, "covered");
        assert_eq!(screens[1].name, "Display 2");
        assert_eq!(
            screens[1].paused_reason.as_deref(),
            Some("Paused while an app is in full screen.")
        );
        assert!(!screens[2].on);
        assert_eq!(screens[2].name, "Studio (2)");
        assert_eq!(screens[2].paused_reason, None);
        assert!(screens[3].on);
        assert_eq!(screens[3].name, "Studio");
        assert_eq!(screens[3].paused_reason, None);
        inputs.status = PanelState::Game.status(false, false);
        let screens = inputs.build().screens;
        assert_eq!(screens[2].paused_reason, None);
        assert_eq!(
            screens[3].paused_reason.as_deref(),
            Some("Paused while a game is active.")
        );
    }

    #[test]
    fn home_updates_skip_unchanged_snapshots_and_publish_reversions() {
        let store = SettingsStore::open(Settings::default(), None);
        let initial = state_inputs(&store).build();
        assert!(!initial.launch_at_login_available);
        assert_eq!(initial.launch_at_login_requires_approval, None);
        assert!(!initial.wallpaper_available);
        assert_eq!(initial.wallpaper_scene, None);
        assert_eq!(initial.applied, None);
        let mut updates = StateUpdates::default();
        updates.snapshot(&initial, WallpaperTime::Auto);
        assert_eq!(updates.changed(initial.clone(), WallpaperTime::Auto), None);
        let mut next = initial.clone();
        next.launch_at_login = true;
        next.launch_at_login_available = true;
        next.launch_at_login_requires_approval = Some(false);
        // A second Home refreshes after the change, before the first is told.
        updates.snapshot(&next, WallpaperTime::Auto);
        assert_eq!(
            updates.changed(next.clone(), WallpaperTime::Auto),
            Some(&Message::State(Box::new(next.clone())))
        );
        assert_eq!(updates.changed(next, WallpaperTime::Auto), None);
        assert!(
            updates
                .changed(initial.clone(), WallpaperTime::Auto)
                .is_some()
        );
        assert_eq!(updates.changed(initial.clone(), WallpaperTime::Auto), None);

        // Home alone sees a third ball before the two frames' notices arrive.
        let mut private = initial.clone();
        private.snowman = Some(vec![24., 18., 12.]);
        updates.snapshot(&private, WallpaperTime::Auto);
        updates.snapshot(&initial, WallpaperTime::Auto);
        assert!(
            updates
                .changed(initial.clone(), WallpaperTime::Auto)
                .is_some()
        );
        assert_eq!(updates.changed(initial, WallpaperTime::Auto), None);
    }

    #[test]
    fn corner_radii_match_windows_10_and_windows_11_builds() {
        for build in [0, 19_045, 21_999] {
            assert_eq!(window_corner_radius(build), 0.0, "build={build}");
        }
        for build in [WIN11_BUILD, 26_100] {
            assert_eq!(window_corner_radius(build), 8.0, "build={build}");
        }
    }

    #[test]
    fn the_shell_is_left_alone_only_while_its_answer_changes_nothing() {
        use NotificationState::*;
        let monitors = [Rect::new(0.0, 0.0, 1920.0, 1080.0)];
        let awake = SystemState::default();
        let asleep = SystemState {
            system_sleeping: true,
            ..awake
        };
        let mut left_alone = 0;
        for (user_paused, on_break, game_active, system) in [
            (false, false, false, awake),
            (true, false, false, awake),
            (false, true, false, awake),
            (false, false, true, awake),
            (false, false, false, asleep),
        ] {
            let decide = |notification| {
                let system = SystemState {
                    notification,
                    ..system
                };
                let decision = evaluate_pause(&PauseInputs {
                    user_paused,
                    on_break,
                    game_active,
                    system,
                    foreground: None,
                    foreground_verified_non_fullscreen: false,
                    monitors: &monitors,
                    monitor_keys: &[],
                    screens_off: &[],
                });
                (decision.hangs_on_shell(system), decision.active)
            };
            let answers = [AcceptsNotifications, NotPresent, Busy, RunningD3dFullScreen];
            for before in answers {
                let (asks, active) = decide(before);
                left_alone += usize::from(!asks);
                assert!(asks || answers.iter().all(|&after| decide(after).1 == active));
            }
        }
        assert_eq!(left_alone, 4 * 3);
    }

    #[test]
    fn only_the_pause_the_user_asked_for_lets_the_snow_fade() {
        let monitors = [0.0, 1920.0].map(|x| Rect::new(x, 0.0, 1920.0, 1080.0));
        let awake = SystemState::default();
        let locked = SystemState {
            session_locked: true,
            ..awake
        };
        for (user_paused, on_break, game_active, system, foreground, fades) in [
            (true, false, false, awake, None, [true, true]),
            (true, false, false, locked, None, [false, false]),
            (false, false, false, locked, None, [false, false]),
            (false, true, false, awake, None, [false, false]),
            (false, false, true, awake, None, [false, false]),
            (
                false,
                false,
                false,
                awake,
                Some(monitors[0]),
                [false, false],
            ),
            // Another reason beside the pause.
            (true, true, false, awake, None, [false, false]),
            (true, false, true, awake, None, [false, false]),
            (true, false, false, awake, Some(monitors[0]), [false, true]),
        ] {
            let inputs = PauseInputs {
                user_paused,
                on_break,
                game_active,
                system,
                foreground,
                foreground_verified_non_fullscreen: true,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            };
            assert!(!evaluate_pause(&inputs).active[0]);
            assert_eq!(fading(&inputs), fades, "{inputs:?}");
        }
    }

    #[test]
    fn actions_refused_together_are_all_explained() {
        let wait = "Wait for snow to resume.";
        assert_eq!(refusal_notice(&[]), None);
        assert_eq!(refusal_notice(&[(Action::Pause, wait)]), None);
        let make = (Action::Make, "Try again on a connected display.");
        let (title, text) = refusal_notice(&[make]).unwrap();
        assert_eq!(
            (Some(title), text.as_str()),
            (Action::Make.refusal(), make.1)
        );
        let all = refusal_notice(&[make, make, (Action::Invite, wait)]).unwrap();
        assert_eq!(all.0, title);
        assert_eq!(
            all.1,
            "Try again on a connected display.\nCan’t Invite Hesper: Wait for snow to resume."
        );

        let paused = "Wait for snow to resume on a display, then try again.";
        let here = "Wait for snow to resume on this display, then try again.";
        let room = "Make some space along the bottom of the screen and try again.";
        let mut batch = vec![(Action::Make, here), make];
        batch.extend([(Action::Invite, room), (Action::Plow, paused)]);
        let (_, text) = refusal_notice(&batch).unwrap();
        let lines = [
            here.to_owned(),
            make.1.to_owned(),
            format!("Can’t Invite Hesper: {room}"),
            format!("Can’t Run the Snowplow: {paused}"),
        ];
        assert_eq!(text.split('\n').collect::<Vec<_>>(), lines);
        assert!(text.encode_utf16().count() <= NOTICE_LEN);
        // What no longer fits is not cut off in the middle.
        batch.push((Action::Invite, paused));
        assert_eq!(refusal_notice(&batch).unwrap().1, text);
    }

    #[test]
    fn everything_else_can_be_hidden_from_a_display_without_a_full_screen_app() {
        use NotificationState::{AcceptsNotifications, Busy, PresentationMode};
        let monitors = [
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
            Rect::new(1920.0, 0.0, 2560.0, 1440.0),
        ];
        let (left, right) = (Some((900, 1070)), Some((2000, 1430)));
        let window = Rect::new(100.0, 100.0, 800.0, 600.0);
        for (notification, foreground, verified, free) in [
            (AcceptsNotifications, window, true, [true, true, true]),
            // A stale answer of the shell alone counts only while the front window is unknown.
            (Busy, window, true, [true, true, true]),
            (Busy, window, false, [false, false, false]),
            (Busy, monitors[0], false, [false, true, true]),
            (PresentationMode, window, true, [false, false, false]),
        ] {
            let inputs = PauseInputs {
                user_paused: true,
                on_break: false,
                game_active: false,
                system: SystemState {
                    notification,
                    ..SystemState::default()
                },
                foreground: Some(foreground),
                foreground_verified_non_fullscreen: verified,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            };
            let found = [left, right, None].map(|anchor| on_desktop(&inputs, &[], anchor));
            assert_eq!(found, free, "{notification:?} {foreground:?}");
        }
        // The taskbar is the foreground, and the windows behind it tell.
        let inputs = PauseInputs {
            user_paused: true,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        };
        let shown = |frame: [i32; 4], style| WindowCandidate {
            id: 1,
            pid: 7,
            frame: PixelRect::from_xywh(frame[0], frame[1], frame[2], frame[3]),
            work_area: Default::default(),
            dwm_confirmed: true,
            visible: true,
            iconic: false,
            cloaked: false,
            style,
            ex_style: 0,
            has_owner: false,
            layered_alpha: None,
            class_name: "App".into(),
        };
        let film = shown([0, 0, 1920, 1080], 0);
        let small = shown([100, 100, 800, 600], WS_CAPTION);
        let maximised = shown(
            [0, 0, 1920, 1032],
            WS_CAPTION | crate::geometry::WS_MAXIMIZE,
        );
        for (windows, free) in [
            (vec![film.clone()], [false, true, true]),
            (vec![small.clone(), film.clone()], [false, true, true]),
            (vec![small, maximised, film], [true, true, true]),
        ] {
            let found = [left, right, None].map(|anchor| on_desktop(&inputs, &windows, anchor));
            assert_eq!(found, free, "{windows:?}");
        }
    }

    #[test]
    fn pause_rules_stop_all_monitors_on_global_signals_and_pause_tracking() {
        let monitors = [
            Rect::new(0.0, 0.0, 1920.0, 1080.0),
            Rect::new(1920.0, 0.0, 2560.0, 1440.0),
        ];

        // Normal active desktop renders every monitor and keeps tracking live.
        let normal = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: Some(Rect::new(100.0, 100.0, 800.0, 600.0)),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(
            normal,
            PauseDecision {
                active: vec![true, true],
                tracking_active: true,
                poll_fullscreen: false,
                state: PanelState::Snowing,
            }
        );

        // Dimmed display still renders; only DisplayPower::Off pauses.
        let dimmed = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState {
                display: DisplayPower::Dimmed,
                ..SystemState::default()
            },
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(dimmed.active, vec![true, true]);
        assert!(dimmed.tracking_active);
        assert_eq!(dimmed.state, PanelState::Snowing);

        let global_cases = [
            (true, false, SystemState::default(), PanelState::Paused),
            (false, true, SystemState::default(), PanelState::Break),
            (true, true, SystemState::default(), PanelState::Paused),
            (
                false,
                false,
                SystemState {
                    power: PowerState {
                        thermal: Thermal::Critical,
                        ..PowerState::default()
                    },
                    ..SystemState::default()
                },
                PanelState::Thermal,
            ),
            (
                false,
                false,
                SystemState {
                    session_locked: true,
                    ..SystemState::default()
                },
                PanelState::Paused,
            ),
            (
                false,
                false,
                SystemState {
                    session_active: false,
                    ..SystemState::default()
                },
                PanelState::Paused,
            ),
            (
                false,
                false,
                SystemState {
                    display: DisplayPower::Off,
                    ..SystemState::default()
                },
                PanelState::Paused,
            ),
            (
                false,
                false,
                SystemState {
                    system_sleeping: true,
                    ..SystemState::default()
                },
                PanelState::Paused,
            ),
            (
                false,
                false,
                SystemState {
                    notification: NotificationState::NotPresent,
                    ..SystemState::default()
                },
                PanelState::Paused,
            ),
        ];

        for (user_paused, on_break, system, state) in global_cases {
            let decision = evaluate_pause(&PauseInputs {
                user_paused,
                on_break,
                game_active: false,
                system,
                foreground: None,
                foreground_verified_non_fullscreen: false,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            });
            assert!(decision.stops_snowfall());
            assert_eq!(
                decision,
                PauseDecision {
                    active: vec![false, false],
                    tracking_active: false,
                    poll_fullscreen: false,
                    state,
                },
                "user_paused={user_paused} on_break={on_break} system={system:?}"
            );
        }

        // Empty monitor list disables tracking and polling cleanly.
        assert_eq!(
            evaluate_pause(&PauseInputs {
                user_paused: false,
                on_break: false,
                game_active: true,
                system: SystemState::default(),
                foreground: None,
                foreground_verified_non_fullscreen: false,
                monitors: &[],
                monitor_keys: &[],
                screens_off: &[],
            }),
            PauseDecision {
                active: vec![],
                tracking_active: false,
                poll_fullscreen: false,
                state: PanelState::Off,
            }
        );
    }

    #[test]
    fn pause_rules_combine_covered_monitors_with_notification_state() {
        let primary = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let secondary = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let monitors = [primary, secondary];

        // Borderless full-screen on secondary pauses only secondary, even when QUNS reports Busy or
        // RunningD3dFullScreen; tracking stays active for the uncovered primary monitor, and
        // fullscreen polling runs whenever any enabled monitor is fullscreen-paused.
        for notification in [
            NotificationState::AcceptsNotifications,
            NotificationState::App,
            NotificationState::Busy,
            NotificationState::RunningD3dFullScreen,
        ] {
            let decision = evaluate_pause(&PauseInputs {
                user_paused: false,
                on_break: false,
                game_active: false,
                system: SystemState {
                    notification,
                    ..SystemState::default()
                },
                foreground: Some(secondary),
                foreground_verified_non_fullscreen: true,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            });
            assert!(!decision.stops_snowfall());
            assert_eq!(
                decision,
                PauseDecision {
                    active: vec![true, false],
                    tracking_active: true,
                    poll_fullscreen: true,
                    state: PanelState::Snowing,
                },
                "{notification:?}"
            );
        }

        // Maximised window stops above the taskbar and does not pause its monitor.
        let maximised = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: Some(Rect::new(0.0, 0.0, 1920.0, 1032.0)),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(maximised.active, vec![true, true]);
        assert!(!maximised.poll_fullscreen);
        assert_eq!(maximised.state, PanelState::Snowing);

        // Single covered monitor pauses tracking and turns on fullscreen polling.
        let single_covered = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState {
                notification: NotificationState::App,
                ..SystemState::default()
            },
            foreground: Some(primary),
            foreground_verified_non_fullscreen: true,
            monitors: &[primary],
            monitor_keys: &[],
            screens_off: &[],
        });
        assert!(!single_covered.stops_snowfall());
        assert_eq!(
            single_covered,
            PauseDecision {
                active: vec![false],
                tracking_active: false,
                poll_fullscreen: true,
                state: PanelState::FullScreen,
            }
        );

        // QUNS RunningD3dFullScreen / Busy / PresentationMode with an unverified or null
        // foreground pauses all monitors safely.
        for notification in [
            NotificationState::Busy,
            NotificationState::RunningD3dFullScreen,
            NotificationState::PresentationMode,
        ] {
            let decision = evaluate_pause(&PauseInputs {
                user_paused: false,
                on_break: false,
                game_active: false,
                system: SystemState {
                    notification,
                    ..SystemState::default()
                },
                foreground: None,
                foreground_verified_non_fullscreen: false,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            });
            assert_eq!(
                decision,
                PauseDecision {
                    active: vec![false, false],
                    tracking_active: false,
                    poll_fullscreen: true,
                    state: PanelState::FullScreen,
                },
                "{notification:?}"
            );
        }

        // Coarse QUNS_BUSY must NOT pause monitors when the foreground window was positively
        // verified as non-fullscreen (Desktop, Start Menu, framed maximized app, or non-covering
        // normal window).
        for foreground in [None, Some(Rect::new(100.0, 100.0, 800.0, 600.0))] {
            let busy_verified = evaluate_pause(&PauseInputs {
                user_paused: false,
                on_break: false,
                game_active: false,
                system: SystemState {
                    notification: NotificationState::Busy,
                    ..SystemState::default()
                },
                foreground,
                foreground_verified_non_fullscreen: true,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            });
            assert_eq!(
                busy_verified,
                PauseDecision {
                    active: vec![true, true],
                    tracking_active: true,
                    poll_fullscreen: false,
                    state: PanelState::Snowing,
                },
                "QUNS_BUSY with verified non-fullscreen foreground={foreground:?}"
            );
        }

        // Authoritative QUNS_RUNNING_D3D_FULL_SCREEN still pauses all monitors when no monitor
        // rect is covered, even if a foreground window was positively inspected.
        for foreground in [None, Some(Rect::new(100.0, 100.0, 800.0, 600.0))] {
            let d3d_fs = evaluate_pause(&PauseInputs {
                user_paused: false,
                on_break: false,
                game_active: false,
                system: SystemState {
                    notification: NotificationState::RunningD3dFullScreen,
                    ..SystemState::default()
                },
                foreground,
                foreground_verified_non_fullscreen: true,
                monitors: &monitors,
                monitor_keys: &[],
                screens_off: &[],
            });
            assert_eq!(
                d3d_fs,
                PauseDecision {
                    active: vec![false, false],
                    tracking_active: false,
                    poll_fullscreen: true,
                    state: PanelState::FullScreen,
                },
                "QUNS_RUNNING_D3D_FULL_SCREEN with foreground={foreground:?}"
            );
        }

        // PresentationMode pauses all monitors even when foreground covers only one monitor.
        let presentation = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState {
                notification: NotificationState::PresentationMode,
                ..SystemState::default()
            },
            foreground: Some(secondary),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(presentation.active, vec![false, false]);
        assert!(!presentation.tracking_active);
        assert!(presentation.poll_fullscreen);
        assert_eq!(presentation.state, PanelState::FullScreen);
    }

    #[test]
    fn tray_status_and_panel_model_match_mac_rules_across_states_and_breaks() {
        let primary = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let secondary = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let monitors = [primary, secondary];

        // Power saving appears only while at least one monitor is snowing.
        let battery = SystemState {
            power: PowerState {
                on_battery: true,
                low_power: false,
                thermal: Thermal::Nominal,
            },
            ..SystemState::default()
        };
        let partial_fs_on_battery = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: battery,
            foreground: Some(secondary),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(partial_fs_on_battery.state, PanelState::PowerSaver);

        let full_fs_on_battery = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: battery,
            foreground: Some(primary),
            foreground_verified_non_fullscreen: true,
            monitors: &[primary],
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(full_fs_on_battery.state, PanelState::FullScreen);

        // Device-loss recovery reports Starting unless overridden by all-off or a global pause.
        assert_eq!(
            recovery_pause_decision(false, false, false, false, SystemState::default()).state,
            PanelState::Starting
        );
        assert_eq!(
            recovery_pause_decision(false, false, false, true, SystemState::default()).state,
            PanelState::Off
        );
        assert_eq!(
            recovery_pause_decision(true, false, false, true, SystemState::default()).state,
            PanelState::Off
        );
        assert_eq!(
            recovery_pause_decision(true, false, false, false, SystemState::default()).state,
            PanelState::Paused
        );
        assert_eq!(
            recovery_pause_decision(false, true, false, false, SystemState::default()).state,
            PanelState::Break
        );
        assert_eq!(
            recovery_pause_decision(false, false, true, false, SystemState::default()).state,
            PanelState::Game
        );

        // Settings-save warning attaches to the Status line without altering the sleeping glyph.
        assert_eq!(
            PanelState::PowerSaver.status(true, false).line(),
            "Snowing (power saver). Settings not saved"
        );
        assert_eq!(
            PanelState::FullScreen.status(false, false).line(),
            "Paused for full screen"
        );

        // Panel builder uses effects-core's Panel::new with unwired features disabled.
        let mut settings = Settings::default();
        let running = build_panel_model(
            &settings,
            PanelState::Snowing.status(false, false),
            Event::Idle,
            false,
            false,
            false,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert_eq!(running.primary.action, Action::Pause);
        assert!(!running.settings.enabled());
        assert!(!running.tiles[1].enabled()); // Remove Snowballs…
        assert!(!running.tiles[2].enabled()); // Run Snowplow
        assert!(!running.tiles[3].enabled()); // Invite Hesper
        assert!(running.undo_remove.is_none());
        assert!(running.quit.enabled());

        // Break line renders local end time using the provided local-minutes callback.
        settings
            .apply_at(
                &Action::StartBreak(30).command(&settings).unwrap(),
                effects_core::effects_break::Clock {
                    unix_ms: 0,
                    uptime_ms: None,
                },
            )
            .unwrap();
        let on_break = build_panel_model(
            &settings,
            PanelState::Break.status(false, false),
            Event::Idle,
            false,
            false,
            true,
            false,
            true,
            false,
            |ms| {
                assert_eq!(ms, 30 * 60_000);
                LocalTime::resolve(ms, |_| {
                    Some(LocalTime {
                        year: 1970,
                        month: 1,
                        day: 1,
                        hour: 3,
                        minute: 30,
                        second: 0,
                    })
                })
                .minutes_of_day()
            },
        );
        assert!(on_break.settings.enabled());
        assert_eq!(
            on_break.break_line.as_ref().unwrap().text(),
            "Effects resume at 03:30"
        );
        assert_eq!(on_break.primary.action, Action::EndBreak);
    }

    #[test]
    fn filetime_and_utc_civil_conversion_round_trip_across_epoch_leap_days_and_bounds() {
        let epoch = LocalTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
        assert_eq!(epoch.minutes_since_epoch(), 0.0);
        assert_eq!(LocalTime::from_unix_ms_utc(0), epoch);
        assert_eq!(
            unix_ms_to_filetime_ticks(0),
            Some((0xD53E_8000, 0x019D_B1DE))
        );
        assert_eq!(unix_ms_to_filetime_ticks(u64::MAX), None);
        // Right at `FileTimeToSystemTime`'s signed 64-bit limit (`0x7FFF_FFFF_FFFF_FFFF`).
        let max_valid_ms = (i64::MAX as u64 - UNIX_EPOCH_FILETIME_TICKS) / 10_000;
        assert!(unix_ms_to_filetime_ticks(max_valid_ms).is_some());
        assert_eq!(unix_ms_to_filetime_ticks(max_valid_ms + 1), None);

        assert_eq!(system_time_to_unix_ms(UNIX_EPOCH), 0);
        assert_eq!(
            system_time_to_unix_ms(UNIX_EPOCH + std::time::Duration::from_millis(12_345)),
            12_345
        );

        // Matches `effects_core::weather::tests::START` (Tuesday 15 December 2026, local midnight).
        let dec15 = LocalTime {
            year: 2026,
            month: 12,
            day: 15,
            hour: 0,
            minute: 0,
            second: 0,
        };
        assert_eq!(dec15.minutes_since_epoch(), 29_954_880.0);
        assert_eq!(LocalTime::from_unix_ms_utc(29_954_880 * 60_000), dec15);

        // Leap day 2000-02-29 sits one day after 2000-02-28 and one day before 2000-03-01.
        let feb28 = LocalTime {
            year: 2000,
            month: 2,
            day: 28,
            hour: 12,
            minute: 30,
            second: 0,
        };
        let feb29 = LocalTime { day: 29, ..feb28 };
        let mar01 = LocalTime {
            month: 3,
            day: 1,
            ..feb28
        };
        assert_eq!(
            feb29.minutes_since_epoch() - feb28.minutes_since_epoch(),
            1440.0
        );
        assert_eq!(
            mar01.minutes_since_epoch() - feb29.minutes_since_epoch(),
            1440.0
        );
        for sample in [feb28, feb29, mar01] {
            let ms = sample.minutes_since_epoch() as u64 * 60_000;
            assert_eq!(LocalTime::from_unix_ms_utc(ms), sample);
        }
    }

    #[test]
    fn dst_transitions_format_break_end_and_wind_minutes_at_the_target_instant() {
        // Spring-forward (America/New_York, 2026-03-08): 01:30 EST (06:30 UTC) + 60 min
        // = 07:30 UTC = 03:30 EDT (not 02:30, which does not exist).
        let spring_start_utc = LocalTime {
            year: 2026,
            month: 3,
            day: 8,
            hour: 6,
            minute: 30,
            second: 0,
        };
        let spring_start_ms = spring_start_utc.minutes_since_epoch() as u64 * 60_000;
        let mut settings = Settings::default();
        settings
            .apply_at(
                &Action::StartBreak(60).command(&settings).unwrap(),
                Clock {
                    unix_ms: spring_start_ms,
                    uptime_ms: Some(1_000),
                },
            )
            .unwrap();
        let spring_end_ms = settings.effects_break.unwrap().until_ms;
        assert_eq!(spring_end_ms, spring_start_ms + 60 * 60_000);
        let spring_panel = build_panel_model(
            &settings,
            PanelState::Break.status(false, false),
            Event::Idle,
            false,
            false,
            false,
            false,
            true,
            false,
            |ms| {
                assert_eq!(ms, spring_end_ms);
                LocalTime::resolve(ms, |_| {
                    Some(LocalTime {
                        year: 2026,
                        month: 3,
                        day: 8,
                        hour: 3,
                        minute: 30,
                        second: 0,
                    })
                })
                .minutes_of_day()
            },
        );
        assert_eq!(
            spring_panel.break_line.as_ref().unwrap().text(),
            "Effects resume at 03:30"
        );

        // Fall-back (America/New_York, 2026-11-01): 01:30 EDT (05:30 UTC) + 60 min
        // = 06:30 UTC = 01:30 EST (not 02:30).
        let fall_start_utc = LocalTime {
            year: 2026,
            month: 11,
            day: 1,
            hour: 5,
            minute: 30,
            second: 0,
        };
        let fall_start_ms = fall_start_utc.minutes_since_epoch() as u64 * 60_000;
        settings
            .apply_at(
                &Action::StartBreak(60).command(&settings).unwrap(),
                Clock {
                    unix_ms: fall_start_ms,
                    uptime_ms: Some(2_000),
                },
            )
            .unwrap();
        let fall_end_ms = settings.effects_break.unwrap().until_ms;
        let fall_panel = build_panel_model(
            &settings,
            PanelState::Break.status(false, false),
            Event::Idle,
            false,
            false,
            false,
            false,
            true,
            false,
            |ms| {
                assert_eq!(ms, fall_end_ms);
                LocalTime::resolve(ms, |_| {
                    Some(LocalTime {
                        year: 2026,
                        month: 11,
                        day: 1,
                        hour: 1,
                        minute: 30,
                        second: 45,
                    })
                })
                .minutes_of_day()
            },
        );
        assert_eq!(
            fall_panel.break_line.as_ref().unwrap().text(),
            "Effects resume at 01:30"
        );

        // Resting wind uses the same UTC-to-local reader; if TZ conversion fails, both helpers
        // degrade cleanly to UTC fields.
        let instant_ms = (29_954_880 * 60 + 30) * 1_000; // 2026-12-15 00:00:30 UTC
        assert_eq!(
            LocalTime::resolve(instant_ms, |_| {
                Some(LocalTime {
                    year: 2026,
                    month: 12,
                    day: 15,
                    hour: 5,
                    minute: 30,
                    second: 30,
                })
            })
            .minutes_since_epoch(),
            29_954_880.0 + 330.5
        );
        assert_eq!(
            LocalTime::resolve(instant_ms, |_| None).minutes_since_epoch(),
            29_954_880.5
        );
        assert_eq!(
            LocalTime::resolve(fall_end_ms, |_| None).minutes_of_day(),
            6 * 60 + 30
        );
    }

    #[test]
    fn snow_config_diff_and_rate_changes_only_apply_modified_fields() {
        let monitor = sample_monitor(
            1,
            PixelRect::new(0, 0, 2880, 1620),
            PixelRect::new(0, 0, 2880, 1548),
            144, // 150% -> 1920x1080 pt
        );
        let mut store = SettingsStore::open(Settings::default(), None);
        store.path = Some("settings.json".into());
        let initial = store.snow_config(SystemState::default());
        assert_eq!(initial.fps, 30);
        assert_eq!(initial.power_scale, 1.0);
        assert!(!initial.reduce_motion);
        assert!(initial.wind_resting);
        assert_eq!(initial.held_share, 1.0);

        let mut weather = initial.weather.at(0.0, 0.5);
        let mut snow = create_snow(
            &monitor,
            initial,
            weather,
            window_corner_radius(WIN11_BUILD),
        );
        assert_eq!(snow.params().screen, [1920.0, 1080.0]);
        assert_eq!(snow.params().window_corner[0], 8.0);
        assert_eq!(snow.params().dock_corner[0], 0.0);
        assert!((snow.params().dt - 1.0 / 30.0).abs() < 1e-6);
        let expected_rested = weather::rested(WINDS[initial.weather.wind].1, 0.5);
        assert_eq!(snow.params().wind, expected_rested.swirl);
        assert_eq!(snow.params().drift, expected_rested.drift);
        assert_eq!(initial.window_snow, effects_core::DEFAULT_WINDOW_SNOW);
        assert!((snow.params().veil - 0.7).abs() < 1e-6);

        let mut applied = initial;
        let half = weather;
        apply_snow_config(&mut snow, &mut applied, &mut weather, initial, half);
        assert_eq!(applied, initial);
        assert_eq!(weather, half);

        // Changing only the rested wind share triggers a wind update alone.
        let stronger = initial.weather.at(0.0, 0.75);
        apply_snow_config(&mut snow, &mut applied, &mut weather, initial, stronger);
        assert_eq!(weather, stronger);
        let rested_75 = weather::rested(WINDS[initial.weather.wind].1, 0.75);
        assert_eq!(snow.params().wind, rested_75.swirl);
        assert_eq!(snow.params().drift, rested_75.drift);

        // Update density, wind, fps, reduce_motion and power_scale.
        let next_settings = &mut store.settings;
        next_settings.set_density(3);
        next_settings.set_wind(3);
        next_settings.set_fps(60);
        next_settings.keep_windows_clean = true;
        next_settings.window_snow = Some(0);
        let next_system = SystemState {
            power: PowerState {
                on_battery: true,
                low_power: false,
                thermal: Thermal::Nominal,
            },
            reduce_motion: true,
            ..SystemState::default()
        };
        let next = store.snow_config(next_system);
        assert!(!next.wind_resting);
        let full = next.weather.at(0.0, 1.0);
        apply_snow_config(&mut snow, &mut applied, &mut weather, next, full);
        assert_eq!(applied, next);
        assert_eq!(weather, full);
        assert_eq!(snow.params().veil, 1.0);
        assert!((snow.params().dt - 1.0 / 60.0).abs() < 1e-6);
        // The new density arrives over the next seconds, not at once.
        assert_eq!(snow.falling(), DENSITIES[1].1.flakes);
        for _ in 0..8 * 60 {
            snow.step(&[], &[]);
        }
        assert_eq!(snow.falling(), DENSITIES[3].1.flakes / 2);
        let before_repeat = *snow.params();
        apply_snow_config(&mut snow, &mut applied, &mut weather, next, full);
        assert_eq!(snow.params().count, before_repeat.count);
        assert_eq!(snow.params().wind, before_repeat.wind);
        assert_eq!(snow.params().dt, before_repeat.dt);
    }

    #[test]
    fn automatic_weather_and_no_snowfall_are_saved_and_give_way_to_a_preview() {
        let dir = std::env::temp_dir().join(format!("mistle-win-weather-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut store = SettingsStore::open(Settings::default(), Some(path.clone()));
        let now = Clock::new(UNIX_EPOCH, None);
        let send = |store: &mut SettingsStore, command: Command, from| {
            store.apply_command(&command, now, from).unwrap();
        };
        send(&mut store, Command::SetAutomaticWeather { on: true }, None);
        let run = store.shown_weather().automatic;
        assert!(run.is_some());
        let preview = Command::Preview {
            density: Some("Heavy".into()),
            wind: None,
        };
        send(&mut store, preview.clone(), Some(1));
        let shown = store.shown_weather();
        assert_eq!((shown.automatic, shown.density), (None, 3));
        send(&mut store, Command::EndPreview, Some(1));
        assert_eq!(store.shown_weather().automatic, run, "the same run goes on");

        send(&mut store, Command::SetSnowfall { on: false }, None);
        assert!(!store.shown_weather().snowfall);
        let state = state_inputs(&store).build();
        assert_eq!(
            (state.snowfall, state.automatic_weather),
            (Some(false), Some(true))
        );
        send(&mut store, preview, Some(1));
        assert!(store.shown_weather().snowfall);
        send(&mut store, Command::SetSnowfall { on: false }, None);
        assert!(!store.shown_weather().snowfall, "a choice ends the preview");

        let saved = Settings::try_load(&path).unwrap();
        assert!(!saved.snowfall() && saved.automatic_weather);
        let reopened = SettingsStore::open(saved, None);
        assert!(reopened.shown_weather().automatic.is_some());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resting_wind_follows_daylight_holds_for_power_or_motion_and_honours_held_share() {
        const START: f64 = 29_954_880.0; // Tuesday 15 December 2026, local midnight

        let mut store = SettingsStore::open(Settings::default(), None);
        // Measurement mode (saving = false) never rests and keeps full strength.
        let non_saving = store.snow_config(SystemState::default());
        assert!(!non_saving.wind_resting);
        assert_eq!(non_saving.held_share, 1.0);
        let mut wind = WindState::new();
        assert_eq!(wind.share(0.0, &non_saving, || unreachable!()), 1.0);

        // Saved profile with untouched wind rests over the day and refreshes at most every 30 s.
        store.path = Some("settings.json".into());
        let resting = store.snow_config(SystemState::default());
        assert!(resting.wind_resting);
        let mut reads = 0;
        let first = wind.share(10.0, &resting, || {
            reads += 1;
            START + 120.0
        });
        assert_eq!(reads, 1);
        assert_eq!(first, weather::share(START + 120.0) as f32);

        // Before 30 s elapse, the cached share is reused without re-reading local time.
        let cached = wind.share(39.9, &resting, || {
            reads += 1;
            START + 720.0
        });
        assert_eq!(reads, 1);
        assert_eq!(cached, first);

        // While Reduce Motion or power saving applies, the resting share stays held.
        let battery = store.snow_config(SystemState {
            power: PowerState {
                on_battery: true,
                low_power: false,
                thermal: Thermal::Nominal,
            },
            ..SystemState::default()
        });
        let reduce = store.snow_config(SystemState {
            reduce_motion: true,
            ..SystemState::default()
        });
        assert_eq!(
            wind.share(10.0 + 1800.0, &battery, || {
                reads += 1;
                START + 720.0
            }),
            first
        );
        assert_eq!(
            wind.share(10.0 + 3600.0, &reduce, || {
                reads += 1;
                START + 750.0
            }),
            first
        );
        assert_eq!(reads, 3);

        // Once both clear, it eases gradually rather than jumping straight to midday.
        let midday = weather::share(START + 751.0) as f32;
        assert!((midday - first).abs() > 0.1);
        let resumed = wind.share(10.0 + 3660.0, &resting, || START + 751.0);
        assert!((resumed - first).abs() <= 0.015 + 1e-5);
        assert!((midday - resumed).abs() < (midday - first).abs());

        let dir = std::env::temp_dir().join(format!("mistle-win-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut store = SettingsStore::open(Settings::default(), Some(path.clone()));
        store
            .apply_command(
                &Command::HoldWind { share: None },
                Clock::new(UNIX_EPOCH, None),
                None,
            )
            .unwrap();
        assert_eq!(store.settings.held_share(), Some(resumed));
        assert_eq!(
            Settings::try_load(&path).unwrap().held_share(),
            Some(resumed)
        );
        let state = state_inputs(&store).build();
        assert_eq!(state.wind_resting, Some(false));
        assert_eq!(state.wind_held, Some(true));
        std::fs::remove_dir_all(dir).unwrap();

        // Keep Steady (`HoldWind`) stops resting and holds `settings.held_share()`.
        store
            .settings
            .apply(&effects_core::ipc::Command::HoldWind { share: Some(0.42) })
            .unwrap();
        let held = store.snow_config(SystemState::default());
        assert!(!held.wind_resting);
        assert_eq!(held.held_share, 0.42);
        assert_eq!(wind.share(10.0 + 4000.0, &held, || unreachable!()), 0.42);

        // Picking an explicit wind preset clears `held_share` and returns to full strength.
        store.settings.set_wind(2);
        let chosen = store.snow_config(SystemState::default());
        assert!(!chosen.wind_resting);
        assert_eq!(chosen.held_share, 1.0);
        assert_eq!(wind.share(10.0 + 4060.0, &chosen, || unreachable!()), 1.0);
    }

    #[test]
    fn hold_wind_preserves_explicit_shares_and_full_strength_presets() {
        let now = Clock::new(UNIX_EPOCH, None);
        let mut store = SettingsStore::open(Settings::default(), None);
        let hold = Command::HoldWind { share: None };
        store.apply_command(&hold, now, None).unwrap();
        assert_eq!(store.settings.held_share(), Some(1.0));
        store
            .apply_command(&Command::HoldWind { share: Some(0.42) }, now, None)
            .unwrap();
        store.apply_command(&hold, now, None).unwrap();
        assert_eq!(store.settings.held_share(), Some(0.42));
        store.settings.set_wind(2);
        store.apply_command(&hold, now, None).unwrap();
        assert_eq!(store.settings.held_share(), Some(1.0));
        assert_eq!(store.settings.wind(), 2);
    }

    #[test]
    fn pointer_conversion_handles_dpi_negative_monitors_edges_and_hide_rules() {
        let left = sample_monitor(
            1,
            PixelRect::new(-2880, 0, 0, 1620),
            PixelRect::new(-2880, 0, 0, 1548),
            144, // 150% -> 1920x1080 pt
        );
        let primary = sample_monitor(
            2,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            96, // 100% -> 1920x1080 pt
        );
        let right = sample_monitor(
            3,
            PixelRect::new(1920, 0, 5760, 2160),
            PixelRect::new(1920, 0, 5760, 2064),
            192, // 200% -> 1920x1080 pt
        );

        // Cursor on the left negative-origin monitor converts at 150% DPI and hides elsewhere.
        assert_eq!(
            pointer_for_monitor(Some((-1440, 810)), &left, false),
            Some([960.0, 540.0])
        );
        assert_eq!(
            pointer_for_monitor(Some((-1440, 810)), &primary, false),
            None
        );
        assert_eq!(pointer_for_monitor(Some((-1440, 810)), &right, false), None);

        // Shared boundaries belong strictly to the monitor whose left/top edge they touch.
        assert_eq!(pointer_for_monitor(Some((0, 500)), &left, false), None);
        assert_eq!(
            pointer_for_monitor(Some((0, 500)), &primary, false),
            Some([0.0, 500.0])
        );
        assert_eq!(
            pointer_for_monitor(Some((1920, 500)), &primary, false),
            None
        );
        assert_eq!(
            pointer_for_monitor(Some((1920, 500)), &right, false),
            Some([0.0, 250.0])
        );

        // Off-screen coordinates, missing cursor readings and paused monitors all hide the pointer.
        for cursor in [None, Some((0, -1)), Some((9999, 500)), Some((500, 1080))] {
            assert_eq!(
                pointer_for_monitor(cursor, &primary, false),
                None,
                "{cursor:?}"
            );
        }
        assert_eq!(pointer_for_monitor(Some((500, 500)), &primary, true), None);
    }

    #[test]
    fn apply_pointer_sweeps_floor_pile_and_hides_cleanly_across_pauses_and_monitor_hops() {
        let monitor = sample_monitor(
            1,
            PixelRect::new(0, 0, 2880, 1620),
            PixelRect::new(0, 0, 2880, 1620),
            144, // 150% -> 1920x1080 pt
        );
        let config =
            SettingsStore::open(Settings::default(), None).snow_config(SystemState::default());
        let mut snow = create_snow(
            &monitor,
            config,
            config.weather.at(0.0, 1.0),
            window_corner_radius(WIN11_BUILD),
        );

        // First tick with cursor near the floor establishes `pointer_last` without sweeping yet.
        // Local y = 1072 pt -> 1608 physical px at 150% DPI.
        apply_pointer(&mut snow, 1.0, Some((300, 1608)), &monitor, false);
        assert_eq!(snow.step(&[], &[]).sweep_mask, 0);

        // Moving horizontally across the floor pile sweeps slot 0 in local points (200 -> 260 pt).
        apply_pointer(&mut snow, 1.033, Some((390, 1608)), &monitor, false);
        let swept = *snow.step(&[], &[]);
        assert_ne!(swept.sweep_mask & 1, 0);
        assert_eq!(swept.sweep, [200.0, 1072.0, 260.0, 1072.0]);
        assert!(swept.sweep_vel[0] > 0.0);

        // Cursor moving to another monitor (or pausing) hides the pointer and clears history so
        // re-entering within 0.25 s does not sweep a ghost stroke across the screen.
        apply_pointer(&mut snow, 1.066, Some((3200, 1608)), &monitor, false);
        assert_eq!(snow.step(&[], &[]).sweep_mask, 0);

        apply_pointer(&mut snow, 1.100, Some((1500, 1608)), &monitor, false);
        assert_eq!(snow.step(&[], &[]).sweep_mask, 0);

        // Pausing mid-stroke suppresses sweeping immediately too.
        apply_pointer(&mut snow, 1.133, Some((1590, 1608)), &monitor, true);
        assert_eq!(snow.step(&[], &[]).sweep_mask, 0);
    }

    #[test]
    fn interrupted_pile_transfer_defers_and_resumes_through_ledger_retry() {
        use effects_core::Window;
        use effects_render::piles::Ledger;

        let mut left = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut right = Snow::new(800.0, 500.0, DENSITIES[1].1, 30.0);
        let mut ledger: Ledger<&'static str> = Ledger::default();
        let window = Window {
            id: 7,
            frame: Rect::new(200.0, 200.0, 300.0, 100.0),
            seen: 0.0,
        };

        // Window 7 catches snow on the left monitor.
        left.step(&[window], &[]);
        ledger.after(0, &left, "left-frame-1", 1.0);

        // Window 7 moves to the right monitor; right adopts and steps, then a pause cancels its
        // GPU submission before rendering.
        let incoming = ledger.before(1, &mut right, &[7]);
        right.set_plow(Some([100.0, 140.0]), false);
        right.set_tire(Some([80.0, 110.0]), false);
        let mut cancelled_params = *right.step(&[window], &[]);
        cancelled_params.foot_load = 1.0;
        cancelled_params.paw_prints[0] = [120.0, 1.0, 0.0, 0.0];
        let copies = Ledger::copies(&incoming, &right);
        assert_eq!(copies, [("left-frame-1", 1, 1)]);
        assert_eq!(cancelled_params.clear_mask & (1 << 1), 0);

        let pending = defer_step(&cancelled_params, copies.iter().map(|&(_, _, dst)| dst));
        assert_eq!(pending.plow_slot, SLOTS as u32);
        assert_eq!(pending.tire_slot, SLOTS as u32);
        assert_eq!(pending.foot_load, 0.0);
        assert!(!pending.has_paw_prints());
        // Existing track mask stays set so earlier marks still age, while the adopted slot is
        // guarded with `clear_mask` in case the source reuses its slot before resume.
        assert_eq!(pending.track_mask, cancelled_params.track_mask);
        assert_ne!(pending.clear_mask & (1 << 1), 0);

        // While right is paused, left swaps its ping-pong buffer (keeping window 7 held) and
        // right's live settings change (density, wind, power scale).
        left.step(&[], &[7]);
        ledger.after(0, &left, "left-frame-2", 2.0);
        right.set_density(DENSITIES[3].1);
        right.set_wind(WINDS[3].1);
        right.set_power_scale(0.5);
        right.set_window_snow(0);

        // On wake, `Ledger::retry` follows the window to left's newest buffer and clears the
        // guard bit in `clear_mask` while adopting wake-time settings.
        let retry = ledger.retry(1, &mut right);
        assert_eq!(retry, [("left-frame-2", 1, 1)]);
        let resumed = prepare_resume_step(
            &pending,
            right.params(),
            retry.iter().map(|&(_, _, dst)| dst),
        );
        assert_eq!(resumed.clear_mask & (1 << 1), 0);
        assert_eq!(resumed.count, right.params().count);
        assert_eq!(resumed.front_share, right.params().front_share);
        assert_eq!(resumed.wind, right.params().wind);
        assert_eq!(resumed.drift, right.params().drift);
        assert_eq!(resumed.veil, 1.0);

        // If instead left reused slot 1 for a different window during the pause, `Ledger::retry`
        // returns empty and `prepare_resume_step` keeps `clear_mask` set so slot 1 is zeroed.
        left.step(&[Window { id: 8, ..window }], &[]);
        ledger.after(0, &left, "left-reused", 3.0);
        let retry_reused = ledger.retry(1, &mut right);
        assert!(retry_reused.is_empty());
        let resumed_reused = prepare_resume_step(
            &pending,
            right.params(),
            retry_reused.iter().map(|&(_, _, dst)| dst),
        );
        assert_ne!(resumed_reused.clear_mask & (1 << 1), 0);

        // After the resumed step completes on the GPU, the next live frame keeps window 7's slot
        // without copying again and hands it over cleanly in the ledger.
        let incoming_next = ledger.before(1, &mut right, &[7]);
        let next_params = *right.step(&[window], &[]);
        assert!(Ledger::copies(&incoming_next, &right).is_empty());
        assert_eq!(next_params.clear_mask & (1 << 1), 0);
        ledger.after(1, &right, "right-frame-1", 4.0);
        assert_eq!(right.piles().next(), Some((7, 1, true)));
    }

    #[test]
    fn monitor_specs_pair_each_monitor_with_its_own_taskbar_and_skip_empty_frames() {
        let primary = sample_monitor(
            10,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            96,
        );
        let secondary = sample_monitor(
            20,
            PixelRect::new(-3840, 0, 0, 2160),
            PixelRect::new(-3840, 0, 0, 2064),
            192, // 200% -> 1920x1080 pt
        );
        let tertiary = sample_monitor(
            30,
            PixelRect::new(1920, 0, 3840, 1080),
            PixelRect::new(1920, 0, 3840, 1080),
            96,
        );
        let broken = sample_monitor(
            40,
            PixelRect::new(0, 0, 0, 1080),
            PixelRect::new(0, 0, 0, 1080),
            96,
        );

        let layout = DisplayLayout {
            monitors: vec![primary, secondary, tertiary, broken],
            taskbars: vec![
                // Secondary taskbar listed first to prove matching is by monitor handle, not index.
                Taskbar {
                    monitor: 20,
                    edge: TaskbarEdge::Bottom,
                    rect: PixelRect::new(-3840, 2064, 0, 2160),
                    auto_hide: false,
                },
                Taskbar {
                    monitor: 10,
                    edge: TaskbarEdge::Bottom,
                    rect: PixelRect::new(0, 1032, 1920, 1080),
                    auto_hide: false,
                },
                // Auto-hide taskbar on tertiary yields no snow ledge.
                Taskbar {
                    monitor: 30,
                    edge: TaskbarEdge::Bottom,
                    rect: PixelRect::new(1920, 1032, 3840, 1080),
                    auto_hide: true,
                },
            ],
        };

        let mut store = SettingsStore::open(Settings::default(), None);
        let resolved = store.remember_displays(&[], &layout.monitors);
        let specs = plan_monitor_specs(&resolved.monitors, &layout.taskbars, true);
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[0].monitor.handle, 10);
        assert_eq!(specs[0].key, resolved.monitors[0].key);
        assert_eq!(
            specs[0].overlay_rect,
            overlay::PixelRect::new(0, 0, 1920, 1080).unwrap()
        );
        assert_eq!(specs[0].taskbar, Some(Rect::new(0.0, 1032.0, 1920.0, 48.0)));

        assert_eq!(specs[1].monitor.handle, 20);
        assert_eq!(specs[1].key, resolved.monitors[1].key);
        assert_eq!(
            specs[1].overlay_rect,
            overlay::PixelRect::new(-3840, 0, 3840, 2160).unwrap()
        );
        assert_eq!(specs[1].taskbar, Some(Rect::new(0.0, 1032.0, 1920.0, 48.0)));

        assert_eq!(specs[2].monitor.handle, 30);
        assert_eq!(specs[2].key, resolved.monitors[2].key);
        assert_eq!(specs[2].taskbar, None);

        // Turning `dock_support` off suppresses taskbar surfaces across every monitor.
        let specs_off = plan_monitor_specs(&resolved.monitors, &layout.taskbars, false);
        assert_eq!(specs_off.len(), 3);
        assert!(specs_off.iter().all(|s| s.taskbar.is_none()));

        // Surviving overlays always receive work areas, even without taskbar snow.
        let keys = vec![specs[1].key.clone(), specs[2].key.clone()];
        for source in [&specs, &specs_off] {
            let bars = effective_taskbars(source, &keys);
            assert_eq!(bars.len(), 2);
            for (bar, spec) in bars.iter().zip(&source[1..]) {
                assert_eq!(bar.surface, spec.taskbar);
                assert_eq!(bar.work_area, spec.monitor.work_area);
            }
        }
    }

    #[test]
    fn stable_monitor_keys_resolve_persist_and_survive_rebuilds() {
        let mut twin_a = sample_monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            96,
        );
        twin_a.display = Display {
            vendor: 0x10ac,
            model: 0xd0e4,
            serial: 0,
            unit: 0x40100,
            id: 100,
        };
        let mut twin_b = sample_monitor(
            2,
            PixelRect::new(1920, 0, 3840, 1080),
            PixelRect::new(1920, 0, 3840, 1080),
            96,
        );
        twin_b.display = Display {
            vendor: 0x10ac,
            model: 0xd0e4,
            serial: 0,
            unit: 0x40200,
            id: 200,
        };

        // Single monitor at startup needs no collision record.
        let dir = std::env::temp_dir().join(format!(
            "mistle-win-app-display-keys-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut store = SettingsStore::open(Settings::default(), Some(path.clone()));
        let initial = store.remember_displays(&[], &[twin_a]);
        assert!(!initial.changed);
        assert!(store.settings.display_keys.is_empty());
        assert_eq!(initial.keys(), ["10ac-d0e4-0"]);

        // Plugging in an identical twin on a screens-changed rebuild updates `display_keys` and
        // preserves the existing monitor's key.
        let with_twin = store.remember_displays(&initial.displays(), &[twin_b, twin_a]);
        assert!(with_twin.changed);
        assert_eq!(store.settings.display_keys, with_twin.display_keys);
        assert_eq!(with_twin.keys(), ["10ac-d0e4-0-u40200", "10ac-d0e4-0"]);

        // Persisting and reloading keeps the same keys across unplugging the primary twin.
        let mut reloaded = SettingsStore::open(Settings::load(&path), None);
        let _ = std::fs::remove_dir_all(&dir);

        let originals = [("10ac-d0e4-0-u40200", "b.jpg"), ("10ac-d0e4-0", "a.jpg")];
        for (key, url) in originals {
            reloaded.settings.wallpaper_before.push(key, url);
        }
        let after_unplug = reloaded.remember_displays(&with_twin.displays(), &[twin_b]);
        assert!(!after_unplug.changed);
        assert_eq!(after_unplug.keys(), ["10ac-d0e4-0-u40200"]);
        for (key, url) in originals {
            assert_eq!(reloaded.settings.wallpaper_before.get(key), Some(url));
        }

        // Swapping display identity on the same handle/frame/scale triggers a full rebuild.
        let layout_a = DisplayLayout {
            monitors: vec![twin_a],
            taskbars: Vec::new(),
        };
        let layout_swapped = DisplayLayout {
            monitors: vec![Monitor {
                display: twin_b.display,
                ..twin_a
            }],
            taskbars: Vec::new(),
        };
        assert_eq!(
            plan_layout_change(&layout_a, &layout_swapped),
            LayoutAction::RebuildAll
        );
    }

    #[test]
    fn a_picture_recorded_before_the_serial_was_read_follows_its_monitor() {
        let monitor = |serial, unit| {
            let frame = PixelRect::from_xywh(0, 0, 1920, 1080);
            let mut monitor = sample_monitor(1, frame, frame, 96);
            monitor.display = Display {
                vendor: 0x10ac,
                model: 0xd0e4,
                serial,
                unit,
                id: unit,
            };
            monitor
        };
        let (known, other) = (monitor(0xb0b, 1), monitor(0xca7, 2));
        let recorded = |keys: &[&str], before: &[Monitor], monitors: &[Monitor]| {
            let mut store = SettingsStore::open(Settings::default(), None);
            store.remember_displays(&[], before);
            for key in keys {
                store.settings.wallpaper_before.push(key, r"C:\lake.jpg");
            }
            store.remember_displays(&[], monitors);
            store.settings.wallpaper_before.keys()
        };
        let keys = ["10ac-d0e4-0", "10ac-d0e-0"];
        assert_eq!(recorded(&keys, &[], &[known]), ["10ac-d0e4-b0b", keys[1]]);
        // It could belong to either of two twins, and still belongs to one without a serial.
        for monitors in [&[known, other][..], &[monitor(0, 1)], &[]] {
            assert_eq!(recorded(&keys, &[], monitors), keys);
        }
        // A monitor that has its own record keeps it.
        let own = ["10ac-d0e4-0", "10ac-d0e4-b0b"];
        assert_eq!(recorded(&own, &[], &[known]), own);

        // Of twins that were both without a serial, each goes on with its own.
        let twins = [monitor(0, 1), monitor(0, 2)];
        let keys = ["10ac-d0e4-0", "10ac-d0e4-0-u2"];
        for (monitors, followed) in [
            (&[known][..], ["10ac-d0e4-b0b", keys[1]]),
            (&[other], [keys[0], "10ac-d0e4-ca7"]),
            (&[other, known], ["10ac-d0e4-b0b", "10ac-d0e4-ca7"]),
        ] {
            assert_eq!(recorded(&keys, &twins, monitors), followed);
        }
    }

    #[test]
    fn layout_change_plan_distinguishes_noop_taskbar_update_and_full_rebuild() {
        let m1 = sample_monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            96,
        );
        let bar = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 1032, 1920, 1080),
            auto_hide: false,
        };
        let base = DisplayLayout {
            monitors: vec![m1],
            taskbars: vec![bar],
        };
        assert_eq!(plan_layout_change(&base, &base), LayoutAction::Noop);

        // Taskbar auto-hide toggled: monitor geometry unchanged -> UpdateTaskbars only.
        let hidden_bar = DisplayLayout {
            monitors: vec![m1],
            taskbars: vec![Taskbar {
                auto_hide: true,
                ..bar
            }],
        };
        assert_eq!(
            plan_layout_change(&base, &hidden_bar),
            LayoutAction::UpdateTaskbars
        );

        let mut side = hidden_bar.clone();
        side.monitors[0].work_area = PixelRect::new(48, 0, 1920, 1080);
        assert_eq!(
            plan_layout_change(&hidden_bar, &side),
            LayoutAction::UpdateTaskbars
        );

        // DPI scale changed -> RebuildAll.
        let rescaled = DisplayLayout {
            monitors: vec![sample_monitor(
                1,
                PixelRect::new(0, 0, 1920, 1080),
                PixelRect::new(0, 0, 1920, 1032),
                144,
            )],
            taskbars: vec![bar],
        };
        assert_eq!(
            plan_layout_change(&base, &rescaled),
            LayoutAction::RebuildAll
        );

        // Second monitor plugged in -> RebuildAll.
        let added = DisplayLayout {
            monitors: vec![
                m1,
                sample_monitor(
                    2,
                    PixelRect::new(1920, 0, 3840, 1080),
                    PixelRect::new(1920, 0, 3840, 1080),
                    96,
                ),
            ],
            taskbars: vec![bar],
        };
        assert_eq!(plan_layout_change(&base, &added), LayoutAction::RebuildAll);
    }

    #[test]
    fn only_a_taskbar_on_its_way_back_keeps_its_reading_waiting() {
        let left = Duration::from_millis(400);
        for (action, left, wait) in [
            (LayoutAction::UpdateTaskbars, left, Some(400)),
            (LayoutAction::UpdateTaskbars, Duration::ZERO, None),
            (LayoutAction::Noop, left, None),
            (LayoutAction::RebuildAll, left, None),
        ] {
            assert_eq!(taskbar_wait(action, left), wait);
        }
    }

    #[test]
    fn action_handling_applies_pause_resume_density_wind_quit_and_saves() {
        let now = Clock {
            unix_ms: 1_800_000_000_000,
            uptime_ms: Some(10_000_000),
        };
        let mut settings = Settings::default();
        assert_eq!(
            apply_action(&mut settings, Action::Pause, now),
            ActionOutcome::Changed
        );
        assert!(settings.paused);
        assert_eq!(
            apply_action(&mut settings, Action::Pause, now),
            ActionOutcome::Ignored
        );

        assert_eq!(
            apply_action(&mut settings, Action::Resume, now),
            ActionOutcome::Changed
        );
        assert!(!settings.paused);
        assert_eq!(
            apply_action(&mut settings, Action::Resume, now),
            ActionOutcome::Ignored
        );

        assert_eq!(
            apply_action(&mut settings, Action::StartBreak(10), now),
            ActionOutcome::Changed
        );
        assert_eq!(
            settings.effects_break.map(|b| b.until_ms),
            Some(now.unix_ms + 10 * 60_000)
        );
        assert_eq!(
            apply_action(&mut settings, Action::EndBreak, now),
            ActionOutcome::Changed
        );
        assert!(settings.effects_break.is_none());
        assert_eq!(
            apply_action(&mut settings, Action::EndBreak, now),
            ActionOutcome::Ignored
        );

        assert_eq!(
            apply_action(&mut settings, Action::Density(4), now),
            ActionOutcome::Changed
        );
        assert_eq!(settings.density(), 4);
        assert_eq!(
            apply_action(&mut settings, Action::Density(99), now),
            ActionOutcome::Ignored
        );

        assert_eq!(
            apply_action(&mut settings, Action::Wind(3), now),
            ActionOutcome::Changed
        );
        assert_eq!(settings.wind(), 3);
        assert_eq!(
            apply_action(&mut settings, Action::Wind(99), now),
            ActionOutcome::Ignored
        );

        assert_eq!(
            apply_action(&mut settings, Action::Quit, now),
            ActionOutcome::Quit
        );
        assert_eq!(
            apply_action(&mut settings, Action::Settings, now),
            ActionOutcome::Ignored
        );

        // Saving with `None` succeeds as a no-op; saving to a file round-trips.
        let mut none_store = SettingsStore::open(settings.clone(), None);
        assert!(none_store.save(|_| {}).is_ok());
        let dir = std::env::temp_dir().join(format!("mistle-win-app-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let mut file_store = SettingsStore::open(Settings::default(), Some(path.clone()));
        file_store
            .apply_command(
                &Command::SetDensity {
                    name: "Very heavy".into(),
                },
                now,
                None,
            )
            .unwrap();
        file_store
            .apply_command(
                &Command::SetWind {
                    name: "Blizzard".into(),
                },
                now,
                None,
            )
            .unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded.density(), 4);
        assert_eq!(loaded.wind(), 3);
        assert!(!loaded.paused);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn break_timer_plan_covers_absent_expired_short_normal_and_capped_deadlines() {
        let start = Clock {
            unix_ms: 1_800_000_000_000,
            uptime_ms: Some(10_000_000),
        };
        assert_eq!(plan_break_timer(None, start.unix_ms), None);

        let brk = EffectsBreak::start(10, start).unwrap();
        assert_eq!(
            plan_break_timer(Some(brk), start.unix_ms),
            Some(10 * 60_000)
        );
        assert_eq!(plan_break_timer(Some(brk), brk.until_ms - 10), Some(10));
        // Sub-10 ms and overdue remainders clamp up to Win32 `USER_TIMER_MINIMUM`.
        for rem in [0u64, 1, 5, 9] {
            assert_eq!(
                plan_break_timer(Some(brk), brk.until_ms - rem),
                Some(USER_TIMER_MIN),
                "rem={rem}"
            );
        }
        assert_eq!(
            plan_break_timer(Some(brk), brk.until_ms + 5_000),
            Some(USER_TIMER_MIN)
        );

        // Max allowed 24 h break fits without capping; corrupted distant deadlines clamp to
        // `USER_TIMER_MAXIMUM` so `SetTimer` stays bounded.
        let day = EffectsBreak::start(effects_core::effects_break::MAX_MINUTES, start).unwrap();
        assert_eq!(
            plan_break_timer(Some(day), start.unix_ms),
            Some(24 * 60 * 60_000)
        );
        let mut far = day;
        far.until_ms = start.unix_ms + u64::from(USER_TIMER_MAX) + 50_000;
        assert_eq!(
            plan_break_timer(Some(far), start.unix_ms),
            Some(USER_TIMER_MAX)
        );
    }

    #[test]
    fn check_break_at_mirrors_mac_expiry_manual_pause_forward_jump_and_rollback() {
        let clock = |secs: u64| Clock {
            unix_ms: 1_800_000_000_000 + secs * 1_000,
            uptime_ms: Some(10_000_000 + secs * 1_000),
        };
        let monitor = [Rect::new(0.0, 0.0, 1920.0, 1080.0)];

        // No active break: no-op and disarm.
        let mut settings = Settings::default();
        assert_eq!(
            check_break_at(&mut settings, clock(0)),
            BreakCheck {
                changed: false,
                ended: false,
                timer_ms: None,
            }
        );

        // Start a 30-minute break and re-check halfway through: still active, re-armed, no save.
        assert_eq!(
            apply_action(&mut settings, Action::StartBreak(30), clock(0)),
            ActionOutcome::Changed
        );
        assert_eq!(
            check_break_at(&mut settings, clock(300)),
            BreakCheck {
                changed: false,
                ended: false,
                timer_ms: Some(1_500_000),
            }
        );

        // Forward wall-clock jump (> 60 s) before expiry updates observed clock (persisted) and
        // shortens the timer without ending the break.
        let jumped = Clock {
            unix_ms: clock(900).unix_ms,
            uptime_ms: clock(310).uptime_ms,
        };
        assert_eq!(
            check_break_at(&mut settings, jumped),
            BreakCheck {
                changed: true,
                ended: false,
                timer_ms: Some(900_000),
            }
        );
        assert!(settings.effects_break.is_some());

        // Reaching the deadline expires the break, disarms, requests save and resumes snow.
        let expired = check_break_at(
            &mut settings,
            Clock {
                unix_ms: clock(1800).unix_ms,
                uptime_ms: clock(1210).uptime_ms,
            },
        );
        assert_eq!(
            expired,
            BreakCheck {
                changed: true,
                ended: true,
                timer_ms: None,
            }
        );
        assert!(!settings.effects_paused());
        assert_eq!(
            evaluate_pause(&PauseInputs {
                user_paused: settings.paused,
                on_break: settings.effects_break.is_some(),
                game_active: false,
                system: SystemState::default(),
                foreground: None,
                foreground_verified_non_fullscreen: false,
                monitors: &monitor,
                monitor_keys: &[],
                screens_off: &[],
            })
            .state,
            PanelState::Snowing
        );

        // Expiring a break while manually paused clears the break but keeps manual pause intact.
        assert_eq!(
            apply_action(&mut settings, Action::Pause, clock(2000)),
            ActionOutcome::Changed
        );
        assert_eq!(
            apply_action(&mut settings, Action::StartBreak(10), clock(2000)),
            ActionOutcome::Changed
        );
        assert_eq!(
            check_break_at(&mut settings, clock(2600)),
            BreakCheck {
                changed: true,
                ended: true,
                timer_ms: None,
            }
        );
        assert!(settings.paused && settings.effects_break.is_none());
        assert_eq!(
            evaluate_pause(&PauseInputs {
                user_paused: settings.paused,
                on_break: settings.effects_break.is_some(),
                game_active: false,
                system: SystemState::default(),
                foreground: None,
                foreground_verified_non_fullscreen: false,
                monitors: &monitor,
                monitor_keys: &[],
                screens_off: &[],
            })
            .state,
            PanelState::Paused
        );

        // Large wall-clock rollback ends the break cleanly.
        assert_eq!(
            apply_action(&mut settings, Action::Resume, clock(2700)),
            ActionOutcome::Changed
        );
        assert_eq!(
            apply_action(&mut settings, Action::StartBreak(30), clock(2700)),
            ActionOutcome::Changed
        );
        let rolled_back = Clock {
            unix_ms: clock(2800).unix_ms,
            uptime_ms: clock(2950).uptime_ms,
        };
        assert_eq!(
            check_break_at(&mut settings, rolled_back),
            BreakCheck {
                changed: true,
                ended: true,
                timer_ms: None,
            }
        );
        assert!(!settings.effects_paused());

        // Watcher wake and unlock transitions re-check breaks and due wallpapers.
        let awake = SystemState::default();
        let sleeping = SystemState {
            system_sleeping: true,
            ..awake
        };
        let locked = SystemState {
            session_locked: true,
            ..awake
        };
        assert!(system_transition_rechecks_break(sleeping, awake));
        assert!(system_transition_rechecks_break(locked, awake));
        assert!(!system_transition_rechecks_break(awake, sleeping));
        assert!(!system_transition_rechecks_break(awake, locked));
        assert!(!system_transition_rechecks_break(awake, awake));
    }

    #[test]
    fn recovery_backoff_and_tracking_counters_behave_as_specified() {
        assert_eq!(recovery_delay_ms(0), 500);
        assert_eq!(recovery_delay_ms(1), 1_000);
        assert_eq!(recovery_delay_ms(2), 2_000);
        assert_eq!(recovery_delay_ms(3), 5_000);
        assert_eq!(recovery_delay_ms(99), 5_000);

        // Hardware-only attempts span ~10–15 s total before the first WARP-allowed attempt.
        let mut elapsed_ms = 0u32;
        let mut attempt = 0u32;
        while crate::gpu::recovery_driver_preference(attempt, true)
            == crate::gpu::DriverPreference::HardwareOnly
        {
            elapsed_ms += recovery_delay_ms(attempt);
            attempt += 1;
        }
        elapsed_ms += recovery_delay_ms(attempt);
        assert_eq!(elapsed_ms, 13_500);
        assert!((10_000..=15_000).contains(&elapsed_ms));

        let counters = stats::Counters::new();
        sync_tracking_counters(
            (10, 20),
            TrackingStats {
                full_enumerations: 3,
                single_reads: 17,
                events: 99,
            },
            &counters,
        );
        // Repeated syncs are idempotent and never double-count.
        sync_tracking_counters(
            (10, 20),
            TrackingStats {
                full_enumerations: 3,
                single_reads: 17,
                events: 99,
            },
            &counters,
        );
        let snap = counters.snapshot();
        assert_eq!(snap.full_polls, 13);
        assert_eq!(snap.number_polls, 37);
    }

    #[test]
    fn measurement_setup_formatters_and_pause_events_match_mac_conventions() {
        let mut settings = Settings::default();
        assert_eq!(
            format_snow_setup(&settings),
            format!(
                "snow: {} ({} flakes) · wind {} · {} fps · taskbar support off",
                DENSITIES[settings.density()].0,
                DENSITIES[settings.density()].1.flakes,
                WINDS[settings.wind()].0,
                settings.fps(),
            )
        );
        settings.dock_support = true;
        assert!(format_snow_setup(&settings).ends_with("taskbar support exact"));

        let mon = sample_monitor(
            1,
            PixelRect::new(0, 0, 2560, 1440),
            PixelRect::new(0, 0, 2560, 1392),
            120,
        );
        assert_eq!(
            format_screen_setup(&mon, "10ac-1234-0"),
            "screen 10ac-1234-0 2048x1152 pt (2560x1440 px) @1.25x"
        );

        assert_eq!(
            format_power_setup(PowerState {
                on_battery: true,
                low_power: true,
                thermal: Thermal::Nominal,
            }),
            "power: battery true · low power true · thermal Nominal · flake scale 0.5"
        );

        let mut tracker = PauseEventTracker::default();
        tracker.reset(2, 0.25);
        let mut log = Vec::new();
        tracker.update(
            &[true, false],
            PanelState::Snowing,
            0.50,
            stats::CounterSnapshot {
                frames: 0,
                paused_ticks: 0,
                paused_frames: 0,
                ..Default::default()
            },
            |line| log.push(line),
        );
        assert_eq!(
            log,
            [
                "screen 0 resumed after 0.25 s · frames 0 · whole run: ticks while paused 0, frames while paused 0"
            ]
        );

        log.clear();
        tracker.update(
            &[false, false],
            PanelState::FullScreen,
            3.00,
            stats::CounterSnapshot {
                frames: 75,
                paused_ticks: 1,
                paused_frames: 0,
                ..Default::default()
            },
            |line| log.push(line),
        );
        assert_eq!(
            log,
            ["screen 0 stopped (Paused for full screen) · frames 75"]
        );

        log.clear();
        tracker.update(
            &[true, false],
            PanelState::Snowing,
            5.50,
            stats::CounterSnapshot {
                frames: 75,
                paused_ticks: 1,
                paused_frames: 0,
                ..Default::default()
            },
            |line| log.push(line),
        );
        assert_eq!(
            log,
            [
                "screen 0 resumed after 2.50 s · frames 75 · whole run: ticks while paused 1, frames while paused 0"
            ]
        );
    }

    #[test]
    fn game_pause_stops_every_monitor_and_follows_mac_status_precedence() {
        let primary = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let secondary = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let monitors = [primary, secondary];

        // A windowed game pauses every monitor, stops window tracking, keeps the 1 Hz backup poll
        // alive, reports "Paused for game" and shows the sleeping tray glyph even on battery.
        let battery = SystemState {
            power: PowerState {
                on_battery: true,
                low_power: false,
                thermal: Thermal::Nominal,
            },
            ..SystemState::default()
        };
        let windowed_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: true,
            system: battery,
            foreground: Some(Rect::new(100.0, 100.0, 1280.0, 720.0)),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(
            windowed_game,
            PauseDecision {
                active: vec![false, false],
                tracking_active: false,
                poll_fullscreen: true,
                state: PanelState::Game,
            }
        );
        assert_eq!(
            windowed_game.state.status(false, false).line(),
            "Paused for game"
        );
        assert!(windowed_game.state.sleeping(false));

        // Precedence matches macOS `pause::state`: Paused > Break > Game > Thermal > FullScreen.
        let fullscreen_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: true,
            system: SystemState {
                notification: NotificationState::RunningD3dFullScreen,
                ..SystemState::default()
            },
            foreground: Some(primary),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(fullscreen_game.state, PanelState::Game);
        assert!(fullscreen_game.poll_fullscreen);

        let thermal_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: true,
            system: SystemState {
                power: PowerState {
                    thermal: Thermal::Critical,
                    ..PowerState::default()
                },
                ..SystemState::default()
            },
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(thermal_game.state, PanelState::Game);
        assert!(!thermal_game.poll_fullscreen);

        let locked_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: true,
            system: SystemState {
                session_locked: true,
                ..SystemState::default()
            },
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(locked_game.state, PanelState::Game);
        assert!(!locked_game.poll_fullscreen);

        let break_and_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: true,
            game_active: true,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(break_and_game.state, PanelState::Break);
        assert!(!break_and_game.poll_fullscreen);

        let user_and_game = evaluate_pause(&PauseInputs {
            user_paused: true,
            on_break: false,
            game_active: true,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &[],
            screens_off: &[],
        });
        assert_eq!(user_and_game.state, PanelState::Paused);
        assert!(!user_and_game.poll_fullscreen);
    }

    #[test]
    fn per_screen_off_pauses_selected_monitors_and_matches_mac_precedence() {
        use effects_core::ipc::Command;

        let primary = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let secondary = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let monitors = [primary, secondary];
        let keys = ["10ac-a15b-1".to_owned(), "1e6d-5b7f-2".to_owned()];

        let mut settings = Settings::default();
        settings
            .apply(&Command::SetScreen {
                key: keys[0].clone(),
                on: false,
            })
            .unwrap();

        // Turning off one screen stops only that monitor; the other keeps snowing and tracking stays live.
        let one_off = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &settings.screens_off,
        });
        assert_eq!(
            one_off,
            PauseDecision {
                active: vec![false, true],
                tracking_active: true,
                poll_fullscreen: false,
                state: PanelState::Snowing,
            }
        );

        // Full-screen app covering the off screen does not stop the enabled screen.
        let fs_on_off_screen = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState {
                notification: NotificationState::RunningD3dFullScreen,
                ..SystemState::default()
            },
            foreground: Some(primary),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &settings.screens_off,
        });
        assert_eq!(
            fs_on_off_screen,
            PauseDecision {
                active: vec![false, true],
                tracking_active: true,
                poll_fullscreen: false,
                state: PanelState::Snowing,
            }
        );

        // Full-screen app covering the only enabled screen stops tracking, reports FullScreen and
        // enables 1 Hz polling.
        let fs_on_enabled_screen = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: Some(secondary),
            foreground_verified_non_fullscreen: true,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &settings.screens_off,
        });
        assert_eq!(
            fs_on_enabled_screen,
            PauseDecision {
                active: vec![false, false],
                tracking_active: false,
                poll_fullscreen: true,
                state: PanelState::FullScreen,
            }
        );

        // With one screen off and one enabled, global pauses (e.g. game) apply to the enabled screen.
        let one_off_game = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: true,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &settings.screens_off,
        });
        assert_eq!(
            one_off_game,
            PauseDecision {
                active: vec![false, false],
                tracking_active: false,
                poll_fullscreen: true,
                state: PanelState::Game,
            }
        );

        // Turning off every screen stops tracking and polling and reports "Off on every screen"
        // (matching macOS `pause::state`: OFF wins over thermal, user pause, break and game).
        settings
            .apply(&Command::SetScreen {
                key: keys[1].clone(),
                on: false,
            })
            .unwrap();
        for (user_paused, on_break, game_active, system) in [
            (false, false, false, SystemState::default()),
            (true, false, false, SystemState::default()),
            (false, true, false, SystemState::default()),
            (false, false, true, SystemState::default()),
            (
                false,
                false,
                false,
                SystemState {
                    power: PowerState {
                        thermal: Thermal::Critical,
                        ..PowerState::default()
                    },
                    ..SystemState::default()
                },
            ),
            (
                false,
                false,
                false,
                SystemState {
                    notification: NotificationState::PresentationMode,
                    ..SystemState::default()
                },
            ),
        ] {
            let all_off = evaluate_pause(&PauseInputs {
                user_paused,
                on_break,
                game_active,
                system,
                foreground: Some(primary),
                foreground_verified_non_fullscreen: true,
                monitors: &monitors,
                monitor_keys: &keys,
                screens_off: &settings.screens_off,
            });
            assert_eq!(
                all_off,
                PauseDecision {
                    active: vec![false, false],
                    tracking_active: false,
                    poll_fullscreen: false,
                    state: PanelState::Off,
                }
            );
        }

        // Tray status & sleeping glyph reflect "Off on every screen".
        let status = PanelState::Off.status(false, false);
        assert_eq!(status.line(), "Off on every screen");
        assert!(status.state.sleeping(false));
        let panel = build_panel_model(
            &settings,
            status,
            Event::Idle,
            false,
            false,
            false,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert_eq!(panel.status.line(), "Off on every screen");
        assert!(panel.tiles[2..].iter().all(|b| !b.enabled()));

        // Re-enabling a screen via `Command::SetScreen` restores snow on that display alone.
        settings
            .apply(&Command::SetScreen {
                key: keys[0].clone(),
                on: true,
            })
            .unwrap();
        let re_enabled = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &settings.screens_off,
        });
        assert_eq!(
            re_enabled,
            PauseDecision {
                active: vec![true, false],
                tracking_active: true,
                poll_fullscreen: false,
                state: PanelState::Snowing,
            }
        );

        // Unplugged screen keys in `screens_off` never pause connected monitors.
        let unplugged_only = vec!["disconnected-key".to_owned()];
        let unaffected = evaluate_pause(&PauseInputs {
            user_paused: false,
            on_break: false,
            game_active: false,
            system: SystemState::default(),
            foreground: None,
            foreground_verified_non_fullscreen: false,
            monitors: &monitors,
            monitor_keys: &keys,
            screens_off: &unplugged_only,
        });
        assert_eq!(unaffected.active, vec![true, true]);
        assert!(unaffected.tracking_active);
        assert_eq!(unaffected.state, PanelState::Snowing);
    }

    #[test]
    fn foreground_game_classifier_feeds_shared_rules_and_guards_parent_chains() {
        let entry = |pid, parent_pid, exe_name: &str| ProcessEntry {
            pid,
            parent_pid,
            exe_name: exe_name.to_owned(),
        };

        // Zero PID and own PID return false without querying the OS.
        assert!(!classify_foreground_game(
            0,
            42,
            |_| unreachable!(),
            || unreachable!(),
            |_| unreachable!(),
        ));
        assert!(!classify_foreground_game(
            42,
            42,
            |_| unreachable!(),
            || unreachable!(),
            |_| unreachable!(),
        ));

        // Steam library path resolves immediately without needing a ToolHelp snapshot.
        assert!(classify_foreground_game(
            100,
            42,
            |_| Some(r"C:\Program Files (x86)\Steam\steamapps\common\Hades\Hades.exe".into()),
            || unreachable!(),
            |_| unreachable!(),
        ));

        // Steam client and web helper are excluded immediately without a snapshot.
        for helper in [
            r"C:\Program Files (x86)\Steam\steam.exe",
            r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
        ] {
            assert!(
                !classify_foreground_game(
                    101,
                    42,
                    |_| Some(helper.into()),
                    || unreachable!(),
                    |_| unreachable!(),
                ),
                "{helper}"
            );
        }

        // Non-steamapps executable spawned within 4 hops of `steam.exe` is detected via `steam_child`.
        let steam_tree = vec![
            entry(10, 1, "steam.exe"),
            entry(20, 10, "launcher.exe"),
            entry(30, 20, "bootstrap.exe"),
            entry(40, 30, "wrapper.exe"),
            entry(50, 40, "game.exe"),
            entry(60, 50, "too_deep.exe"),
        ];
        assert!(classify_foreground_game(
            50,
            42,
            |_| Some(r"D:\Games\Wrapper\game.exe".into()),
            || steam_tree.clone(),
            |pid| Some(u64::from(pid) * 100),
        ));
        // 5 hops below `steam.exe` exceeds the 4-hop cap (matching macOS `games::steam_child`).
        assert!(!classify_foreground_game(
            60,
            42,
            |_| Some(r"D:\Games\Wrapper\too_deep.exe".into()),
            || steam_tree.clone(),
            |pid| Some(u64::from(pid) * 100),
        ));

        // Elevated Steam game whose image path cannot be read still matches via ToolHelp parent,
        // while an elevated `steamwebhelper.exe` under `steam.exe` stays excluded.
        let elevated_tree = vec![
            entry(10, 1, "steam.exe"),
            entry(70, 10, "anticheat_game.exe"),
            entry(71, 10, "steamwebhelper.exe"),
        ];
        assert!(classify_foreground_game(
            70,
            42,
            |_| None,
            || elevated_tree.clone(),
            |pid| (pid == 10).then_some(1_000),
        ));
        assert!(!classify_foreground_game(
            71,
            42,
            |_| None,
            || elevated_tree,
            |_| unreachable!(),
        ));

        // Reused parent PIDs (parent created after child) are rejected both directly and mid-chain.
        let reused = vec![
            entry(10, 1, "steam.exe"),
            entry(20, 10, "reused_mid.exe"),
            entry(30, 20, "notepad.exe"),
            entry(31, 10, "old_app.exe"),
        ];
        assert!(!classify_foreground_game(
            31,
            42,
            |_| Some(r"C:\Windows\notepad.exe".into()),
            || reused.clone(),
            |pid| match pid {
                31 => Some(500),
                10 => Some(900), // `steam.exe` started after `old_app.exe`
                _ => None,
            },
        ));
        assert!(!classify_foreground_game(
            30,
            42,
            |_| Some(r"C:\Windows\notepad.exe".into()),
            || reused,
            |pid| match pid {
                10 => Some(100),
                30 => Some(500),
                20 => Some(800), // intermediate PID reused after `notepad.exe`
                _ => None,
            },
        ));

        // Parent cycles and ordinary desktop apps return false without calling `created_ticks`.
        let cycle = vec![entry(80, 81, "a.exe"), entry(81, 80, "b.exe")];
        assert!(!classify_foreground_game(
            80,
            42,
            |_| Some(r"C:\Apps\a.exe".into()),
            || cycle,
            |_| unreachable!(),
        ));
        let desktop = vec![entry(2, 0, "explorer.exe"), entry(90, 2, "chrome.exe")];
        assert!(!classify_foreground_game(
            90,
            42,
            |_| Some(r"C:\Program Files\Chrome\chrome.exe".into()),
            || desktop,
            |_| unreachable!(),
        ));
    }

    #[test]
    fn foreground_tracker_queries_game_only_on_window_change_and_ignores_own_tray_menu() {
        let mut tracker = ForegroundTracker::default();
        let mut queries = 0usize;
        let game_rect = Some(Rect::new(0.0, 0.0, 1920.0, 1080.0));

        // First foreground window queries once.
        let first = tracker.update(
            ForegroundReading {
                hwnd_id: 100,
                pid: 500,
                iconic: false,
                rect: game_rect,
                verified_non_fullscreen: true,
            },
            42,
            |pid| {
                queries += 1;
                pid == 500
            },
        );
        assert_eq!(
            first,
            ForegroundUpdate {
                window_changed: true,
                rect_changed: true,
                ignored_own_process: false,
            }
        );
        assert_eq!(queries, 1);
        assert!(tracker.game);
        assert_eq!(tracker.rect, game_rect);
        assert!(tracker.verified_non_fullscreen);

        // Repeated ticks on the same window update the rect without re-querying process image.
        let resized = Some(Rect::new(100.0, 100.0, 1280.0, 720.0));
        let same = tracker.update(
            ForegroundReading {
                hwnd_id: 100,
                pid: 500,
                iconic: false,
                rect: resized,
                verified_non_fullscreen: true,
            },
            42,
            |_| unreachable!("same foreground window must not re-query process image"),
        );
        assert_eq!(
            same,
            ForegroundUpdate {
                window_changed: false,
                rect_changed: true,
                ignored_own_process: false,
            }
        );
        assert!(tracker.game);
        assert_eq!(tracker.rect, resized);

        let unchanged = tracker.update(
            ForegroundReading {
                hwnd_id: 100,
                pid: 500,
                iconic: false,
                rect: resized,
                verified_non_fullscreen: true,
            },
            42,
            |_| unreachable!("unchanged foreground window must not re-query process image"),
        );
        assert_eq!(
            unchanged,
            ForegroundUpdate {
                window_changed: false,
                rect_changed: false,
                ignored_own_process: false,
            }
        );

        // Opening our own tray menu (pid == own_pid) leaves game, rect and verified state intact.
        let tray = tracker.update(
            ForegroundReading {
                hwnd_id: 200,
                pid: 42,
                iconic: false,
                rect: None,
                verified_non_fullscreen: false,
            },
            42,
            |_| unreachable!("own process must not trigger game lookup"),
        );
        assert_eq!(
            tray,
            ForegroundUpdate {
                window_changed: false,
                rect_changed: false,
                ignored_own_process: true,
            }
        );
        assert!(tracker.game);
        assert_eq!(tracker.rect, resized);
        assert!(tracker.verified_non_fullscreen);

        // Minimizing the foreground game clears `game` without querying; restoring re-queries.
        tracker.update(
            ForegroundReading {
                hwnd_id: 100,
                pid: 500,
                iconic: true,
                rect: None,
                verified_non_fullscreen: true,
            },
            42,
            |_| unreachable!(),
        );
        assert!(!tracker.game);
        assert!(tracker.verified_non_fullscreen);
        tracker.update(
            ForegroundReading {
                hwnd_id: 100,
                pid: 500,
                iconic: false,
                rect: resized,
                verified_non_fullscreen: true,
            },
            42,
            |pid| {
                queries += 1;
                pid == 500
            },
        );
        assert_eq!(queries, 2);
        assert!(tracker.game);

        // Switching to a non-game window queries once and clears `game`.
        let browser = tracker.update(
            ForegroundReading {
                hwnd_id: 300,
                pid: 600,
                iconic: false,
                rect: resized,
                verified_non_fullscreen: true,
            },
            42,
            |pid| {
                queries += 1;
                pid == 500
            },
        );
        assert!(browser.window_changed);
        assert_eq!(queries, 3);
        assert!(!tracker.game);
        assert!(tracker.verified_non_fullscreen);

        // Clearing foreground (desktop / null HWND) clears `game` and verified state without querying.
        let none = tracker.update(ForegroundReading::default(), 42, |_| unreachable!());
        assert!(none.window_changed);
        assert!(!tracker.game);
        assert_eq!(tracker.rect, None);
        assert!(!tracker.verified_non_fullscreen);
    }

    #[test]
    fn game_cache_reuses_by_pid_and_creation_time_and_bounds_entries() {
        let mut cache = GameCache::default();
        let mut calls = 0usize;

        // Zero and own PID bypass creation-time and classifier lookups.
        assert!(!cache.lookup_or_classify(0, 42, |_| unreachable!(), |_| unreachable!()));
        assert!(!cache.lookup_or_classify(42, 42, |_| unreachable!(), |_| unreachable!()));

        // Cache hit on same (pid, created_ticks).
        assert!(!cache.lookup_or_classify(
            100,
            42,
            |_| Some(1_000),
            |t| {
                assert_eq!(t, Some(1_000));
                calls += 1;
                false
            }
        ));
        assert!(!cache.lookup_or_classify(100, 42, |_| Some(1_000), |_| unreachable!()));
        assert_eq!(calls, 1);

        // PID reuse (different creation timestamp) invalidates the cached entry.
        assert!(cache.lookup_or_classify(
            100,
            42,
            |_| Some(2_000),
            |t| {
                assert_eq!(t, Some(2_000));
                calls += 1;
                true
            }
        ));
        assert!(cache.lookup_or_classify(100, 42, |_| Some(2_000), |_| unreachable!()));
        assert_eq!(calls, 2);

        // Inaccessible process (no creation timestamp) is never cached.
        for _ in 0..2 {
            assert!(cache.lookup_or_classify(
                200,
                42,
                |_| None,
                |t| {
                    assert_eq!(t, None);
                    calls += 1;
                    true
                }
            ));
        }
        assert_eq!(calls, 4);

        // Cache stays bounded at GAME_CACHE_MAX and evicts the least-recently-used entry.
        for pid in 1_000..(1_000 + GAME_CACHE_MAX as u32 + 10) {
            cache.lookup_or_classify(pid, 42, |_| Some(u64::from(pid)), |_| false);
        }
        assert_eq!(cache.entries.len(), GAME_CACHE_MAX);
        assert!(!cache.entries.contains_key(&100));
    }

    #[test]
    fn wallpaper_timer_clamps_schedule_durations_and_disarms_without_next_change() {
        use std::time::Duration;

        assert_eq!(plan_wallpaper_timer(None), None);
        let tiny = NextChange {
            at: TimeOfDay::from_hm(6, 30).unwrap(),
            after: Duration::from_millis(1),
        };
        assert_eq!(plan_wallpaper_timer(Some(tiny)), Some(USER_TIMER_MIN));
        let normal = NextChange {
            at: TimeOfDay::from_hm(17, 30).unwrap(),
            after: Duration::from_secs(3_600),
        };
        assert_eq!(plan_wallpaper_timer(Some(normal)), Some(3_600_000));
        let huge = NextChange {
            at: TimeOfDay::from_hm(0, 0).unwrap(),
            after: Duration::from_secs(u64::from(USER_TIMER_MAX)),
        };
        assert_eq!(plan_wallpaper_timer(Some(huge)), Some(USER_TIMER_MAX));
    }

    #[test]
    fn wallpaper_lifecycle_applies_schedules_switches_restores_and_persists_before_write() {
        use crate::wallpaper::mock::{MockBackend, desk};
        use crate::wallpaper::{DWPOS_FILL_VAL, Library, Manager};

        let dir =
            std::env::temp_dir().join(format!("mistle-win-app-wallpaper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let wall_dir = dir.join("Wallpapers");
        std::fs::create_dir_all(&wall_dir).unwrap();
        std::fs::write(wall_dir.join("aurora-fjord-3840x2160-dawn.jpg"), b"dawn").unwrap();
        std::fs::write(wall_dir.join("aurora-fjord-3840x2160-night.jpg"), b"night").unwrap();
        std::fs::write(wall_dir.join("pine-valley-3840x2160.jpg"), b"pine").unwrap();
        std::fs::write(
            wall_dir.join("aurora-fjord-3840x2160.json"),
            r#"{
                "frames": [
                    { "file": "aurora-fjord-3840x2160-dawn.jpg", "from": "06:30" },
                    { "file": "aurora-fjord-3840x2160-night.jpg", "from": "17:30" }
                ]
            }"#,
        )
        .unwrap();
        let settings_path = dir.join("settings.json");

        let frame_a = PixelRect::new(0, 0, 1920, 1080);
        let frame_b = PixelRect::new(1920, 0, 3840, 1080);
        let target_a = MonitorTarget::new("mon-a", frame_a);
        let target_b = MonitorTarget::new("mon-b", frame_b);

        let backend = MockBackend::new(
            vec![
                desk("dev-a", Some(frame_a), Some(r"C:\orig-a.jpg")),
                desk("dev-b", Some(frame_b), Some(r"C:\orig-b.jpg")),
            ],
            0,
        );
        let mut manager = Manager::new(Library::load(wall_dir.clone()), backend);
        let mut settings = Settings::default();
        let morning = TimeOfDay::from_hm(9, 0).unwrap();
        let evening = TimeOfDay::from_hm(17, 30).unwrap();

        // 1. Startup with wallpaper off and no pending restore touches neither desktop nor disk.
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target_a),
            morning,
            WallpaperTime::Auto,
            |_| unreachable!("startup off must not persist"),
        )
        .unwrap();
        assert_eq!(timer, None);
        assert!(manager.backend().writes.borrow().is_empty());

        // 2. Failed checkpoint save aborts before touching the desktop or mutating settings.
        let failed = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target_a),
            morning,
            WallpaperTime::Auto,
            |_| Err("disk full".into()),
        );
        assert_eq!(failed, Err("disk full".into()));
        assert!(!settings.wallpaper);
        assert!(settings.wallpaper_before.0.is_empty());
        assert!(manager.backend().writes.borrow().is_empty());

        // The checkpoint was durable, but the second write could not publish the switch.
        let mut disk = settings.clone();
        let failed = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target_a),
            morning,
            WallpaperTime::Auto,
            |s| {
                if s.wallpaper {
                    return Err("disk full".into());
                }
                disk.clone_from(s);
                Ok(())
            },
        );
        assert_eq!(failed, Err("disk full".into()));
        assert_eq!(
            manager.backend().wp("dev-a").as_deref(),
            Some(r"C:\orig-a.jpg")
        );
        assert_eq!(*manager.backend().position.borrow(), 0);
        assert_eq!(disk, Settings::default());
        assert_eq!(settings, disk);

        let save_file = |s: &Settings| s.save(&settings_path).map_err(|e| e.to_string());
        // 3. Turning wallpaper on persists `wallpaper_before` BEFORE `SetWallpaper`, then saves
        // `wallpaper = true` and returns the next scheduled switch delay (09:00 -> 17:30 = 8.5h).
        let mut persisted = Vec::new();
        let timer = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target_a),
            morning,
            WallpaperTime::Auto,
            |s| {
                persisted.push((s.wallpaper, s.wallpaper_before.clone()));
                save_file(s)
            },
        )
        .unwrap();
        assert_eq!(timer, Some(30_600_000));
        assert_eq!(persisted.len(), 2);
        assert!(!persisted[0].0);
        assert_eq!(persisted[0].1.get("mon-a"), Some(r"C:\orig-a.jpg"));
        assert!(persisted[1].0);
        assert_eq!(persisted[1].1.get("mon-a"), Some(r"C:\orig-a.jpg"));
        assert_eq!(*manager.backend().position.borrow(), DWPOS_FILL_VAL);
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-dawn.jpg")
        );

        // 4. Scheduled timer fire at 17:30 switches monitor A to night and re-arms for 06:30 (13h).
        let timer = advance_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target_a),
            evening,
            WallpaperTime::Auto,
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(timer, Some(46_800_000));
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-night.jpg")
        );

        // 5. Screens changed adds monitor B -> remembers B's original before applying and leaves A's
        // original intact.
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(timer, Some(46_800_000));
        assert_eq!(
            settings.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );
        assert_eq!(
            settings.wallpaper_before.get("mon-b"),
            Some(r"C:\orig-b.jpg")
        );
        assert!(
            manager
                .backend()
                .wp("dev-b")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-night.jpg")
        );

        // 6. Missing scene is rejected without changing desktop or settings; switching to static
        // `pine-valley` updates both monitors, keeps originals, and disarms the timer.
        assert!(
            apply_wallpaper_command_with(
                &mut manager,
                &mut settings,
                &Command::SetWallpaperScene {
                    scene: "alpine-village".into(),
                },
                &[target_a.clone(), target_b.clone()],
                evening,
                WallpaperTime::Auto,
                &save_file,
            )
            .is_err()
        );
        // A failed scene switch must return to the last frame on both monitors.
        let pine = Command::SetWallpaperScene {
            scene: "pine-valley".into(),
        };
        let before = manager.backend().desktop.borrow().clone();
        let failed = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &pine,
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            |_| Err("disk full".into()),
        );
        assert_eq!(failed, Err("disk full".into()));
        assert_eq!(*manager.backend().desktop.borrow(), before);
        assert_eq!(settings.scene(), "aurora-fjord");
        let timer = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &pine,
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(timer, None);
        assert_eq!(settings.scene(), "pine-valley");
        assert_eq!(
            settings.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );
        assert_eq!(
            settings.wallpaper_before.get("mon-b"),
            Some(r"C:\orig-b.jpg")
        );

        // With pictures chosen by hand on every monitor, a new scene says why nothing would change.
        let shown = manager.backend().desktop.borrow().clone();
        for monitor in manager.backend().desktop.borrow_mut().iter_mut() {
            monitor.wallpaper = Some(r"C:\by-hand.jpg".into());
        }
        let refused = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaperScene {
                scene: "aurora-fjord".into(),
            },
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            &save_file,
        );
        assert_eq!(refused, Err(DIFFERENT.into()));
        assert_eq!(settings.scene(), "pine-valley");
        *manager.backend().desktop.borrow_mut() = shown;

        // Without the original files the switch still goes off, but the user hears about it.
        let mut off = settings.clone();
        let originals = [r"C:\orig-a.jpg", r"C:\orig-b.jpg"].map(str::to_owned);
        *manager.backend().gone.borrow_mut() = originals.to_vec();
        let refused = apply_wallpaper_command_with(
            &mut manager,
            &mut off,
            &Command::SetWallpaper { on: false },
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            |_| Ok(()),
        );
        assert_eq!(refused, Err(NOT_RESTORED.into()));
        assert!(!off.wallpaper && off.wallpaper_before == settings.wallpaper_before);

        // A picture whose file is already gone would be lost under ours, so it does not go on.
        let (gone, writes) = (r"C:\gone.jpg", manager.backend().writes.borrow().len());
        *manager.backend().gone.borrow_mut() = vec![gone.to_owned()];
        let shown = manager.backend().desktop.borrow().clone();
        manager.backend().desktop.borrow_mut()[1].wallpaper = Some(gone.into());
        let refused = apply_wallpaper_command_with(
            &mut manager,
            &mut off,
            &Command::SetWallpaper { on: true },
            &[target_a.clone(), target_b.clone()],
            evening,
            WallpaperTime::Auto,
            |_| panic!("saved"),
        );
        assert_eq!(refused, Err(NO_ORIGINAL.into()));
        assert!(!off.wallpaper && manager.backend().writes.borrow().len() == writes);
        *manager.backend().desktop.borrow_mut() = shown;

        // 7. Quit while monitor B is unplugged restores A, keeps `settings.wallpaper == true`, and
        // retains B in `wallpaper_before` on disk.
        restore_wallpaper_on_quit_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target_a),
            &save_file,
        )
        .unwrap();
        assert!(settings.wallpaper);
        assert_eq!(
            manager.backend().wp("dev-a").as_deref(),
            Some(r"C:\orig-a.jpg")
        );
        assert_eq!(settings.wallpaper_before.get("mon-a"), None);
        assert_eq!(
            settings.wallpaper_before.get("mon-b"),
            Some(r"C:\orig-b.jpg")
        );
        let disk = Settings::load(&settings_path);
        assert!(disk.wallpaper);
        assert_eq!(disk.wallpaper_before.get("mon-b"), Some(r"C:\orig-b.jpg"));

        // 8. Turning wallpaper off while B is unplugged restores nothing right now but persists
        // `wallpaper = false` and keeps B pending.
        let timer = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: false },
            std::slice::from_ref(&target_a),
            evening,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(timer, None);
        assert!(!settings.wallpaper);
        assert_eq!(
            settings.wallpaper_before.get("mon-b"),
            Some(r"C:\orig-b.jpg")
        );
        assert!(!Settings::load(&settings_path).wallpaper);

        // 9. Switching scene while off persists the scene without touching the desktop.
        let writes_before = manager.backend().writes.borrow().len();
        let timer = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaperScene {
                scene: "aurora-fjord".into(),
            },
            std::slice::from_ref(&target_a),
            evening,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(timer, None);
        assert_eq!(settings.scene(), "aurora-fjord");
        assert_eq!(manager.backend().writes.borrow().len(), writes_before);

        // 10. When B reconnects while wallpaper is off, `sync_wallpaper_with` completes the
        // deferred restore and clears `wallpaper_before` on disk.
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            &[target_a, target_b],
            evening,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(timer, None);
        assert_eq!(
            manager.backend().wp("dev-b").as_deref(),
            Some(r"C:\orig-b.jpg")
        );
        assert!(settings.wallpaper_before.0.is_empty());
        assert!(Settings::load(&settings_path).wallpaper_before.0.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_solid_colour_waits_until_winter_is_up_and_then_comes_back() {
        use crate::wallpaper::mock::{MockBackend, desk};
        use crate::wallpaper::{Backend, Library, Manager};

        let dir = std::env::temp_dir().join(format!("mistle-win-app-solid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pine-valley-3840x2160.jpg"), b"pine").unwrap();
        let frame = PixelRect::new(0, 0, 1920, 1080);
        let targets = &[MonitorTarget::new("mon-a", frame)];
        let backend = MockBackend::new(vec![desk("dev-a", Some(frame), Some(""))], 0);
        let mut manager = Manager::new(Library::load(dir.clone()), backend);
        let mut settings = Settings {
            wallpaper_scene: Some("pine-valley".into()),
            ..Default::default()
        };
        let (morning, auto) = (TimeOfDay::from_hm(9, 0).unwrap(), WallpaperTime::Auto);
        let saved = |_: &Settings| Ok(());
        let set = |manager: &mut Manager<_>, settings: &mut _, on| {
            let command = Command::SetWallpaper { on };
            apply_wallpaper_command_with(manager, settings, &command, targets, morning, auto, saved)
        };

        set(&mut manager, &mut settings, true).unwrap();
        let rest = Some(Duration::from_millis(400));
        manager.backend().settling.set(rest);
        assert_eq!(set(&mut manager, &mut settings, false), Ok(Some(400)));
        manager.backend().settle();
        let late =
            advance_wallpaper_with(&mut manager, &mut settings, targets, morning, auto, saved);
        assert_eq!(late, Ok(None));
        assert_eq!(manager.backend().wp("dev-a").as_deref(), Some(""));

        // No timer is left after a quit.
        set(&mut manager, &mut settings, true).unwrap();
        manager.backend().settling.set(rest);
        let quit = ExitKind::UserQuit;
        restore_wallpaper_on_exit_with(quit, &mut manager, &mut settings, targets, saved).unwrap();
        assert_eq!(manager.backend().wp("dev-a").as_deref(), Some(""));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quitting_takes_winter_down_beside_a_picture_that_comes_back_first() {
        use crate::wallpaper::mock::{MockBackend, WINDOWS_OWN, desk};
        use crate::wallpaper::{Library, Manager};

        let dir = std::env::temp_dir().join(format!("mistle-win-app-mixed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pine-valley-3840x2160.jpg"), b"pine").unwrap();
        let frames = [0, 1920].map(|x| PixelRect::new(x, 0, x + 1920, 1080));
        let targets = [("a", frames[0]), ("b", frames[1])];
        let desktop = targets.map(|(id, frame)| desk(id, Some(frame), Some("")));
        let targets = targets.map(|(id, frame)| MonitorTarget::new(id, frame));
        let mut manager = Manager::new(
            Library::load(dir.clone()),
            MockBackend::new(desktop.to_vec(), 0),
        );
        let mut settings = Settings {
            wallpaper_scene: Some("pine-valley".into()),
            ..Default::default()
        };
        let (morning, auto) = (TimeOfDay::from_hm(9, 0).unwrap(), WallpaperTime::Auto);
        let saved = |_: &Settings| Ok(());
        let set = |manager: &mut Manager<_>, settings: &mut _, on| {
            let command = Command::SetWallpaper { on };
            apply_wallpaper_command_with(
                manager, settings, &command, &targets, morning, auto, saved,
            )
            .unwrap()
        };

        // The second monitor gets a picture of its own while the colour is under winter.
        set(&mut manager, &mut settings, true);
        manager.backend().show("b", r"C:\mine.jpg");
        let rest = Some(Duration::from_millis(400));
        manager.backend().settling.set(rest);
        set(&mut manager, &mut settings, false);
        set(&mut manager, &mut settings, true);
        manager.backend().settles.set(rest);
        let quit = ExitKind::UserQuit;
        restore_wallpaper_on_exit_with(quit, &mut manager, &mut settings, &targets, saved).unwrap();
        let shown = ["a", "b"].map(|id| manager.backend().wp(id).unwrap());
        assert_eq!(shown, [WINDOWS_OWN, r"C:\mine.jpg"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wallpaper_restore_runs_on_user_quit_and_skips_session_ending() {
        use crate::wallpaper::mock::{MockBackend, desk};
        use crate::wallpaper::{Library, Manager};

        let dir = std::env::temp_dir().join(format!(
            "mistle-win-app-wallpaper-exit-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let wall_dir = dir.join("Wallpapers");
        std::fs::create_dir_all(&wall_dir).unwrap();
        std::fs::write(wall_dir.join("pine-valley-3840x2160.jpg"), b"pine").unwrap();
        let settings_path = dir.join("settings.json");

        let frame = PixelRect::new(0, 0, 1920, 1080);
        let target = MonitorTarget::new("mon-a", frame);
        let morning = TimeOfDay::from_hm(9, 0).unwrap();
        let backend = MockBackend::new(vec![desk("dev-a", Some(frame), Some(r"C:\orig-a.jpg"))], 0);
        let mut manager = Manager::new(Library::load(wall_dir), backend);
        let mut settings = Settings {
            wallpaper_scene: Some("pine-valley".into()),
            ..Default::default()
        };
        let save_file = |s: &Settings| s.save(&settings_path).map_err(|e| e.to_string());

        apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target),
            morning,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        let mistle_wall = manager.backend().wp("dev-a").unwrap();
        assert!(mistle_wall.ends_with("pine-valley-3840x2160.jpg"));
        assert!(settings.wallpaper);
        assert_eq!(
            settings.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );

        // Windows logoff/shutdown (`SessionEnding`) skips wallpaper restoration and persistence so
        // Mistle's wallpaper stays active across reboots with the original backup preserved.
        let writes_before = manager.backend().writes.borrow().len();
        restore_wallpaper_on_exit_with(
            ExitKind::SessionEnding,
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            |_| unreachable!("session ending must not persist wallpaper changes"),
        )
        .unwrap();
        assert_eq!(manager.backend().writes.borrow().len(), writes_before);
        assert_eq!(
            manager.backend().wp("dev-a").as_deref(),
            Some(mistle_wall.as_str())
        );
        assert!(settings.wallpaper);
        assert_eq!(
            settings.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );
        let disk = Settings::load(&settings_path);
        assert!(disk.wallpaper);
        assert_eq!(disk.wallpaper_before.get("mon-a"), Some(r"C:\orig-a.jpg"));

        // Next boot sync sees Mistle's wallpaper already active and keeps the user's original backup.
        sync_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            morning,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(
            settings.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );

        // Explicit user quit (`UserQuit`) restores the user's wallpaper and clears `wallpaper_before`.
        restore_wallpaper_on_exit_with(
            ExitKind::UserQuit,
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            &save_file,
        )
        .unwrap();
        assert_eq!(
            manager.backend().wp("dev-a").as_deref(),
            Some(r"C:\orig-a.jpg")
        );
        assert!(settings.wallpaper);
        assert!(settings.wallpaper_before.0.is_empty());
        let disk_after_quit = Settings::load(&settings_path);
        assert!(disk_after_quit.wallpaper);
        assert!(disk_after_quit.wallpaper_before.0.is_empty());

        // Turning wallpaper off via IPC continues to restore immediately and clear `wallpaper`.
        apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target),
            morning,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("pine-valley-3840x2160.jpg")
        );
        apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: false },
            std::slice::from_ref(&target),
            morning,
            WallpaperTime::Auto,
            &save_file,
        )
        .unwrap();
        assert_eq!(
            manager.backend().wp("dev-a").as_deref(),
            Some(r"C:\orig-a.jpg")
        );
        assert!(!settings.wallpaper);
        assert!(settings.wallpaper_before.0.is_empty());

        // The next launch shows the winter picture again, also when an older record stayed behind
        // because the user chose another picture by hand in between.
        let shown = |manager: &Manager<MockBackend>| manager.backend().wp("dev-a").unwrap();
        let launch = |manager: &mut Manager<_>, settings: &mut Settings| {
            sync_wallpaper_with(
                manager,
                settings,
                std::slice::from_ref(&target),
                morning,
                WallpaperTime::Auto,
                &save_file,
            )
            .unwrap();
        };
        settings.wallpaper = true;
        launch(&mut manager, &mut settings);
        assert_eq!(shown(&manager), mistle_wall);
        manager.backend().desktop.borrow_mut()[0].wallpaper = Some(r"C:\by-hand.jpg".into());
        launch(&mut manager, &mut settings);
        assert_eq!(shown(&manager), r"C:\by-hand.jpg");
        for on in [false, true] {
            apply_wallpaper_command_with(
                &mut manager,
                &mut settings,
                &Command::SetWallpaper { on },
                std::slice::from_ref(&target),
                morning,
                WallpaperTime::Auto,
                &save_file,
            )
            .unwrap();
        }
        for _ in 0..2 {
            assert_eq!(shown(&manager), mistle_wall);
            restore_wallpaper_on_exit_with(
                ExitKind::UserQuit,
                &mut manager,
                &mut settings,
                std::slice::from_ref(&target),
                &save_file,
            )
            .unwrap();
            assert_eq!(shown(&manager), r"C:\by-hand.jpg");
            settings = Settings::load(&settings_path);
            launch(&mut manager, &mut settings);
        }
        assert_eq!(shown(&manager), mistle_wall);
        assert_eq!(settings.wallpaper_before.0.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_overrides_are_shown_live_but_excluded_from_later_saves() {
        let dir = std::env::temp_dir().join(format!(
            "mistle-win-settings-overrides-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.set_density(1);
        disk.set_wind(0);
        disk.paused = true;
        disk.apply_at(
            &Command::StartBreak { minutes: 10 },
            Clock::new(UNIX_EPOCH, None),
        )
        .unwrap();
        disk.save(&path).unwrap();

        // Simulate CLI flags (`--fps 60 --density 3 --dock-support`) layered on top of disk.
        let mut live = Settings::load(&path);
        live.set_fps(60);
        live.set_density(3);
        live.dock_support = true;

        let mut store = SettingsStore::open(live, Some(path.clone()));
        assert!(store.settings_error.is_none());
        assert_eq!(
            (
                store.settings.fps(),
                store.settings.density(),
                store.settings.wind(),
                store.settings.dock_support
            ),
            (60, 3, 0, true)
        );
        // Opening never writes CLI overrides to disk.
        assert_eq!(Settings::load(&path), disk);

        // Expiring a break saves only `effects_break`, keeping CLI overrides out of disk.
        let now = Clock {
            unix_ms: 1_800_000_000_000,
            uptime_ms: Some(10_000),
        };
        assert!(store.check_break(now).ended);
        assert_eq!(store.settings.fps(), 60);
        disk.effects_break = None;
        assert_eq!(Settings::load(&path), disk);

        // A later user change saves to disk without the CLI overrides while keeping them live.
        store
            .apply_command(
                &Command::SetWind {
                    name: "Windy".into(),
                },
                now,
                None,
            )
            .unwrap();
        assert_eq!(
            (
                store.settings.fps(),
                store.settings.density(),
                store.settings.wind(),
                store.settings.dock_support
            ),
            (60, 3, 2, true)
        );
        disk.set_wind(2);
        assert_eq!(Settings::load(&path), disk);

        // Explicitly choosing the same density as the CLI override saves that choice alone.
        store
            .apply_command(
                &Command::SetDensity {
                    name: "Heavy".into(),
                },
                now,
                None,
            )
            .unwrap();
        disk.set_density(3);
        assert_eq!(Settings::load(&path), disk);
        assert_eq!(store.settings.fps(), 60);
        assert!(store.settings.dock_support);

        // Remembering twin displays saves `display_keys` without leaking overrides.
        let mut twin_a = sample_monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            96,
        );
        twin_a.display = Display {
            vendor: 1,
            model: 2,
            serial: 0,
            unit: 7,
            id: 93,
        };
        let mut twin_b = sample_monitor(
            2,
            PixelRect::new(1920, 0, 3840, 1080),
            PixelRect::new(1920, 0, 3840, 1080),
            96,
        );
        twin_b.display = Display {
            unit: 3,
            id: 55,
            ..twin_a.display
        };
        let first = store.remember_displays(&[], &[twin_a]);
        let both = store.remember_displays(&first.displays(), &[twin_b, twin_a]);
        assert!(both.changed);
        disk.display_keys = both.display_keys;
        assert_eq!(Settings::load(&path), disk);
        assert_eq!(store.settings.fps(), 60);

        // Wallpaper persistence saves only wallpaper fields, never CLI overrides.
        let mut selected = store.settings.clone();
        selected.wallpaper_scene = Some("pine-valley".into());
        persist_wallpaper_test(&mut store, &selected).unwrap();
        disk.wallpaper_scene = Some("pine-valley".into());
        assert_eq!(Settings::load(&path), disk);
        assert_eq!(store.settings.scene(), "pine-valley");
        assert_eq!(store.settings.fps(), 60);

        // Non-persisted commands leave the file untouched.
        let before_bytes = std::fs::read(&path).unwrap();
        for cmd in [
            Command::Refresh,
            Command::SetLaunchAtLogin { on: true },
            Command::Preview {
                density: Some("Very light".into()),
                wind: None,
            },
        ] {
            store.apply_command(&cmd, now, None).unwrap();
        }
        assert_eq!(std::fs::read(&path).unwrap(), before_bytes);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovered_profile_and_unrecoverable_file_match_mac_settings_rules() {
        let dir = std::env::temp_dir().join(format!(
            "mistle-win-settings-recovery-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        // Corrupt primary with valid backup: recovers, archives bad file, and excludes overrides.
        let recovered_dir = dir.join("backup");
        let path = recovered_dir.join("settings.json");
        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.wallpaper_before.remember("B", r"C:\before.jpg", false);
        disk.save(&path).unwrap();
        std::fs::write(&path, b"broken").unwrap();

        let mut live = Settings::load(&path);
        live.set_fps(60);
        let mut store = SettingsStore::open(live, Some(path.clone()));
        assert!(store.settings_error.is_none());
        assert_eq!(store.settings.wallpaper_before, disk.wallpaper_before);
        store.save(|s| s.set_wind(3)).unwrap();
        disk.set_wind(3);
        assert_eq!(Settings::load(&path), disk);
        assert_eq!(
            std::fs::read(recovered_dir.join("settings.corrupt-0")).unwrap(),
            b"broken"
        );

        // Unrecoverable file: error surfaces immediately and later writes never overwrite a file
        // repaired externally during this session.
        let broken_dir = dir.join("broken");
        let broken_path = broken_dir.join("settings.json");
        std::fs::create_dir_all(&broken_dir).unwrap();
        std::fs::write(&broken_path, r#"{"fps":"#).unwrap();
        let mut broken =
            SettingsStore::open(Settings::load(&broken_path), Some(broken_path.clone()));
        assert!(broken.settings_error.is_some());
        assert_eq!(
            PanelState::Snowing
                .status(broken.settings_error.is_some(), false)
                .line(),
            "Snowing. Settings not saved"
        );
        let err = broken.save(|s| s.toured = true).unwrap_err();
        assert_eq!(broken.settings_error.as_deref(), Some(err.as_str()));

        let restored = r#"{"fps":20,"wallpaper_before":[["B","C:\\original.jpg"]]}"#;
        std::fs::write(&broken_path, restored).unwrap();
        let now = Clock {
            unix_ms: 1_800_000_000_000,
            uptime_ms: Some(10_000),
        };
        assert!(
            broken
                .apply_command(
                    &Command::SetDensity {
                        name: "Moderate".into(),
                    },
                    now,
                    None,
                )
                .is_err()
        );
        // Live settings still reflect the user's choice even when saving is blocked.
        assert_eq!(broken.settings.density(), 2);
        let wallpaper_attempt = broken.settings.clone();
        assert!(persist_wallpaper_test(&mut broken, &wallpaper_attempt).is_err());
        broken.flush();
        assert_eq!(std::fs::read_to_string(&broken_path).unwrap(), restored);

        // Next launch recovers the repaired file and writes changes cleanly.
        let mut relaunched =
            SettingsStore::open(Settings::load(&broken_path), Some(broken_path.clone()));
        assert!(relaunched.settings_error.is_none());
        relaunched.save(|s| s.set_density(2)).unwrap();
        let after = Settings::load(&broken_path);
        assert_eq!((after.fps(), after.density()), (20, 2));
        assert_eq!(after.wallpaper_before.get("B"), Some(r"C:\original.jpg"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_save_retains_unsaved_changes_and_retries_without_overrides_or_failed_wallpaper() {
        let dir =
            std::env::temp_dir().join(format!("mistle-win-settings-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");

        let mut disk = Settings::default();
        disk.set_fps(20);
        disk.save(&path).unwrap();

        let mut live = disk.clone();
        live.set_fps(60);
        let mut store = SettingsStore::open(live, Some(path.clone()));
        assert_eq!(store.settings.fps(), 60);

        let partial = path.with_extension("partial");
        std::fs::create_dir(&partial).unwrap();
        let now = Clock {
            unix_ms: 1_800_000_000_000,
            uptime_ms: Some(10_000),
        };
        let message = store
            .apply_command(
                &Command::SetWind {
                    name: "Windy".into(),
                },
                now,
                None,
            )
            .unwrap_err();
        assert!(message.contains("Couldn't save"));
        assert_eq!(store.settings_error.as_deref(), Some(message.as_str()));
        assert_eq!(
            PanelState::Paused
                .status(store.settings_error.is_some(), false)
                .line(),
            "Paused. Settings not saved"
        );
        assert_eq!(Settings::load(&path), disk);

        // Failed wallpaper persist does not mutate live settings or queue wallpaper into `saved`.
        let original = store.settings.clone();
        let mut attempt = original.clone();
        attempt.wallpaper = true;
        attempt.wallpaper_scene = Some("pine-valley".into());
        attempt.wallpaper_before.remember("A", r"C:\a.jpg", false);
        assert!(persist_wallpaper_test(&mut store, &attempt).is_err());
        assert_eq!(store.settings, original);

        // Once unblocked, the next save writes both the previously failed wind and the new density
        // without the CLI override or the aborted wallpaper change.
        std::fs::remove_dir(&partial).unwrap();
        store
            .apply_command(
                &Command::SetDensity {
                    name: "Heavy".into(),
                },
                now,
                None,
            )
            .unwrap();
        assert_eq!(store.settings_error, None);
        let after = Settings::load(&path);
        assert_eq!((after.fps(), after.wind(), after.density()), (20, 2, 3));
        assert!(!after.wallpaper);
        assert!(after.wallpaper_before.0.is_empty());
        assert_eq!(after.wallpaper_scene, None);

        // Flush retries a single failed save cleanly on shutdown.
        std::fs::create_dir(&partial).unwrap();
        assert!(store.save(|s| s.set_wind(3)).is_err());
        assert!(store.settings_error.is_some());
        std::fs::remove_dir(&partial).unwrap();
        store.flush();
        assert!(store.settings_error.is_none());
        assert_eq!(Settings::load(&path).wind(), 3);
        assert_eq!(Settings::load(&path).fps(), 20);

        // Measurement mode (`path: None`) never writes and rejects wallpaper persistence.
        let mut measuring = SettingsStore::open(Settings::default(), None);
        assert!(!measuring.is_saving());
        assert!(measuring.settings_error.is_none());
        measuring
            .apply_command(
                &Command::SetDensity {
                    name: "Heavy".into(),
                },
                now,
                None,
            )
            .unwrap();
        assert!(persist_wallpaper_test(&mut measuring, &Settings::default()).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn console_attach_plan_attaches_only_when_needed_and_preserves_redirected_streams() {
        assert_eq!(
            plan_console_attach(false, false),
            ConsolePlan {
                attach: true,
                restore_stdout: false,
                restore_stderr: false,
            }
        );
        assert_eq!(
            plan_console_attach(true, false),
            ConsolePlan {
                attach: true,
                restore_stdout: true,
                restore_stderr: false,
            }
        );
        assert_eq!(
            plan_console_attach(false, true),
            ConsolePlan {
                attach: true,
                restore_stdout: false,
                restore_stderr: true,
            }
        );
        assert_eq!(
            plan_console_attach(true, true),
            ConsolePlan {
                attach: false,
                restore_stdout: false,
                restore_stderr: false,
            }
        );
    }

    #[test]
    fn a_pending_startup_task_change_keeps_its_client_until_windows_replies() {
        let mut state = LoginState::default();
        state.reserve_change(Some(1)).unwrap();
        assert!(state.reserve_change(Some(2)).is_err());
        assert_eq!(state.client.take(), Some(1));
        state.reserve_change(Some(2)).unwrap();
    }

    #[test]
    fn login_state_and_slot_handle_measurement_skip_ordering_approval_and_shutdown() {
        let mut state = LoginState::default();
        assert_eq!(
            state.protocol_status(),
            ProtocolStatus {
                launch_at_login: false,
                launch_at_login_available: false,
                launch_at_login_requires_approval: None,
            }
        );

        // Measurement mode skips launch-at-login requests entirely.
        assert_eq!(state.begin(false, None), None);

        let slot = LoginSlot::new();
        let mut posts = 0usize;

        // Startup query (`seq = 1`) reports disabled-but-available.
        let seq1 = state.begin(true, None).unwrap();
        // A refresh while the first query is still waiting shares its reply.
        assert_eq!(state.begin(true, None), None);
        assert_eq!(seq1, 1);
        let disabled = Login {
            enabled: false,
            requires_approval: false,
        };
        assert!(slot.deliver(
            LoginOutcome {
                seq: seq1,
                change: None,
                result: Ok(Some(disabled)),
            },
            || posts += 1,
        ));
        assert_eq!(posts, 1);
        assert_eq!(state.finish(slot.take().unwrap()), Ok(true));
        assert_eq!(
            state.protocol_status(),
            ProtocolStatus {
                launch_at_login: false,
                launch_at_login_available: true,
                launch_at_login_requires_approval: Some(false),
            }
        );

        // Two overlapping requests: newer (`seq3`) supersedes older (`seq2`) in the single slot,
        // and an even older stale completion is rejected without posting or mutating state.
        let seq2 = state.begin(true, Some(false)).unwrap();
        let seq3 = state.begin(true, Some(true)).unwrap();
        let enabled = Login {
            enabled: true,
            requires_approval: false,
        };
        assert!(slot.deliver(
            LoginOutcome {
                seq: seq3,
                change: Some(true),
                result: Ok(Some(enabled)),
            },
            || posts += 1,
        ));
        assert!(!slot.deliver(
            LoginOutcome {
                seq: seq2,
                change: Some(false),
                result: Ok(Some(disabled)),
            },
            || posts += 1,
        ));
        assert_eq!(posts, 2);
        assert_eq!(state.finish(slot.take().unwrap()), Ok(true));
        assert_eq!(
            state.protocol_status(),
            ProtocolStatus {
                launch_at_login: true,
                launch_at_login_available: true,
                launch_at_login_requires_approval: Some(false),
            }
        );
        // Late delivery of stale `seq2` after slot drain is also ignored (including errors).
        assert_eq!(
            state.finish(LoginOutcome {
                seq: seq2,
                change: Some(false),
                result: Err("stale error".into()),
            }),
            Ok(false)
        );
        assert!(state.protocol_status().launch_at_login);

        // Error on current request logs a clear message and preserves the last known state.
        let seq4 = state.begin(true, Some(false)).unwrap();
        let err = state
            .finish(LoginOutcome {
                seq: seq4,
                change: Some(false),
                result: Err("access denied".into()),
            })
            .unwrap_err();
        assert_eq!(err, "Launch at login update failed: access denied");
        assert!(state.protocol_status().launch_at_login);

        // `DisabledByUser` surfaces `requires_approval: Some(true)`; policy-disabled maps to `None`.
        let seq5 = state.begin(true, Some(true)).unwrap();
        assert_eq!(
            state.finish(LoginOutcome {
                seq: seq5,
                change: Some(true),
                result: Ok(Some(Login {
                    enabled: false,
                    requires_approval: true,
                })),
            }),
            Ok(true)
        );
        assert_eq!(
            state.protocol_status(),
            ProtocolStatus {
                launch_at_login: false,
                launch_at_login_available: true,
                launch_at_login_requires_approval: Some(true),
            }
        );
        let seq6 = state.begin(true, None).unwrap();
        assert_eq!(
            state.finish(LoginOutcome {
                seq: seq6,
                change: None,
                result: Ok(None),
            }),
            Ok(true)
        );
        assert_eq!(
            state.protocol_status(),
            ProtocolStatus {
                launch_at_login: false,
                launch_at_login_available: false,
                launch_at_login_requires_approval: None,
            }
        );

        // Closing the slot on shutdown drops queued outcomes and rejects late WinRT deliveries.
        let seq7 = state.begin(true, None).unwrap();
        assert!(slot.deliver(
            LoginOutcome {
                seq: seq7,
                change: None,
                result: Ok(Some(enabled)),
            },
            || posts += 1,
        ));
        slot.close();
        assert_eq!(slot.take(), None);
        assert!(!slot.deliver(
            LoginOutcome {
                seq: seq7 + 1,
                change: None,
                result: Ok(Some(enabled)),
            },
            || posts += 1,
        ));
        assert_eq!(posts, 3);
    }

    #[test]
    fn an_installer_closing_mistle_is_a_quit_and_a_logoff_is_not() {
        for (lparam, exit) in [
            (0x1, ExitKind::UserQuit),
            (0x4000_0001, ExitKind::UserQuit),
            (0, ExitKind::SessionEnding),
            (0x4000_0000, ExitKind::SessionEnding),
            (0x8000_0000_u32 as i32 as isize, ExitKind::SessionEnding),
            (0x8000_0001_u32 as i32 as isize, ExitKind::SessionEnding),
        ] {
            assert_eq!(ExitKind::from_end_session(lparam), exit, "{lparam:#x}");
        }
    }

    #[test]
    fn deferred_ui_events_hold_wallpaper_work_while_busy() {
        let mut deferred = DeferredUiEvents::new();
        assert!(deferred.is_empty());

        deferred.sync_system = true;
        deferred.screens_changed = true;
        deferred.time_changed = true;
        deferred.record_quit(ExitKind::UserQuit);
        deferred.device_lost = true;
        deferred.tracking_update = true;
        deferred.login_result = true;
        deferred.sync_wallpaper = true;
        deferred.advance_wallpaper = true;
        deferred.render_events = true;
        assert!(!deferred.is_empty());

        // While a COM wallpaper call is in flight, non-wallpaper events drain and wallpaper ops stay
        // queued, as does a quit that has to put the user's picture back.
        let ready = deferred.take_ready(true);
        assert!(ready.sync_system);
        assert!(ready.screens_changed);
        assert!(ready.time_changed);
        assert_eq!(ready.quit_requested, None);
        assert!(ready.device_lost);
        assert!(ready.tracking_update);
        assert!(ready.login_result);
        assert!(ready.render_events);
        assert!(!ready.sync_wallpaper);
        assert!(!ready.advance_wallpaper);

        assert!(!deferred.is_empty());
        assert!(deferred.take_ready(true).is_empty());
        let after = deferred.take_ready(false);
        assert!(after.sync_wallpaper);
        assert!(after.advance_wallpaper);
        assert_eq!(after.quit_requested, Some(ExitKind::UserQuit));
        assert!(deferred.is_empty());

        // Deferred shutdown preserves `SessionEnding`, and OS session ending wins over `UserQuit`
        // regardless of arrival order.
        deferred.record_quit(ExitKind::SessionEnding);
        assert_eq!(deferred.quit_requested, Some(ExitKind::SessionEnding));
        deferred.record_quit(ExitKind::UserQuit);
        assert_eq!(deferred.quit_requested, Some(ExitKind::SessionEnding));
        assert_eq!(
            deferred.take_ready(true).quit_requested,
            Some(ExitKind::SessionEnding)
        );
        assert!(deferred.is_empty());

        deferred.record_quit(ExitKind::UserQuit);
        deferred.record_quit(ExitKind::SessionEnding);
        assert_eq!(
            deferred.take_ready(false).quit_requested,
            Some(ExitKind::SessionEnding)
        );
        assert!(deferred.is_empty());
    }

    #[test]
    fn framed_maximised_helper_excludes_normal_maximised_windows_and_keeps_fullscreen() {
        const WS_BORDER: u32 = 0x0080_0000;
        const WS_DLGFRAME: u32 = 0x0040_0000;
        const WS_THICKFRAME: u32 = 0x0004_0000;
        const WS_POPUP: u32 = 0x8000_0000;
        const WS_VISIBLE: u32 = 0x1000_0000;
        const WS_MAXIMIZE: u32 = crate::geometry::WS_MAXIMIZE;

        // Normal maximized window with caption and sizing frame is excluded from fullscreen check.
        assert!(is_framed_maximised(
            WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME
        ));
        assert!(is_framed_maximised(WS_MAXIMIZE | WS_CAPTION | WS_VISIBLE));

        // Borderless maximized window without caption is still treated as potential fullscreen.
        assert!(!is_framed_maximised(WS_MAXIMIZE | WS_POPUP));
        assert!(!is_framed_maximised(WS_MAXIMIZE | WS_BORDER));
        assert!(!is_framed_maximised(WS_MAXIMIZE | WS_DLGFRAME));

        // F11 captionless fullscreen window and normal unmaximized framed windows are not excluded.
        assert!(!is_framed_maximised(WS_POPUP | WS_VISIBLE));
        assert!(!is_framed_maximised(
            WS_CAPTION | WS_THICKFRAME | WS_VISIBLE
        ));
        assert!(!is_framed_maximised(0));
    }

    #[test]
    fn taskbar_update_refreshes_resolved_monitor_work_areas_before_planning_specs() {
        let frame = PixelRect::new(0, 0, 1920, 1080);
        let docked_work = PixelRect::new(0, 0, 1920, 1032);
        let top_work = PixelRect::new(0, 48, 1920, 1080);
        let bottom_bar = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 1032, 1920, 1080),
            auto_hide: false,
        };
        let hidden_bar = Taskbar {
            auto_hide: true,
            ..bottom_bar
        };
        let top_bar = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Top,
            rect: PixelRect::new(0, 0, 1920, 48),
            auto_hide: false,
        };

        // Start with auto-hide enabled: work_area == frame and taskbar surface is None.
        let before = DisplayLayout {
            monitors: vec![sample_monitor(1, frame, frame, 96)],
            taskbars: vec![hidden_bar],
        };
        let mut resolved = vec![KeyedMonitor {
            monitor: before.monitors[0],
            key: "primary".into(),
        }];
        assert_eq!(
            plan_monitor_specs(&resolved, &before.taskbars, true)[0].taskbar,
            None
        );

        // Turning auto-hide off shrinks work_area at the bottom; updating resolved monitors first
        // yields the new bottom taskbar surface instead of None from stale work_area.
        let after_docked = DisplayLayout {
            monitors: vec![sample_monitor(1, frame, docked_work, 96)],
            taskbars: vec![bottom_bar],
        };
        assert_eq!(
            plan_layout_change(&before, &after_docked),
            LayoutAction::UpdateTaskbars
        );
        assert!(update_resolved_monitors(
            &mut resolved,
            &after_docked.monitors
        ));
        assert_eq!(
            plan_monitor_specs(&resolved, &after_docked.taskbars, true)[0].taskbar,
            Some(Rect::new(0.0, 1032.0, 1920.0, 48.0))
        );
        assert_eq!(
            plan_monitor_specs(&resolved, &after_docked.taskbars, false)[0].taskbar,
            None
        );

        // Moving taskbar to top clears the surface, then moving it back to bottom restores it.
        let at_top = DisplayLayout {
            monitors: vec![sample_monitor(1, frame, top_work, 96)],
            taskbars: vec![top_bar],
        };
        assert_eq!(
            plan_layout_change(&after_docked, &at_top),
            LayoutAction::UpdateTaskbars
        );
        assert!(update_resolved_monitors(&mut resolved, &at_top.monitors));
        assert_eq!(
            plan_monitor_specs(&resolved, &at_top.taskbars, true)[0].taskbar,
            None
        );

        assert_eq!(
            plan_layout_change(&at_top, &after_docked),
            LayoutAction::UpdateTaskbars
        );
        assert!(update_resolved_monitors(
            &mut resolved,
            &after_docked.monitors
        ));
        assert_eq!(
            plan_monitor_specs(&resolved, &after_docked.taskbars, true)[0].taskbar,
            Some(Rect::new(0.0, 1032.0, 1920.0, 48.0))
        );

        // Mismatched monitor count or handle leaves resolved untouched and falls back to rebuild.
        let snapshot = resolved.clone();
        assert!(!update_resolved_monitors(&mut resolved, &[]));
        assert!(!update_resolved_monitors(
            &mut resolved,
            &[sample_monitor(2, frame, frame, 96)]
        ));
        assert_eq!(resolved, snapshot);
    }

    #[test]
    fn a_wallpaper_that_did_not_work_out_is_tried_again_while_it_matters() {
        let failed = || Err("COM transient error".into());
        let retry = Some(WALLPAPER_RETRY_MS);
        for (result, wanted, next) in [
            (Ok(Some(12_345)), true, Some(12_345)),
            (Ok(Some(12_345)), false, Some(12_345)),
            (Ok(None), true, None),
            (Ok(None), false, None),
            (failed(), true, retry),
            (failed(), false, None),
        ] {
            assert_eq!(resolve_wallpaper_timer(&result, wanted), next);
        }

        let mut opening = WALLPAPER_OPENING;
        let waits: Vec<_> = (0..9)
            .map(|_| wallpaper_open_delay_ms(&mut opening).map(|ms| ms / 1_000))
            .collect();
        assert_eq!(waits[..7], [2, 4, 8, 16, 32, 60, 60].map(Some));
        assert_eq!(waits[7..], [None, None]);
    }

    #[test]
    fn apply_recipe_changes_wallpaper_scene_first_and_stays_atomic_on_failure() {
        use crate::wallpaper::mock::{MockBackend, desk};
        use crate::wallpaper::{Library, Manager};

        let dir =
            std::env::temp_dir().join(format!("mistle-win-app-recipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let wall_dir = dir.join("Wallpapers");
        std::fs::create_dir_all(&wall_dir).unwrap();
        std::fs::write(wall_dir.join("aurora-fjord-3840x2160-dawn.jpg"), b"dawn").unwrap();
        std::fs::write(wall_dir.join("aurora-fjord-3840x2160-night.jpg"), b"night").unwrap();
        std::fs::write(wall_dir.join("pine-valley-3840x2160.jpg"), b"pine").unwrap();
        std::fs::write(
            wall_dir.join("aurora-fjord-3840x2160.json"),
            r#"{
                "frames": [
                    { "file": "aurora-fjord-3840x2160-dawn.jpg", "from": "06:30" },
                    { "file": "aurora-fjord-3840x2160-night.jpg", "from": "17:30" }
                ]
            }"#,
        )
        .unwrap();

        let path = dir.join("settings.json");
        let frame = PixelRect::new(0, 0, 1920, 1080);
        let target = MonitorTarget::new("mon-a", frame);
        let morning = TimeOfDay::from_hm(9, 0).unwrap();
        let now = Clock::new(UNIX_EPOCH, None);

        let initial = Settings {
            wallpaper: true,
            wallpaper_scene: Some("pine-valley".into()),
            ..Default::default()
        };
        initial.save(&path).unwrap();

        let mut store = SettingsStore::open(initial, Some(path.clone()));
        let mut manager = Manager::new(
            Library::load(wall_dir),
            MockBackend::new(vec![desk("dev-a", Some(frame), Some(r"C:\orig-a.jpg"))], 0),
        );

        let apply_recipe = |store: &mut SettingsStore,
                            manager: Option<&mut Manager<MockBackend>>,
                            code: &str|
         -> Result<Option<Option<u32>>, String> {
            let mut timer = None;
            if let Some(scene_cmd) = recipe_scene_command(&store.settings, code)? {
                let manager = manager.ok_or("Desktop wallpaper control is unavailable.")?;
                let mode = store.wallpaper_time();
                let ms = store.run_wallpaper(|settings, persist| {
                    apply_wallpaper_command_with(
                        manager,
                        settings,
                        &scene_cmd,
                        std::slice::from_ref(&target),
                        morning,
                        mode,
                        persist,
                    )
                })?;
                timer = Some(ms);
            }
            store.apply_command(
                &Command::ApplyRecipe {
                    code: code.to_owned(),
                },
                now,
                Some(1),
            )?;
            Ok(timer)
        };

        // Invalid code fails before touching wallpaper or settings.
        assert!(recipe_scene_command(&store.settings, "not-a-recipe").is_err());

        // Start a preview so we can verify failed ApplyRecipe leaves both settings and preview intact.
        store
            .apply_command(
                &Command::Preview {
                    density: Some("Very light".into()),
                    wind: None,
                },
                now,
                Some(1),
            )
            .unwrap();
        let before = store.settings.clone();

        // 1. Missing scene fails atomically without mutating snow settings, preview, or disk.
        let mut missing_scene = Recipe::of(&before);
        missing_scene.density = "Heavy".into();
        missing_scene.scene = "alpine-village".into();
        let err = apply_recipe(&mut store, Some(&mut manager), &missing_scene.code()).unwrap_err();
        assert!(err.contains("missing"));
        assert_eq!(store.settings, before);
        assert!(store.preview.is_some());
        assert_eq!(Settings::load(&path), before);

        // 2. Backend write failure on a valid different scene also leaves snow settings untouched.
        let mut fjord = Recipe::of(&before);
        fjord.density = "Heavy".into();
        fjord.scene = "aurora-fjord".into();
        manager.backend().fail("dev-a", None);
        assert!(apply_recipe(&mut store, Some(&mut manager), &fjord.code()).is_err());
        assert_eq!(store.settings.density(), before.density());
        assert_eq!(store.settings.scene(), "pine-valley");
        assert!(store.preview.is_some());

        // 3. Succeeding scene switch updates desktop, returns scheduled timer, applies snow, clears preview.
        manager.backend().fail_rules.borrow_mut().clear();
        let timer = apply_recipe(&mut store, Some(&mut manager), &fjord.code()).unwrap();
        assert_eq!(timer, Some(Some(30_600_000)));
        assert_eq!(store.settings.scene(), "aurora-fjord");
        assert_eq!(store.settings.density(), 3);
        assert!(store.preview.is_none());
        assert!(
            manager.backend().desktop.borrow()[0]
                .wallpaper
                .as_deref()
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-dawn.jpg")
        );
        let disk = Settings::load(&path);
        assert_eq!(disk.scene(), "aurora-fjord");
        assert_eq!(disk.density(), 3);

        // 4. Same-scene recipe does not need wallpaper control and updates snow settings directly.
        let mut same_scene = Recipe::of(&store.settings);
        same_scene.density = "Light".into();
        assert_eq!(
            recipe_scene_command(&store.settings, &same_scene.code()).unwrap(),
            None
        );
        assert_eq!(
            apply_recipe(&mut store, None, &same_scene.code()).unwrap(),
            None
        );
        assert_eq!(store.settings.density(), 1);
        assert_eq!(store.settings.scene(), "aurora-fjord");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_settings_store_defaults_dock_support_on_and_preserves_opt_out_and_reset_effects() {
        let dir = std::env::temp_dir().join(format!(
            "mistle-win-dock-default-store-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let now = Clock::new(UNIX_EPOCH, None);

        // Fresh Windows profile: both live settings and `saved` start with `dock_support = true`,
        // so the first unrelated edit persists `dock_support: true` instead of flipping it off.
        let live = Settings::load_with_dock_default(&path, true);
        assert!(live.dock_support);
        let mut store = SettingsStore::open(live, Some(path.clone()));
        store
            .apply_command(
                &Command::SetDensity {
                    name: "Heavy".into(),
                },
                now,
                None,
            )
            .unwrap();
        assert!(store.settings.dock_support);
        assert_eq!(
            state_inputs(&store).build().dock_support,
            DockSupport::Exact
        );
        let disk = Settings::try_load_with_dock_default(&path, true).unwrap();
        assert!(disk.dock_support);
        assert_eq!(disk.density(), 3);

        // `ResetEffects` resets only the look of effects and preserves `dock_support = true`.
        store
            .apply_command(&Command::ResetEffects, now, None)
            .unwrap();
        assert!(store.settings.dock_support);
        assert_eq!(store.settings.density(), effects_core::DEFAULT_DENSITY);
        assert!(
            Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );

        // Turning taskbar support off via tray (`Action::Dock`) or IPC persists `"dock_support": false`.
        let toggle_off = Action::Dock.command(&store.settings).unwrap();
        assert_eq!(toggle_off, Command::SetDockSupport { on: false });
        store.apply_command(&toggle_off, now, None).unwrap();
        assert!(!store.settings.dock_support);
        assert_eq!(state_inputs(&store).build().dock_support, DockSupport::Off);
        assert!(
            !Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );

        // Reopening on Windows honors explicit `"dock_support": false` across unrelated edits and `ResetEffects`.
        let reopened_live = Settings::load_with_dock_default(&path, true);
        assert!(!reopened_live.dock_support);
        let mut reopened = SettingsStore::open(reopened_live, Some(path.clone()));
        reopened
            .apply_command(
                &Command::SetWind {
                    name: "Windy".into(),
                },
                now,
                None,
            )
            .unwrap();
        reopened
            .apply_command(&Command::ResetEffects, now, None)
            .unwrap();
        assert!(!reopened.settings.dock_support);
        assert!(
            !Settings::try_load_with_dock_default(&path, true)
                .unwrap()
                .dock_support
        );

        // Legacy profile on disk omitting `dock_support` defaults `saved.dock_support` to `true`.
        let legacy_path = dir.join("legacy.json");
        std::fs::write(&legacy_path, r#"{"fps":60}"#).unwrap();
        let legacy_live = Settings::load_with_dock_default(&legacy_path, true);
        assert!(legacy_live.dock_support);
        let mut legacy_store = SettingsStore::open(legacy_live, Some(legacy_path.clone()));
        legacy_store
            .apply_command(&Command::SetFps { fps: 30 }, now, None)
            .unwrap();
        assert!(
            Settings::try_load_with_dock_default(&legacy_path, true)
                .unwrap()
                .dock_support
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_state_populates_wallpaper_motion_scenes_from_available_scenes() {
        let store = SettingsStore::open(Settings::default(), None);
        let available = vec![
            "aurora-fjord".to_owned(),
            "unknown-static-scene".to_owned(),
            "pine-valley".to_owned(),
            "lantern-bridge".to_owned(),
        ];
        let state = StateInputs {
            wallpaper_scenes: &available,
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(
            state.wallpaper_motion_scenes,
            Some(vec![
                "aurora-fjord".to_owned(),
                "pine-valley".to_owned(),
                "lantern-bridge".to_owned(),
            ])
        );

        let empty_state = state_inputs(&store).build();
        assert_eq!(empty_state.wallpaper_motion_scenes, Some(Vec::new()));

        let disabled_motion_state = StateInputs {
            wallpaper_scenes: &available,
            motion_available: false,
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(
            disabled_motion_state.wallpaper_motion_scenes,
            Some(Vec::new())
        );
    }

    #[test]
    fn wallpaper_setting_change_detects_spi_and_modern_win11_desktop_broadcasts() {
        assert!(is_wallpaper_setting_change(
            SPI_SETDESKWALLPAPER_ACTION,
            None
        ));
        assert!(is_wallpaper_setting_change(
            SPI_SETDESKWALLPAPER_ACTION,
            Some("Control Panel\\Desktop")
        ));
        assert!(is_wallpaper_setting_change(
            0,
            Some("Control Panel\\Desktop")
        ));
        assert!(is_wallpaper_setting_change(
            0,
            Some("control panel\\desktop")
        ));
        assert!(is_wallpaper_setting_change(
            0,
            Some("CONTROL PANEL\\DESKTOP")
        ));

        assert!(!is_wallpaper_setting_change(0, None));
        assert!(!is_wallpaper_setting_change(0, Some("WindowMetrics")));
        assert!(!is_wallpaper_setting_change(0, Some("ImmersiveColorSet")));
        assert!(!is_wallpaper_setting_change(
            0,
            Some("Control Panel\\Desktop\\WindowMetrics")
        ));
        assert!(!is_wallpaper_setting_change(
            0x002F,
            Some("Control Panel\\Desktop")
        ));
    }

    #[test]
    fn build_motion_state_gates_per_monitor_and_respects_preview_power_and_ownership() {
        use effects_core::MotionLevel;

        let f1 = PixelRect::new(0, 0, 1920, 1080);
        let f2 = PixelRect::new(1920, 0, 4480, 1440);
        let f3 = PixelRect::new(4480, 0, 7920, 1440);
        let monitors = vec![
            KeyedMonitor {
                monitor: sample_monitor(1, f1, f1, 96),
                key: "mon-a".into(),
            },
            KeyedMonitor {
                monitor: sample_monitor(2, f2, f2, 96),
                key: "mon-b".into(),
            },
            KeyedMonitor {
                monitor: sample_monitor(3, f3, f3, 96),
                key: "mon-c".into(),
            },
        ];
        // Simulate mon-b failing overlay creation so overlay_keys has a gap.
        let overlay_keys = vec!["mon-a".to_owned(), "mon-c".to_owned()];
        let active = vec![true, true];
        let owned = vec![true, true, true];
        let variants = vec![Some([3840, 2160]), Some([3840, 2160]), Some([5120, 2160])];

        let mut store = SettingsStore::open(
            Settings {
                wallpaper: true,
                wallpaper_scene: Some("aurora-fjord".into()),
                wallpaper_motion: Some(true),
                wallpaper_motion_level: Some(MotionLevel::Vivid),
                wallpaper_motion_details: Some(true),
                ..Settings::default()
            },
            None,
        );
        store.settings.set_wind(2);
        let normal_system = SystemState::default();

        // Active monitors with overlays, ownership, and variants run; missing overlay stays off.
        let state = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(state.enabled);
        assert_eq!(state.scene, "aurora-fjord");
        assert_eq!(state.level, MotionLevel::Vivid);
        assert!(state.details);
        assert_eq!(state.weather.wind, 2);
        assert!(!state.power_saving);
        assert!(!state.reduce_motion);
        assert_eq!(state.targets.len(), 3);
        assert!(state.targets[0].active);
        assert_eq!(state.targets[0].variant_size, Some([3840, 2160]));
        assert!(!state.targets[1].active); // overlay failed to create
        assert!(state.targets[2].active);
        assert_eq!(state.targets[2].variant_size, Some([5120, 2160]));

        // Covering only mon-a pauses mon-a while mon-c keeps running.
        let covered = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[true, false, false],
        });
        assert!(!covered.targets[0].active);
        assert!(covered.targets[2].active);

        // External wallpaper replacement on mon-c hides motion only on mon-c.
        let replaced = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &[true, true, false],
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(replaced.targets[0].active);
        assert!(!replaced.targets[2].active);

        // Missing or zero variant_size disables only that monitor.
        let missing_variant = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &[Some([0, 2160]), Some([3840, 2160]), None],
            covered: &[],
        });
        assert!(!missing_variant.targets[0].active);
        assert_eq!(missing_variant.targets[0].variant_size, None);
        assert!(!missing_variant.targets[2].active);

        // Paused overlay (fullscreen / break / screen-off / manual pause) disables that monitor.
        let paused = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &[false, true],
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(!paused.targets[0].active);
        assert!(paused.targets[2].active);

        // Power saving (`flake_scale() < 1.0`) flags `power_saving = true` without disabling motion.
        let battery_system = SystemState {
            power: PowerState {
                on_battery: true,
                ..PowerState::default()
            },
            ..SystemState::default()
        };
        let saving = build_motion_state(&MotionInputs {
            store: &store,
            system: battery_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(saving.enabled);
        assert!(saving.power_saving);
        assert!(saving.targets[0].active);

        // Reduce motion disables motion globally and clears every target's active flag.
        let reduced = build_motion_state(&MotionInputs {
            store: &store,
            system: SystemState {
                reduce_motion: true,
                ..SystemState::default()
            },
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(!reduced.enabled);
        assert!(reduced.reduce_motion);
        assert!(reduced.targets.iter().all(|t| !t.active));

        // Wallpaper off or motion toggle off disables everything cleanly.
        store.settings.wallpaper_motion = Some(false);
        let motion_off = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(!motion_off.enabled);
        assert!(motion_off.targets.iter().all(|t| !t.active));

        store.settings.wallpaper_motion = Some(true);
        store.settings.wallpaper = false;
        let wp_off = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert!(!wp_off.enabled);
        assert!(wp_off.targets.iter().all(|t| !t.active));

        // Wind preview and recipe preview update `wind` while preserving the active desktop scene.
        store.settings.wallpaper = true;
        let now = Clock::new(UNIX_EPOCH, None);
        store
            .apply_command(
                &Command::Preview {
                    density: None,
                    wind: Some("Blizzard".into()),
                },
                now,
                Some(1),
            )
            .unwrap();
        let preview_wind = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert_eq!(preview_wind.weather.wind, 3);
        assert_eq!(preview_wind.scene, "aurora-fjord");

        let mut recipe = Recipe::of(&store.settings);
        recipe.scene = "lantern-bridge".into();
        recipe.wind = "Calm".into();
        recipe.wind_resting = false;
        store
            .apply_command(
                &Command::PreviewRecipe {
                    code: recipe.code(),
                },
                now,
                Some(1),
            )
            .unwrap();
        let preview_recipe = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert_eq!(preview_recipe.weather.wind, 0);
        // Desktop wallpaper hasn't switched yet during PreviewRecipe, so scene stays aurora-fjord.
        assert_eq!(preview_recipe.scene, "aurora-fjord");

        store
            .apply_command(&Command::EndPreview, now, Some(1))
            .unwrap();
        let restored = build_motion_state(&MotionInputs {
            store: &store,
            system: normal_system,
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        });
        assert_eq!(restored.weather.wind, 2);

        // Keyed wallpaper ownership merge/align preserves surviving monitors and prunes unplugged ones.
        let mut known = Vec::new();
        let targets = [
            MonitorTarget::new("mon-a", f1),
            MonitorTarget::new("mon-b", f2),
        ];
        merge_wallpaper_ownership(
            &mut known,
            &monitors,
            &pair_wallpaper_ownership(&targets, &[true, false]),
        );
        assert_eq!(
            align_wallpaper_ownership(&monitors, &known),
            vec![true, false, false]
        );
        // Re-order monitors and unplug mon-b; merge preserves mon-a and drops mon-b.
        let reordered = vec![monitors[2].clone(), monitors[0].clone()];
        merge_wallpaper_ownership(&mut known, &reordered, &[("mon-c".into(), true)]);
        assert_eq!(
            align_wallpaper_ownership(&reordered, &known),
            vec![true, true]
        );
        assert!(!known.iter().any(|(k, _)| k == "mon-b"));
    }

    #[test]
    fn motion_cover_pause_delays_stopping_restarts_immediately_and_stays_safe_without_fresh_data() {
        let f1 = PixelRect::new(0, 0, 1920, 1080);
        let w1 = PixelRect::new(0, 0, 1920, 1032);
        let f2 = PixelRect::new(1920, 0, 4480, 1440);
        let w2 = PixelRect::new(1920, 0, 4480, 1392);
        let monitors = vec![
            KeyedMonitor {
                monitor: sample_monitor(1, f1, w1, 96),
                key: "mon-a".into(),
            },
            KeyedMonitor {
                monitor: sample_monitor(2, f2, w2, 96),
                key: "mon-b".into(),
            },
        ];

        let mut cover = MotionCoverPause::default();
        let t0 = Instant::now();

        // Covering mon-a does not stop motion immediately; it arms a 1 s timer.
        let e0 = cover.update(&monitors, &[true, false], t0);
        assert_eq!(e0.paused, vec![false, false]);
        assert_eq!(e0.next_deadline, Some(t0 + MOTION_COVER_PAUSE_DELAY));
        assert_eq!(e0.next_timer_ms, Some(1_000));

        // Rapid uncover within 1 s cancels cleanly without ever pausing.
        let e_cancel = cover.update(&monitors, &[false, false], t0 + Duration::from_millis(400));
        assert_eq!(e_cancel.paused, vec![false, false]);
        assert_eq!(e_cancel.next_deadline, None);
        assert_eq!(e_cancel.next_timer_ms, None);

        // Cover mon-a at t1, then mon-b 400 ms later; deadlines track independently.
        let t1 = t0 + Duration::from_secs(2);
        let e1 = cover.update(&monitors, &[true, false], t1);
        assert_eq!(e1.paused, vec![false, false]);
        assert_eq!(e1.next_timer_ms, Some(1_000));

        let e2 = cover.update(&monitors, &[true, true], t1 + Duration::from_millis(400));
        assert_eq!(e2.paused, vec![false, false]);
        assert_eq!(e2.next_deadline, Some(t1 + MOTION_COVER_PAUSE_DELAY));
        assert_eq!(e2.next_timer_ms, Some(600));

        // Timer waking 5 ms early re-arms clamped to USER_TIMER_MIN without pausing early.
        let e_early = cover.update(&monitors, &[true, true], t1 + Duration::from_millis(995));
        assert_eq!(e_early.paused, vec![false, false]);
        assert_eq!(e_early.next_timer_ms, Some(USER_TIMER_MIN));

        // At 1 s mon-a pauses while mon-b stays active for its remaining 400 ms.
        let e3 = cover.update(&monitors, &[true, true], t1 + Duration::from_secs(1));
        assert_eq!(e3.paused, vec![true, false]);
        assert_eq!(
            e3.next_deadline,
            Some(t1 + Duration::from_millis(400) + MOTION_COVER_PAUSE_DELAY)
        );
        assert_eq!(e3.next_timer_ms, Some(400));

        // At 1.4 s both pause and no timer remains armed.
        let e4 = cover.update(&monitors, &[true, true], t1 + Duration::from_millis(1_400));
        assert_eq!(e4.paused, vec![true, true]);
        assert_eq!(e4.next_deadline, None);
        assert_eq!(e4.next_timer_ms, None);

        // Uncovering mon-a restarts it immediately while mon-b stays paused.
        let e5 = cover.update(&monitors, &[false, true], t1 + Duration::from_millis(1_401));
        assert_eq!(e5.paused, vec![false, true]);
        assert_eq!(e5.next_deadline, None);
        assert_eq!(e5.next_timer_ms, None);

        // Unplugging mon-b prunes its state cleanly.
        let e6 = cover.update(&monitors[..1], &[false], t1 + Duration::from_millis(1_500));
        assert_eq!(e6.paused, vec![false]);
        assert!(cover.covered_since.is_empty());

        // End-to-end check with `covered_motion_monitors` + `build_motion_state`:
        // stale/absent snapshot keeps rendering; fresh opaque maximised window covers only mon-a.
        let store = SettingsStore::open(
            Settings {
                wallpaper: true,
                wallpaper_scene: Some("aurora-fjord".into()),
                wallpaper_motion: Some(true),
                ..Settings::default()
            },
            None,
        );
        let overlay_keys = vec!["mon-a".to_owned(), "mon-b".to_owned()];
        let active = vec![true, true];
        let owned = vec![true, true];
        let owned_keys = vec![("mon-a".to_owned(), true), ("mon-b".to_owned(), true)];
        let variants = vec![Some([3840, 2160]), Some([3840, 2160])];
        let base = MotionInputs {
            store: &store,
            system: SystemState::default(),
            monitors: &monitors,
            overlay_keys: &overlay_keys,
            active: &active,
            owned_by_mistle: &owned,
            variant_sizes: &variants,
            covered: &[],
        };
        assert_eq!(
            covered_motion_monitors(&monitors, &overlay_keys, &active, &owned_keys, None),
            vec![false, false]
        );

        let windows = [
            crate::geometry::PixelWindow {
                id: 1,
                frame: PixelRect::new(-8, -8, 1928, 1040),
                seen: 1.0,
                opaque: true,
            },
            crate::geometry::PixelWindow {
                id: 2,
                frame: w2,
                seen: 1.0,
                opaque: false, // layered/transparent window on mon-b must not cover
            },
        ];
        let now_covered = covered_motion_monitors(
            &monitors,
            &overlay_keys,
            &active,
            &owned_keys,
            Some(&windows),
        );
        assert_eq!(now_covered, vec![true, false]);

        let mut cover = MotionCoverPause::default();
        let _ = cover.update(&monitors, &now_covered, t0);
        let after_delay = cover.update(&monitors, &now_covered, t0 + MOTION_COVER_PAUSE_DELAY);
        let state = build_motion_state(&MotionInputs {
            covered: &after_delay.paused,
            ..base
        });
        assert!(!state.targets[0].active);
        assert!(state.targets[1].active);

        // Deferred cover timer check drains while wallpaper COM is busy.
        let mut deferred = DeferredUiEvents::new();
        deferred.motion_cover_check = true;
        assert!(!deferred.is_empty());
        assert!(deferred.take_ready(true).motion_cover_check);
        assert!(deferred.is_empty());
    }

    #[test]
    fn resolve_home_exe_prefers_packaged_helpers_then_dev_sibling_then_none() {
        let dir = Path::new("/install/Mistle");
        let packaged = dir.join("Helpers").join("Home.exe");
        let dev = dir.join("home-win.exe");

        // Both present -> packaged Helpers\Home.exe wins.
        assert_eq!(resolve_home_exe(dir, |_| true), Some(packaged.clone()));
        // Only packaged present -> Helpers\Home.exe.
        assert_eq!(
            resolve_home_exe(dir, |p| p == packaged),
            Some(packaged.clone())
        );
        // Only dev sibling present -> home-win.exe.
        assert_eq!(resolve_home_exe(dir, |p| p == dev), Some(dev));
        // Neither present -> None.
        assert_eq!(resolve_home_exe(dir, |_| false), None);
    }

    #[test]
    fn build_panel_model_toggles_settings_action_with_has_home() {
        let settings = Settings::default();
        let status = PanelState::Snowing.status(false, false);

        let with_home = build_panel_model(
            &settings,
            status,
            Event::Idle,
            false,
            false,
            true,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert_eq!(with_home.settings.action, Action::Settings);
        assert!(with_home.settings.enabled());

        let without_home = build_panel_model(
            &settings,
            status,
            Event::Idle,
            false,
            false,
            false,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert_eq!(without_home.settings.action, Action::Settings);
        assert!(!without_home.settings.enabled());
    }

    #[test]
    fn deferred_ui_events_records_explorer_restart_and_holds_wallpaper_check_when_busy() {
        let mut deferred = DeferredUiEvents::new();
        assert!(deferred.is_empty());

        deferred.explorer_restarted = true;
        deferred.wallpaper_check = true;
        assert!(!deferred.is_empty());

        // While COM wallpaper is busy, explorer_restarted drains immediately and wallpaper_check stays queued.
        let busy_ready = deferred.take_ready(true);
        assert!(busy_ready.explorer_restarted);
        assert!(!busy_ready.wallpaper_check);
        assert!(!deferred.is_empty());
        assert!(deferred.take_ready(true).is_empty());

        // Once COM wallpaper finishes, wallpaper_check drains cleanly.
        let free_ready = deferred.take_ready(false);
        assert!(!free_ready.explorer_restarted);
        assert!(free_ready.wallpaper_check);
        assert!(deferred.is_empty());
    }

    #[test]
    fn wallpaper_time_store_state_updates_motion_and_orchestration() {
        use crate::wallpaper::mock::{MockBackend, desk};
        use crate::wallpaper::{Backend, Library, Manager};

        let dir = std::env::temp_dir().join(format!(
            "mistle-win-app-wallpaper-time-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let settings_path = dir.join("settings.json");

        // 1. SettingsStore::set_wallpaper_time persists beside settings.json and reloads cleanly.
        let mut store = SettingsStore::open(Settings::default(), Some(settings_path.clone()));
        assert_eq!(store.wallpaper_time(), WallpaperTime::Auto);
        assert_eq!(store.set_wallpaper_time(WallpaperTime::Auto), Ok(false));
        assert!(!wallpaper::wallpaper_time_path(&settings_path).exists());

        assert_eq!(store.set_wallpaper_time(WallpaperTime::Night), Ok(true));
        assert_eq!(store.wallpaper_time(), WallpaperTime::Night);
        assert_eq!(store.set_wallpaper_time(WallpaperTime::Night), Ok(false));
        let reopened = SettingsStore::open(Settings::default(), Some(settings_path.clone()));
        assert_eq!(reopened.wallpaper_time(), WallpaperTime::Night);

        // Measure mode (`path == None`) starts at Auto and updates only in memory.
        let mut measure_store = SettingsStore::open(Settings::default(), None);
        assert_eq!(measure_store.wallpaper_time(), WallpaperTime::Auto);
        assert_eq!(
            measure_store.set_wallpaper_time(WallpaperTime::Day),
            Ok(true)
        );
        assert_eq!(measure_store.wallpaper_time(), WallpaperTime::Day);

        // 2. StateUpdates::changed triggers on WallpaperTime change alone.
        let state = state_inputs(&store).build();
        let mut updates = StateUpdates::default();
        updates.snapshot(&state, WallpaperTime::Auto);
        assert_eq!(updates.changed(state.clone(), WallpaperTime::Auto), None);
        assert!(
            updates
                .changed(state.clone(), WallpaperTime::Night)
                .is_some()
        );
        assert_eq!(updates.changed(state.clone(), WallpaperTime::Night), None);
        assert!(updates.changed(state.clone(), WallpaperTime::Day).is_some());
        assert_eq!(updates.changed(state, WallpaperTime::Day), None);

        // 3. build_motion_state propagates wallpaper_time from SettingsStore.
        let frame = PixelRect::new(0, 0, 1920, 1080);
        let monitors = vec![KeyedMonitor {
            monitor: sample_monitor(1, frame, frame, 96),
            key: "mon-a".into(),
        }];
        let overlay_keys = vec!["mon-a".to_owned()];
        let active = vec![true];
        let owned = vec![true];
        let variants = vec![Some([3840, 2160])];
        store.settings.wallpaper = true;
        store.settings.wallpaper_scene = Some("aurora-fjord".into());
        for mode in [
            WallpaperTime::Auto,
            WallpaperTime::Day,
            WallpaperTime::Night,
        ] {
            let _ = store.set_wallpaper_time(mode).unwrap();
            let motion = build_motion_state(&MotionInputs {
                store: &store,
                system: SystemState::default(),
                monitors: &monitors,
                overlay_keys: &overlay_keys,
                active: &active,
                owned_by_mistle: &owned,
                variant_sizes: &variants,
                covered: &[],
            });
            assert_eq!(motion.wallpaper_time, mode);
        }

        // 4. sync/advance/apply_wallpaper_command honor Day & Night frames and return Ok(None).
        let wall_dir = dir.join("Wallpapers");
        std::fs::create_dir_all(&wall_dir).unwrap();
        let times = ["06:30", "12:00", "17:30", "22:00"];
        let frames_json: Vec<String> = times
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let file = format!("aurora-fjord-3840x2160-{i}.jpg");
                std::fs::write(wall_dir.join(&file), b"jpg").unwrap();
                format!(r#"{{"file":"{file}","from":"{t}"}}"#)
            })
            .collect();
        std::fs::write(
            wall_dir.join("aurora-fjord-3840x2160.json"),
            format!(
                r#"{{"scene":"aurora-fjord","width":3840,"height":2160,"frames":[{}]}}"#,
                frames_json.join(",")
            ),
        )
        .unwrap();

        let target = MonitorTarget::new("mon-a", frame);
        let backend = MockBackend::new(vec![desk("dev-a", Some(frame), Some(r"C:\orig-a.jpg"))], 0);
        let mut manager = Manager::new(Library::load(wall_dir), backend);
        let mut settings = Settings::default();
        let noon = TimeOfDay::from_hm(12, 30).unwrap();
        let late_night = TimeOfDay::from_hm(23, 30).unwrap();

        // A startup retry still needs to capture the original before it can advance the scene.
        let mut startup = Settings {
            wallpaper: true,
            ..Settings::default()
        };
        let targets = std::slice::from_ref(&target);
        let first = sync_wallpaper_with(
            &mut manager,
            &mut startup,
            targets,
            noon,
            WallpaperTime::Auto,
            |_| Err("disk busy".into()),
        );
        assert_eq!(
            resolve_wallpaper_timer(&first, true),
            Some(WALLPAPER_RETRY_MS)
        );
        let retry = advance_wallpaper_with(
            &mut manager,
            &mut startup,
            targets,
            noon,
            WallpaperTime::Auto,
            |_| Ok(()),
        );
        assert_eq!(retry, Ok(Some(5 * 3_600_000)));
        assert_eq!(
            startup.wallpaper_before.get("mon-a"),
            Some(r"C:\orig-a.jpg")
        );
        assert_eq!(manager.active_ownership(targets), [true]);

        // A control that opened late also brings back what an earlier session left behind, as soon
        // as Windows names the picture that is up.
        startup.wallpaper = false;
        startup.wallpaper_before = Previous::default();
        startup.wallpaper_before.push("mon-a", "");
        manager.retry = Some(wallpaper::RETRY);
        let winter = manager.backend().wp("dev-a");
        for (named, retry) in [(None, Some(WALLPAPER_RETRY_MS)), (winter, None)] {
            // Another scene chosen meanwhile does not call that off.
            let chosen = apply_wallpaper_command_with(
                &mut manager,
                &mut startup,
                &Command::SetWallpaperScene {
                    scene: "aurora-fjord".into(),
                },
                targets,
                noon,
                WallpaperTime::Auto,
                |_| Ok(()),
            );
            assert_eq!(chosen, Ok(Some(WALLPAPER_RETRY_MS)));
            manager.backend().desktop.borrow_mut()[0].wallpaper = named;
            let late = advance_wallpaper_with(
                &mut manager,
                &mut startup,
                targets,
                noon,
                WallpaperTime::Auto,
                |_| Ok(()),
            );
            assert_eq!(late, Ok(retry));
        }
        assert_eq!(startup.wallpaper_before, Previous::default());
        assert_eq!(manager.active_ownership(targets), [false]);
        manager
            .backend()
            .set_wallpaper("dev-a", r"C:\orig-a.jpg")
            .unwrap();

        // Enable wallpaper under Night mode at 12:30 -> selects `-3.jpg` and returns Ok(None).
        let timer = apply_wallpaper_command_with(
            &mut manager,
            &mut settings,
            &Command::SetWallpaper { on: true },
            std::slice::from_ref(&target),
            noon,
            WallpaperTime::Night,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(timer, None);
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-3.jpg")
        );

        // Sync under Day mode at 23:30 -> switches to `-1.jpg` and returns Ok(None).
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            late_night,
            WallpaperTime::Day,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(timer, None);
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-1.jpg")
        );

        // Advance under Night mode at 12:30 -> switches to `-3.jpg` and returns Ok(None).
        let timer = advance_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            noon,
            WallpaperTime::Night,
            |_| unreachable!(),
        )
        .unwrap();
        assert_eq!(timer, None);
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-3.jpg")
        );

        // Sync back to Auto at 12:30 -> selects `-1.jpg` and arms timer until 17:30 (5h).
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            std::slice::from_ref(&target),
            noon,
            WallpaperTime::Auto,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(timer, Some(5 * 3_600_000));
        assert!(
            manager
                .backend()
                .wp("dev-a")
                .unwrap()
                .ends_with("aurora-fjord-3840x2160-1.jpg")
        );

        // A known second display misses the change to Night. Fixed modes have no next frame.
        let b = MonitorTarget::new("mon-b", PixelRect::new(1920, 0, 3840, 1080));
        let both = &[target, b.clone()];
        settings
            .wallpaper_before
            .remember("mon-b", "original-b", false);
        let day = manager.backend().wp("dev-a");
        let unread = desk("dev-b", Some(b.frame), None);
        manager.backend().desktop.borrow_mut().push(unread);
        let timer = sync_wallpaper_with(
            &mut manager,
            &mut settings,
            both,
            noon,
            WallpaperTime::Night,
            |_| Ok(()),
        );
        assert_eq!(timer, Ok(Some(WALLPAPER_RETRY_MS)));
        manager.backend().desktop.borrow_mut()[1].wallpaper = day;
        let retry = advance_wallpaper_with(
            &mut manager,
            &mut settings,
            both,
            noon,
            WallpaperTime::Night,
            |_| Ok(()),
        );
        assert_eq!(retry, Ok(None));
        assert!(manager.backend().wp("dev-b").unwrap().ends_with("-3.jpg"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_state_populates_desktop_objects_events_memory_and_merged_errors() {
        use effects_core::SnowmanStyle;

        let mut store = SettingsStore::open(Settings::default(), None);
        store.settings_error = Some("Settings failed".into());

        let frame = PixelRect::new(0, 0, 1920, 1080);
        let monitors = [
            KeyedMonitor {
                monitor: sample_monitor(1, frame, frame, 96),
                key: "mon-a".into(),
            },
            KeyedMonitor {
                monitor: sample_monitor(2, frame, frame, 96),
                key: "mon-b".into(),
            },
        ];
        let per_screen_balls = vec![
            (
                "mon-a".to_owned(),
                ipc::Snowballs {
                    loose: 2,
                    snowmen: 1,
                },
            ),
            (
                "mon-b".to_owned(),
                ipc::Snowballs {
                    loose: 1,
                    snowmen: 2,
                },
            ),
        ];
        let mut undo = BTreeMap::new();
        undo.insert(
            "mon-a".to_owned(),
            ipc::Snowballs {
                loose: 1,
                snowmen: 0,
            },
        );
        undo.insert(
            "disconnected".to_owned(),
            ipc::Snowballs {
                loose: 3,
                snowmen: 1,
            },
        );
        let memory = ipc::Memory {
            style: SnowmanStyle::Beanie,
            balls: 3,
            wind: "Windy".into(),
            density: "Heavy".into(),
            light: ipc::Light::Evening,
            kept: false,
        };
        let restored = ipc::Snowballs {
            loose: 2,
            snowmen: 1,
        };

        let idle_state = StateInputs {
            status: PanelState::Snowing.status(true, true),
            event: Event::Idle,
            event_available: true,
            monitors: &monitors,
            friendly_names: &["Left".into(), "Right".into()],
            overlay_keys: &["mon-a".into(), "mon-b".into()],
            active: &[true, true],
            snowballs: &per_screen_balls,
            undo_snowballs: &undo,
            snowman: Some(vec![24.0, 18.0, 12.0]),
            memory: Some(memory.clone()),
            memory_error: Some("Memory failed"),
            objects_error: Some("Objects failed"),
            restored_snowballs: Some(restored),
            ..state_inputs(&store)
        }
        .build();

        assert_eq!(
            idle_state.settings_error.as_deref(),
            Some("Settings failed\nMemory failed")
        );
        assert_eq!(idle_state.objects_error.as_deref(), Some("Objects failed"));
        assert_eq!(
            idle_state.snowballs,
            Some(ipc::Snowballs {
                loose: 3,
                snowmen: 3,
            })
        );
        assert_eq!(
            idle_state.undo_snowballs,
            Some(ipc::Snowballs {
                loose: 4,
                snowmen: 1,
            })
        );
        assert_eq!(idle_state.screens[0].snowballs, Some(per_screen_balls[0].1));
        assert_eq!(
            idle_state.screens[0].undo_snowballs,
            Some(ipc::Snowballs {
                loose: 1,
                snowmen: 0,
            })
        );
        assert_eq!(idle_state.screens[1].snowballs, Some(per_screen_balls[1].1));
        assert_eq!(idle_state.screens[1].undo_snowballs, None);
        assert_eq!(idle_state.snowman, Some(vec![24.0, 18.0, 12.0]));
        assert_eq!(idle_state.memory, Some(memory));
        assert_eq!(idle_state.restored_snowballs, Some(restored));
        assert_eq!(idle_state.snowplow_running, Some(false));
        assert_eq!(idle_state.snowplow_available, Some(true));
        assert_eq!(idle_state.hesper_running, Some(false));
        assert_eq!(idle_state.hesper_available, Some(true));

        // Running Snowplow marks Snowplow running/available and disables Hesper.
        let plow_state = StateInputs {
            event: Event::Plow,
            event_available: true,
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(plow_state.snowplow_running, Some(true));
        assert_eq!(plow_state.snowplow_available, Some(true));
        assert_eq!(plow_state.hesper_running, Some(false));
        assert_eq!(plow_state.hesper_available, Some(false));

        // Running Hesper marks Hesper running/available and disables Snowplow;
        // memory_error surfaces alone when settings_error is absent.
        store.settings_error = None;
        let hesper_state = StateInputs {
            event: Event::Hesper,
            event_available: true,
            memory_error: Some("Only memory failed"),
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(
            hesper_state.settings_error.as_deref(),
            Some("Only memory failed")
        );
        assert_eq!(hesper_state.snowplow_running, Some(false));
        assert_eq!(hesper_state.snowplow_available, Some(false));
        assert_eq!(hesper_state.hesper_running, Some(true));
        assert_eq!(hesper_state.hesper_available, Some(true));

        // When event_available is false, neither event is available even while idle.
        let unavailable = StateInputs {
            event: Event::Idle,
            event_available: false,
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(unavailable.snowplow_available, Some(false));
        assert_eq!(unavailable.hesper_available, Some(false));

        // Disconnected displays still show up in top-level `snowballs` when live screens are empty.
        let offline = ipc::Snowballs {
            loose: 2,
            snowmen: 1,
        };
        let empty_screens = [
            ("mon-a".into(), ipc::Snowballs::default()),
            ("mon-b".into(), ipc::Snowballs::default()),
        ];
        let offline_state = StateInputs {
            monitors: &monitors,
            friendly_names: &["Left".into(), "Right".into()],
            overlay_keys: &["mon-a".into(), "mon-b".into()],
            active: &[true, true],
            snowballs: &empty_screens,
            total_snowballs: Some(offline),
            ..state_inputs(&store)
        }
        .build();
        assert_eq!(offline_state.snowballs, Some(offline));
        assert_eq!(
            offline_state.screens[0].snowballs,
            Some(ipc::Snowballs::default())
        );
        assert_eq!(
            offline_state.screens[1].snowballs,
            Some(ipc::Snowballs::default())
        );
    }

    #[test]
    fn build_panel_model_enables_desktop_object_and_event_actions() {
        let settings = Settings::default();
        let status = PanelState::Snowing.status(false, false);

        let idle = build_panel_model(
            &settings,
            status,
            Event::Idle,
            true,
            true,
            true,
            true,
            true,
            false,
            |_| unreachable!(),
        );
        assert_eq!(idle.tiles[0].action, Action::Make);
        assert!(idle.tiles[0].enabled());
        assert_eq!(idle.tiles[1].action, Action::Remove);
        assert!(idle.tiles[1].enabled());
        assert_eq!(idle.tiles[2].action, Action::Plow);
        assert!(idle.tiles[2].enabled());
        assert_eq!(idle.tiles[3].action, Action::Invite);
        assert!(idle.tiles[3].enabled());
        let undo = idle.undo_remove.expect("undo remove button");
        assert_eq!(undo.action, Action::UndoRemove);
        assert!(undo.enabled());

        let visit = build_panel_model(
            &settings,
            status,
            Event::Hesper,
            true,
            false,
            false,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert!(!visit.tiles[1].enabled());
        assert!(!visit.tiles[2].enabled());
        assert_eq!(visit.tiles[3].action, Action::EndVisit);
        assert!(visit.tiles[3].enabled());
        assert!(visit.undo_remove.is_none());

        let plow = build_panel_model(
            &settings,
            status,
            Event::Plow,
            true,
            true,
            true,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert!(!plow.tiles[2].enabled());
        assert!(!plow.tiles[3].enabled());

        let unavailable = build_panel_model(
            &settings,
            status,
            Event::Idle,
            false,
            true,
            true,
            false,
            true,
            false,
            |_| unreachable!(),
        );
        assert!(!unavailable.tiles[0].enabled());
        assert!(unavailable.tiles[1].enabled());
        assert!(!unavailable.tiles[2].enabled());
        assert!(!unavailable.tiles[3].enabled());
    }

    #[test]
    fn snow_config_gates_desktop_features_by_saving_and_power_state() {
        let mut settings = Settings {
            snowplow_auto: Some(true),
            cat_enabled: Some(true),
            cozy_box: Some(true),
            cat_purr: Some(true),
            cat_coat: Some(CatCoat::Black),
            ..Settings::default()
        };
        let normal = SystemState::default();
        let battery = SystemState {
            power: PowerState {
                on_battery: true,
                ..PowerState::default()
            },
            ..SystemState::default()
        };

        let measuring = SettingsStore::open(settings.clone(), None);
        let m_cfg = measuring.snow_config_with_cat(normal, true);
        assert!(!m_cfg.snowplow_auto);
        assert!(!m_cfg.cat_enabled);
        assert_eq!(m_cfg.cat_coat, CatCoat::Black);
        assert!(!m_cfg.surprises);

        let mut saving = SettingsStore::open(settings.clone(), None);
        saving.path = Some("settings.json".into());
        let ac_cfg = saving.snow_config_with_cat(normal, true);
        assert!(ac_cfg.snowplow_auto);
        assert!(ac_cfg.cat_enabled && ac_cfg.cozy_box && ac_cfg.cat_purr);
        assert_eq!(ac_cfg.cat_coat, CatCoat::Black);
        assert!(ac_cfg.surprises);
        assert!(!saving.snow_config_with_cat(normal, false).cat_enabled);
        assert_eq!(
            saving.snow_config(normal).cat_enabled,
            crate::scene::cat::available()
        );

        let bat_cfg = saving.snow_config_with_cat(battery, true);
        assert!(bat_cfg.snowplow_auto);
        assert!(bat_cfg.cat_enabled);
        assert!(bat_cfg.surprises);
        let mut saver = battery;
        saver.power.low_power = true;
        assert!(!saving.snow_config_with_cat(saver, true).surprises);

        settings.cat_enabled = Some(false);
        settings.snowplow_auto = Some(false);
        saving.settings = settings;
        let off_cfg = saving.snow_config_with_cat(normal, true);
        assert!(!off_cfg.snowplow_auto);
        assert!(!off_cfg.cat_enabled && !off_cfg.cozy_box && !off_cfg.cat_purr);
        assert!(off_cfg.surprises);
    }

    #[test]
    fn deferred_ui_events_drain_render_events_and_objects_changed_while_wallpaper_busy() {
        let mut deferred = DeferredUiEvents::new();
        assert!(deferred.is_empty());

        deferred.render_events = true;
        deferred.objects_changed = true;
        deferred.sync_wallpaper = true;
        assert!(!deferred.is_empty());

        let ready = deferred.take_ready(true);
        assert!(ready.render_events);
        assert!(ready.objects_changed);
        assert!(!ready.sync_wallpaper);
        assert!(!deferred.is_empty());

        let remaining = deferred.take_ready(false);
        assert!(!remaining.render_events);
        assert!(!remaining.objects_changed);
        assert!(remaining.sync_wallpaper);
        assert!(deferred.is_empty());
    }

    #[test]
    fn tree_gifts_store_persists_propagates_to_snow_config_and_triggers_state_updates() {
        use effects_core::tree::TreeGift;

        let dir =
            std::env::temp_dir().join(format!("mistle-win-app-tree-gifts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let settings_path = dir.join("settings.json");

        let mut store = SettingsStore::open(Settings::default(), Some(settings_path.clone()));
        assert_eq!(store.tree_gifts, TreeGifts::default());
        assert_eq!(
            store.snow_config(SystemState::default()).tree_gifts,
            TreeGifts::default()
        );
        assert_eq!(store.set_tree_gifts(TreeGifts::default()), Ok(()));
        assert!(!tree::tree_gifts_path(&dir).exists());

        let custom = TreeGifts::new(
            true,
            &[
                TreeGift { style: 1, x: 24.5 },
                TreeGift { style: 3, x: 90.0 },
            ],
        );
        assert_eq!(
            store.apply_command(
                &Command::SetTreeGifts { gifts: custom },
                Clock::new(UNIX_EPOCH, None),
                None
            ),
            Ok(())
        );
        assert_eq!(store.tree_gifts, custom);
        assert_eq!(store.snow_config(SystemState::default()).tree_gifts, custom);
        assert!(tree::tree_gifts_path(&dir).is_file());

        let reopened = SettingsStore::open(Settings::default(), Some(settings_path));
        assert_eq!(reopened.tree_gifts, custom);

        // Measure mode (`path == None`) updates in memory only.
        let mut measure = SettingsStore::open(Settings::default(), None);
        let hidden = TreeGifts::new(false, &[]);
        assert_eq!(measure.set_tree_gifts(hidden), Ok(()));
        assert_eq!(measure.tree_gifts, hidden);
        assert_eq!(
            measure.snow_config(SystemState::default()).tree_gifts,
            hidden
        );

        let mut updates = StateUpdates::default();
        let state = state_inputs(&reopened).build();
        assert_eq!(state.tree_gifts, Some(custom));
        updates.snapshot(&state, WallpaperTime::Auto);
        assert_eq!(updates.changed(state.clone(), WallpaperTime::Auto), None);
        store.set_tree_gifts(hidden).unwrap();
        let next = state_inputs(&store).build();
        assert_eq!(next.tree_gifts, Some(hidden));
        assert!(updates.changed(next.clone(), WallpaperTime::Auto).is_some());
        assert_eq!(updates.changed(next, WallpaperTime::Auto), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tray_sync_refreshes_on_break_changes_while_paused_and_after_time_change_reset() {
        let paused_status = PanelState::Paused.status(false, false);
        let mut settings = Settings {
            paused: true,
            ..Settings::default()
        };
        let mut synced = None;

        assert_eq!(
            take_tray_sync(&mut synced, paused_status, &settings),
            Some((paused_status, true))
        );
        assert_eq!(take_tray_sync(&mut synced, paused_status, &settings), None);

        // Starting a break while manually paused keeps status=Paused and user_paused=true,
        // so widening `tray_synced` with `until_ms` forces a tooltip refresh.
        settings.effects_break =
            Some(EffectsBreak::start(10, Clock::new(UNIX_EPOCH, None)).unwrap());
        assert_eq!(
            take_tray_sync(&mut synced, paused_status, &settings),
            Some((paused_status, true))
        );
        assert_eq!(take_tray_sync(&mut synced, paused_status, &settings), None);

        // Changing break duration refreshes the tooltip again.
        settings.effects_break =
            Some(EffectsBreak::start(30, Clock::new(UNIX_EPOCH, None)).unwrap());
        assert_eq!(
            take_tray_sync(&mut synced, paused_status, &settings),
            Some((paused_status, true))
        );

        // Clearing `tray_synced` (as on WM_TIMECHANGE) refreshes even with identical until_ms.
        synced = None;
        assert_eq!(
            take_tray_sync(&mut synced, paused_status, &settings),
            Some((paused_status, true))
        );

        // Ending the break while still manually paused refreshes the tooltip back to Paused.
        settings.effects_break = None;
        assert_eq!(
            take_tray_sync(&mut synced, paused_status, &settings),
            Some((paused_status, true))
        );
        assert_eq!(take_tray_sync(&mut synced, paused_status, &settings), None);
    }

    #[test]
    fn resolve_tray_make_screen_prefers_anchor_and_falls_back_to_first_active_enabled_monitor() {
        let left_frame = PixelRect::from_xywh(-2880, 0, 2880, 1620);
        let right_frame = PixelRect::from_xywh(0, 0, 1920, 1080);
        let monitors = [
            KeyedMonitor {
                monitor: sample_monitor(1, left_frame, left_frame, 144),
                key: "left".into(),
            },
            KeyedMonitor {
                monitor: sample_monitor(2, right_frame, right_frame, 96),
                key: "right".into(),
            },
        ];
        let keys = vec!["left".to_owned(), "right".to_owned()];

        // Active anchor monitor uses its local DIP x.
        assert_eq!(
            resolve_tray_make_screen(
                &monitors,
                &[],
                &keys,
                &[true, true],
                false,
                Some((-2580, 300)),
            ),
            Ok(("left".into(), 200.0))
        );

        // Anchor monitor covered by fullscreen (not in screens_off) falls back to active monitor.
        assert_eq!(
            resolve_tray_make_screen(
                &monitors,
                &[],
                &keys,
                &[false, true],
                false,
                Some((-2580, 300)),
            ),
            Ok(("right".into(), 960.0))
        );

        // Anchor monitor turned off in Snow falls back to active enabled monitor.
        assert_eq!(
            resolve_tray_make_screen(
                &monitors,
                &["right".to_owned()],
                &keys,
                &[true, false],
                false,
                Some((500, 500)),
            ),
            Ok(("left".into(), 960.0))
        );

        // Missing or off-screen anchor still falls back to an active monitor.
        assert_eq!(
            resolve_tray_make_screen(&monitors, &[], &keys, &[false, true], false, None),
            Ok(("right".into(), 960.0))
        );

        // No active monitors or device recovery returns an error.
        assert_eq!(
            resolve_tray_make_screen(
                &monitors,
                &[],
                &keys,
                &[false, false],
                false,
                Some((500, 500)),
            ),
            Err("Wait for snow to resume on a display, then try again.")
        );
        assert_eq!(
            resolve_tray_make_screen(&monitors, &[], &keys, &[true, true], true, Some((500, 500))),
            Err("Wait for snow to resume on a display, then try again.")
        );
    }

    #[test]
    fn unavailable_captures_omit_cat_controls_without_changing_settings() {
        let settings = Settings {
            cat_enabled: Some(true),
            cozy_box: Some(true),
            cat_purr: Some(true),
            cat_coat: Some(CatCoat::Black),
            ..Settings::default()
        };
        let store = SettingsStore::open(settings, None);
        let state = state_inputs(&store).build_with_cat(false);
        let line = Message::State(Box::new(state)).line();
        assert!(!line.contains("cozy_box"));
        assert!(!line.contains("cat_purr"));
        assert!(!line.contains("cat_enabled") && !line.contains("cat_coat"));
        assert!(!line.contains("cat_name") && !line.contains("cat_default_name"));
        let state = state_inputs(&store).build_with_cat(true);
        assert_eq!(state.cozy_box, Some(true));
        assert_eq!(state.cat_purr, Some(true));
        assert_eq!(state.cat_enabled, Some(true));
        assert_eq!(state.cat_coat, Some(CatCoat::Black));
        assert_eq!(
            state.cat_name.as_deref(),
            Some(effects_core::cat::DEFAULT_CAT_NAME)
        );
        assert_eq!(state.cat_name, state.cat_default_name);
        assert_eq!(
            state.cat_name_limit,
            Some(effects_core::cat::CAT_NAME_LIMIT)
        );
    }
}
