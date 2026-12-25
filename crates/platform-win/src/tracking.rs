//! Follows top-level windows live through WinEvent hooks.

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};

use crate::geometry::{PixelSnapshot, WindowEventKind};

#[cfg(any(windows, test))]
mod pending;
#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::Tracker;
#[cfg(windows)]
pub(crate) use win::{app_in_front, app_windows, return_behind};

/// Shared global window snapshot updated by the tracker thread and projected per monitor by the
/// renderer.
pub type SharedSnapshot = Arc<Mutex<PixelSnapshot>>;

/// Plain Win32 `EVENT_*` numeric constants mirrored here so range definitions and classification
/// stay host-testable without the `windows` crate.
pub const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub const EVENT_SYSTEM_MOVESIZESTART: u32 = 0x000A;
pub const EVENT_SYSTEM_MOVESIZEEND: u32 = 0x000B;
pub const EVENT_SYSTEM_SWITCHSTART: u32 = 0x0014;
pub const EVENT_SYSTEM_SWITCHEND: u32 = 0x0015;
pub const EVENT_SYSTEM_MINIMIZESTART: u32 = 0x0016;
pub const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
pub const EVENT_OBJECT_DESTROY: u32 = 0x8001;
pub const EVENT_OBJECT_SHOW: u32 = 0x8002;
pub const EVENT_OBJECT_HIDE: u32 = 0x8003;
pub const EVENT_OBJECT_REORDER: u32 = 0x8004;
pub const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
pub const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
pub const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;

/// Smallest inclusive `(min, max)` WinEvent ranges covering all 14 tracked events with zero
/// extraneous event IDs inside any range.
pub const HOOK_RANGES: [(u32, u32); 6] = [
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
    (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_SWITCHSTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
];

/// Counters for measuring window-tracking work against the agent's CPU budget (Windows analogue of
/// macOS `stats::Counters::full_polls` and `number_polls`).
#[derive(Default)]
pub struct TrackingCounters {
    /// Full `EnumWindows` passes executed.
    pub full_enumerations: AtomicU64,
    /// Single-window queries executed (e.g. while dragging a window).
    pub single_reads: AtomicU64,
    /// Filtered top-level WinEvents handed to the coalescer.
    pub events: AtomicU64,
}

/// Plain snapshot of `TrackingCounters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackingStats {
    pub full_enumerations: u64,
    pub single_reads: u64,
    pub events: u64,
}

impl TrackingCounters {
    pub fn snapshot(&self) -> TrackingStats {
        TrackingStats {
            full_enumerations: self.full_enumerations.load(Relaxed),
            single_reads: self.single_reads.load(Relaxed),
            events: self.events.load(Relaxed),
        }
    }
}

/// Maps a raw Win32 `EVENT_*` identifier to a plain `WindowEventKind`.
pub const fn classify_win_event(event: u32) -> Option<WindowEventKind> {
    match event {
        EVENT_SYSTEM_FOREGROUND => Some(WindowEventKind::ForegroundChanged),
        EVENT_SYSTEM_MOVESIZESTART => Some(WindowEventKind::MoveSizeStart),
        EVENT_SYSTEM_MOVESIZEEND => Some(WindowEventKind::MoveSizeEnd),
        EVENT_SYSTEM_SWITCHSTART => Some(WindowEventKind::SwitchStart),
        EVENT_SYSTEM_SWITCHEND => Some(WindowEventKind::SwitchEnd),
        EVENT_SYSTEM_MINIMIZESTART => Some(WindowEventKind::MinimiseStart),
        EVENT_SYSTEM_MINIMIZEEND => Some(WindowEventKind::MinimiseEnd),
        EVENT_OBJECT_DESTROY => Some(WindowEventKind::Destroyed),
        EVENT_OBJECT_SHOW => Some(WindowEventKind::Shown),
        EVENT_OBJECT_HIDE => Some(WindowEventKind::Hidden),
        EVENT_OBJECT_REORDER => Some(WindowEventKind::Reordered),
        EVENT_OBJECT_LOCATIONCHANGE => Some(WindowEventKind::LocationChanged),
        EVENT_OBJECT_CLOAKED => Some(WindowEventKind::Cloaked),
        EVENT_OBJECT_UNCLOAKED => Some(WindowEventKind::Uncloaked),
        _ => None,
    }
}

/// True for `EVENT_OBJECT_*` events, which must be filtered to `OBJID_WINDOW` and `CHILDID_SELF`.
pub const fn is_object_event(kind: WindowEventKind) -> bool {
    matches!(
        kind,
        WindowEventKind::Destroyed
            | WindowEventKind::Shown
            | WindowEventKind::Hidden
            | WindowEventKind::Reordered
            | WindowEventKind::LocationChanged
            | WindowEventKind::Cloaked
            | WindowEventKind::Uncloaked
    )
}

/// Truncates a Win32 `HWND` pointer value to a `u32` window ID (Win32 user handles fit in 32 bits).
pub const fn handle_to_u32(raw: usize) -> u32 {
    raw as u32
}

/// Converts a `QueryPerformanceCounter` reading relative to `origin` into non-negative seconds.
pub fn qpc_elapsed_secs(origin: i64, count: i64, freq: i64) -> f64 {
    if freq <= 0 || count <= origin {
        return 0.0;
    }
    count.saturating_sub(origin) as f64 / freq as f64
}

/// Converts a coalescer deadline into a millisecond timeout for `MsgWaitForMultipleObjectsEx`.
/// Returns `0` if already due, `infinite` if no deadline is pending, or at least `1` ms otherwise.
pub fn wait_timeout_ms(deadline: Option<f64>, now: f64, infinite: u32) -> u32 {
    let Some(due) = deadline else {
        return infinite;
    };
    let remaining = due - now;
    if remaining <= 0.0 {
        return 0;
    }
    let ms = (remaining * 1000.0).ceil();
    let max_finite = infinite.saturating_sub(1).max(1);
    if !ms.is_finite() || ms >= f64::from(max_finite) {
        max_finite
    } else {
        (ms as u32).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_ranges_cover_every_tracked_event_with_no_extra_ids() {
        let mut covered = Vec::new();
        for &(min, max) in &HOOK_RANGES {
            assert!(min <= max);
            for event in min..=max {
                assert!(
                    classify_win_event(event).is_some(),
                    "unexpected event {event:#x} inside hook range {min:#x}..={max:#x}"
                );
                covered.push(event);
            }
        }
        assert_eq!(covered.len(), 14);
        // Unrelated noisy events stay outside every range.
        for noisy in [0x8000, 0x8005, 0x800A, 0x800C, 0x800E, 0x0001] {
            assert_eq!(classify_win_event(noisy), None);
        }
    }

    #[test]
    fn object_event_predicate_splits_system_and_object_events() {
        for kind in [
            WindowEventKind::Destroyed,
            WindowEventKind::Shown,
            WindowEventKind::Hidden,
            WindowEventKind::Reordered,
            WindowEventKind::LocationChanged,
            WindowEventKind::Cloaked,
            WindowEventKind::Uncloaked,
        ] {
            assert!(is_object_event(kind));
        }
        for kind in [
            WindowEventKind::ForegroundChanged,
            WindowEventKind::MoveSizeStart,
            WindowEventKind::MoveSizeEnd,
            WindowEventKind::SwitchStart,
            WindowEventKind::SwitchEnd,
            WindowEventKind::MinimiseStart,
            WindowEventKind::MinimiseEnd,
        ] {
            assert!(!is_object_event(kind));
        }
    }

    #[test]
    fn qpc_and_wait_timeout_handle_boundaries_cleanly() {
        assert_eq!(qpc_elapsed_secs(100, 100, 10_000_000), 0.0);
        assert_eq!(qpc_elapsed_secs(100, 50, 10_000_000), 0.0);
        assert_eq!(qpc_elapsed_secs(100, 200, 0), 0.0);
        assert!((qpc_elapsed_secs(1_000_000, 11_000_000, 10_000_000) - 1.0).abs() < 1e-12);

        const INF: u32 = u32::MAX;
        assert_eq!(wait_timeout_ms(None, 1.0, INF), INF);
        assert_eq!(wait_timeout_ms(Some(1.0), 1.0, INF), 0);
        assert_eq!(wait_timeout_ms(Some(0.9), 1.0, INF), 0);
        assert_eq!(wait_timeout_ms(Some(1.0001), 1.0, INF), 1);
        assert_eq!(wait_timeout_ms(Some(1.095), 1.0, INF), 95);
        assert_eq!(wait_timeout_ms(Some(f64::INFINITY), 1.0, INF), INF - 1);
        assert_eq!(handle_to_u32(0x0000_0000_0012_3456), 0x0012_3456);
    }

    #[test]
    fn counters_snapshot_reads_all_fields() {
        let counters = TrackingCounters::default();
        counters.full_enumerations.fetch_add(3, Relaxed);
        counters.single_reads.fetch_add(17, Relaxed);
        counters.events.fetch_add(42, Relaxed);
        assert_eq!(
            counters.snapshot(),
            TrackingStats {
                full_enumerations: 3,
                single_reads: 17,
                events: 42,
            }
        );
    }
}
