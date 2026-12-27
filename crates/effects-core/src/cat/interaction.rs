use super::*;
use crate::objects::play::{HEAVY, TOES, TOY};

/// The longest way from a hug back to sitting.
pub(super) const RISE_MS: Ms = 900;
/// The largest ball a paw sends rolling.
const PAW_BALL: f64 = 16.;
/// How high above the ground the paw strikes.
const PAW_HEIGHT: f64 = 7.;

impl Ball {
    /// How far before its centre a paw meets the ball.
    fn girth(&self) -> f64 {
        let half = PAW_HEIGHT * (2. * self.radius - PAW_HEIGHT);
        half.max(0.).sqrt() + if self.radius > TOY { TOES } else { 0. }
    }

    /// How much further out and higher the paws hold a ball larger than the
    /// captured one, so that it rests on the snow and clears the chin.
    pub fn grasp_offset(&self) -> [f64; 2] {
        let extra = (self.radius - crate::objects::NEW_RADIUS).clamp(0., 2.);
        [2.2 * extra, extra]
    }
}

impl CatSchedule {
    pub fn target(&self) -> Option<Ball> {
        self.ball
    }

    pub fn impact(&self) -> Option<u64> {
        self.impact
    }

    pub fn timing(&self) -> &CatTiming {
        &self.timing
    }

    pub fn aim(&mut self, x: f64) {
        if self.state == Crouch && self.stage != Stage::Exit {
            let further = self.ball.map_or(0., |b| b.grasp_offset()[0]);
            let reach = (self.timing.captured_grasp + further) * self.facing.sign();
            let edge = match self.facing {
                Facing::Right => self.span[1] - self.x,
                Facing::Left => self.x - self.span[0],
            };
            let room = ((edge - self.timing.edge_margin).max(0.)) * JUMP / self.timing.jump_peak;
            let limit = self.timing.max_jump.min(room);
            self.timing.jump_distance =
                ((x - self.x - reach) * self.facing.sign()).clamp(0., limit);
        }
    }

    // Lane occupancy can change even while the active clock is frozen.
    pub(super) fn signals(&mut self, events: &[Event]) {
        let blocked = self.blocked();
        self.guest = None;
        for &event in events {
            match event {
                Event::Pause => {
                    self.paused = true;
                    self.beats.cancel_snow_watch_pending();
                }
                Event::Resume => self.paused = false,
                Event::SnowfallStopped => self.beats.cancel_snow_watch_pending(),
                Event::HesperStart => {
                    self.visiting = true;
                    self.greeted = false;
                    self.watch =
                        !matches!(self.state, Sleep | LieDown | Carried | Dangle | SitFront);
                }
                Event::HesperEnd => {
                    self.visiting = false;
                    self.watch = false;
                    self.lantern = false;
                }
                Event::HesperNear { x, .. } => {
                    self.guest = Some(x);
                    self.watch = false;
                }
                Event::LanternRaised => self.lantern = self.visiting,
                Event::PlowPassing(active) => {
                    self.plow = active;
                    if !active {
                        self.plow_reacted = false;
                        self.plow_watch = false;
                    }
                }
                _ => {}
            }
        }
        if blocked != self.blocked() {
            self.plan_seated();
        }
    }

    pub fn catching_fall(&self) -> bool {
        self.state == Land && self.marker == 0 && self.fall_ms > 225
    }

    pub(super) fn direct(&mut self, events: &[Event], surface: Surface) -> bool {
        let mut pickup = false;
        let mut lowered = false;
        let mut pet = false;
        let mut drop = None;
        let mut hit = None;
        let mut near = None;
        let mut plow_near = false;
        let mut refuge = None;
        let mut burst = None;
        for &event in events {
            match event {
                Event::Lifted { x, height }
                    if self.state == Sit
                        && self.stage == Stage::Hold
                        && !self.reduced
                        && !self.passed()
                        && !self.retreating() =>
                {
                    let ahead = (x - self.x) * self.facing.sign();
                    if (0. ..=self.timing.notice_radius).contains(&ahead) && height > 0. {
                        self.beats.follow(height / ahead.max(NOSE));
                    }
                }
                Event::Shattered { .. } => burst = Some(event),
                Event::Pressed => {
                    self.interrupt_retreat();
                    self.cancel_play();
                    self.beats.stop_snow_watch(self.now, &self.timing);
                    self.beats.stop_seated(self.now, &self.timing);
                    self.plan_seated();
                }
                Event::PickedUp => {
                    pickup = true;
                    self.snow = false;
                    self.plow_watch = false;
                }
                Event::Dropped { x } => drop = Some(x),
                Event::SupportLowered => lowered = true,
                Event::Petted => pet = true,
                Event::HesperNear { strokes: true, .. } => (pet, self.greeted) = (true, true),
                Event::SnowAccumulated => self.snow = true,
                Event::PlowNear => plow_near = true,
                Event::Flee(to) => refuge = Some(to),
                Event::BallNear(b) => near = Some(b),
                Event::BallContact { id, speed, .. } => {
                    if speed >= self.timing.impact_speed && self.impact != Some(id) {
                        hit = Some(event);
                    }
                }
                Event::BallGone(id) => {
                    if self.impact == Some(id) {
                        self.impact = None;
                    }
                    if self.ball.is_some_and(|b| b.id == id) {
                        self.lose_ball();
                    }
                }
                Event::Caught(id)
                    if matches!(self.next_marker(), Some(Marker(_, Cue::HugBranch)))
                        && self.ball.is_some_and(|b| b.id == id) =>
                {
                    self.caught = true;
                }
                _ => {}
            }
        }
        if self.plow {
            self.hush();
        }
        if pickup && (GROUNDED.contains(&self.state) || self.catching_fall() || self.fleeing()) {
            self.enter(Carried);
            self.ball = None;
        }
        if let Some(x) = drop {
            self.drop_at(x, surface);
        }
        if self.vault_airborne() {
            // A hit or a stroke may last only one frame. The plow and Hesper are
            // checked again on the new ground.
            self.nap.after_landing = hit
                .or(self.nap.after_landing)
                .or(pet.then_some(Event::Petted))
                .or(burst);
            return false;
        }
        let fell = lowered && self.dock && self.fall();
        if let Some(Event::BallContact { id, rear, .. }) =
            hit.filter(|_| GROUNDED.contains(&self.state))
        {
            self.impact = Some(id);
            self.enter(Startled);
            (self.struck, self.rear, self.snow) = (true, rear, true);
            self.ball = None;
        } else if let Some(to) = refuge.filter(|&to| self.escape_ms(to).is_some()) {
            self.flee(to);
        } else if plow_near && !self.plow_reacted {
            if matches!(self.state, Sleep | LieDown) {
                self.plow_reacted = true;
                if self.state == Sleep && self.stage == Stage::Hold {
                    self.beats.request(Beat::SleepSigh, self.now);
                }
            } else if GROUNDED.contains(&self.state) {
                self.plow_reacted = true;
                self.plow_watch = self.plow;
                self.enter(Startled);
                (self.struck, self.rear) = (false, false);
                self.ball = None;
            }
        } else if pet {
            self.pet();
        } else if let Some(b) = near {
            self.notice(b);
        } else if let Some(Event::Shattered {
            x,
            dock,
            radius,
            ago,
        }) = burst
        {
            self.burst(x, dock, radius, ago);
        }
        fell
    }

    fn pet(&mut self) {
        if GROUNDED.contains(&self.state) {
            self.mood.pet(self.now);
        }
        if self.purr_on() {
            return;
        }
        if self.state == Petted && self.stage != Stage::Exit {
            self.pet_until = self.now + self.timing.pet_sway;
            if self.stage == Stage::Hold {
                self.clock.duration = self.clock.elapsed as Ms + self.timing.pet_sway;
            }
        } else if matches!(self.state, Sleep | LieDown) {
            if self.state == LieDown {
                self.enter(Sleep);
            }
            self.beats.request(Beat::SleepSigh, self.now);
            let sigh = self.timing.beats[Beat::SleepSigh as usize].duration[self.reduced as usize];
            self.clock.duration = self.clock.duration.max(self.clock.elapsed as Ms + sigh);
        } else if GROUNDED.contains(&self.state) {
            self.enter(Petted);
            self.ball = None;
        }
    }

    pub(super) fn drop_at(&mut self, x: f64, surface: Surface) {
        if self.state == Carried {
            self.enter(Dangle);
        }
        if self.state == Dangle {
            let x = if x.is_finite() { x } else { self.x };
            self.enter(Land);
            self.place(x, surface);
        }
    }

    pub(super) fn place(&mut self, x: f64, surface: Surface) {
        let margin = self.timing.edge_margin;
        let boxed = self.drop_into_box();
        self.x = boxed.unwrap_or_else(|| surface.anchor(x, margin));
        (self.span, self.dock) = surface.span(self.x, margin);
        let [a, b] = self.span;
        if boxed.is_none() && b - a >= 2. * margin {
            self.x = self.x.clamp(a + margin, b - margin);
        }
        // Where it comes down it meets the plow anew.
        self.plow_reacted = false;
    }

    /// Fall from the last displayed position, even if the edge disappeared
    /// during the previous landing's descent or recovery.
    pub fn leave_edge(&mut self, x: f64, surface: Surface, distances: [f64; 2]) {
        if self.nap.inside
            && self.nap.x.is_some()
            && !self.over_rim()
            && matches!(self.state, Alarm | Spin | Dash)
        {
            // The destination vanished, but she hasn't left the box yet.
            self.enter(Startled);
            self.flinch_in_place = true;
            return;
        }
        if self.state == Land {
            self.marker = 0;
        } else {
            self.enter(Land);
        }
        self.place(x, surface);
        self.fall_ms = CatTiming::fall_ms(distances[self.dock as usize]);
        self.clock.reset(self.land_duration());
    }

    /// The game is over, but she finishes a swat or a leap that is under way.
    pub(super) fn lose_ball(&mut self) {
        if matches!(self.state, Bat | Pounce) {
            self.ball = None;
            self.caught = false;
        } else {
            self.cancel_play();
        }
    }

    pub(super) fn cancel_play(&mut self) {
        if self.state == Crouch {
            if self.stage != Stage::Exit {
                self.exit();
            }
        } else if matches!(self.state, Bat | Pounce | Hug)
            || self.state == Shove && !self.ease_off()
        {
            if self.state == Hug && self.clock.elapsed < self.clock.duration as f64 {
                self.rising_until = self.now + RISE_MS;
            }
            self.enter(Sit);
        }
        self.ball = None;
        // The ball would have stopped her before the edge she is headed for.
        if self.chase.take().is_some()
            && matches!(self.state, Start | Walk)
            && !self.room(self.timing.cycle_distance + self.timing.ramp_distance)
        {
            self.enter(Stand);
        }
    }

    /// Distance to the ball ahead of the cat, negative behind it.
    pub(super) fn ball_ahead(&self) -> Option<(Ball, f64)> {
        let b = self.ball?;
        Some((b, (b.x - self.x) * self.facing.sign()))
    }

    /// Whether the paw lands on the ball without a step.
    pub(super) fn within_paw(&self) -> bool {
        let [near, paw] = self.timing.bat_range;
        self.ball_ahead()
            .is_some_and(|(b, dx)| b.radius <= PAW_BALL && (near..paw + b.girth()).contains(&dx))
    }

    /// Whether a leap from `step` points ahead catches the ball. One too big to hold never is.
    pub(super) fn within_leap(&self, step: f64) -> bool {
        let reach = self.timing.captured_grasp + self.timing.max_jump;
        self.ball_ahead()
            .is_some_and(|(b, dx)| self.holds(b) && dx - step <= reach - 2.)
    }

    pub(super) fn holds(&self, b: Ball) -> bool {
        b.radius <= self.timing.grasp_radius
    }

    /// The radius from which a ball stops her. On her way in from beyond the edge none does.
    pub fn strength(&self) -> f64 {
        if self.arrival.is_some() {
            f64::INFINITY
        } else {
            HEAVY
        }
    }

    /// She has walked into a ball, which ends a stroll.
    pub fn meet(&mut self, radius: f64) {
        if radius >= self.strength() && matches!(self.state, Start | Walk | Stop) {
            self.enter(Stand);
        } else if self.state == Walk && !self.chasing() {
            self.stopping = true;
        }
    }

    /// As much of `distance` as the ball she is after leaves her.
    pub(super) fn way(&self, distance: f64) -> f64 {
        if self.chasing() {
            distance.min(self.before_ball())
        } else {
            distance
        }
    }

    /// How far the balls on her lane let her go each way.
    pub fn set_limits(&mut self, limits: [f64; 2]) {
        self.limits = limits;
    }

    fn can_leap(&self) -> bool {
        !self.reduced
            && self
                .ball_ahead()
                .is_some_and(|(_, dx)| dx >= self.timing.bat_range[0])
            && self.within_leap(0.)
            && self.room(self.timing.jump_peak * self.jump_scale())
    }

    pub(super) fn chasing(&self) -> bool {
        self.chase.is_some() && self.chase == self.ball.map(|b| b.id)
    }

    /// A ball thrown for the cat that stopped out of reach is worth getting up for, once.
    pub(super) fn can_chase(&self) -> bool {
        self.stage == Stage::Hold
            && !self.reduced
            && !self.chasing()
            && !self.within_leap(0.)
            && self.ball.is_some_and(|b| b.user_thrown)
            && self.room(self.timing.stroll_distance().min(self.before_ball()))
    }

    fn notice(&mut self, b: Ball) {
        if self.nap.inside
            || self.visiting
            || self.plow
            || self.struck
            || (self.working && !b.user_thrown)
        {
            return;
        }
        let tracking = self.ball.is_some_and(|ball| ball.id == b.id);
        match self.state {
            Sit | SitFront | Loaf | Stand | Start | Walk | Stop | Turn | Crouch | Shy => {}
            SitToStand | StandToSit if tracking => {}
            // It gave way.
            Shove if tracking && b.speed > 0. => return self.cancel_play(),
            // She breaks off a purr for it.
            Petted if tracking || self.purr.lasts(self.now) => {}
            _ => return,
        }
        if !tracking && b.speed < self.timing.notice_speed {
            return;
        }
        if b.speed < self.timing.impact_speed
            && (b.x - self.x - self.walk_offset()).abs() <= self.timing.notice_radius
        {
            self.interrupt_retreat();
            self.hush();
            self.ball = Some(b);
        } else if tracking {
            self.cancel_play();
        }
    }

    pub(super) fn pursue(&mut self) {
        let Some((_, dx)) = self.ball_ahead() else {
            return;
        };
        match self.state {
            Sit | Stand if dx < 0. => {
                if self.can_turn() {
                    self.enter(Turn);
                } else {
                    self.ball = None;
                    if self.state == Stand {
                        self.enter(StandToSit);
                    }
                }
            }
            Sit if self.within_paw() => self.enter(Bat),
            Sit if self.can_shove() => {
                self.close = self.up_close();
                self.enter(Shove);
            }
            // She sits down in front of it first.
            Stand if self.at_ball() => {}
            Sit if self.chasing() && !self.within_leap(0.) && !self.at_ball() => {
                self.enter(SitToStand)
            }
            Stand if self.chasing() && !self.within_leap(0.) => {
                if self.room(self.timing.stroll_distance()) {
                    self.enter(Start);
                } else {
                    self.cancel_play();
                    self.enter(StandToSit);
                }
            }
            Sit | Stand => self.enter(Crouch),
            Crouch if self.stage == Stage::Hold => {
                let paw = self.within_paw();
                // Out of the paw's reach, only a leap can touch the ball.
                if self.can_leap() && (!paw || self.choose(Pounce)) {
                    self.beats.cancel(self.now, &self.timing);
                    self.stage = Stage::Clip;
                    self.clock.elapsed = CROUCH_HOLD[0] as f64;
                    self.clock.duration = self.timing.clip(Crouch).duration[0];
                } else if paw {
                    self.enter(Bat);
                } else if self.can_shove() {
                    self.exit();
                }
            }
            _ => {}
        }
    }
}
