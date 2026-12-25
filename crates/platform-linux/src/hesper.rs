//! When Hesper comes by unasked, and the record of past visits beside the settings.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use effects_core::hesper_schedule::{Calendar, Schedule, Visits};

/// Time between looks at whether a visit is due.
const LOOK_EVERY: Duration = Duration::from_secs(5);

pub struct Hesper {
    /// `None` when the record can't be read: without it there could be too many visits.
    schedule: Option<Schedule>,
    path: Option<PathBuf>,
    next_look: Duration,
}

impl Hesper {
    /// Every `now` is time since the agent started.
    pub fn new(settings: Option<&Path>, enabled: bool, seed: u64, calendar: Calendar) -> Self {
        let path = settings.map(|path| path.with_file_name("visits.json"));
        let visits = path.as_deref().map(Visits::load).transpose();
        let visits = visits.inspect_err(|e| eprintln!("Cannot read Hesper's visit count: {e}"));
        Self {
            schedule: visits
                .ok()
                .map(|visits| Schedule::new(seed, enabled, visits.unwrap_or_default(), calendar)),
            path,
            next_look: Duration::ZERO,
        }
    }

    /// Whether snow falls somewhere, and what the user chose.
    pub fn set(&mut self, now: Duration, active: bool, enabled: bool) {
        if let Some(schedule) = &mut self.schedule {
            schedule.set_active(now, active);
            schedule.set_enabled(now, enabled);
        }
    }

    /// The user played with the snow on `screen`.
    pub fn toy(&mut self, now: Duration, screen: &str) {
        if let Some(schedule) = &mut self.schedule {
            schedule.toy(now, screen);
        }
    }

    pub fn due(&mut self, now: Duration, day: i32) -> bool {
        self.schedule.as_mut().is_some_and(|s| s.due(now, day))
    }

    /// Whether this is the moment, at most once in a while. `idle` is how long the user has
    /// touched nothing.
    pub fn ready(&mut self, now: Duration, day: i32, idle: Option<Duration>) -> bool {
        let Some(schedule) = self.schedule.as_mut().filter(|_| now >= self.next_look) else {
            return false;
        };
        self.next_look = now + LOOK_EVERY;
        schedule.ready(now, day, idle)
    }

    /// The screen the user last played on, if that is why the visit is due.
    pub fn preferred(&self) -> Option<&str> {
        self.schedule.as_ref().and_then(Schedule::preferred)
    }

    /// A visit has begun, asked for or not.
    pub fn started(&mut self, now: Duration, calendar: Calendar) {
        let Some(schedule) = &mut self.schedule else {
            return;
        };
        let visits = schedule.started(now, calendar);
        if let Some(path) = self.path.clone() {
            // The disk may be slow, and snow is falling.
            thread::spawn(move || {
                if let Err(e) = visits.save(&path) {
                    eprintln!("Cannot save Hesper's visit count: {e}");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Calendar = Calendar {
        day: 100,
        unix_seconds: 1_800_000_000,
    };
    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_visit_comes_within_the_first_minutes_once_the_user_rests() {
        let mut hesper = Hesper::new(None, true, 1, DAY);
        hesper.set(Duration::ZERO, true, true);
        assert!(!hesper.due(MINUTE, DAY.day));
        let now = 20 * MINUTE;
        assert!(hesper.due(now, DAY.day));
        assert!(!hesper.ready(now, DAY.day, None), "nobody tells of rest");
        let resting = Some(3 * MINUTE);
        assert!(!hesper.ready(now, DAY.day, resting), "looked just now");
        assert!(hesper.ready(now + LOOK_EVERY, DAY.day, resting));
        hesper.started(now, DAY);
        assert!(!hesper.due(now + 24 * MINUTE, DAY.day));
        hesper.set(now, true, false);
        assert!(!hesper.due(now + 100 * MINUTE, DAY.day), "turned off");
    }

    #[test]
    fn an_unreadable_record_keeps_him_away() {
        let dir = std::env::temp_dir().join(format!("mistle-visits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A folder where the file should be.
        std::fs::create_dir_all(dir.join("visits.json")).unwrap();
        let mut hesper = Hesper::new(Some(&dir.join("settings.json")), true, 1, DAY);
        hesper.set(Duration::ZERO, true, true);
        assert!(!hesper.due(20 * MINUTE, DAY.day));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
