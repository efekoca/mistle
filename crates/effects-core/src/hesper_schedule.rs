//! One active clock for the whole desktop. All times except the local day
//! and the restart guard are relative to the caller's monotonic clock.

use std::time::Duration;

const MINUTE: u64 = 60;
const FIRST: (u64, u64) = (8, 20);
const LATER: (u64, u64) = (35, 70);
const DAILY_LIMIT: u8 = 8;
const GAP: Duration = Duration::from_secs(25 * MINUTE);
// A toy can bring a visit forward, but never bypass the last five minutes of the gap.
const TOY_AFTER: Duration = Duration::from_secs(20 * MINUTE);
const EXPIRE: Duration = Duration::from_secs(30 * MINUTE);
const IDLE: Duration = Duration::from_secs(MINUTE);
const AWAY: Duration = Duration::from_secs(5 * MINUTE);
const RETURN: Duration = Duration::from_secs(2 * MINUTE);

/// A surprise starts only after `IDLE` without input, so less means the user is back.
pub fn returned(idle: Duration) -> bool {
    idle < IDLE
}

#[derive(Clone, Copy)]
pub struct Calendar {
    pub day: i32,
    pub unix_seconds: u64,
}

/// Only the quota and restart guard survive relaunch. No upcoming visit is saved.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Visits {
    day: i32,
    count: u8,
    last: u64,
}

impl Visits {
    /// Only the agent that owns the profile loads this, so it may repair the file.
    pub fn load(path: &std::path::Path) -> std::io::Result<Self> {
        crate::persistence::load(path, true)
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        crate::persistence::save(path, self)
    }
}

#[derive(Clone, Copy)]
pub struct Activity {
    pub power_allows: bool,
    pub event_running: bool,
    pub window_held: bool,
    pub object_held: bool,
}

impl Activity {
    pub fn allows_visit(self) -> bool {
        self.power_allows && !self.event_running && !self.window_held && !self.object_held
    }
}

pub struct Schedule {
    seed: u64,
    enabled: bool,
    active_since: Option<Duration>,
    elapsed: Duration,
    due: Duration,
    preferred: Option<String>,
    gap_until: Duration,
    previous_idle: Option<(Duration, Duration)>,
    quiet_until: Duration,
    visits: Visits,
}

impl Schedule {
    pub fn new(seed: u64, enabled: bool, visits: Visits, calendar: Calendar) -> Self {
        let since = Duration::from_secs(calendar.unix_seconds.saturating_sub(visits.last));
        let mut schedule = Self {
            seed,
            enabled,
            active_since: None,
            elapsed: Duration::ZERO,
            due: Duration::ZERO,
            preferred: None,
            gap_until: if visits.count == 0 {
                Duration::ZERO
            } else {
                GAP.saturating_sub(since)
            },
            previous_idle: None,
            quiet_until: Duration::ZERO,
            visits,
        };
        schedule.plan(Duration::ZERO, FIRST);
        schedule
    }

    fn plan(&mut self, at: Duration, (min, max): (u64, u64)) {
        // SplitMix64 advances only when drawing a new interval.
        self.seed = self.seed.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        let seconds = min * MINUTE + (z ^ (z >> 31)) % ((max - min) * MINUTE + 1);
        self.due = at + Duration::from_secs(seconds);
        self.preferred = None;
        self.previous_idle = None;
    }

    fn time(&self, now: Duration) -> Duration {
        self.elapsed
            + self
                .active_since
                .map_or(Duration::ZERO, |start| now.saturating_sub(start))
    }

    pub fn set_active(&mut self, now: Duration, active: bool) {
        if active == self.active_since.is_some() {
            return;
        }
        self.elapsed = self.time(now);
        self.active_since = active.then_some(now);
        if !active {
            self.previous_idle = None;
            self.quiet_until = self.elapsed + RETURN;
            if self.elapsed >= self.due {
                self.plan(self.elapsed, LATER);
            }
        }
    }

    pub fn set_enabled(&mut self, now: Duration, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.plan(self.time(now), FIRST);
        }
    }

    pub fn toy(&mut self, now: Duration, screen: &str) {
        let at = self.time(now);
        if self.enabled && self.active_since.is_some() && at + (GAP - TOY_AFTER) >= self.gap_until {
            self.due = self.due.min(at);
            self.preferred = Some(screen.to_owned());
        }
    }

    pub fn due(&mut self, now: Duration, day: i32) -> bool {
        let at = self.time(now);
        if !self.enabled || self.active_since.is_none() || at < self.due {
            return false;
        }
        if at >= self.due + EXPIRE {
            self.plan(at, LATER);
            return false;
        }
        at >= self.gap_until && (day > self.visits.day || self.visits.count < DAILY_LIMIT)
    }

    /// Missing input history can hide a return just before the first sample.
    /// In that case wait out the remainder of the return guard.
    pub fn ready(&mut self, now: Duration, day: i32, idle: Option<Duration>) -> bool {
        if !self.due(now, day) {
            return false;
        }
        let Some(idle) = idle else { return false };
        let at = self.time(now);
        let possible_return = self
            .previous_idle
            .replace((at, idle))
            .is_none_or(|(last, was)| {
                let uninterrupted = was + at.saturating_sub(last);
                uninterrupted.saturating_sub(idle) >= AWAY
            });
        if possible_return && idle < RETURN {
            self.quiet_until = self.quiet_until.max(at + (RETURN - idle));
        }
        idle >= IDLE && at >= self.quiet_until
    }

    pub fn preferred(&self) -> Option<&str> {
        self.preferred.as_deref()
    }

    /// Called only on an actual start, including an invitation.
    pub fn started(&mut self, now: Duration, calendar: Calendar) -> Visits {
        let at = self.time(now);
        if calendar.day > self.visits.day {
            self.visits.day = calendar.day;
            self.visits.count = 0;
        }
        self.visits.count = self.visits.count.saturating_add(1);
        self.visits.last = calendar.unix_seconds;
        self.gap_until = at + GAP;
        self.plan(at, LATER);
        self.visits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Calendar = Calendar {
        day: 10,
        unix_seconds: 100_000,
    };
    const SEC: Duration = Duration::from_secs(1);

    fn session(seed: u64) -> Schedule {
        let mut s = Schedule::new(seed, true, Visits::default(), TODAY);
        s.set_active(Duration::ZERO, true);
        s
    }

    #[test]
    fn holding_anything_another_event_or_a_reduced_budget_blocks_surprises() {
        let free = Activity {
            power_allows: true,
            event_running: false,
            window_held: false,
            object_held: false,
        };
        assert!(free.allows_visit());
        for busy in [
            Activity {
                power_allows: false,
                ..free
            },
            Activity {
                event_running: true,
                ..free
            },
            Activity {
                window_held: true,
                ..free
            },
            Activity {
                object_held: true,
                ..free
            },
        ] {
            assert!(!busy.allows_visit());
        }
    }

    #[test]
    fn seeded_delays_count_one_active_clock_even_with_multiple_screens() {
        let mut first = Vec::new();
        for seed in 0..128 {
            let mut s = session(seed);
            let due = s.due;
            assert_eq!(due, session(seed).due);
            assert!((480..=1200).contains(&due.as_secs()));
            first.push(due);
            s.set_active(due / 2, true);
            s.set_active(due - 200 * SEC, false);
            assert!(!s.due(due + 5000 * SEC, 10));
            s.set_active(due + 5000 * SEC, true);
            let start = due + 5200 * SEC;
            assert!(!s.due(start - SEC, 10));
            assert!(s.ready(start, 10, Some(RETURN)));
            s.started(start, TODAY);
            assert!((2100..=4200).contains(&(s.due - due).as_secs()));
        }
        first.sort_unstable();
        first.dedup();
        assert!(first.len() > 100);
    }

    #[test]
    fn an_invitation_resets_the_gap_and_toys_cannot_queue_or_extend_it() {
        let mut s = session(1);
        s.toy(SEC, "left");
        assert!(s.due(SEC, 10));
        s.started(SEC, TODAY);
        assert!(s.preferred().is_none());
        s.toy(TOY_AFTER, "left");
        assert!(s.preferred().is_none());
        s.toy(TOY_AFTER + SEC, "left");
        s.toy(GAP, "right");
        assert_eq!(s.preferred(), Some("right"));
        assert!(!s.due(GAP, 10));
        assert!(s.due(GAP + SEC, 10));
        assert!(!s.due(SEC + TOY_AFTER + EXPIRE, 10));
        assert!(s.preferred().is_none());
        assert!(s.due >= SEC + TOY_AFTER + EXPIRE + 2100 * SEC);
    }

    #[test]
    fn a_pause_or_opt_out_drops_pending_opportunities() {
        let mut s = session(3);
        s.toy(SEC, "left");
        s.set_active(SEC, false);
        s.toy(SEC * 2, "right");
        s.set_active(SEC * 6000, true);
        assert!(s.preferred().is_none());
        assert!(!s.due(SEC * 6001, 10));
        s.toy(SEC * 6001, "left");
        assert!(!s.ready(SEC * 6002, 10, Some(AWAY)));
        assert!(s.ready(SEC * 6120, 10, Some(AWAY)));
        s.set_enabled(SEC * 6120, false);
        s.toy(SEC * 6121, "right");
        assert!(!s.due(SEC * 8000, 10));
        s.set_enabled(SEC * 8000, true);
        assert!(!s.due(SEC * 8001, 10));
        assert!(s.preferred().is_none());
    }

    #[test]
    fn unknown_input_and_returns_from_long_idle_fail_closed() {
        let mut s = session(2);
        let t = s.due;
        assert!(!s.ready(t, 10, None));
        assert!(!s.ready(t, 10, Some(IDLE)));
        assert!(s.ready(t + IDLE, 10, Some(RETURN)));
        assert!(!s.ready(t + 61 * SEC, 10, Some(Duration::ZERO)));
        assert!(!s.ready(t + 120 * SEC, 10, Some(IDLE - SEC)));
        assert!(s.ready(t + 121 * SEC, 10, Some(IDLE)));
        let back = t + 361 * SEC;
        assert!(s.ready(back - SEC, 10, Some(AWAY - SEC)));
        assert!(!s.ready(back + SEC, 10, Some(SEC)));
        assert!(!s.ready(back + RETURN - SEC, 10, Some(RETURN - SEC)));
        assert!(s.ready(back + RETURN, 10, Some(RETURN)));
    }

    #[test]
    fn the_local_day_caps_surprises_across_restarts_and_invites_still_count() {
        let mut s = session(7);
        let mut visits = Visits::default();
        for i in 0..8 {
            let at = GAP * i;
            s.toy(at, "left");
            assert!(s.due(at, TODAY.day));
            visits = s.started(at, TODAY);
        }
        let mut next = Schedule::new(8, true, visits, TODAY);
        next.set_active(Duration::ZERO, true);
        assert!(!next.due(GAP - SEC, 11));
        assert!(!next.due(GAP, 9));
        assert!(!next.due(GAP, 10));
        assert!(next.due(GAP, 11));
        assert_eq!(next.started(GAP, Calendar { day: 11, ..TODAY }).count, 1);
    }
}
