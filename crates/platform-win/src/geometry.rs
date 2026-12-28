//! Pixel and point conversions, monitor layout, taskbar geometry, window filtering and event
//! coalescing, shaped as plain data so every rule builds and tests on every host.

use std::collections::VecDeque;
use std::sync::Arc;

use effects_core::screens::{Area, Display, Placement, Snapshot, TRAIL};
use effects_core::{FRAME_RATES, Rect, Window};

/// Standard Windows DPI at 100% scale.
pub const BASE_DPI: f64 = 96.0;

/// Win32 window style and extended-style bits checked by the window filter.
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_MAXIMIZE: u32 = 0x0100_0000;
pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
pub const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
pub const WS_EX_APPWINDOW: u32 = 0x0004_0000;
pub const WS_EX_LAYERED: u32 = 0x0008_0000;
pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

/// Maximum off-desktop windows held in `Snapshot.held` (newest kept), matching macOS.
pub const MAX_HELD: usize = 32;

/// Seconds a minimised window stays in `Snapshot.minimised` so every screen can spill its pile.
pub const MINIMISED_FOR: f64 = 2.0;

/// Maximum room (in local points) allowed between a bottom taskbar's bottom edge and its monitor's
/// bottom edge, matching macOS `dock::EDGE_GAP`.
const TASKBAR_EDGE_GAP: f64 = 40.0;

/// Upper bound on full `EnumWindows` passes per second.
///
/// A full enumeration inspects ~20-30 visible windows via `DwmGetWindowAttribute` (~0.5 ms total),
/// so capping bursts at 10/s keeps worst-case tracking CPU around 5 ms/s (the tracking share of the
/// ~50 ms/s agent budget) and matches the 100 ms busy cadence on macOS. Leading-edge execution
/// still delivers isolated events with zero delay for a 30 fps renderer; window drags bypass full
/// enumeration and issue single-window queries at most once per frame.
pub const MAX_FULL_ENUMS_PER_SEC: u32 = 10;

/// Minimum interval in seconds between full enumerations (`1 / MAX_FULL_ENUMS_PER_SEC`).
pub const MIN_ENUM_INTERVAL: f64 = 1.0 / MAX_FULL_ENUMS_PER_SEC as f64;

// Tracking runs independently of the renderer. Keep up with its fastest supported cadence.
const MIN_DRAG_INTERVAL: f64 = 1.0 / FRAME_RATES[FRAME_RATES.len() - 1] as f64;

// Both minimise events precede the state change. Give IsIconic time to settle after the last one.
const MINIMISE_RECHECK_DELAY: f64 = 0.250;

/// Top-level Win32 window classes that belong to the desktop shell or transient system UI rather
/// than user applications. Compared ASCII case-insensitively because Win32 class names are.
pub const EXCLUDED_CLASSES: &[&str] = &[
    // Desktop and wallpaper hosts.
    "Progman",
    "WorkerW",
    // Primary and secondary taskbars and tray flyouts (taskbars are handled separately).
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "TrayNotifyWnd",
    "Shell_InputSwitchTopLevelWindow",
    "Shell_InputSwitchDismissOverlay",
    // Start menu, Search, Quick Settings, Widgets and XAML shell islands.
    // Real UWP apps are hosted inside `ApplicationFrameWindow`, not bare top-level CoreWindow.
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "XamlExplorerHostIslandWindow_WASDK",
    "Windows.UI.Input.InputSite.WindowClass",
    "Wnd_StartFeed",
    "ControlCenterWindow",
    "ApplicationManager_ImmersiveShellWindow",
    // Alt-Tab, Task View, Snap Assist and taskbar thumbnail previews.
    "MultitaskingViewFrame",
    "TaskSwitcherWnd",
    "TaskSwitcherOverlayWnd",
    "ForegroundStaging",
    "LivePreview",
    "TaskListThumbnailWnd",
    "TaskListOverlayWnd",
    "ThumbnailDeviceHelperWnd",
    "Windows.Internal.Shell.TabProxyWindow",
    // Standard system menus, tooltips, shadows, drag ghosts, IME and edge gesture hosts.
    "#32768",
    "#32769",
    "#32771",
    "tooltips_class32",
    "ComboLBox",
    "SysShadow",
    "SysDragImage",
    "IME",
    "MSCTFIME UI",
    "EdgeUiInputTopWndClass",
    "EdgeUiInputWndClass",
    "DummyDWMListenerWindow",
    "Shell_LightDismissOverlay",
    "Shell_DismissOverlay",
];

/// A rectangle in global physical pixels, origin at the primary monitor's top-left, y down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl From<PixelRect> for Rect {
    fn from(r: PixelRect) -> Self {
        Self::new(
            f64::from(r.left),
            f64::from(r.top),
            f64::from(r.width()),
            f64::from(r.height()),
        )
    }
}

impl PixelRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn from_xywh(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        }
    }

    pub const fn width(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn height(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    /// Touching edges do not intersect, matching `effects_core::Rect::intersects`.
    pub const fn intersects(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.left < other.right
            && other.left < self.right
            && self.top < other.bottom
            && other.top < self.bottom
    }

    pub const fn contains_point(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    /// Overlapping area of two rectangles, or `None` if they do not intersect.
    pub const fn intersect(self, other: Self) -> Option<Self> {
        let left = if self.left > other.left {
            self.left
        } else {
            other.left
        };
        let top = if self.top > other.top {
            self.top
        } else {
            other.top
        };
        let right = if self.right < other.right {
            self.right
        } else {
            other.right
        };
        let bottom = if self.bottom < other.bottom {
            self.bottom
        } else {
            other.bottom
        };
        let clipped = Self {
            left,
            top,
            right,
            bottom,
        };
        if clipped.is_empty() {
            None
        } else {
            Some(clipped)
        }
    }
}

/// Decodes a NUL-terminated UTF-16 buffer (such as `MONITORINFOEXW.szDevice`) into a `String`.
pub fn utf16z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Converts a Win32 effective DPI value into a scale factor (`dpi / 96.0`), falling back to 1.0.
pub fn scale_from_dpi(dpi: u32) -> f64 {
    if dpi == 0 {
        1.0
    } else {
        f64::from(dpi) / BASE_DPI
    }
}

/// One monitor in global physical pixels, with its per-monitor DPI scale and stable identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    /// Opaque system monitor handle (`HMONITOR` cast to `u64`) for associating taskbar readings.
    pub handle: u64,
    /// Full monitor rectangle in virtual-screen physical pixels.
    pub frame: PixelRect,
    /// Work area in virtual-screen physical pixels (excludes docked taskbars and appbars).
    pub work_area: PixelRect,
    /// Effective scale factor (`dpi / 96.0`).
    pub scale: f64,
    /// The monitor and DWM window readings share physical pixel coordinates.
    pub dpi_confirmed: bool,
    /// Whether this is the primary monitor (`MONITORINFOF_PRIMARY`).
    pub primary: bool,
    /// Stable display identity usable with `effects_core::screens::DisplayKeys`.
    pub display: Display,
}

impl Monitor {
    fn safe_scale(&self) -> f64 {
        if self.scale > 0.0 && self.scale.is_finite() {
            self.scale
        } else {
            1.0
        }
    }

    /// Monitor size in its own local points.
    pub fn size_points(&self) -> [f64; 2] {
        let s = self.safe_scale();
        [
            self.frame.width() as f64 / s,
            self.frame.height() as f64 / s,
        ]
    }

    /// Monitor rectangle in its own local points (`origin = (0, 0)`).
    pub fn local_frame(&self) -> Rect {
        let [w, h] = self.size_points();
        Rect::new(0.0, 0.0, w, h)
    }

    /// Work area in this monitor's local points.
    pub fn local_work_area(&self) -> Rect {
        self.pixels_to_local_points(self.work_area)
    }

    pub fn perch_area(&self) -> Rect {
        if self.dpi_confirmed {
            self.local_work_area()
        } else {
            Rect::default()
        }
    }

    /// Screen `Area` in local points; `menu_bar` holds any top work-area inset (e.g. a top taskbar).
    pub fn local_area(&self) -> Area {
        let top_inset = self.work_area.top.saturating_sub(self.frame.top).max(0);
        Area {
            frame: self.local_frame(),
            menu_bar: top_inset as f64 / self.safe_scale(),
        }
    }

    /// Placement tuple compatible with `effects_core::screens::unchanged` for overlay reuse.
    pub fn placement(&self) -> Placement {
        (
            self.display.id,
            [
                f64::from(self.frame.left),
                f64::from(self.frame.top),
                f64::from(self.frame.width()),
                f64::from(self.frame.height()),
            ],
            self.safe_scale(),
        )
    }

    /// Converts a rectangle in global physical pixels to this monitor's local points.
    pub fn pixels_to_local_points(&self, rect: PixelRect) -> Rect {
        let s = self.safe_scale();
        Rect::new(
            f64::from(rect.left - self.frame.left) / s,
            f64::from(rect.top - self.frame.top) / s,
            f64::from(rect.width()) / s,
            f64::from(rect.height()) / s,
        )
    }

    /// Converts a rectangle in this monitor's local points back to global physical pixels.
    pub fn local_points_to_pixels(&self, rect: Rect) -> PixelRect {
        let s = self.safe_scale();
        let left = self.frame.left + (rect.x * s).round() as i32;
        let top = self.frame.top + (rect.y * s).round() as i32;
        let right = self.frame.left + ((rect.x + rect.width) * s).round() as i32;
        let bottom = self.frame.top + ((rect.y + rect.height) * s).round() as i32;
        PixelRect::new(left, top, right, bottom)
    }

    /// Converts a point in global physical pixels to this monitor's local points.
    pub fn pixel_point_to_local(&self, x: i32, y: i32) -> [f64; 2] {
        let s = self.safe_scale();
        [
            f64::from(x - self.frame.left) / s,
            f64::from(y - self.frame.top) / s,
        ]
    }

    /// Converts a point in this monitor's local points back to global physical pixels.
    pub fn local_point_to_pixel(&self, [x, y]: [f64; 2]) -> (i32, i32) {
        let s = self.safe_scale();
        (
            self.frame.left + (x * s).round() as i32,
            self.frame.top + (y * s).round() as i32,
        )
    }
}

/// Screen edge a taskbar is docked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarEdge {
    Left,
    Top,
    Right,
    Bottom,
}

/// A taskbar reading for one monitor, in global physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taskbar {
    /// Monitor this taskbar belongs to (matches `Monitor::handle`).
    pub monitor: u64,
    pub edge: TaskbarEdge,
    pub rect: PixelRect,
    /// True when taskbar auto-hide (`ABS_AUTOHIDE`) is enabled.
    pub auto_hide: bool,
}

/// Monitors and taskbars read together from the system.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayLayout {
    pub monitors: Vec<Monitor>,
    pub taskbars: Vec<Taskbar>,
}

impl DisplayLayout {
    /// Places the primary monitor at index 0 while preserving system order among the rest.
    pub fn sort_primary_first(&mut self) {
        self.monitors.sort_by_key(|m| !m.primary);
    }

    /// Dock-equivalent snow surface in local points for each monitor in `self.monitors`.
    pub fn taskbar_surfaces(&self) -> Vec<Option<Rect>> {
        taskbar_surfaces(&self.monitors, &self.taskbars)
    }
}

/// Infers which edge of `monitor_frame` a taskbar occupies from its pixel rectangle.
/// Used for `Shell_SecondaryTrayWnd`, which has no `SHAppBarMessage` query.
pub fn infer_taskbar_edge(
    monitor_frame: PixelRect,
    taskbar_rect: PixelRect,
) -> Option<TaskbarEdge> {
    let clipped = monitor_frame.intersect(taskbar_rect)?;
    if clipped.width() >= clipped.height() {
        let to_top = (clipped.top - monitor_frame.top).abs();
        let to_bottom = (monitor_frame.bottom - clipped.bottom).abs();
        Some(if to_bottom <= to_top {
            TaskbarEdge::Bottom
        } else {
            TaskbarEdge::Top
        })
    } else {
        let to_left = (clipped.left - monitor_frame.left).abs();
        let to_right = (monitor_frame.right - clipped.right).abs();
        Some(if to_left <= to_right {
            TaskbarEdge::Left
        } else {
            TaskbarEdge::Right
        })
    }
}

/// Computes the Dock-equivalent snow surface in `monitor`'s local points from its work area and
/// taskbar reading.
///
/// Mirrors macOS `dock::strip`:
/// - Auto-hide taskbars return `None` (no persistent ledge; snow falls to the screen bottom).
/// - Bottom taskbars return the taskbar strip clipped to `monitor.frame` and extended to the bottom
///   edge, provided the work area reserves bottom space and the bar sits near the bottom edge.
/// - Top, left and right taskbars return `None`: on Windows they span flush from `y = 0`, leaving
///   no horizontal top edge inside the screen for snow to pile onto (and matching macOS's non-AX
///   vertical Dock rule).
pub fn taskbar_surface(monitor: &Monitor, taskbar: Option<&Taskbar>) -> Option<Rect> {
    let taskbar = taskbar?;
    if taskbar.monitor != monitor.handle || taskbar.auto_hide || taskbar.edge != TaskbarEdge::Bottom
    {
        return None;
    }
    let bottom_inset = monitor.frame.bottom - monitor.work_area.bottom;
    if bottom_inset <= 0 {
        return None;
    }
    let clipped = monitor.frame.intersect(taskbar.rect)?;
    let scale = monitor.safe_scale();
    let gap_pt = f64::from((monitor.frame.bottom - clipped.bottom).max(0)) / scale;
    if gap_pt > TASKBAR_EDGE_GAP {
        return None;
    }
    if clipped.top <= monitor.frame.top {
        return None;
    }
    let local_x = f64::from(clipped.left - monitor.frame.left) / scale;
    let local_y = f64::from(clipped.top - monitor.frame.top) / scale;
    let local_w = f64::from(clipped.width()) / scale;
    let local_h = f64::from(monitor.frame.bottom - clipped.top) / scale;
    (local_w > 0.0 && local_h > 0.0).then_some(Rect::new(local_x, local_y, local_w, local_h))
}

/// Computes the Dock-equivalent snow surface for each monitor in `monitors`.
pub fn taskbar_surfaces(monitors: &[Monitor], taskbars: &[Taskbar]) -> Vec<Option<Rect>> {
    monitors
        .iter()
        .map(|monitor| {
            let bar = taskbars.iter().find(|t| t.monitor == monitor.handle);
            taskbar_surface(monitor, bar)
        })
        .collect()
}

/// An app window reading in global physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelWindow {
    pub id: u32,
    pub frame: PixelRect,
    /// When `frame` was read, in seconds on the tracker's monotonic clock.
    pub seen: f64,
    /// True when DWM confirmed the window's visible bounds and uncloaked state and it is neither
    /// layered nor transparent.
    pub opaque: bool,
}

/// Maximum pixel gap allowed along each edge when checking whether one opaque window covers a
/// monitor's work area (absorbs 1–2 px auto-hide taskbar strips and fractional DPI rounding).
pub const WORK_AREA_COVER_TOLERANCE_PX: i32 = 4;

/// True when `window` covers `work_area` within [`WORK_AREA_COVER_TOLERANCE_PX`] on every edge.
///
/// Maximised windows on Windows often extend past the monitor while auto-hide taskbars leave a
/// 1–2 px edge strip; both count as covering.
pub fn rect_covers_work_area(window: PixelRect, work_area: PixelRect) -> bool {
    let tol = i64::from(WORK_AREA_COVER_TOLERANCE_PX);
    if window.is_empty()
        || work_area.is_empty()
        || i64::from(work_area.width()) <= tol * 2
        || i64::from(work_area.height()) <= tol * 2
    {
        return false;
    }
    i64::from(window.left) <= i64::from(work_area.left) + tol
        && i64::from(window.top) <= i64::from(work_area.top) + tol
        && i64::from(window.right) >= i64::from(work_area.right) - tol
        && i64::from(window.bottom) >= i64::from(work_area.bottom) - tol
}

/// True when at least one opaque visible window in `windows` covers `work_area`.
pub fn work_area_covered(work_area: PixelRect, windows: &[PixelWindow]) -> bool {
    windows
        .iter()
        .any(|w| w.opaque && rect_covers_work_area(w.frame, work_area))
}

/// Latest global window snapshot in physical pixels, projected per monitor into local point
/// `effects_core::screens::Snapshot`s.
///
/// `windows` is front-to-back (topmost z-order first), matching `EnumWindows` and macOS
/// `Snapshot.windows`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PixelSnapshot {
    pub windows: Vec<PixelWindow>,
    /// Those of `windows` that float over the others and catch no snow.
    pub panels: Vec<u32>,
    /// Visible masks whose top edges cannot support the cat.
    pub no_perch: Arc<[u32]>,
    pub held: Vec<u32>,
    pub minimised: Vec<u32>,
    pub trail: VecDeque<PixelWindow>,
}

impl PixelSnapshot {
    /// Appends a reading to the drag trail, oldest first, capped at `effects_core::screens::TRAIL`.
    pub fn note(&mut self, reading: PixelWindow) {
        if self.trail.len() == TRAIL {
            self.trail.pop_front();
        }
        self.trail.push_back(reading);
    }

    /// Projects this global physical-pixel snapshot into `monitor`'s local points, reusing `local`'s
    /// allocations. Mirrors `effects_core::screens::Snapshot::project` with per-monitor DPI scale:
    /// windows that span two monitors appear on both (each with that monitor's scale), while
    /// windows off `monitor` move into `local.held` so their piles wait rather than drop.
    pub fn project(&self, monitor: &Monitor, local: &mut Snapshot) {
        let to_local = |w: &PixelWindow| Window {
            id: w.id,
            frame: monitor.pixels_to_local_points(w.frame),
            seen: w.seen,
        };
        local.panels.clone_from(&self.panels);
        local.held.clone_from(&self.held);
        local.minimised.clone_from(&self.minimised);
        local.windows.clear();
        for w in &self.windows {
            if w.frame.intersects(monitor.frame) {
                local.windows.push(to_local(w));
            } else if !self.panels.contains(&w.id) {
                local.held.push(w.id);
            }
        }
        local.trail.clear();
        local.trail.extend(self.trail.iter().map(to_local));
    }

    /// Convenience wrapper returning `(windows, held)` in `monitor`'s local points.
    pub fn on(&self, monitor: &Monitor) -> (Vec<Window>, Vec<u32>) {
        let mut local = Snapshot::default();
        self.project(monitor, &mut local);
        (local.windows, local.held)
    }
}

/// Top-level Win32 window attributes read by the `cfg(windows)` layer for filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowCandidate {
    /// `HWND` truncated to `u32`.
    pub id: u32,
    pub pid: u32,
    /// Global physical pixels, including resize borders only on GetWindowRect fallback.
    pub frame: PixelRect,
    /// Of the monitor it is on, read only for a window that `may_float`.
    pub work_area: PixelRect,
    /// DWM confirmed both the visible bounds and the uncloaked state.
    pub dwm_confirmed: bool,
    pub visible: bool,
    /// `IsIconic(hwnd)`.
    pub iconic: bool,
    /// Non-zero `DWMWA_CLOAKED` (other virtual desktop, suspended UWP, or shell-cloaked).
    pub cloaked: bool,
    pub style: u32,
    pub ex_style: u32,
    /// Whether `GetWindow(hwnd, GW_OWNER)` is non-null.
    pub has_owner: bool,
    /// `GetLayeredWindowAttributes` `bAlpha` when `WS_EX_LAYERED` uses `LWA_ALPHA`; `None` for
    /// non-layered windows and `UpdateLayeredWindow` per-pixel alpha windows.
    pub layered_alpha: Option<u8>,
    pub class_name: String,
}

impl WindowCandidate {
    fn can_perch(&self) -> bool {
        self.dwm_confirmed && self.style & WS_MAXIMIZE == 0
    }

    fn is_opaque(&self) -> bool {
        self.dwm_confirmed && (self.ex_style & (WS_EX_LAYERED | WS_EX_TRANSPARENT)) == 0
    }

    /// Whether a window that `may_float` hides what is behind it. Windows doesn't say which are
    /// see-through: the ones with an alpha of their own per pixel may be, and so may an overlay
    /// over the whole work area.
    fn floats(&self) -> bool {
        let (width, height) = MIN_PANEL_PX;
        self.visible
            && !self.iconic
            && !self.cloaked
            && self.frame.width() >= width
            && self.frame.height() >= height
            && !rect_covers_work_area(self.frame, self.work_area)
            && ((self.ex_style & WS_EX_LAYERED) == 0 || self.layered_alpha.is_some_and(|a| a != 0))
    }
}

/// Result of classifying a top-level window candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    /// Visible app window on the current desktop: included in `Snapshot.windows`.
    Visible,
    /// Minimised app window (`IsIconic`): excluded from `windows` and `held`, triggers `minimised`.
    Minimised,
    /// Alive app window off the current desktop (cloaked or hidden): may stay in `held`.
    OffDesktop,
    /// Topmost tool or no-activate window: hides what is behind it, but has no pile of its own.
    Panel,
    /// Not an app window (own process, shell/system surface, tool window, transparent, zero-sized).
    Ignored,
}

/// The smallest panel worth hiding snow behind, in physical pixels.
const MIN_PANEL_PX: (i32, i32) = (48, 32);

/// Whether `class_name` matches one of the excluded shell/system window classes.
pub fn is_excluded_class(class_name: &str) -> bool {
    EXCLUDED_CLASSES
        .iter()
        .any(|&excluded| excluded.eq_ignore_ascii_case(class_name))
}

/// Fast pre-DWM rejection check: true when identity, styles or class rule out a window before
/// querying DWM attributes (`DWMWA_CLOAKED`, `DWMWA_EXTENDED_FRAME_BOUNDS`).
///
/// Owned windows and dialogs (such as Save/Open `#32770` dialogs or Preferences windows) are
/// intentionally allowed when they are not tool/no-activate/click-through surfaces, matching macOS
/// tracking all normal app windows at layer 0.
pub fn is_candidate_ignored(
    pid: u32,
    own_pid: u32,
    style: u32,
    ex_style: u32,
    class_name: &str,
) -> bool {
    if pid == own_pid || (style & WS_CHILD) != 0 || is_excluded_class(class_name) {
        return true;
    }
    let app_window = (ex_style & WS_EX_APPWINDOW) != 0;
    if !app_window && (ex_style & WS_EX_TOOLWINDOW) != 0 {
        return true;
    }
    if !app_window && (ex_style & WS_EX_NOACTIVATE) != 0 {
        return true;
    }
    let click_through_layered =
        (ex_style & (WS_EX_LAYERED | WS_EX_TRANSPARENT)) == (WS_EX_LAYERED | WS_EX_TRANSPARENT);
    !app_window && click_through_layered
}

/// Whether identity, styles and class allow a floating panel. No app window passes, and like
/// `is_candidate_ignored` it needs no DWM query.
pub fn may_float(pid: u32, own_pid: u32, style: u32, ex_style: u32, class_name: &str) -> bool {
    pid != own_pid
        && (style & WS_CHILD) == 0
        && (ex_style & WS_EX_TOPMOST) != 0
        && (ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)) != 0
        && (ex_style & (WS_EX_APPWINDOW | WS_EX_TRANSPARENT)) == 0
        && !is_excluded_class(class_name)
}

/// Classifies a top-level window candidate.
pub fn classify_window(candidate: &WindowCandidate, own_pid: u32) -> WindowState {
    if may_float(
        candidate.pid,
        own_pid,
        candidate.style,
        candidate.ex_style,
        &candidate.class_name,
    ) {
        return if candidate.floats() {
            WindowState::Panel
        } else {
            WindowState::Ignored
        };
    }
    if is_candidate_ignored(
        candidate.pid,
        own_pid,
        candidate.style,
        candidate.ex_style,
        &candidate.class_name,
    ) {
        return WindowState::Ignored;
    }
    // Check iconic and cloaked/hidden before frame bounds: minimised and suspended windows often
    // report off-screen stub or zero-sized frames.
    if candidate.iconic {
        return WindowState::Minimised;
    }
    if !candidate.visible || candidate.cloaked {
        return WindowState::OffDesktop;
    }
    if (candidate.ex_style & WS_EX_LAYERED) != 0 && candidate.layered_alpha == Some(0) {
        return WindowState::Ignored;
    }
    if candidate.frame.is_empty() {
        return WindowState::Ignored;
    }
    WindowState::Visible
}

/// True when `candidate` is a visible app window that belongs in `Snapshot.windows`.
pub fn is_app_window(candidate: &WindowCandidate, own_pid: u32) -> bool {
    classify_window(candidate, own_pid) == WindowState::Visible
}

/// Filters top-level candidates into visible `PixelWindow`s, keeping front-to-back z-order
/// (matching `EnumWindows` and macOS `Snapshot.windows`).
pub fn filter_windows(candidates: &[WindowCandidate], own_pid: u32, seen: f64) -> Vec<PixelWindow> {
    candidates
        .iter()
        .filter(|c| is_app_window(c, own_pid))
        .map(|c| PixelWindow {
            id: c.id,
            frame: c.frame,
            seen,
            opaque: c.is_opaque(),
        })
        .collect()
}

/// Maintains `PixelSnapshot` across full enumerations and single-window drag updates:
/// tracks which off-desktop windows stay `held` and which newly minimised windows spill.
#[derive(Clone, Debug, Default)]
pub struct SnapshotState {
    snapshot: PixelSnapshot,
    last_visible: Vec<u32>,
    held: Vec<u32>,
    minimised: Vec<(u32, f64)>,
}

impl SnapshotState {
    pub fn snapshot(&self) -> &PixelSnapshot {
        &self.snapshot
    }

    /// True if `id` is currently visible on screen or held off-desktop.
    pub fn knows_window(&self, id: u32) -> bool {
        self.last_visible.contains(&id)
            || self.held.contains(&id)
            || self.snapshot.panels.contains(&id)
    }

    /// Clears the drag trail without discarding tracked window presence.
    pub fn clear_trail(&mut self) {
        self.snapshot.trail.clear();
    }

    /// Resets all tracked state (used when pausing/stopping tracking).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Applies one full front-to-back `EnumWindows` candidate list at timestamp `seen`.
    pub fn apply_full(
        &mut self,
        candidates: &[WindowCandidate],
        own_pid: u32,
        seen: f64,
        dragged: Option<u32>,
    ) -> &PixelSnapshot {
        let mut visible = Vec::new();
        let mut minimised_now = Vec::new();
        let mut off_desktop_now = Vec::new();

        let mut no_perch = Vec::new();
        self.snapshot.panels.clear();
        for c in candidates {
            match classify_window(c, own_pid) {
                state @ (WindowState::Visible | WindowState::Panel) => {
                    let panel = state == WindowState::Panel;
                    if panel {
                        self.snapshot.panels.push(c.id);
                    }
                    if panel || !c.can_perch() {
                        no_perch.push(c.id);
                    }
                    visible.push(PixelWindow {
                        id: c.id,
                        frame: c.frame,
                        seen,
                        opaque: !panel && c.is_opaque(),
                    });
                }
                WindowState::Minimised => minimised_now.push(c.id),
                WindowState::OffDesktop => off_desktop_now.push(c.id),
                WindowState::Ignored => {}
            }
        }

        let is_visible = |id: u32| visible.iter().any(|w| w.id == id);

        // Windows that just left the visible set: spill if minimised, hold if off-desktop, drop if closed.
        for &id in &self.last_visible {
            if is_visible(id) {
                continue;
            }
            if minimised_now.contains(&id) {
                self.held.retain(|&h| h != id);
                record_minimised(&mut self.minimised, id, seen);
            } else if off_desktop_now.contains(&id) && !self.held.contains(&id) {
                self.held.push(id);
            }
        }

        // Reconcile previously held windows: returned to screen, minimised while held, or closed.
        let mut still_held = Vec::with_capacity(self.held.len());
        for &id in &self.held {
            if is_visible(id) {
                continue;
            }
            if minimised_now.contains(&id) {
                record_minimised(&mut self.minimised, id, seen);
            } else if off_desktop_now.contains(&id) {
                still_held.push(id);
            }
        }
        let over = still_held.len().saturating_sub(MAX_HELD);
        still_held.drain(..over);
        self.held = still_held;

        self.minimised
            .retain(|&(id, at)| !is_visible(id) && seen - at < MINIMISED_FOR);

        let panels = &self.snapshot.panels;
        let app_windows = visible.iter().filter(|w| !panels.contains(&w.id));
        self.last_visible = app_windows.map(|w| w.id).collect();
        self.snapshot.windows = visible;
        if self.snapshot.no_perch.as_ref() != no_perch {
            self.snapshot.no_perch = no_perch.into();
        }
        self.snapshot.held.clone_from(&self.held);
        self.snapshot.minimised.clear();
        self.snapshot
            .minimised
            .extend(self.minimised.iter().map(|&(id, _)| id));

        if let Some(drag_id) = dragged
            && let Some(w) = self
                .snapshot
                .windows
                .iter()
                .find(|w| w.id == drag_id)
                .copied()
        {
            self.snapshot.note(w);
        }

        &self.snapshot
    }

    /// Applies a single-window reading (during a drag) and appends it to `trail`.
    /// Returns true if the candidate is a visible app window or panel and was recorded.
    pub fn apply_single(&mut self, candidate: &WindowCandidate, own_pid: u32, seen: f64) -> bool {
        let state = classify_window(candidate, own_pid);
        if !matches!(state, WindowState::Visible | WindowState::Panel) {
            return false;
        }
        let panel = state == WindowState::Panel;
        let reading = PixelWindow {
            id: candidate.id,
            frame: candidate.frame,
            seen,
            opaque: !panel && candidate.is_opaque(),
        };
        if let Some(existing) = self
            .snapshot
            .windows
            .iter_mut()
            .find(|w| w.id == candidate.id)
        {
            *existing = reading;
            let excluded = panel || !candidate.can_perch();
            if self.snapshot.no_perch.contains(&candidate.id) != excluded {
                let mut ids = self.snapshot.no_perch.to_vec();
                if excluded {
                    ids.push(candidate.id);
                } else {
                    ids.retain(|&id| id != candidate.id);
                }
                self.snapshot.no_perch = ids.into();
            }
        }
        self.snapshot.note(reading);
        true
    }
}

fn record_minimised(minimised: &mut Vec<(u32, f64)>, id: u32, seen: f64) {
    if let Some(entry) = minimised.iter_mut().find(|(existing, _)| *existing == id) {
        entry.1 = seen;
    } else {
        minimised.push((id, seen));
    }
}

/// Classification of the WinEvents subscribed to by `tracking`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEventKind {
    LocationChanged,
    MoveSizeStart,
    MoveSizeEnd,
    SwitchStart,
    SwitchEnd,
    MinimiseStart,
    MinimiseEnd,
    Shown,
    Hidden,
    Destroyed,
    Cloaked,
    Uncloaked,
    ForegroundChanged,
    Reordered,
}

/// Plain window event fed into `Coalescer`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowEvent {
    pub kind: WindowEventKind,
    /// `HWND` truncated to `u32`, or `0` for desktop-level events without a window target.
    pub window: u32,
    /// Monotonic timestamp in seconds.
    pub at: f64,
}

/// Action the event loop should take after processing an event or coalescing deadline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Query only this window's frame and note it in `trail`.
    ReadWindow(u32),
    /// Run a full `EnumWindows` pass and rebuild the snapshot.
    EnumerateAll,
}

/// Coalesces full enumerations and single-window drag reads on separate deadlines.
#[derive(Clone, Debug)]
pub struct Coalescer {
    dragging: Option<u32>,
    read_allowed_at: f64,
    pending_read: bool,
    full_allowed_at: f64,
    pending_full: bool,
    recheck_at: Option<f64>,
    min_enum_interval: f64,
}

impl Default for Coalescer {
    fn default() -> Self {
        Self::new()
    }
}

impl Coalescer {
    pub const fn new() -> Self {
        Self {
            dragging: None,
            read_allowed_at: 0.0,
            pending_read: false,
            full_allowed_at: 0.0,
            pending_full: false,
            recheck_at: None,
            min_enum_interval: MIN_ENUM_INTERVAL,
        }
    }

    pub fn with_max_rate(max_full_per_sec: u32) -> Self {
        let interval = if max_full_per_sec == 0 {
            MIN_ENUM_INTERVAL
        } else {
            1.0 / f64::from(max_full_per_sec)
        };
        Self {
            min_enum_interval: interval,
            ..Self::new()
        }
    }

    /// The window currently inside a move/size loop, if any.
    pub const fn dragging(&self) -> Option<u32> {
        self.dragging
    }

    /// Records a full enumeration, including those triggered by startup or resume.
    pub fn note_full_enumeration(&mut self, at: f64) {
        self.full_allowed_at = at + self.min_enum_interval;
        self.pending_full = false;
        // A full pass also samples the dragged window for the trail.
        if self.dragging.is_some() {
            self.note_drag_read(at);
        }
        if self.recheck_at.is_some_and(|due| at >= due) {
            self.recheck_at = None;
        }
    }

    /// Resets drag and pending work on pause/resume.
    pub fn reset(&mut self) {
        *self = Self {
            min_enum_interval: self.min_enum_interval,
            ..Self::new()
        };
    }

    /// Feeds one plain event and returns the immediate action to execute.
    pub fn on_event(&mut self, event: WindowEvent) -> Action {
        self.record_event(event);
        self.tick(event.at)
    }

    /// Record a batch in order, then tick once at the actual sampling time.
    pub(crate) fn record_event(&mut self, event: WindowEvent) {
        use WindowEventKind::*;

        let target = Some(event.window);
        match event.kind {
            ForegroundChanged | SwitchStart | SwitchEnd | Reordered => {}
            MoveSizeEnd if event.window == 0 && self.dragging.is_some() => self.end_drag(),
            _ if event.window == 0 => return,
            MoveSizeStart => {
                self.dragging = target;
                self.pending_read = true;
                return;
            }
            LocationChanged if self.dragging == target => {
                self.pending_read = true;
                return;
            }
            MoveSizeEnd | MinimiseStart | Hidden | Destroyed | Cloaked => {
                if self.dragging == target {
                    self.end_drag();
                }
            }
            LocationChanged | MinimiseEnd | Shown | Uncloaked => {}
        }
        if matches!(event.kind, MinimiseStart | MinimiseEnd | SwitchEnd) {
            self.recheck_at = Some(event.at + MINIMISE_RECHECK_DELAY);
        }
        self.pending_full = true;
    }

    #[cfg(any(windows, test))]
    pub(crate) fn retry_enumeration(&mut self, at: f64) {
        self.recheck_at.get_or_insert(at + 1.);
    }

    #[cfg(any(windows, test))]
    pub(crate) fn events_lost(&mut self, at: f64) {
        // A discarded event could have ended a drag or started a minimise transition.
        self.end_drag();
        self.pending_full = true;
        self.recheck_at = Some(at + MINIMISE_RECHECK_DELAY);
    }

    fn end_drag(&mut self) {
        self.dragging = None;
        self.pending_read = false;
    }

    fn note_drag_read(&mut self, at: f64) {
        self.pending_read = false;
        self.read_allowed_at = at + MIN_DRAG_INTERVAL;
    }

    fn full_deadline(&self) -> Option<f64> {
        if self.pending_full {
            Some(self.full_allowed_at)
        } else {
            self.recheck_at.map(|due| due.max(self.full_allowed_at))
        }
    }

    /// Monotonic timestamp (seconds) of the next pending action, if any.
    pub fn next_deadline(&self) -> Option<f64> {
        self.full_deadline()
            .into_iter()
            .chain(self.pending_read.then_some(self.read_allowed_at))
            .reduce(f64::min)
    }

    /// Run at most one action, preferring a full pass when both are due.
    pub fn tick(&mut self, at: f64) -> Action {
        if self.full_deadline().is_some_and(|due| at >= due) {
            self.note_full_enumeration(at);
            return Action::EnumerateAll;
        }
        if self.pending_read
            && at >= self.read_allowed_at
            && let Some(window) = self.dragging
        {
            self.note_drag_read(at);
            return Action::ReadWindow(window);
        }
        Action::None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const OWN_PID: u32 = 4242;

    pub(crate) fn monitor(
        handle: u64,
        frame: PixelRect,
        work_area: PixelRect,
        scale: f64,
    ) -> Monitor {
        Monitor {
            handle,
            frame,
            work_area,
            scale,
            dpi_confirmed: true,
            primary: frame.left == 0 && frame.top == 0,
            display: Display {
                vendor: 0x10ac,
                model: 0xd0e4,
                serial: 0,
                unit: handle as u32,
                id: handle as u32,
            },
        }
    }

    pub(crate) fn candidate(id: u32, frame: PixelRect) -> WindowCandidate {
        WindowCandidate {
            id,
            pid: 1000,
            frame,
            work_area: PixelRect::new(0, 0, 1920, 1032),
            dwm_confirmed: true,
            visible: true,
            iconic: false,
            cloaked: false,
            style: 0,
            ex_style: 0,
            has_owner: false,
            layered_alpha: None,
            class_name: "Notepad".to_owned(),
        }
    }

    #[test]
    fn uncertain_and_maximised_frames_remain_masks_but_never_perches() {
        let mut tracker = SnapshotState::default();
        let frame = PixelRect::new(80, 96, 720, 400);
        let mut w = candidate(1, frame);
        w.dwm_confirmed = false;
        let mut maximised = candidate(2, frame);
        maximised.style = WS_MAXIMIZE;
        let snap = tracker.apply_full(
            &[w.clone(), maximised, candidate(3, frame)],
            OWN_PID,
            0.,
            None,
        );
        assert_eq!(&*snap.no_perch, &[1, 2]);
        assert_eq!(snap.windows.len(), 3);
        w.dwm_confirmed = true;
        assert!(tracker.apply_single(&w, OWN_PID, 0.1));
        assert_eq!(&*tracker.snapshot().no_perch, &[2]);
        w.style = WS_MAXIMIZE;
        assert!(tracker.apply_single(&w, OWN_PID, 0.2));
        assert!(tracker.snapshot().no_perch.contains(&1));
        w.iconic = true;
        let snap = tracker.apply_full(&[w], OWN_PID, 0.3, None);
        assert!(snap.no_perch.is_empty());
        assert_eq!(snap.minimised, [1]);
    }

    /// A topmost tool window, such as a media player's floating controls.
    fn panel(id: u32, frame: PixelRect) -> WindowCandidate {
        WindowCandidate {
            ex_style: WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            ..candidate(id, frame)
        }
    }

    #[test]
    fn only_topmost_tool_and_no_activate_windows_float() {
        let frame = PixelRect::new(100, 100, 500, 160);
        let state = |ex_style, layered_alpha| {
            let w = WindowCandidate {
                ex_style,
                layered_alpha,
                ..candidate(1, frame)
            };
            classify_window(&w, OWN_PID)
        };
        let tool = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        assert_eq!(state(tool, None), WindowState::Panel);
        for (ex_style, alpha, expected) in [
            (WS_EX_TOPMOST | WS_EX_NOACTIVATE, None, WindowState::Panel),
            (tool | WS_EX_LAYERED, Some(200), WindowState::Panel),
            // Perhaps see-through, invisible, or click-through.
            (tool | WS_EX_LAYERED, None, WindowState::Ignored),
            (tool | WS_EX_LAYERED, Some(0), WindowState::Ignored),
            (tool | WS_EX_TRANSPARENT, None, WindowState::Ignored),
            // Among the app windows, not over them.
            (WS_EX_TOOLWINDOW, None, WindowState::Ignored),
            // App windows kept on top go on catching snow.
            (WS_EX_TOPMOST, None, WindowState::Visible),
            (tool | WS_EX_APPWINDOW, None, WindowState::Visible),
        ] {
            assert_eq!(state(ex_style, alpha), expected, "{ex_style:#x} {alpha:?}");
        }
    }

    #[test]
    fn a_panel_that_hides_nothing_is_ignored_rather_than_held_or_minimised() {
        let frame = PixelRect::new(100, 100, 500, 160);
        let work_area = candidate(1, frame).work_area;
        type Change = fn(&mut WindowCandidate);
        let changes: [Change; 9] = [
            |w| w.pid = OWN_PID,
            |w| w.style = WS_CHILD,
            |w| w.class_name = "tooltips_class32".to_owned(),
            |w| w.visible = false,
            |w| w.cloaked = true,
            |w| w.iconic = true,
            |w| w.frame.right = w.frame.left + 47,
            |w| w.frame.bottom = w.frame.top + 31,
            |w| w.frame = w.work_area,
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut w = panel(1, frame);
            change(&mut w);
            assert_eq!(classify_window(&w, OWN_PID), WindowState::Ignored, "{i}");
        }
        for frame in [
            PixelRect::from_xywh(100, 100, 48, 32),
            PixelRect {
                top: work_area.top + 200,
                ..work_area
            },
        ] {
            assert_eq!(
                classify_window(&panel(1, frame), OWN_PID),
                WindowState::Panel
            );
        }
    }

    #[test]
    fn panels_keep_their_place_but_are_no_app_windows() {
        let frame = PixelRect::new(100, 100, 500, 400);
        let mut state = SnapshotState::default();
        let mut windows = [panel(5, frame), candidate(1, frame), panel(6, frame)];
        let snap = state.apply_full(&windows, OWN_PID, 1.0, None);
        let ids: Vec<u32> = snap.windows.iter().map(|w| w.id).collect();
        assert_eq!((&ids[..], &snap.panels[..]), (&[5, 1, 6][..], &[5, 6][..]));
        assert_eq!(&*snap.no_perch, &[5, 6]);
        assert!(!work_area_covered(frame, &snap.windows[..1]));
        assert!(work_area_covered(frame, &snap.windows[1..2]));
        assert!([5, 1, 6].iter().all(|&id| state.knows_window(id)));

        // Dragged alone.
        windows[0].frame = PixelRect::new(140, 100, 540, 400);
        assert!(state.apply_single(&windows[0], OWN_PID, 1.016));
        assert_eq!(state.snapshot().windows[0].frame, windows[0].frame);
        assert_eq!(&*state.snapshot().no_perch, &[5, 6]);

        // Hidden or closed, they leave nothing behind.
        windows[0].cloaked = true;
        let snap = state.apply_full(&windows[..2], OWN_PID, 2.0, None);
        assert_eq!((snap.windows.len(), snap.panels.len()), (1, 0));
        assert!(snap.held.is_empty() && snap.minimised.is_empty());
        assert!(!state.knows_window(5) && !state.knows_window(6));

        // An app window that starts to float is one of them, not a held window.
        windows[1].ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let snap = state.apply_full(&windows[1..2], OWN_PID, 3.0, None);
        assert_eq!((&snap.panels[..], snap.held.len()), (&[1][..], 0));
        windows[1].visible = false;
        assert!(
            state
                .apply_full(&windows[1..2], OWN_PID, 4.0, None)
                .held
                .is_empty()
        );
    }

    #[test]
    fn pixel_rect_touching_edges_and_empty_rects_do_not_intersect() {
        let a = PixelRect::new(0, 0, 1920, 1080);
        assert!(!a.intersects(PixelRect::new(1920, 0, 3840, 1080)));
        assert!(!a.intersects(PixelRect::new(0, 1080, 1920, 2160)));
        assert!(!a.intersects(PixelRect::new(100, 100, 100, 200)));
        assert!(!a.intersects(PixelRect::new(200, 100, 100, 200)));
        assert!(a.intersects(PixelRect::new(1919, 1079, 2500, 1500)));
        assert_eq!(
            a.intersect(PixelRect::new(1900, 1000, 2000, 1200)),
            Some(PixelRect::new(1900, 1000, 1920, 1080))
        );
        assert_eq!(a.intersect(PixelRect::new(1920, 0, 2000, 500)), None);
    }

    #[test]
    fn global_pixels_and_local_points_round_trip_across_scales_and_offsets() {
        // Primary 1920x1080 @ 100%, secondary to the left @ 150%, tertiary above @ 125%.
        let monitors = [
            monitor(
                1,
                PixelRect::new(0, 0, 1920, 1080),
                PixelRect::new(0, 0, 1920, 1032),
                scale_from_dpi(96),
            ),
            monitor(
                2,
                PixelRect::new(-3840, 0, 0, 2160),
                PixelRect::new(-3840, 0, 0, 2088),
                scale_from_dpi(144),
            ),
            monitor(
                3,
                PixelRect::new(240, -1440, 2800, 0),
                PixelRect::new(240, -1440, 2800, 0),
                scale_from_dpi(120),
            ),
        ];

        assert_eq!(monitors[0].size_points(), [1920.0, 1080.0]);
        assert_eq!(monitors[1].size_points(), [2560.0, 1440.0]);
        assert_eq!(monitors[2].size_points(), [2048.0, 1152.0]);

        let sample_rects = [
            PixelRect::new(100, 50, 900, 650),
            PixelRect::new(-3500, 123, -1201, 1777),
            PixelRect::new(241, -1439, 1000, -12),
        ];
        for mon in monitors {
            for px in sample_rects {
                let local = mon.pixels_to_local_points(px);
                assert_eq!(mon.local_points_to_pixels(local), px);
            }
            let pt = mon.pixel_point_to_local(-123, 456);
            assert_eq!(mon.local_point_to_pixel(pt), (-123, 456));
        }
        assert_eq!(scale_from_dpi(0), 1.0);
        assert_eq!(scale_from_dpi(192), 2.0);
    }

    #[test]
    fn snapshot_projects_spanning_windows_with_each_monitors_scale_and_holds_the_rest() {
        // Left monitor @ 100% (1920x1080), right monitor @ 200% (3840x2160 -> 1920x1080 pt).
        let left = monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            1.0,
        );
        let right = monitor(
            2,
            PixelRect::new(1920, 0, 5760, 2160),
            PixelRect::new(1920, 0, 5760, 2064),
            2.0,
        );

        let mut global = PixelSnapshot {
            windows: vec![
                // On left only.
                PixelWindow {
                    id: 10,
                    frame: PixelRect::new(100, 100, 500, 400),
                    seen: 1.0,
                    opaque: true,
                },
                // Spans across the seam between left (1x) and right (2x).
                PixelWindow {
                    id: 20,
                    frame: PixelRect::new(1720, 200, 2520, 800),
                    seen: 1.0,
                    opaque: true,
                },
                // Flush with right's left edge: belongs to right only.
                PixelWindow {
                    id: 30,
                    frame: PixelRect::new(1920, 400, 2920, 1000),
                    seen: 1.0,
                    opaque: true,
                },
                // A panel on right waits on neither monitor.
                PixelWindow {
                    id: 40,
                    frame: PixelRect::new(3000, 400, 3400, 460),
                    seen: 1.0,
                    opaque: false,
                },
            ],
            panels: vec![40],
            no_perch: Arc::default(),
            held: vec![99],
            minimised: vec![77],
            trail: VecDeque::new(),
        };
        global.note(PixelWindow {
            id: 20,
            frame: PixelRect::new(1720, 200, 2520, 800),
            seen: 1.02,
            opaque: true,
        });

        let mut on_left = Snapshot::default();
        global.project(&left, &mut on_left);
        assert_eq!(
            on_left.windows,
            vec![
                Window {
                    id: 10,
                    frame: Rect::new(100.0, 100.0, 400.0, 300.0),
                    seen: 1.0,
                },
                Window {
                    id: 20,
                    frame: Rect::new(1720.0, 200.0, 800.0, 600.0),
                    seen: 1.0,
                },
            ]
        );
        assert_eq!((on_left.held, on_left.panels), (vec![99, 30], vec![40]));
        assert_eq!(on_left.minimised, vec![77]);
        assert_eq!(
            on_left.trail[0].frame,
            Rect::new(1720.0, 200.0, 800.0, 600.0)
        );

        let mut on_right = Snapshot::default();
        global.project(&right, &mut on_right);
        assert_eq!(
            on_right.windows,
            vec![
                Window {
                    id: 20,
                    frame: Rect::new(-100.0, 100.0, 400.0, 300.0),
                    seen: 1.0,
                },
                Window {
                    id: 30,
                    frame: Rect::new(0.0, 200.0, 500.0, 300.0),
                    seen: 1.0,
                },
                Window {
                    id: 40,
                    frame: Rect::new(540.0, 200.0, 200.0, 30.0),
                    seen: 1.0,
                },
            ]
        );
        assert_eq!(on_right.held, vec![99, 10]);
        assert_eq!(on_right.minimised, vec![77]);
        assert_eq!(
            on_right.trail[0].frame,
            Rect::new(-100.0, 100.0, 400.0, 300.0)
        );

        // Reusing `on_right` clears old entries and preserves allocated storage.
        let capacity = on_right.windows.capacity();
        PixelSnapshot::default().project(&right, &mut on_right);
        assert!(on_right.windows.is_empty());
        assert!(on_right.held.is_empty());
        assert!(on_right.minimised.is_empty());
        assert!(on_right.trail.is_empty());
        assert_eq!(on_right.windows.capacity(), capacity);
    }

    #[test]
    fn trail_keeps_oldest_first_and_evicts_past_limit() {
        let mut snap = PixelSnapshot::default();
        for i in 0..(TRAIL as u32 + 5) {
            snap.note(PixelWindow {
                id: 1,
                frame: PixelRect::from_xywh(i as i32 * 10, 0, 400, 300),
                seen: f64::from(i) * 0.016,
                opaque: true,
            });
        }
        assert_eq!(snap.trail.len(), TRAIL);
        assert_eq!(snap.trail.front().unwrap().frame.left, 50);
        assert_eq!(
            snap.trail.back().unwrap().frame.left,
            (TRAIL as i32 + 4) * 10
        );
    }

    #[test]
    fn work_area_coverage_handles_maximised_overhang_autohide_and_non_opaque_windows() {
        let primary_work = PixelRect::new(0, 0, 1920, 1032);
        let autohide_work = PixelRect::new(0, 0, 1920, 1080);
        let left_work = PixelRect::new(-1920, 0, 0, 1040);

        // Exact fit, maximised extending past the monitor, and edge gaps within 4 px tolerance.
        assert!(rect_covers_work_area(primary_work, primary_work));
        assert!(rect_covers_work_area(
            PixelRect::new(-8, -8, 1928, 1040),
            primary_work
        ));
        assert!(rect_covers_work_area(
            PixelRect::new(0, 0, 1920, 1078),
            autohide_work
        ));
        assert!(rect_covers_work_area(
            PixelRect::new(4, 4, 1916, 1028),
            primary_work
        ));
        assert!(rect_covers_work_area(
            PixelRect::new(-1928, -8, 8, 1048),
            left_work
        ));

        // Beyond tolerance, half-screen, adjacent monitor, empty, or tiny degenerate rects.
        assert!(!rect_covers_work_area(
            PixelRect::new(5, 0, 1920, 1032),
            primary_work
        ));
        assert!(!rect_covers_work_area(
            PixelRect::new(0, 0, 1920, 1027),
            primary_work
        ));
        assert!(!rect_covers_work_area(
            PixelRect::new(0, 0, 960, 1032),
            primary_work
        ));
        assert!(!rect_covers_work_area(
            PixelRect::new(1920, 0, 3840, 1032),
            primary_work
        ));
        assert!(!rect_covers_work_area(
            PixelRect::new(0, 0, 0, 1032),
            primary_work
        ));
        assert!(!rect_covers_work_area(
            PixelRect::new(0, 0, 1920, 1032),
            PixelRect::new(0, 0, 8, 8)
        ));

        // Non-opaque, own-process, minimised, cloaked, and unconfirmed windows never count.
        let mut tracker = SnapshotState::default();
        let mut layered_translucent = candidate(1, primary_work);
        layered_translucent.ex_style = WS_EX_LAYERED;
        layered_translucent.layered_alpha = Some(200);

        let mut layered_per_pixel = candidate(2, primary_work);
        layered_per_pixel.ex_style = WS_EX_LAYERED;

        let mut transparent = candidate(3, primary_work);
        transparent.ex_style = WS_EX_TRANSPARENT;

        let mut unconfirmed = candidate(4, primary_work);
        unconfirmed.dwm_confirmed = false;

        let mut own_overlay = candidate(5, primary_work);
        own_overlay.pid = OWN_PID;

        let mut minimised = candidate(6, primary_work);
        minimised.iconic = true;

        let mut cloaked = candidate(7, primary_work);
        cloaked.cloaked = true;

        let snap = tracker.apply_full(
            &[
                layered_translucent,
                layered_per_pixel,
                transparent,
                unconfirmed,
                own_overlay,
                minimised,
                cloaked,
            ],
            OWN_PID,
            1.0,
            None,
        );
        assert!(!work_area_covered(primary_work, &snap.windows));

        // One opaque visible maximised window covers only the monitor it fills.
        let mut maximised = candidate(8, PixelRect::new(-8, -8, 1928, 1040));
        maximised.style = WS_MAXIMIZE;
        let snap = tracker.apply_full(&[maximised], OWN_PID, 2.0, None);
        assert!(work_area_covered(primary_work, &snap.windows));
        assert!(!work_area_covered(left_work, &snap.windows));
    }

    #[test]
    fn bottom_taskbar_becomes_dock_surface_and_respects_scale_and_shelf_rules() {
        // 4K monitor @ 200% with 96 px (48 pt) bottom taskbar.
        let primary = monitor(
            1,
            PixelRect::new(0, 0, 3840, 2160),
            PixelRect::new(0, 0, 3840, 2064),
            2.0,
        );
        let bar = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 2064, 3840, 2160),
            auto_hide: false,
        };
        let surface = taskbar_surface(&primary, Some(&bar)).unwrap();
        assert_eq!(surface, Rect::new(0.0, 1032.0, 1920.0, 48.0));
        // Compatible with `effects_core::objects::shelf`.
        assert_eq!(
            effects_core::objects::shelf(Some(surface), primary.size_points()[1]),
            Some(surface)
        );

        // Partial-width bottom bar keeps its horizontal extent and spans to the bottom edge.
        let narrow = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(400, 2064, 3440, 2144),
            auto_hide: false,
        };
        assert_eq!(
            taskbar_surface(&primary, Some(&narrow)),
            Some(Rect::new(200.0, 1032.0, 1520.0, 48.0))
        );

        // A strip too far above the bottom edge (> 40 pt) is rejected.
        let floating = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 1900, 3840, 1996),
            auto_hide: false,
        };
        assert_eq!(taskbar_surface(&primary, Some(&floating)), None);
    }

    #[test]
    fn monitor_placements_work_with_effects_core_unchanged() {
        let primary = monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            1.0,
        );
        let external = monitor(
            2,
            PixelRect::new(1920, 0, 5760, 2160),
            PixelRect::new(1920, 0, 5760, 2064),
            2.0,
        );
        let rescaled = Monitor {
            scale: 1.5,
            ..external
        };
        let before = [primary.placement(), external.placement()];
        let after = [primary.placement(), rescaled.placement()];
        assert_eq!(
            effects_core::screens::unchanged(&before, &after),
            vec![Some(0), None]
        );
    }

    #[test]
    fn top_left_right_and_auto_hide_taskbars_produce_no_surface() {
        let top_mon = monitor(
            1,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 48, 1920, 1080),
            1.0,
        );
        let left_mon = monitor(
            2,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(62, 0, 1920, 1080),
            1.0,
        );
        let right_mon = monitor(
            3,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1858, 1080),
            1.0,
        );
        let bottom_mon = monitor(
            4,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1032),
            1.0,
        );

        let top_bar = Taskbar {
            monitor: 1,
            edge: TaskbarEdge::Top,
            rect: PixelRect::new(0, 0, 1920, 48),
            auto_hide: false,
        };
        let left_bar = Taskbar {
            monitor: 2,
            edge: TaskbarEdge::Left,
            rect: PixelRect::new(0, 0, 62, 1080),
            auto_hide: false,
        };
        let right_bar = Taskbar {
            monitor: 3,
            edge: TaskbarEdge::Right,
            rect: PixelRect::new(1858, 0, 1920, 1080),
            auto_hide: false,
        };
        let auto_hide_bar = Taskbar {
            monitor: 4,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 1032, 1920, 1080),
            auto_hide: true,
        };
        // Bottom taskbar without a work-area inset (e.g. hidden/collapsed).
        let no_inset_mon = monitor(
            5,
            PixelRect::new(0, 0, 1920, 1080),
            PixelRect::new(0, 0, 1920, 1080),
            1.0,
        );
        let no_inset_bar = Taskbar {
            monitor: 5,
            edge: TaskbarEdge::Bottom,
            rect: PixelRect::new(0, 1032, 1920, 1080),
            auto_hide: false,
        };

        assert_eq!(taskbar_surface(&top_mon, Some(&top_bar)), None);
        assert_eq!(top_mon.local_area().menu_bar, 48.0);
        assert_eq!(taskbar_surface(&left_mon, Some(&left_bar)), None);
        assert_eq!(taskbar_surface(&right_mon, Some(&right_bar)), None);
        assert_eq!(taskbar_surface(&bottom_mon, Some(&auto_hide_bar)), None);
        assert_eq!(taskbar_surface(&no_inset_mon, Some(&no_inset_bar)), None);
        assert_eq!(taskbar_surface(&bottom_mon, None), None);
    }

    #[test]
    fn secondary_monitor_taskbar_and_edge_inference_match_windows_11_multi_display() {
        let primary = monitor(
            1,
            PixelRect::new(0, 0, 2560, 1440),
            PixelRect::new(0, 0, 2560, 1380),
            1.25,
        );
        let secondary_with_bar = monitor(
            2,
            PixelRect::new(2560, 0, 4480, 1080),
            PixelRect::new(2560, 0, 4480, 1032),
            1.0,
        );
        let secondary_without_bar = monitor(
            3,
            PixelRect::new(-1920, 0, 0, 1080),
            PixelRect::new(-1920, 0, 0, 1080),
            1.0,
        );

        let sec_rect = PixelRect::new(2560, 1032, 4480, 1080);
        assert_eq!(
            infer_taskbar_edge(secondary_with_bar.frame, sec_rect),
            Some(TaskbarEdge::Bottom)
        );
        assert_eq!(
            infer_taskbar_edge(primary.frame, PixelRect::new(0, 0, 2560, 60)),
            Some(TaskbarEdge::Top)
        );
        assert_eq!(
            infer_taskbar_edge(primary.frame, PixelRect::new(0, 0, 80, 1440)),
            Some(TaskbarEdge::Left)
        );
        assert_eq!(
            infer_taskbar_edge(primary.frame, PixelRect::new(2480, 0, 2560, 1440)),
            Some(TaskbarEdge::Right)
        );
        assert_eq!(infer_taskbar_edge(primary.frame, sec_rect), None);

        let mut layout = DisplayLayout {
            monitors: vec![secondary_without_bar, primary, secondary_with_bar],
            taskbars: vec![
                Taskbar {
                    monitor: 1,
                    edge: TaskbarEdge::Bottom,
                    rect: PixelRect::new(0, 1380, 2560, 1440),
                    auto_hide: false,
                },
                Taskbar {
                    monitor: 2,
                    edge: TaskbarEdge::Bottom,
                    rect: sec_rect,
                    auto_hide: false,
                },
            ],
        };
        layout.sort_primary_first();
        assert_eq!(layout.monitors[0].handle, 1);

        let surfaces = layout.taskbar_surfaces();
        assert_eq!(
            surfaces,
            vec![
                Some(Rect::new(0.0, 1104.0, 2048.0, 48.0)),
                None,
                Some(Rect::new(0.0, 1032.0, 1920.0, 48.0)),
            ]
        );
    }

    #[test]
    fn window_filter_excludes_non_app_surfaces_and_keeps_z_order_maximised_and_dialogs() {
        let normal_frame = PixelRect::new(100, 100, 900, 700);
        let maximised_frame = PixelRect::new(0, 0, 1920, 1032);

        let mut candidates = vec![
            // 1: Normal front app window (kept first).
            candidate(1, normal_frame),
            // 2: Maximised window (kept).
            WindowCandidate {
                style: WS_MAXIMIZE,
                ..candidate(2, maximised_frame)
            },
            // 3: Owned modal dialog (kept, matches macOS layer 0).
            WindowCandidate {
                has_owner: true,
                class_name: "#32770".to_owned(),
                ..candidate(3, PixelRect::new(200, 200, 700, 500))
            },
            // 4: UWP app hosted in ApplicationFrameWindow (kept).
            WindowCandidate {
                class_name: "ApplicationFrameWindow".to_owned(),
                ..candidate(4, normal_frame)
            },
            // 5: Tool window with explicit WS_EX_APPWINDOW override (kept).
            WindowCandidate {
                ex_style: WS_EX_TOOLWINDOW | WS_EX_APPWINDOW,
                ..candidate(5, normal_frame)
            },
            // 6: Translucent layered window with non-zero alpha (kept).
            WindowCandidate {
                ex_style: WS_EX_LAYERED,
                layered_alpha: Some(220),
                ..candidate(6, normal_frame)
            },
            // 7: UpdateLayeredWindow per-pixel alpha window (layered_alpha None -> kept).
            WindowCandidate {
                ex_style: WS_EX_LAYERED,
                layered_alpha: None,
                ..candidate(7, normal_frame)
            },
            // Excluded below:
            // 10: Own process.
            WindowCandidate {
                pid: OWN_PID,
                ..candidate(10, normal_frame)
            },
            // 11: Invisible.
            WindowCandidate {
                visible: false,
                ..candidate(11, normal_frame)
            },
            // 12: Cloaked (another virtual desktop / suspended UWP).
            WindowCandidate {
                cloaked: true,
                ..candidate(12, normal_frame)
            },
            // 13: Minimised (iconic).
            WindowCandidate {
                iconic: true,
                ..candidate(13, PixelRect::new(-32000, -32000, -31840, -31972))
            },
            // 14: Zero-sized.
            candidate(14, PixelRect::new(100, 100, 100, 500)),
            // 15: Tool window without WS_EX_APPWINDOW.
            WindowCandidate {
                ex_style: WS_EX_TOOLWINDOW,
                ..candidate(15, normal_frame)
            },
            // 16: No-activate overlay without WS_EX_APPWINDOW.
            WindowCandidate {
                ex_style: WS_EX_NOACTIVATE,
                ..candidate(16, normal_frame)
            },
            // 17: Fully transparent layered window (alpha == 0).
            WindowCandidate {
                ex_style: WS_EX_LAYERED,
                layered_alpha: Some(0),
                ..candidate(17, normal_frame)
            },
            // 18: Click-through layered overlay without WS_EX_APPWINDOW.
            WindowCandidate {
                ex_style: WS_EX_LAYERED | WS_EX_TRANSPARENT,
                ..candidate(18, normal_frame)
            },
            // 19: Child window.
            WindowCandidate {
                style: WS_CHILD,
                ..candidate(19, normal_frame)
            },
        ];

        // Every excluded shell/system class must be filtered out, case-insensitively.
        for (i, &cls) in EXCLUDED_CLASSES.iter().enumerate() {
            candidates.push(WindowCandidate {
                class_name: cls.to_ascii_uppercase(),
                ..candidate(100 + i as u32, normal_frame)
            });
        }

        let visible = filter_windows(&candidates, OWN_PID, 5.0);
        let ids: Vec<u32> = visible.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(
            classify_window(&candidates[8], OWN_PID),
            WindowState::OffDesktop
        );
        assert_eq!(
            classify_window(&candidates[9], OWN_PID),
            WindowState::OffDesktop
        );
        assert_eq!(
            classify_window(&candidates[10], OWN_PID),
            WindowState::Minimised
        );
    }

    #[test]
    fn snapshot_state_tracks_held_minimised_closed_and_drag_trail() {
        let frame = PixelRect::new(100, 100, 900, 700);
        let mut state = SnapshotState::default();

        // Initial enumeration: 3 visible windows (1, 2, 3) plus an unseen hidden window (99).
        let unseen_hidden = WindowCandidate {
            visible: false,
            ..candidate(99, frame)
        };
        state.apply_full(
            &[
                candidate(1, frame),
                candidate(2, frame),
                candidate(3, frame),
                unseen_hidden.clone(),
            ],
            OWN_PID,
            1.0,
            None,
        );
        assert_eq!(
            state
                .snapshot()
                .windows
                .iter()
                .map(|w| w.id)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
        assert!(
            state.snapshot().held.is_empty(),
            "never-seen hidden window is not held"
        );
        assert!(state.snapshot().minimised.is_empty());

        // Single-window drag updates window 1 and appends to trail.
        let moved = candidate(1, PixelRect::new(140, 120, 940, 720));
        assert!(state.apply_single(&moved, OWN_PID, 1.016));
        assert_eq!(state.snapshot().windows[0].frame, moved.frame);
        assert_eq!(state.snapshot().trail.len(), 1);
        assert_eq!(state.snapshot().trail[0].seen, 1.016);

        // Next full enum: 1 cloaked (switched virtual desktop -> held), 2 minimised (-> minimised),
        // 3 closed (absent -> neither visible nor held -> spills immediately).
        let cloaked_1 = WindowCandidate {
            cloaked: true,
            ..moved
        };
        let minimised_2 = WindowCandidate {
            iconic: true,
            frame: PixelRect::new(-32000, -32000, -32000, -32000),
            ..candidate(2, frame)
        };
        state.apply_full(
            &[cloaked_1.clone(), minimised_2.clone(), unseen_hidden],
            OWN_PID,
            2.0,
            None,
        );
        assert!(state.snapshot().windows.is_empty());
        assert_eq!(state.snapshot().held, vec![1]);
        assert_eq!(state.snapshot().minimised, vec![2]);

        // After MINIMISED_FOR elapses, window 2 expires from `minimised`, while 1 stays held.
        state.apply_full(
            &[cloaked_1, minimised_2],
            OWN_PID,
            2.0 + MINIMISED_FOR,
            None,
        );
        assert_eq!(state.snapshot().held, vec![1]);
        assert!(state.snapshot().minimised.is_empty());

        // Window 1 returns to screen: leaves `held`, enters `windows`.
        state.apply_full(&[candidate(1, frame)], OWN_PID, 5.0, None);
        assert_eq!(state.snapshot().windows.len(), 1);
        assert!(state.snapshot().held.is_empty());

        // Already-minimised window never seen on screen does not enter `minimised`.
        let mut fresh = SnapshotState::default();
        let pre_min = WindowCandidate {
            iconic: true,
            ..candidate(50, frame)
        };
        fresh.apply_full(
            &[candidate(10, frame), candidate(11, frame), pre_min],
            OWN_PID,
            0.0,
            None,
        );
        assert!(fresh.snapshot().minimised.is_empty());

        // Both 10 and 11 become cloaked (held); then 10 is minimised while held and 11 closes.
        let c10 = WindowCandidate {
            cloaked: true,
            ..candidate(10, frame)
        };
        let c11 = WindowCandidate {
            cloaked: true,
            ..candidate(11, frame)
        };
        fresh.apply_full(&[c10, c11], OWN_PID, 1.0, None);
        assert_eq!(fresh.snapshot().held, vec![10, 11]);
        let m10 = WindowCandidate {
            iconic: true,
            ..candidate(10, frame)
        };
        fresh.apply_full(&[m10], OWN_PID, 2.0, None);
        assert!(fresh.snapshot().held.is_empty());
        assert_eq!(fresh.snapshot().minimised, vec![10]);

        // Restoring 10 before MINIMISED_FOR clears it from `minimised` immediately.
        fresh.apply_full(&[candidate(10, frame)], OWN_PID, 2.5, None);
        assert!(fresh.snapshot().minimised.is_empty());
        assert_eq!(fresh.snapshot().windows.len(), 1);
    }

    #[test]
    fn held_windows_cap_at_max_held_keeping_newest() {
        let frame = PixelRect::new(0, 0, 500, 400);
        let mut state = SnapshotState::default();
        let all: Vec<WindowCandidate> = (0..MAX_HELD as u32 + 5)
            .map(|id| candidate(id, frame))
            .collect();
        state.apply_full(&all, OWN_PID, 1.0, None);
        let cloaked: Vec<WindowCandidate> = all
            .into_iter()
            .map(|c| WindowCandidate { cloaked: true, ..c })
            .collect();
        state.apply_full(&cloaked, OWN_PID, 2.0, None);
        assert_eq!(state.snapshot().held.len(), MAX_HELD);
        assert_eq!(state.snapshot().held[0], 5);
        assert_eq!(*state.snapshot().held.last().unwrap(), MAX_HELD as u32 + 4);
    }

    #[test]
    fn utf16z_to_string_stops_at_first_nul() {
        assert_eq!(
            utf16z_to_string(&[b'A' as u16, b'B' as u16, 0, b'C' as u16]),
            "AB"
        );
        assert_eq!(utf16z_to_string(&[b'X' as u16, b'Y' as u16]), "XY");
    }

    #[test]
    fn coalescer_limits_bursts_to_max_rate_and_flushes_trailing_edge() {
        let mut coalescer = Coalescer::new();
        let mut full_count = 0u32;

        // Sustained 1 ms burst of structural events across 1 full second [0.0, 1.0).
        for ms in 0..1000 {
            let t = f64::from(ms) * 0.001;
            if coalescer.tick(t) == Action::EnumerateAll {
                full_count += 1;
            }
            let event = WindowEvent {
                kind: if ms % 2 == 0 {
                    WindowEventKind::Shown
                } else {
                    WindowEventKind::Reordered
                },
                window: 10 + (ms % 5),
                at: t,
            };
            if coalescer.on_event(event) == Action::EnumerateAll {
                full_count += 1;
            }
        }
        assert_eq!(full_count, MAX_FULL_ENUMS_PER_SEC);
        assert!(coalescer.next_deadline().is_some());

        // Quiet after t = 1.0: one trailing flush captures the last burst, then nothing.
        let deadline = coalescer.next_deadline().unwrap();
        assert_eq!(coalescer.tick(deadline - 0.001), Action::None);
        assert_eq!(coalescer.tick(deadline), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
        assert_eq!(coalescer.tick(deadline + 1.0), Action::None);
    }

    #[test]
    fn a_failed_enumeration_retries_even_on_a_quiet_desktop() {
        let mut c = Coalescer::new();
        c.note_full_enumeration(1.);
        c.retry_enumeration(1.);
        assert_eq!(c.next_deadline(), Some(2.));
        assert_eq!(c.tick(1.5), Action::None);
        assert_eq!(c.tick(2.), Action::EnumerateAll);
        assert_eq!(c.next_deadline(), None);
        c.retry_enumeration(2.);
        c.reset();
        assert_eq!(c.next_deadline(), None);
    }

    #[test]
    fn coalescer_rechecks_a_lone_minimise_or_restore_once() {
        for kind in [WindowEventKind::MinimiseStart, WindowEventKind::MinimiseEnd] {
            let mut coalescer = Coalescer::new();
            let event = WindowEvent {
                kind,
                window: 5,
                at: 1.0,
            };
            assert_eq!(coalescer.on_event(event), Action::EnumerateAll);
            let due = event.at + MINIMISE_RECHECK_DELAY;
            assert_eq!(coalescer.next_deadline(), Some(due));
            assert_eq!(coalescer.tick(due - 0.001), Action::None);
            assert_eq!(coalescer.tick(due), Action::EnumerateAll);
            assert_eq!(coalescer.next_deadline(), None);
            assert_eq!(coalescer.tick(due + 1.0), Action::None);
        }
    }

    #[test]
    fn coalescer_keeps_one_recheck_after_a_minimise_burst() {
        let mut coalescer = Coalescer::new();
        coalescer.note_full_enumeration(0.0);
        for ms in 1..=90 {
            let event = WindowEvent {
                kind: WindowEventKind::MinimiseStart,
                window: ms,
                at: f64::from(ms) / 1000.0,
            };
            assert_eq!(coalescer.on_event(event), Action::None);
        }
        assert_eq!(coalescer.next_deadline(), Some(MIN_ENUM_INTERVAL));
        assert_eq!(coalescer.tick(MIN_ENUM_INTERVAL), Action::EnumerateAll);
        let due = 0.090 + MINIMISE_RECHECK_DELAY;
        assert_eq!(coalescer.next_deadline(), Some(due));
        assert_eq!(coalescer.tick(due), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
    }

    #[test]
    fn coalescer_rate_limits_rechecks_and_drops_them_on_pause() {
        let mut coalescer = Coalescer::new();
        let event = WindowEvent {
            kind: WindowEventKind::MinimiseEnd,
            window: 5,
            at: 1.0,
        };
        assert_eq!(coalescer.on_event(event), Action::EnumerateAll);
        coalescer.note_full_enumeration(1.2);
        assert_eq!(coalescer.next_deadline(), Some(1.2 + MIN_ENUM_INTERVAL));
        assert_eq!(coalescer.tick(1.25), Action::None);
        coalescer.reset();
        assert_eq!(coalescer.next_deadline(), None);
        assert_eq!(coalescer.tick(2.0), Action::None);
    }

    #[test]
    fn coalescer_limits_drag_reads_and_flushes_the_last_location() {
        let mut coalescer = Coalescer::new();
        let mut event = WindowEvent {
            kind: WindowEventKind::MoveSizeStart,
            window: 42,
            at: 0.0,
        };
        assert_eq!(coalescer.on_event(event), Action::ReadWindow(42));
        event.kind = WindowEventKind::LocationChanged;
        let mut last = 0.0;
        let mut reads = 1;
        for ms in 1..1000 {
            event.at = f64::from(ms) / 1000.0;
            match coalescer.on_event(event) {
                Action::ReadWindow(42) => {
                    assert!(event.at >= last + MIN_DRAG_INTERVAL);
                    last = event.at;
                    reads += 1;
                }
                Action::None => assert!(event.at < last + MIN_DRAG_INTERVAL),
                other => panic!("unexpected drag action {other:?}"),
            }
        }
        assert!(reads <= 60);
        let due = last + MIN_DRAG_INTERVAL;
        assert_eq!(coalescer.next_deadline(), Some(due));
        assert_eq!(coalescer.tick(due), Action::ReadWindow(42));
        assert_eq!(coalescer.next_deadline(), None);
    }

    #[test]
    fn coalescer_prefers_a_due_full_pass_over_a_drag_read() {
        let mut coalescer = Coalescer::new();
        coalescer.note_full_enumeration(1.0);
        for kind in [WindowEventKind::MoveSizeStart, WindowEventKind::Reordered] {
            coalescer.record_event(WindowEvent {
                kind,
                window: 42,
                at: 1.01,
            });
        }
        assert_eq!(coalescer.tick(1.01), Action::ReadWindow(42));
        assert_eq!(coalescer.next_deadline(), Some(1.0 + MIN_ENUM_INTERVAL));
        let location = WindowEvent {
            kind: WindowEventKind::LocationChanged,
            window: 42,
            at: 1.02,
        };
        coalescer.record_event(location);
        assert_eq!(coalescer.next_deadline(), Some(1.01 + MIN_DRAG_INTERVAL));
        let due = 1.0 + MIN_ENUM_INTERVAL;
        assert_eq!(coalescer.tick(due), Action::EnumerateAll);
        assert_eq!(coalescer.next_deadline(), None);
        coalescer.record_event(WindowEvent {
            at: due + 0.001,
            ..location
        });
        assert_eq!(coalescer.next_deadline(), Some(due + MIN_DRAG_INTERVAL));
    }

    #[test]
    fn coalescer_cancels_deferred_reads_on_drag_end_or_pause() {
        let mut coalescer = Coalescer::new();
        coalescer.note_full_enumeration(1.0);
        let mut event = WindowEvent {
            kind: WindowEventKind::MoveSizeStart,
            window: 42,
            at: 1.01,
        };
        assert_eq!(coalescer.on_event(event), Action::ReadWindow(42));
        event.kind = WindowEventKind::LocationChanged;
        event.at = 1.011;
        assert_eq!(coalescer.on_event(event), Action::None);
        assert_eq!(coalescer.next_deadline(), Some(1.01 + MIN_DRAG_INTERVAL));

        let mut paused = coalescer.clone();
        paused.reset();
        assert_eq!(paused.next_deadline(), None);
        assert_eq!(paused.tick(2.0), Action::None);

        event.kind = WindowEventKind::MoveSizeEnd;
        event.at = 1.012;
        assert_eq!(coalescer.on_event(event), Action::None);
        assert_eq!(coalescer.next_deadline(), Some(1.0 + MIN_ENUM_INTERVAL));
        assert_eq!(
            coalescer.tick(1.0 + MIN_ENUM_INTERVAL),
            Action::EnumerateAll
        );
        assert_eq!(coalescer.next_deadline(), None);
    }

    #[test]
    fn coalescer_uses_single_window_reads_during_drag_and_enumerates_on_end() {
        let mut coalescer = Coalescer::new();
        coalescer.note_full_enumeration(0.0);

        // Drag starts at t = 0.500: immediately reads the dragged window to seed `trail`.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MoveSizeStart,
                window: 42,
                at: 0.500,
            }),
            Action::ReadWindow(42)
        );
        assert_eq!(coalescer.dragging(), Some(42));

        // Spaced-out location changes query only the dragged window.
        for step in 1..=20 {
            let t = 0.500 + f64::from(step) * 0.017;
            assert_eq!(
                coalescer.on_event(WindowEvent {
                    kind: WindowEventKind::LocationChanged,
                    window: 42,
                    at: t,
                }),
                Action::ReadWindow(42)
            );
            assert_eq!(coalescer.next_deadline(), None);
        }

        // Drag ends at t = 0.850: immediately triggers one full enumeration.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MoveSizeEnd,
                window: 42,
                at: 0.850,
            }),
            Action::EnumerateAll
        );
        assert_eq!(coalescer.dragging(), None);

        // Quick drag right after a full enum defers the end enumeration until MIN_ENUM_INTERVAL.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MoveSizeStart,
                window: 42,
                at: 0.860,
            }),
            Action::ReadWindow(42)
        );
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MoveSizeEnd,
                window: 42,
                at: 0.870,
            }),
            Action::None
        );
        assert_eq!(coalescer.dragging(), None);
        let due = coalescer.next_deadline().unwrap();
        assert!((due - (0.850 + MIN_ENUM_INTERVAL)).abs() < 1e-9);
        assert_eq!(coalescer.tick(due), Action::EnumerateAll);
    }

    #[test]
    fn coalescer_handles_programmatic_moves_cancelled_drags_and_empty_targets() {
        let mut coalescer = Coalescer::new();

        // Non-drag LocationChanged (e.g. Win+Left snap or Maximize button) triggers full enum.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::LocationChanged,
                window: 7,
                at: 1.0,
            }),
            Action::EnumerateAll
        );

        // Window-specific events with window == 0 do nothing; desktop foreground/reorder still work.
        for kind in [
            WindowEventKind::LocationChanged,
            WindowEventKind::MoveSizeStart,
            WindowEventKind::MoveSizeEnd,
            WindowEventKind::MinimiseStart,
            WindowEventKind::MinimiseEnd,
            WindowEventKind::Shown,
            WindowEventKind::Hidden,
            WindowEventKind::Destroyed,
            WindowEventKind::Cloaked,
            WindowEventKind::Uncloaked,
        ] {
            assert_eq!(
                coalescer.on_event(WindowEvent {
                    kind,
                    window: 0,
                    at: 2.0,
                }),
                Action::None
            );
        }
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::ForegroundChanged,
                window: 0,
                at: 2.0,
            }),
            Action::EnumerateAll
        );
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::Reordered,
                window: 0,
                at: 2.2,
            }),
            Action::EnumerateAll
        );
        // Alt-Tab switch events accept a zero HWND and SwitchEnd schedules a settle recheck.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::SwitchStart,
                window: 0,
                at: 2.4,
            }),
            Action::EnumerateAll
        );
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::SwitchEnd,
                window: 0,
                at: 2.6,
            }),
            Action::EnumerateAll
        );
        assert_eq!(
            coalescer.next_deadline(),
            Some(2.6 + MINIMISE_RECHECK_DELAY)
        );
        assert_eq!(
            coalescer.tick(2.6 + MINIMISE_RECHECK_DELAY),
            Action::EnumerateAll
        );
        assert_eq!(coalescer.next_deadline(), None);

        // Dragged window destroyed or minimised mid-drag clears `dragging` and schedules full enum.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MoveSizeStart,
                window: 88,
                at: 3.0,
            }),
            Action::ReadWindow(88)
        );
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::Destroyed,
                window: 88,
                at: 3.01,
            }),
            Action::EnumerateAll
        );
        assert_eq!(coalescer.dragging(), None);

        // Reset clears pending state on pause/resume.
        assert_eq!(
            coalescer.on_event(WindowEvent {
                kind: WindowEventKind::MinimiseStart,
                window: 5,
                at: 3.02,
            }),
            Action::None
        );
        assert!(coalescer.next_deadline().is_some());
        coalescer.reset();
        assert_eq!(coalescer.next_deadline(), None);
        assert_eq!(coalescer.dragging(), None);
    }
}
