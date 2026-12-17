use super::*;

pub(super) struct Beats {
    due: [Ms; BEAT_COUNT],
    intervals: [Option<Range>; BEAT_COUNT],
    active: Option<Beat>,
    clock: Clock,
    ready: Ms,
    reduced: bool,
    pub glance: f32,
}

impl Default for Beats {
    fn default() -> Self {
        Self {
            due: [Ms::MAX; BEAT_COUNT],
            intervals: [None; BEAT_COUNT],
            active: None,
            clock: Clock::default(),
            ready: 0,
            reduced: false,
            glance: 1.,
        }
    }
}

impl Beats {
    pub fn current(&self) -> Option<(Beat, f64)> {
        self.active.map(|beat| (beat, self.clock.elapsed))
    }

    pub fn advance(&mut self, dt: Ms) {
        self.clock.elapsed += dt as f64;
    }

    pub fn cancel(&mut self, now: Ms, timing: &CatTiming) {
        if self.active.take().is_some() {
            self.ready = now + timing.beat_gap;
        }
        self.intervals.fill(None);
        self.due.fill(Ms::MAX);
    }

    pub fn plan(
        &mut self,
        now: Ms,
        timing: &CatTiming,
        rng: &mut Random,
        state: State,
        working: bool,
        reduced: bool,
    ) {
        self.reduced = reduced;
        for (i, b) in timing.beats.iter().enumerate() {
            let range = b.interval(state, working, reduced);
            if self.active == Some(b.beat) {
                if range.is_some() {
                    self.clock.retime(b.duration[reduced as usize]);
                } else {
                    self.active = None;
                    self.ready = now + timing.beat_gap;
                }
            } else if range != self.intervals[i] {
                self.due[i] = range.map_or(Ms::MAX, |r| now + rng.draw(r));
            }
            self.intervals[i] = range;
        }
    }

    pub fn request(&mut self, beat: Beat, now: Ms) {
        let i = beat as usize;
        if self.active != Some(beat) && self.intervals[i].is_some() {
            self.due[i] = now;
        }
    }

    pub fn next(&self, now: Ms) -> Ms {
        if self.active.is_some() {
            return now + self.clock.until(self.clock.duration);
        }
        (*self.due.iter().min().unwrap()).max(self.ready).max(now)
    }

    pub fn step(&mut self, now: Ms, timing: &CatTiming, rng: &mut Random) {
        if let Some(beat) = self.active.take() {
            let i = beat as usize;
            self.due[i] = now + rng.draw(self.intervals[i].unwrap());
            self.ready = now + timing.beat_gap;
        } else {
            let i = (0..self.due.len()).min_by_key(|&i| self.due[i]).unwrap();
            let b = timing.beats[i];
            if b.beat == Beat::HeadGlance {
                self.glance = rng.draw([0, 2000]) as f32 / 1000. - 1.;
            }
            self.active = Some(b.beat);
            self.clock.reset(b.duration[self.reduced as usize]);
            self.due[i] = Ms::MAX;
        }
    }
}
