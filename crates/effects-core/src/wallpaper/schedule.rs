//! Local-time frame schedules for multi-frame wallpapers on platforms without dynamic HEIC.

use std::fmt;
use std::time::Duration;

/// Whole seconds in a 24-hour wall-clock day.
pub const SECONDS_PER_DAY: u32 = 86_400;

/// Local wall-clock time of day in whole seconds (`00:00:00`..=`23:59:59`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimeOfDay(u32);

impl TimeOfDay {
    pub fn from_hms(hour: u8, minute: u8, second: u8) -> Option<Self> {
        if hour < 24 && minute < 60 && second < 60 {
            Some(Self(
                u32::from(hour) * 3600 + u32::from(minute) * 60 + u32::from(second),
            ))
        } else {
            None
        }
    }

    pub fn from_hm(hour: u8, minute: u8) -> Option<Self> {
        Self::from_hms(hour, minute, 0)
    }

    pub fn from_seconds(seconds: u32) -> Option<Self> {
        (seconds < SECONDS_PER_DAY).then_some(Self(seconds))
    }

    /// Parses strict two-digit `"HH:MM"` or `"HH:MM:SS"` in `00:00:00`..=`23:59:59`.
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let two_digits = |hi: u8, lo: u8| -> Option<u8> {
            if hi.is_ascii_digit() && lo.is_ascii_digit() {
                Some((hi - b'0') * 10 + (lo - b'0'))
            } else {
                None
            }
        };
        match bytes.len() {
            5 if bytes[2] == b':' => Self::from_hm(
                two_digits(bytes[0], bytes[1])?,
                two_digits(bytes[3], bytes[4])?,
            ),
            8 if bytes[2] == b':' && bytes[5] == b':' => Self::from_hms(
                two_digits(bytes[0], bytes[1])?,
                two_digits(bytes[3], bytes[4])?,
                two_digits(bytes[6], bytes[7])?,
            ),
            _ => None,
        }
    }

    pub const fn seconds(self) -> u32 {
        self.0
    }

    pub const fn hour(self) -> u8 {
        (self.0 / 3600) as u8
    }

    pub const fn minute(self) -> u8 {
        ((self.0 % 3600) / 60) as u8
    }

    pub const fn second(self) -> u8 {
        (self.0 % 60) as u8
    }

    /// Positive duration from `self` until the next occurrence of `target`, wrapping past midnight.
    pub const fn duration_until(self, target: Self) -> Duration {
        let delta = if target.0 > self.0 {
            target.0 - self.0
        } else {
            SECONDS_PER_DAY - self.0 + target.0
        };
        Duration::from_secs(delta as u64)
    }
}

impl fmt::Display for TimeOfDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.second() == 0 {
            write!(f, "{:02}:{:02}", self.hour(), self.minute())
        } else {
            write!(
                f,
                "{:02}:{:02}:{:02}",
                self.hour(),
                self.minute(),
                self.second()
            )
        }
    }
}

/// One frame entry in a wallpaper schedule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduledFrame {
    pub from: TimeOfDay,
    pub file: String,
}

/// When the next scheduled frame switch is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextChange {
    pub at: TimeOfDay,
    pub after: Duration,
}

/// The frame active at a queried local time and when the next change is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveFrame<'a> {
    pub file: &'a str,
    /// `None` when the schedule has only one distinct frame and never switches.
    pub next: Option<NextChange>,
}

/// Ordered local-time schedule for one wallpaper scene and size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Schedule {
    frames: Vec<ScheduledFrame>,
}

#[derive(serde::Deserialize)]
struct RawSchedule {
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    frames: Vec<RawFrame>,
}

#[derive(serde::Deserialize)]
struct RawFrame {
    file: String,
    from: String,
}

impl Schedule {
    /// Parses a JSON schedule (`{"frames": [{"file": "...", "from": "06:30"}, ...]}`).
    /// Empty and one-frame schedules are valid; duplicate times and non-plain filenames are rejected.
    pub fn parse(json: &str) -> Result<Self, String> {
        let raw: RawSchedule = serde_json::from_str(json)
            .map_err(|e| format!("Invalid wallpaper schedule JSON: {e}"))?;
        if raw.width == Some(0) || raw.height == Some(0) {
            return Err("Wallpaper schedule dimensions must be positive.".into());
        }
        let mut frames = Vec::with_capacity(raw.frames.len());
        for entry in raw.frames {
            let from = TimeOfDay::parse(&entry.from).ok_or_else(|| {
                format!(
                    "Invalid schedule time '{}'; expected HH:MM or HH:MM:SS.",
                    entry.from
                )
            })?;
            frames.push(ScheduledFrame {
                from,
                file: entry.file,
            });
        }
        Self::from_frames(frames)
    }

    pub fn from_frames(mut frames: Vec<ScheduledFrame>) -> Result<Self, String> {
        for frame in &frames {
            if !is_plain_file_name(&frame.file) {
                return Err(format!("Invalid schedule frame filename '{}'.", frame.file));
            }
        }
        frames.sort_by_key(|f| f.from);
        for pair in frames.windows(2) {
            if pair[0].from == pair[1].from {
                return Err(format!("Duplicate schedule time '{}'.", pair[0].from));
            }
        }
        Ok(Self { frames })
    }

    pub fn frames(&self) -> &[ScheduledFrame] {
        &self.frames
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Selects the frame active at local wall-clock time `now` and when the next change is due.
    /// Returns `None` for an empty schedule, and `next: None` for a one-frame schedule.
    pub fn at(&self, now: TimeOfDay) -> Option<ActiveFrame<'_>> {
        if self.frames.is_empty() {
            return None;
        }
        let current = self
            .frames
            .iter()
            .rposition(|frame| frame.from <= now)
            .unwrap_or(self.frames.len() - 1);
        let file = self.frames[current].file.as_str();
        let next = (1..self.frames.len())
            .map(|offset| &self.frames[(current + offset) % self.frames.len()])
            .find(|candidate| candidate.file != file)
            .map(|candidate| NextChange {
                at: candidate.from,
                after: now.duration_until(candidate.from),
            });
        Some(ActiveFrame { file, next })
    }
}

/// Returns the soonest change among `changes`, if any.
pub fn earliest_change(changes: impl IntoIterator<Item = NextChange>) -> Option<NextChange> {
    changes.into_iter().min_by_key(|change| change.after)
}

fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|c| c == '/' || c == '\\' || c == ':' || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn winter_schedule() -> Schedule {
        Schedule::parse(
            r#"{
                "scene": "aurora-fjord",
                "width": 3840,
                "height": 2160,
                "frames": [
                    { "file": "aurora-fjord-3840x2160-0.jpg", "from": "06:30" },
                    { "file": "aurora-fjord-3840x2160-1.jpg", "from": "12:00" },
                    { "file": "aurora-fjord-3840x2160-2.jpg", "from": "17:30" },
                    { "file": "aurora-fjord-3840x2160-3.jpg", "from": "22:00" }
                ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn parses_time_of_day_and_wraps_duration_past_midnight() {
        assert_eq!(TimeOfDay::parse("00:00"), TimeOfDay::from_hms(0, 0, 0));
        assert_eq!(TimeOfDay::parse("06:30"), TimeOfDay::from_hm(6, 30));
        assert_eq!(
            TimeOfDay::parse("23:59:59"),
            TimeOfDay::from_hms(23, 59, 59)
        );
        assert_eq!(TimeOfDay::from_hm(6, 30).unwrap().to_string(), "06:30");
        assert_eq!(
            TimeOfDay::from_hms(6, 30, 5).unwrap().to_string(),
            "06:30:05"
        );

        for bad in [
            "", "6:30", "24:00", "12:60", "12:00:60", "-01:00", "12:00:0", "12:0a", "noon",
        ] {
            assert_eq!(TimeOfDay::parse(bad), None, "{bad}");
        }

        let late = TimeOfDay::parse("23:59:30").unwrap();
        let dawn = TimeOfDay::parse("06:30").unwrap();
        assert_eq!(
            late.duration_until(dawn),
            Duration::from_secs(30 + 6 * 3600 + 30 * 60)
        );
        assert_eq!(
            dawn.duration_until(dawn),
            Duration::from_secs(u64::from(SECONDS_PER_DAY))
        );
    }

    #[test]
    fn winter_schedule_switches_at_exact_boundaries_and_wraps_midnight() {
        let schedule = winter_schedule();
        let dawn = TimeOfDay::from_hm(6, 30).unwrap();
        let day = TimeOfDay::from_hm(12, 0).unwrap();
        let dusk = TimeOfDay::from_hm(17, 30).unwrap();
        let night = TimeOfDay::from_hm(22, 0).unwrap();

        let cases = [
            (
                "00:00:00",
                "aurora-fjord-3840x2160-3.jpg",
                dawn,
                6 * 3600 + 30 * 60,
            ),
            ("06:29:59", "aurora-fjord-3840x2160-3.jpg", dawn, 1),
            (
                "06:30:00",
                "aurora-fjord-3840x2160-0.jpg",
                day,
                5 * 3600 + 30 * 60,
            ),
            ("11:59:42", "aurora-fjord-3840x2160-0.jpg", day, 18),
            (
                "12:00:00",
                "aurora-fjord-3840x2160-1.jpg",
                dusk,
                5 * 3600 + 30 * 60,
            ),
            (
                "17:30:00",
                "aurora-fjord-3840x2160-2.jpg",
                night,
                4 * 3600 + 30 * 60,
            ),
            (
                "22:00:00",
                "aurora-fjord-3840x2160-3.jpg",
                dawn,
                8 * 3600 + 30 * 60,
            ),
            (
                "23:59:59",
                "aurora-fjord-3840x2160-3.jpg",
                dawn,
                1 + 6 * 3600 + 30 * 60,
            ),
        ];

        for (now, expected_file, expected_at, expected_secs) in cases {
            let active = schedule.at(TimeOfDay::parse(now).unwrap()).unwrap();
            assert_eq!(active.file, expected_file, "file at {now}");
            assert_eq!(
                active.next,
                Some(NextChange {
                    at: expected_at,
                    after: Duration::from_secs(expected_secs),
                }),
                "next at {now}"
            );
        }
    }

    #[test]
    fn empty_and_one_frame_schedules_degrade_cleanly() {
        let empty = Schedule::parse(r#"{"frames":[]}"#).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.at(TimeOfDay::from_hm(12, 0).unwrap()), None);

        let single = Schedule::parse(
            r#"{"frames":[{"file":"aurora-fjord-3840x2160-0.jpg","from":"06:30"}]}"#,
        )
        .unwrap();
        for time in ["00:00", "06:29:59", "06:30", "18:00", "23:59:59"] {
            let active = single.at(TimeOfDay::parse(time).unwrap()).unwrap();
            assert_eq!(active.file, "aurora-fjord-3840x2160-0.jpg", "{time}");
            assert_eq!(active.next, None, "{time}");
        }
    }

    #[test]
    fn sorts_unsorted_entries_handles_midnight_entry_and_skips_same_file_entries() {
        let schedule = Schedule::parse(
            r#"{
                "frames": [
                    { "file": "day.jpg", "from": "08:00" },
                    { "file": "night.jpg", "from": "00:00" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(schedule.frames()[0].from, TimeOfDay::from_hm(0, 0).unwrap());
        assert_eq!(schedule.frames()[1].from, TimeOfDay::from_hm(8, 0).unwrap());

        let at_midnight = schedule.at(TimeOfDay::from_hm(0, 0).unwrap()).unwrap();
        assert_eq!(at_midnight.file, "night.jpg");
        assert_eq!(
            at_midnight.next,
            Some(NextChange {
                at: TimeOfDay::from_hm(8, 0).unwrap(),
                after: Duration::from_secs(8 * 3600),
            })
        );

        let at_end = schedule
            .at(TimeOfDay::from_hms(23, 59, 59).unwrap())
            .unwrap();
        assert_eq!(at_end.file, "day.jpg");
        assert_eq!(
            at_end.next,
            Some(NextChange {
                at: TimeOfDay::from_hm(0, 0).unwrap(),
                after: Duration::from_secs(1),
            })
        );

        let repeated = Schedule::parse(
            r#"{
                "frames": [
                    { "file": "same.jpg", "from": "06:00" },
                    { "file": "same.jpg", "from": "18:00" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            repeated
                .at(TimeOfDay::from_hm(12, 0).unwrap())
                .unwrap()
                .next,
            None
        );
    }

    #[test]
    fn rejects_invalid_schedules_and_picks_earliest_change() {
        for bad in [
            "not json",
            r#"{"frames":[{"file":"a.jpg","from":"24:00"}]}"#,
            r#"{"frames":[{"file":"a.jpg","from":"06:30"},{"file":"b.jpg","from":"06:30:00"}]}"#,
            r#"{"frames":[{"file":"","from":"06:30"}]}"#,
            r#"{"frames":[{"file":"../a.jpg","from":"06:30"}]}"#,
            r#"{"frames":[{"file":"dir/a.jpg","from":"06:30"}]}"#,
            r#"{"frames":[{"file":"dir\\a.jpg","from":"06:30"}]}"#,
            r#"{"frames":[{"file":"C:a.jpg","from":"06:30"}]}"#,
            r#"{"width":0,"height":2160,"frames":[]}"#,
        ] {
            assert!(Schedule::parse(bad).is_err(), "{bad}");
        }

        let later = NextChange {
            at: TimeOfDay::from_hm(17, 30).unwrap(),
            after: Duration::from_secs(3600),
        };
        let sooner = NextChange {
            at: TimeOfDay::from_hm(12, 0).unwrap(),
            after: Duration::from_secs(600),
        };
        assert_eq!(earliest_change([]), None);
        assert_eq!(earliest_change([later, sooner]), Some(sooner));
    }
}
