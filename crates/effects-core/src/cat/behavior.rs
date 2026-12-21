use super::*;

// Store deadlines on the active clock. Neither polling nor pausing changes
// the strength of an impression, and repeated strokes only refresh it.
#[derive(Default)]
pub(super) struct Mood {
    lively_until: Ms,
    content_until: Ms,
    wary_until: Ms,
}

impl Mood {
    pub(super) fn movement(&mut self, now: Ms) {
        self.lively_until = self.lively_until.max(now + 45_000);
    }

    pub(super) fn pet(&mut self, now: Ms) {
        self.content_until = now + 90_000;
        self.wary_until = 0;
    }

    pub(super) fn enter(&mut self, state: State, now: Ms) {
        match state {
            Walk | Land => self.movement(now),
            Bat | Pounce | Hug => {
                self.lively_until = now + 90_000;
                self.wary_until = 0;
            }
            Startled => {
                self.lively_until = 0;
                self.content_until = 0;
                self.wary_until = now + 60_000;
            }
            Loaf | Sleep => self.content_until = self.content_until.max(now + 60_000),
            _ => {}
        }
    }

    fn liveliness(&self, now: Ms) -> i32 {
        (self.lively_until.saturating_sub(now) / 3000) as i32
    }

    fn comfort(&self, now: Ms) -> i32 {
        (self.content_until.saturating_sub(now) / 3000) as i32
    }

    fn caution(&self, now: Ms) -> i32 {
        (self.wary_until.saturating_sub(now) / 2000) as i32
    }
}

impl CatSchedule {
    fn night(&self) -> bool {
        matches!(self.local_hour, 22..=23 | 0..=5)
    }

    // Bias the draw within the supplied range. Fixed durations, interrupted
    // rests and holds already in progress keep their original deadlines.
    pub(super) fn rest_duration(&mut self, [min, max]: Range) -> Ms {
        let mid = min + (max - min) / 2;
        let range = if !self.desktop_motion() || self.reduced {
            [min, max]
        } else {
            match (self.state, self.night()) {
                (Sleep, true) | (Sit, false) => [mid, max],
                (Sleep, false) | (Sit | Loaf, true) => [min, mid],
                _ => [min, max],
            }
        };
        self.rng.draw(range)
    }

    // Dawn and early evening are the most active parts of the day.
    fn activity(&self) -> i32 {
        match self.local_hour {
            6..=9 | 17..=21 => 18,
            _ if self.night() => -22,
            _ => 8,
        }
    }

    pub(super) fn choose(&mut self, next: State) -> bool {
        let base = match next {
            Loaf => self.timing.loaf_percent,
            SitToStand => self.timing.rise_percent,
            Walk => self.timing.stroll_percent,
            Pounce => self.timing.pounce_percent,
            _ => unreachable!(),
        };
        if !self.desktop_motion() || self.reduced || base == 0 || base >= 100 {
            return self.rng.chance(base);
        }
        let energy = self.activity() + self.mood.liveliness(self.now)
            - self.mood.comfort(self.now)
            - self.mood.caution(self.now);
        let bias = if next == Loaf { -energy } else { energy };
        self.rng.chance((base as i32 + bias).clamp(5, 95) as u64)
    }

    pub(super) fn seated_weight(&self, beat: Beat) -> u64 {
        let interest = self.activity() + self.mood.liveliness(self.now);
        // As a sit settles, quiet grooming gradually wins out over looking around.
        let calm = self.mood.comfort(self.now) + (self.clock.elapsed / 4000.).min(18.) as i32;
        let wary = self.mood.caution(self.now);
        let weight = match beat {
            Beat::Wash => 25 + calm - interest / 2,
            Beat::Scratch => 20,
            Beat::Preen => 23 + calm - interest / 2,
            Beat::Watch => 30 + interest * 2 + wary * 3 - calm,
            _ => unreachable!(),
        };
        let weight = weight.max(5) as u64;
        self.beats.dampen_recent_seated(beat, self.now, weight)
    }
}
