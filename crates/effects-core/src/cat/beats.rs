use super::*;

const SEATED_RECENCY_MS: Ms = 90_000;
const ATTENTION_CENTER: f32 = 0.22;
pub const SNOW_START_DELAY: Range = [600, 1500];
pub const SNOW_START_COOLDOWN_MS: Ms = 300_000;

fn snow_start_delay(seed: u64, now: Ms) -> Ms {
    let mut z = seed ^ now.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    SNOW_START_DELAY[0] + (z ^ (z >> 31)) % (SNOW_START_DELAY[1] - SNOW_START_DELAY[0] + 1)
}

pub(super) struct Beats {
    due: [Ms; BEAT_COUNT],
    intervals: [Option<Range>; BEAT_COUNT],
    active: Option<Beat>,
    attention: bool,
    snow_watch: bool,
    snow_watch_due: Ms,
    snow_watch_ready: Ms,
    clock: Clock,
    ready: Ms,
    /// Nothing new begins before this while she stays in the pose.
    pub quiet: Ms,
    flake_ready: Ms,
    seated_due: Ms,
    recent_seated: [Option<(Beat, Ms)>; 2],
    reduced: bool,
    pub glance: f32,
    lift: f64,
}

impl Default for Beats {
    fn default() -> Self {
        Self {
            due: [Ms::MAX; BEAT_COUNT],
            intervals: [None; BEAT_COUNT],
            active: None,
            lift: 0.,
            attention: false,
            snow_watch: false,
            snow_watch_due: Ms::MAX,
            snow_watch_ready: 0,
            clock: Clock::default(),
            ready: 0,
            quiet: 0,
            flake_ready: 0,
            seated_due: Ms::MAX,
            recent_seated: [None; 2],
            reduced: false,
            glance: 1.,
        }
    }
}

impl Beats {
    pub fn current(&self) -> Option<(Beat, f64)> {
        let beat = self.active?;
        if beat == Beat::Follow {
            // Follow the lift as far as the first high look, then follow the fall back down.
            let down = escape::smooth(self.clock.elapsed / self.clock.duration as f64);
            return Some((Beat::Watch, self.lift * (1. - down)));
        }
        Some((beat, self.clock.elapsed))
    }

    pub fn advance(&mut self, dt: Ms) {
        self.clock.elapsed += dt as f64;
    }

    pub fn cancel(&mut self, now: Ms, timing: &CatTiming) {
        if let Some(beat) = self.active.take() {
            self.finish_seated(beat, now);
            self.ready = now + timing.beat_gap;
        }
        self.quiet = 0;
        self.attention = false;
        self.snow_watch = false;
        self.snow_watch_due = Ms::MAX;
        self.intervals.fill(None);
        self.due.fill(Ms::MAX);
        self.seated_due = Ms::MAX;
    }

    pub fn cancel_snow_watch_pending(&mut self) {
        self.snow_watch_due = Ms::MAX;
    }

    pub fn snow_watch_pending(&self) -> bool {
        self.snow_watch_due != Ms::MAX
    }

    pub fn stop_snow_watch(&mut self, now: Ms, timing: &CatTiming) {
        self.snow_watch_due = Ms::MAX;
        if self.snow_watch {
            self.snow_watch = false;
            if self.active == Some(Beat::Watch) {
                self.active = None;
                self.ready = self.ready.max(now + timing.beat_gap.max(SEATED_RETREAT_MS));
                self.flake_ready = self
                    .flake_ready
                    .max(now + 4000.min(timing.beats[Beat::Watch as usize].interval[0]));
            }
        }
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
        if reduced {
            if matches!(self.active, Some(Beat::Follow | Beat::LookBack)) {
                self.active = None;
                self.attention = false;
            }
            self.stop_flake(now, timing);
        }
        // Falling snow and the longer seated actions have their own triggers.
        for (i, b) in timing.beats[..Beat::CatchFlake as usize].iter().enumerate() {
            let range = b.interval(state, working, reduced);
            if self.active == Some(b.beat) {
                let was_attention = self.attention;
                // A deliberate look can finish while automatic glances are
                // suppressed. State and style changes cancel it separately.
                let keep = if was_attention {
                    !reduced
                } else {
                    range.is_some()
                };
                if keep {
                    self.clock.retime(b.duration[reduced as usize]);
                } else {
                    self.active = None;
                    self.attention = false;
                    self.ready = now + timing.beat_gap;
                }
                if was_attention && range != self.intervals[i] {
                    self.due[i] = range.map_or(Ms::MAX, |r| now + rng.draw(r));
                }
            } else if range != self.intervals[i] {
                self.due[i] = range.map_or(Ms::MAX, |r| now + rng.draw(r));
            }
            self.intervals[i] = range;
        }
    }

    pub fn attention(
        &mut self,
        beat: Beat,
        glance: Option<f32>,
        now: Ms,
        timing: &CatTiming,
        remaining: Ms,
    ) {
        let duration = timing.beats[beat as usize].duration[0];
        if duration == 0 || remaining < duration || self.active.is_some() || now < self.ready {
            return;
        }
        self.active = Some(beat);
        self.attention = true;
        self.clock.reset(duration);
        if let Some(glance) = glance {
            self.glance = glance;
        }
    }

    pub fn follow(&mut self, slope: f64) {
        const HIGH: f64 = 2050.;
        match self.active {
            None => self.lift = 0.,
            Some(Beat::Follow) => {
                let target = HIGH * (slope / 2.).min(1.);
                let dt = self.clock.elapsed;
                self.lift += (target - self.lift).clamp(-dt * HIGH / LOWER_GAZE as f64, dt);
            }
            _ => return,
        }
        self.active = Some(Beat::Follow);
        self.clock.reset(LOWER_GAZE);
    }

    // A downward throw can land before a dropped snowman would.
    pub fn lower_gaze(&mut self, left: Ms) {
        if self.active == Some(Beat::Follow) && self.clock.until(self.clock.duration) > left {
            self.lift = self.current().unwrap().1;
            self.clock.reset(left.max(1));
        }
    }

    pub fn blink_once(&mut self, at: Ms) {
        self.due[Beat::SlowBlink as usize] = at;
    }

    pub fn request(&mut self, beat: Beat, now: Ms) {
        let i = beat as usize;
        if self.active != Some(beat) && self.intervals[i].is_some() {
            self.due[i] = now;
        }
    }

    pub fn catch_flake(&mut self, now: Ms, timing: &CatTiming, remaining: Ms) {
        let flake = timing.beats[Beat::CatchFlake as usize];
        let duration = flake.duration[self.reduced as usize];
        if duration == 0
            || remaining < duration
            || self.active.is_some()
            || now < self.ready
            || now < self.flake_ready
        {
            return;
        }
        self.active = Some(Beat::CatchFlake);
        self.seated_due = Ms::MAX;
        self.clock.reset(duration);
        self.flake_ready = now + flake.interval[0];
    }

    pub fn stop_flake(&mut self, now: Ms, timing: &CatTiming) {
        if self.active == Some(Beat::CatchFlake) {
            self.active = None;
            self.ready = now + timing.beat_gap;
        }
    }

    fn last_seated(&self) -> Option<Beat> {
        self.recent_seated[0].map(|(beat, _)| beat)
    }

    fn record_seated(&mut self, beat: Beat, now: Ms) {
        self.recent_seated = [
            Some((beat, now.saturating_add(SEATED_RECENCY_MS))),
            self.recent_seated[0],
        ];
    }

    fn finish_seated(&mut self, beat: Beat, now: Ms) {
        if let Some((last, until)) = &mut self.recent_seated[0]
            && *last == beat
        {
            *until = now.saturating_add(SEATED_RECENCY_MS);
        }
    }

    // Softly dampen a recent two-step repeat without turning selection into a rotation.
    pub(super) fn dampen_recent_seated(&self, beat: Beat, now: Ms, weight: u64) -> u64 {
        let Some((prev, until)) = self.recent_seated[1] else {
            return weight;
        };
        if prev != beat {
            return weight;
        }
        let recent = until.saturating_sub(now).min(SEATED_RECENCY_MS);
        let penalty = weight * 3 * recent / (4 * SEATED_RECENCY_MS);
        (weight - penalty).max(1)
    }

    pub fn seated(&self) -> bool {
        self.active.is_some() && !self.snow_watch && self.active == self.last_seated()
    }

    pub fn finishing_sit_action(&self) -> bool {
        self.seated() || self.snow_watch || self.active == Some(Beat::CatchFlake)
    }

    pub fn stop_seated(&mut self, now: Ms, timing: &CatTiming) {
        self.seated_due = Ms::MAX;
        if let Some(beat) = self.active.filter(|_| self.seated()) {
            self.active = None;
            self.finish_seated(beat, now);
            // Let the in-place retreat finish before starting a short idle beat.
            self.ready = self.ready.max(now + timing.beat_gap.max(SEATED_RETREAT_MS));
            self.flake_ready = self
                .flake_ready
                .max(now + 4000.min(timing.beats[beat as usize].interval[0]));
        }
    }

    pub fn next(&self, now: Ms) -> Ms {
        if self.active.is_some() {
            return now + self.clock.until(self.clock.duration);
        }
        if self.snow_watch_due != Ms::MAX {
            return self.snow_watch_due.max(self.ready).max(now);
        }
        (*self.due[..Beat::CatchFlake as usize].iter().min().unwrap())
            .min(self.seated_due)
            .max(self.ready)
            .max(self.quiet)
            .max(now)
    }

    fn step(&mut self, now: Ms, timing: &CatTiming, rng: &mut Random) {
        if let Some(beat) = self.active.take() {
            let attention = std::mem::take(&mut self.attention);
            let snow_watch = std::mem::take(&mut self.snow_watch);
            let i = beat as usize;
            if Some(beat) == self.last_seated() && !snow_watch {
                self.finish_seated(beat, now);
                self.seated_due = now + rng.draw(timing.beats[i].interval);
                self.flake_ready = self.flake_ready.max(now + timing.beats[i].interval[0]);
            } else if snow_watch {
                self.flake_ready = self.flake_ready.max(now + timing.beats[i].interval[0]);
            } else if attention {
                if let Some(range) = self.intervals[i]
                    && self.due[i] <= now + timing.beat_gap
                {
                    self.due[i] = now + range[0];
                }
            } else if let Some(range) = self.intervals[i] {
                self.due[i] = now + rng.draw(range);
            }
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

impl CatSchedule {
    fn seated_clips(&self) -> impl Iterator<Item = &BeatTiming> {
        SEATED_BEATS
            .iter()
            .map(|&(beat, _)| &self.timing.beats[beat as usize])
            .filter(|clip| {
                Some(clip.beat) != self.beats.last_seated()
                    && clip
                        .interval(self.state, self.working, self.reduced)
                        .is_some()
            })
    }

    // One shared deadline, not four independent timers competing with blinks.
    // Choose at playback time so changes in mood and the actual time left count.
    pub(super) fn plan_seated(&mut self) {
        if self.state != Sit || self.stage != Stage::Hold {
            return;
        }
        if self.visiting || self.plow || self.reduced {
            self.beats.stop_snow_watch(self.now, &self.timing);
        }
        if self.blocked() || self.reduced {
            self.beats.stop_seated(self.now, &self.timing);
        } else if self.beats.seated_due == Ms::MAX && !self.beats.finishing_sit_action() {
            let left = self.state_delay().saturating_sub(self.timing.beat_gap);
            let shortest = self.seated_clips().map(|clip| clip.duration[0]).min();
            if let Some(duration) = shortest
                && left >= duration + 4000
            {
                self.beats.seated_due = self.now + self.rng.draw([4000, 8000.min(left - duration)]);
            }
        }
    }

    fn can_snow_watch(&self) -> bool {
        !self.reduced
            && !self.paused
            && self.state == Sit
            && self.stage == Stage::Hold
            && !self.visiting
            && !self.plow
            && self.ball.is_none()
            && !(self.snow && !self.working)
    }

    pub(super) fn schedule_snow_watch(&mut self, events: &[Event]) {
        let duration = self.timing.beats[Beat::Watch as usize].duration[0];
        if duration == 0
            || !self.can_snow_watch()
            || self.beats.finishing_sit_action()
            || self.beats.snow_watch_due != Ms::MAX
            || self.now < self.beats.snow_watch_ready
            || events.iter().any(|e| {
                matches!(
                    e,
                    Event::Pressed
                        | Event::Petted
                        | Event::PickedUp
                        | Event::Dropped { .. }
                        | Event::BallNear(_)
                        | Event::BallContact { .. }
                        | Event::BallGone(_)
                        | Event::HesperStart
                        | Event::PlowNear
                        | Event::SupportLowered
                        | Event::SnowAccumulated
                )
            })
        {
            return;
        }
        let earliest = if self.beats.active.is_some() {
            self.now
                .saturating_add(self.beats.clock.until(self.beats.clock.duration))
                .saturating_add(self.timing.beat_gap)
        } else {
            self.beats.ready
        };
        let latest = self.now.saturating_add(SNOW_START_DELAY[1]);
        if earliest > latest {
            return;
        }
        let due = (self.now + snow_start_delay(self.seed, self.now)).max(earliest);
        let delay = due - self.now;
        if self.state_delay() < delay.saturating_add(duration) {
            return;
        }
        self.beats.snow_watch_due = due;
    }

    pub(super) fn attend(&mut self, direction: f32, events: &[Event]) {
        if !direction.is_finite()
            || self.reduced
            || self.paused
            || self.beats.snow_watch_due != Ms::MAX
            || !matches!(self.state, Sit | Loaf)
            || self.stage != Stage::Hold
            || self.visiting
            || self.plow
            || self.ball.is_some()
            || (self.snow && !self.working)
            || events.iter().any(|e| {
                matches!(
                    e,
                    Event::Pressed
                        | Event::Petted
                        | Event::PickedUp
                        | Event::Dropped { .. }
                        | Event::BallContact { .. }
                        | Event::BallGone(_)
                        | Event::SupportLowered
                        | Event::SnowAccumulated
                )
            })
        {
            return;
        }
        let dir = direction.clamp(-1., 1.);
        let (beat, glance) = if self.state == Sit && dir.abs() >= ATTENTION_CENTER {
            (Beat::HeadGlance, Some(dir * self.facing.sign() as f32))
        } else {
            (Beat::SlowBlink, None)
        };
        self.beats
            .attention(beat, glance, self.now, &self.timing, self.state_delay());
    }

    pub(super) fn step_beat(&mut self) {
        if self.beats.active.is_none() && self.beats.snow_watch_due <= self.now {
            self.beats.snow_watch_due = Ms::MAX;
            let duration = self.timing.beats[Beat::Watch as usize].duration[0];
            if duration > 0
                && self.can_snow_watch()
                && self.now >= self.beats.snow_watch_ready
                && self.now >= self.beats.ready
                && self.state_delay() >= duration
            {
                self.beats.active = Some(Beat::Watch);
                self.beats.snow_watch = true;
                self.beats.clock.reset(duration);
                self.beats.snow_watch_ready = self.now.saturating_add(SNOW_START_COOLDOWN_MS);
                let interval = self.timing.beats[Beat::Watch as usize].interval[0];
                let after = self.now.saturating_add(duration).saturating_add(interval);
                self.beats.flake_ready = self.beats.flake_ready.max(after);
                if self.beats.seated_due != Ms::MAX {
                    self.beats.seated_due = self.beats.seated_due.max(after);
                }
            }
            return;
        }
        if self.beats.active.is_some() || self.beats.seated_due > self.now {
            let finishing = self.beats.finishing_sit_action();
            let flake = self.beats.active == Some(Beat::CatchFlake);
            self.beats.step(self.now, &self.timing, &mut self.rng);
            if finishing {
                self.respond();
            }
            if flake
                && self.state == Sit
                && self.stage == Stage::Hold
                && !self.blocked()
                && !self.reduced
            {
                let range = self.seated_clips().next().map(|clip| clip.interval);
                if let Some(range) = range {
                    self.beats.seated_due = self.now + self.rng.draw(range);
                }
            }
            return;
        }

        self.beats.seated_due = Ms::MAX;
        let left = self.state_delay().saturating_sub(self.timing.beat_gap);
        let candidates = SEATED_BEATS.map(|(beat, _)| {
            let clip = &self.timing.beats[beat as usize];
            let weight = if Some(beat) != self.beats.last_seated()
                && clip.duration[0] <= left
                && clip
                    .interval(self.state, self.working, self.reduced)
                    .is_some()
            {
                self.seated_weight(beat)
            } else {
                0
            };
            (beat, weight)
        });
        let total = candidates.iter().map(|(_, weight)| weight).sum();
        if total == 0 {
            return;
        }
        let mut draw = self.rng.draw([1, total]);
        for (beat, weight) in candidates {
            if draw <= weight {
                self.beats.active = Some(beat);
                self.beats.record_seated(beat, self.now);
                self.beats
                    .clock
                    .reset(self.timing.beats[beat as usize].duration[0]);
                return;
            }
            draw -= weight;
        }
    }
}
