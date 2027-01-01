//! When each screen draws its next picture.

use std::time::{Duration, Instant};

/// Every screen draws once in each beat, as soon as it can. Were the beat's start the only chance,
/// a screen that can draw just after it would lose every other picture.
pub struct Pace {
    beat: Instant,
}

impl Pace {
    pub fn new(now: Instant) -> Self {
        Self { beat: now }
    }

    /// During a drag the compositor's frame callback alone sets the pace on this output.
    pub fn due(&self, turn: Option<Instant>, following: bool) -> bool {
        following || turn != Some(self.beat)
    }

    /// The beat `now` is in, which is also the name of a screen's turn in it.
    pub fn reach(&mut self, now: Instant, length: Duration) -> Instant {
        if now >= self.beat + length {
            self.beat += length;
            // Beats that nobody drew in don't pile up.
            if now >= self.beat + length {
                self.beat = now;
            }
        }
        self.beat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many pictures screens draw in ten seconds that take one every `every` microseconds, the
    /// first of them after `first`, and how often one of them woke the loop.
    fn drawn(screens: &[(u64, u64)], fps: u64) -> (Vec<usize>, usize) {
        let start = Instant::now();
        let after = |us: u64| start + Duration::from_micros(us);
        let length = Duration::from_micros(1_000_000 / fps);
        let mut pace = Pace::new(start);
        let mut turns = vec![None; screens.len()];
        let mut free = vec![0; screens.len()];
        let mut count = vec![0; screens.len()];
        let mut wakes = 0;
        for us in (0..10_000_000).step_by(50) {
            let beat = pace.reach(after(us), length);
            let mut woke = false;
            for (i, &(every, first)) in screens.iter().enumerate() {
                if us < free[i] || turns[i] == Some(beat) {
                    continue;
                }
                turns[i] = Some(beat);
                free[i] = first + ((us + every - first) / every) * every;
                count[i] += 1;
                woke = true;
            }
            wakes += usize::from(woke);
        }
        (count, wakes)
    }

    #[test]
    fn no_screen_costs_another_its_pictures() {
        for screens in [
            vec![(16_667, 0)],
            vec![(16_667, 0), (16_667, 6_000)],
            vec![(16_667, 0), (16_683, 6_000)],
            vec![(16_667, 0), (8_333, 6_000)],
            vec![(16_683, 0), (6_944, 3_000), (13_333, 9_000)],
        ] {
            let (count, _) = drawn(&screens, 60);
            assert!(count.iter().all(|n| (595..=601).contains(n)), "{count:?}");
        }
    }

    #[test]
    fn screens_draw_together_where_each_has_the_time() {
        let (count, wakes) = drawn(&[(16_667, 0), (16_667, 6_000)], 30);
        assert!(count.iter().all(|n| (298..=301).contains(n)), "{count:?}");
        assert!(wakes <= 302, "{wakes}");
    }
    #[test]
    fn only_the_held_screen_can_use_two_callbacks_in_one_beat() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        let beat = pace.reach(start, Duration::from_millis(33));
        assert!(pace.due(None, false));
        assert!(!pace.due(Some(beat), false));
        assert!(pace.due(Some(beat), true));
        assert!(!pace.due(Some(beat), false));
    }

}
