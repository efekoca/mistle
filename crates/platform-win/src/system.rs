//! Power, full-screen, session and accessibility signals.

#[cfg(windows)]
mod window;

use std::time::{Duration, Instant};

use effects_core::Rect;
use effects_core::power::{PowerState, Thermal};

/// Maximum cadence for periodic `SHQueryUserNotificationState` polling when the foreground window
/// has not changed.
pub const NOTIFICATION_POLL_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayPower {
    Off,
    #[default]
    On,
    Dimmed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NotificationState {
    NotPresent,
    Busy,
    RunningD3dFullScreen,
    PresentationMode,
    #[default]
    AcceptsNotifications,
    QuietTime,
    /// Packaged UWP/Store app active; includes windowed apps on Windows 10/11, so full-screen UWP
    /// windows are caught by `foreground_covers_monitor` instead.
    App,
}

impl DisplayPower {
    pub fn is_off(self) -> bool {
        self == Self::Off
    }
}

impl NotificationState {
    pub fn is_fullscreen(self) -> bool {
        matches!(self, Self::Busy | Self::RunningD3dFullScreen)
    }

    /// Authoritative exclusive Direct3D full-screen mode (`QUNS_RUNNING_D3D_FULL_SCREEN`).
    pub fn is_d3d_fullscreen(self) -> bool {
        self == Self::RunningD3dFullScreen
    }

    /// Coarse shell busy heuristic (`QUNS_BUSY`), which can latch on Windows 11 during shell or
    /// MSIX launches or when transparent third-party overlays exist.
    pub fn is_busy(self) -> bool {
        self == Self::Busy
    }

    pub fn is_presentation(self) -> bool {
        self == Self::PresentationMode
    }

    pub fn is_fullscreen_or_presentation(self) -> bool {
        self.is_fullscreen() || self.is_presentation()
    }

    pub fn is_user_away(self) -> bool {
        self == Self::NotPresent
    }
}

/// Snapshot of Windows power, session, full-screen and accessibility signals.
///
/// Windows has no user-mode thermal pressure API equivalent to macOS `NSProcessInfo.thermalState`,
/// so `power.thermal` is always `Thermal::Nominal`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemState {
    pub power: PowerState,
    pub display: DisplayPower,
    pub system_sleeping: bool,
    pub session_locked: bool,
    pub session_active: bool,
    pub notification: NotificationState,
    pub reduce_motion: bool,
}

impl Default for SystemState {
    fn default() -> Self {
        Self {
            power: PowerState::default(),
            display: DisplayPower::On,
            system_sleeping: false,
            session_locked: false,
            session_active: true,
            notification: NotificationState::AcceptsNotifications,
            reduce_motion: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    State(SystemState),
    /// Display topology, resolution, DPI scale or work area changed; re-read monitors.
    ScreensChanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerSetting {
    AcDcPowerSource,
    PowerSavingStatus,
    EnergySaverStatus,
    ConsoleDisplayState,
}

/// Per-monitor full-screen check: whether `foreground` covers `monitor`'s entire rectangle.
/// A maximised window stops at the taskbar so it does not cover the full monitor rect.
pub fn foreground_covers_monitor(foreground: Rect, monitor: Rect) -> bool {
    let valid = |r: Rect| {
        r.x.is_finite()
            && r.y.is_finite()
            && r.width.is_finite()
            && r.height.is_finite()
            && r.width > 0.0
            && r.height > 0.0
    };
    valid(foreground)
        && valid(monitor)
        && foreground.x <= monitor.x
        && foreground.y <= monitor.y
        && foreground.x + foreground.width >= monitor.x + monitor.width
        && foreground.y + foreground.height >= monitor.y + monitor.height
}

/// Evaluates `foreground_covers_monitor` for each monitor so only covered monitors pause.
pub fn covered_monitors(foreground: Option<Rect>, monitors: &[Rect]) -> Vec<bool> {
    monitors
        .iter()
        .map(|&monitor| foreground.is_some_and(|fg| foreground_covers_monitor(fg, monitor)))
        .collect()
}

/// Pure state machine translating Win32 signal readings into `SystemState` updates.
///
/// Tracks Windows 10 Battery Saver and Windows 11 Energy Saver separately so an AC Energy Saver
/// notification is never overwritten by a zero Battery Saver reading.
#[derive(Clone, Debug, Default)]
pub struct StateTracker {
    state: SystemState,
    battery_saver: bool,
    energy_saver: bool,
    last_poll: Option<Instant>,
}

impl StateTracker {
    pub fn state(&self) -> SystemState {
        self.state
    }

    pub fn set(&mut self, f: impl FnOnce(&mut SystemState)) -> bool {
        let before = self.state;
        f(&mut self.state);
        self.state != before
    }

    fn sync_low_power(&mut self) {
        self.state.power.low_power = self.battery_saver || self.energy_saver;
        self.state.power.thermal = Thermal::Nominal;
    }

    /// Maps `SYSTEM_POWER_STATUS`: `ac_line_status == 0` is battery (`255` unknown stays AC so
    /// desktops without a battery do not throttle).
    pub fn apply_system_power_status(
        &mut self,
        ac_line_status: u8,
        system_status_flag: u8,
    ) -> bool {
        let before = self.state;
        self.state.power.on_battery = ac_line_status == 0;
        self.battery_saver = system_status_flag != 0;
        self.sync_low_power();
        self.state != before
    }

    pub fn apply_power_setting(&mut self, setting: PowerSetting, payload: &[u8]) -> bool {
        let Some(raw) = payload.get(..4).and_then(|b| b.try_into().ok()) else {
            return false;
        };
        let value = u32::from_le_bytes(raw);
        let before = self.state;
        match setting {
            // `SYSTEM_POWER_CONDITION`: 0 = PoAc, 1 = PoDc, 2 = PoHot (UPS).
            PowerSetting::AcDcPowerSource => match value {
                0 => self.state.power.on_battery = false,
                1 | 2 => self.state.power.on_battery = true,
                _ => {}
            },
            PowerSetting::PowerSavingStatus => {
                self.battery_saver = value != 0;
                self.sync_low_power();
            }
            PowerSetting::EnergySaverStatus => {
                self.energy_saver = value != 0;
                self.sync_low_power();
            }
            PowerSetting::ConsoleDisplayState => match value {
                0 => self.state.display = DisplayPower::Off,
                1 => self.state.display = DisplayPower::On,
                2 => self.state.display = DisplayPower::Dimmed,
                _ => {}
            },
        }
        self.state != before
    }

    pub fn should_poll_notification(&self, now: Instant, foreground_changed: bool) -> bool {
        foreground_changed
            || self.last_poll.is_none_or(|last| {
                now.saturating_duration_since(last) >= NOTIFICATION_POLL_INTERVAL
            })
    }

    pub fn mark_notification_polled(&mut self, now: Instant) {
        self.last_poll = Some(now);
    }
}

#[cfg(windows)]
pub use window::{Watcher, read_current_state};
#[cfg(windows)]
pub(crate) use window::{
    close_requested, create_hidden_window, dispatch_window, is_screens_setting_change,
    setting_section,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_power_status_maps_ac_battery_saver_and_nominal_thermal() {
        let mut t = StateTracker::default();
        for (ac, saver, on_battery, low_power) in [
            (1, 0, false, false),
            (0, 1, true, true),
            // Unknown AC status (255) on a desktop without a battery does not throttle.
            (255, 0, false, false),
        ] {
            t.apply_system_power_status(ac, saver);
            assert_eq!(
                t.state().power,
                PowerState {
                    on_battery,
                    low_power,
                    thermal: Thermal::Nominal,
                }
            );
        }
    }

    #[test]
    fn power_setting_notifications_update_source_savers_and_display_independently() {
        let mut tracker = StateTracker::default();
        assert!(!tracker.apply_power_setting(PowerSetting::AcDcPowerSource, &[1, 0]));

        assert!(tracker.apply_power_setting(PowerSetting::AcDcPowerSource, &1u32.to_le_bytes()));
        assert!(tracker.state().power.on_battery);
        assert!(!tracker.apply_power_setting(PowerSetting::AcDcPowerSource, &2u32.to_le_bytes()));
        assert!(tracker.apply_power_setting(PowerSetting::AcDcPowerSource, &0u32.to_le_bytes()));
        assert!(!tracker.state().power.on_battery);

        // Windows 11 Energy Saver on AC stays active even if Battery Saver reports 0.
        assert!(tracker.apply_power_setting(PowerSetting::EnergySaverStatus, &1u32.to_le_bytes()));
        assert!(tracker.state().power.low_power);
        assert!(!tracker.apply_power_setting(PowerSetting::PowerSavingStatus, &0u32.to_le_bytes()));
        assert!(!tracker.apply_system_power_status(1, 0));
        assert!(tracker.state().power.low_power);
        assert!(tracker.apply_power_setting(PowerSetting::EnergySaverStatus, &0u32.to_le_bytes()));
        assert!(!tracker.state().power.low_power);

        for (raw, expected) in [
            (0u32, DisplayPower::Off),
            (2, DisplayPower::Dimmed),
            (1, DisplayPower::On),
        ] {
            assert!(
                tracker.apply_power_setting(PowerSetting::ConsoleDisplayState, &raw.to_le_bytes())
            );
            assert_eq!(tracker.state().display, expected);
        }
        assert!(
            !tracker.apply_power_setting(PowerSetting::ConsoleDisplayState, &99u32.to_le_bytes())
        );
        assert_eq!(tracker.state().display, DisplayPower::On);
    }

    #[test]
    fn suspend_resume_and_session_events_track_sleep_lock_and_activity() {
        let mut tracker = StateTracker::default();
        assert!(tracker.set(|s| s.system_sleeping = true));
        assert!(tracker.state().system_sleeping);
        assert!(!tracker.set(|s| s.system_sleeping = true));
        assert!(tracker.set(|s| s.system_sleeping = false));
        assert!(!tracker.state().system_sleeping);

        assert!(tracker.set(|s| s.session_locked = true));
        assert!(tracker.state().session_locked && tracker.state().session_active);
        assert!(tracker.set(|s| s.session_active = false));
        assert!(!tracker.state().session_active);
        assert!(tracker.set(|s| s.session_active = true));
        assert!(tracker.state().session_active && tracker.state().session_locked);
        assert!(tracker.set(|s| s.session_locked = false));
        assert!(!tracker.state().session_locked);
    }

    #[test]
    fn quns_values_map_to_notification_state_and_fullscreen_helpers() {
        let mut tracker = StateTracker::default();
        for (expected, d3d_fs, busy, fs_or_pres, away) in [
            (NotificationState::NotPresent, false, false, false, true),
            (NotificationState::Busy, false, true, true, false),
            (
                NotificationState::RunningD3dFullScreen,
                true,
                false,
                true,
                false,
            ),
            (
                NotificationState::PresentationMode,
                false,
                false,
                true,
                false,
            ),
            (
                NotificationState::AcceptsNotifications,
                false,
                false,
                false,
                false,
            ),
            (NotificationState::QuietTime, false, false, false, false),
            (NotificationState::App, false, false, false, false),
        ] {
            assert_eq!(expected.is_d3d_fullscreen(), d3d_fs);
            assert_eq!(expected.is_busy(), busy);
            assert_eq!(expected.is_fullscreen(), d3d_fs || busy);
            assert_eq!(expected.is_fullscreen_or_presentation(), fs_or_pres);
            assert_eq!(expected.is_user_away(), away);
            tracker.set(|s| s.notification = expected);
            assert_eq!(tracker.state().notification, expected);
        }
    }

    #[test]
    fn reduce_motion_tracks_client_area_animation() {
        let mut tracker = StateTracker::default();
        assert!(!tracker.state().reduce_motion);
        assert!(tracker.set(|s| s.reduce_motion = true));
        assert!(!tracker.set(|s| s.reduce_motion = true));
        assert!(tracker.set(|s| s.reduce_motion = false));
        assert!(!tracker.state().reduce_motion);
    }

    #[test]
    fn per_monitor_check_pauses_only_the_covered_monitor_and_ignores_maximised_windows() {
        let primary = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let secondary = Rect::new(1920.0, 0.0, 2560.0, 1440.0);
        let monitors = [primary, secondary];

        assert_eq!(covered_monitors(Some(secondary), &monitors), [false, true]);
        assert_eq!(
            covered_monitors(Some(Rect::new(-1.0, -1.0, 1922.0, 1082.0)), &monitors),
            [true, false]
        );
        // Maximised window stops above the taskbar.
        assert_eq!(
            covered_monitors(Some(Rect::new(0.0, 0.0, 1920.0, 1032.0)), &monitors),
            [false, false]
        );
        assert_eq!(
            covered_monitors(Some(Rect::new(0.0, 0.0, 4480.0, 1440.0)), &monitors),
            [true, true]
        );
        assert_eq!(covered_monitors(None, &monitors), [false, false]);
        for (fg, mon) in [
            (Rect::new(0.0, 0.0, 0.0, 1080.0), primary),
            (primary, Rect::new(0.0, 0.0, 0.0, 0.0)),
            (Rect::new(f64::NAN, 0.0, 1920.0, 1080.0), primary),
        ] {
            assert!(!foreground_covers_monitor(fg, mon));
        }
    }

    #[test]
    fn notification_poller_polls_immediately_on_foreground_change_and_at_most_once_per_second() {
        let mut tracker = StateTracker::default();
        let t0 = Instant::now();
        assert!(tracker.should_poll_notification(t0, false));
        tracker.mark_notification_polled(t0);
        assert!(!tracker.should_poll_notification(t0 + Duration::from_millis(500), false));
        assert!(!tracker.should_poll_notification(t0 + Duration::from_millis(999), false));
        assert!(tracker.should_poll_notification(t0 + Duration::from_millis(200), true));
        tracker.mark_notification_polled(t0 + Duration::from_millis(200));
        assert!(!tracker.should_poll_notification(t0 + Duration::from_millis(1100), false));
        assert!(tracker.should_poll_notification(t0 + Duration::from_millis(1200), false));
    }
}
