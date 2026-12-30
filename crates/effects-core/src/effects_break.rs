//! A break ends at an absolute time, including time spent asleep or outside Mistle.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{Settings, tr, tr_with};

pub const MAX_MINUTES: u32 = 24 * 60;
const MINUTE_MS: u64 = 60_000;
// The wall clock may be corrected by seconds after sleep or slewed over a long break; only a
// larger rollback counts as the clock being set back.
const CLOCK_SKEW_MS: u64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clock {
    pub unix_ms: u64,
    /// Time since boot, including sleep. A clock adjustment can land after the break started.
    pub uptime_ms: Option<u64>,
}

impl Clock {
    pub fn new(time: SystemTime, uptime: Option<Duration>) -> Self {
        Self {
            unix_ms: time
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            uptime_ms: uptime.map(|t| t.as_millis() as u64),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectsBreak {
    observed: Clock,
    pub until_ms: u64,
}

impl EffectsBreak {
    pub fn start(minutes: u32, now: Clock) -> Result<Self, String> {
        if !(1..=MAX_MINUTES).contains(&minutes) {
            return Err(tr_with(
                "Choose a break from 1 to {0} minutes.",
                &[&MAX_MINUTES],
            ));
        }
        let until_ms = now
            .unix_ms
            .checked_add(u64::from(minutes) * MINUTE_MS)
            .ok_or(tr("Couldn't set the break end time."))?;
        Ok(Self {
            observed: now,
            until_ms,
        })
    }

    fn checked(mut self, now: Clock) -> Option<Self> {
        let elapsed = i128::from(now.unix_ms) - i128::from(self.observed.unix_ms);
        let continuous = now
            .uptime_ms
            .zip(self.observed.uptime_ms)
            .map_or(0, |(new, old)| i128::from(new.saturating_sub(old)));
        let span = self.until_ms.checked_sub(self.observed.unix_ms);
        let skew = i128::from(CLOCK_SKEW_MS);
        if now.unix_ms >= self.until_ms
            || span.is_none_or(|span| span > u64::from(MAX_MINUTES) * MINUTE_MS)
            || continuous - elapsed > skew
        {
            return None;
        }
        // Remember a forward jump or reboot so a later rollback cannot undo it.
        if elapsed - continuous > skew {
            self.observed = now;
        }
        Some(self)
    }
}

impl Settings {
    pub fn effects_paused(&self) -> bool {
        self.paused || self.effects_break.is_some()
    }

    /// Recheck on launch, wake, clock changes and the one-shot alarm.
    pub fn check_break(&mut self, now: Clock) {
        self.effects_break = self.effects_break.and_then(|current| current.checked(now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Command::*;

    fn clock(seconds: u64) -> Clock {
        Clock {
            unix_ms: 1_800_000_000_000 + 1000 * seconds,
            uptime_ms: Some(10_000_000 + 1000 * seconds),
        }
    }

    #[test]
    fn a_break_survives_a_restart_but_sleep_counts_towards_its_deadline() {
        let dir = std::env::temp_dir().join(format!("mistle-break-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut s = Settings::default();
        s.apply_at(&StartBreak { minutes: 17 }, clock(0)).unwrap();
        s.save(&path).unwrap();
        let mut restored = Settings::recover(&path).unwrap();
        assert_eq!(s, restored);
        restored.check_break(clock(300));
        assert_eq!(
            restored.effects_break.unwrap().until_ms,
            clock(1020).unix_ms
        );
        restored.check_break(clock(1019));
        assert!(restored.effects_paused());
        restored.check_break(clock(1020));
        assert!(!restored.effects_paused());
        s.check_break(clock(5000));
        assert!(!s.effects_paused());
        restored.save(&path).unwrap();
        assert!(!Settings::load(&path).effects_paused());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn end_and_expiry_leave_manual_pause_alone_but_resume_clears_both() {
        let mut s = Settings::default();
        let start = StartBreak { minutes: 10 };
        let pause = SetPaused { paused: true };
        let resume = SetPaused { paused: false };
        s.apply_at(&pause, clock(0)).unwrap();
        s.apply_at(&start, clock(0)).unwrap();
        s.check_break(clock(600));
        assert!(s.paused && s.effects_break.is_none());
        s.apply_at(&start, clock(610)).unwrap();
        s.apply_at(&EndBreak, clock(620)).unwrap();
        assert!(s.paused && s.effects_break.is_none());
        s.apply_at(&resume, clock(630)).unwrap();
        s.apply_at(&start, clock(640)).unwrap();
        assert!(!s.paused && s.effects_paused());
        s.apply_at(&pause, clock(650)).unwrap();
        assert!(s.paused && s.effects_break.is_some());
        s.apply_at(&resume, clock(660)).unwrap();
        assert!(!s.effects_paused());
        s.apply_at(&start, clock(670)).unwrap();
        s.apply_at(&resume, clock(680)).unwrap();
        assert!(!s.effects_paused());
    }

    #[test]
    fn a_day_is_allowed_but_bad_input_and_distant_deadlines_cannot_hold_effects_off() {
        let mut s = Settings::default();
        s.apply_at(&StartBreak { minutes: 1440 }, clock(0)).unwrap();
        let valid = s.clone();
        for minutes in [0, 1441, u32::MAX] {
            assert!(s.apply_at(&StartBreak { minutes }, clock(0)).is_err());
            assert_eq!(s, valid);
        }
        s.check_break(clock(0));
        assert!(s.effects_paused());
        for end in [clock(86400).unix_ms + 1, u64::MAX, 0] {
            let mut corrupt = valid.clone();
            corrupt.effects_break.as_mut().unwrap().until_ms = end;
            corrupt.check_break(clock(0));
            assert!(!corrupt.effects_paused());
        }
        assert!(
            EffectsBreak::start(
                1,
                Clock {
                    unix_ms: u64::MAX,
                    ..clock(0)
                }
            )
            .is_err()
        );
    }

    #[test]
    fn rollback_ends_a_break_even_if_the_clock_still_reads_after_its_start() {
        let mut s = Settings::default();
        s.apply_at(&StartBreak { minutes: 30 }, clock(100)).unwrap();
        let mut synced = s.clone();
        synced.check_break(Clock {
            uptime_ms: clock(100).uptime_ms,
            ..clock(99)
        });
        assert!(synced.effects_paused(), "a small step back keeps the break");
        let mut before = s.clone();
        before.check_break(clock(30));
        assert!(!before.effects_paused());
        let mut rebooted = s.clone();
        rebooted.check_break(Clock {
            uptime_ms: Some(20),
            ..clock(300)
        });
        assert!(rebooted.effects_paused());
        let mut corrected = s.clone();
        corrected.check_break(Clock {
            unix_ms: clock(1495).unix_ms,
            ..clock(1500)
        });
        assert!(
            corrected.effects_paused(),
            "a time sync after sleep keeps the break"
        );
        s.check_break(Clock {
            unix_ms: clock(400).unix_ms,
            ..clock(500)
        });
        assert!(!s.effects_paused());
    }

    #[test]
    fn a_forward_jump_keeps_the_deadline_and_guards_against_a_later_rollback() {
        let mut s = Settings::default();
        s.apply_at(&StartBreak { minutes: 30 }, clock(0)).unwrap();
        let initial = s.clone();
        s.check_break(clock(300));
        assert_eq!(s, initial, "a normal wake needs no write");
        s.check_break(Clock {
            unix_ms: clock(900).unix_ms,
            ..clock(310)
        });
        assert_eq!(s.effects_break.unwrap().until_ms, clock(1800).unix_ms);
        let mut restored: Settings =
            serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        restored.check_break(Clock {
            unix_ms: clock(920).unix_ms,
            ..clock(400)
        });
        assert!(!restored.effects_paused());
    }

    #[test]
    fn an_old_alarm_cannot_end_a_replacement_break() {
        let mut s = Settings::default();
        s.apply_at(&StartBreak { minutes: 1 }, clock(0)).unwrap();
        s.apply_at(&StartBreak { minutes: 10 }, clock(50)).unwrap();
        s.check_break(clock(60));
        assert_eq!(s.effects_break.unwrap().until_ms, clock(650).unix_ms);
        s.check_break(clock(650));
        assert!(!s.effects_paused());
    }

    #[test]
    fn absent_or_malformed_breaks_leave_other_preferences_intact() {
        for json in [
            r#"{"paused":true,"fps":20}"#,
            r#"{"paused":true,"fps":20,"effects_break":{"until_ms":123}}"#,
            r#"{"paused":true,"fps":20,"effects_break":"invalid"}"#,
        ] {
            let s: Settings = serde_json::from_str(json).unwrap();
            assert!(s.paused);
            assert_eq!(s.fps(), 20);
            assert!(
                serde_json::to_value(s)
                    .unwrap()
                    .get("effects_break")
                    .is_none()
            );
        }
    }
}
