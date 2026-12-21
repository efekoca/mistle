use super::*;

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
            let extra = self.ball.map_or(0., |b| {
                (b.radius - crate::objects::NEW_RADIUS).clamp(0., 2.)
            });
            let reach = (self.timing.captured_grasp + 1.5 * extra) * self.facing.sign();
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
                    self.watch =
                        !matches!(self.state, Sleep | LieDown | Carried | Dangle | SitFront);
                }
                Event::HesperEnd => {
                    self.visiting = false;
                    self.watch = false;
                    self.lantern = false;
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

    pub(super) fn catching_fall(&self) -> bool {
        self.state == Land && self.support_lost && self.marker == 0 && self.fall_ms > 225
    }

    pub(super) fn direct(&mut self, events: &[Event], surface: Surface) {
        let mut pickup = false;
        let mut lowered = false;
        let mut pet = false;
        let mut drop = None;
        let mut hit = None;
        let mut near = None;
        let mut plow_near = false;
        for &event in events {
            match event {
                Event::Pressed => {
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
                Event::SnowAccumulated => self.snow = true,
                Event::PlowNear => plow_near = true,
                Event::BallNear(b) => near = Some(b),
                Event::BallContact { id, speed } => {
                    if speed >= self.timing.impact_speed && self.impact != Some(id) {
                        hit = Some(id);
                    }
                }
                Event::BallGone(id) => {
                    if self.impact == Some(id) {
                        self.impact = None;
                    }
                    if self.ball.is_some_and(|b| b.id == id) {
                        match self.state {
                            Bat | Pounce => {
                                self.ball = None;
                                self.caught = false;
                            }
                            _ => self.cancel_play(),
                        }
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
        if pickup && (GROUNDED.contains(&self.state) || self.catching_fall()) {
            self.enter(Carried);
            self.ball = None;
        }
        if let Some(x) = drop {
            self.drop_at(x, surface);
        }
        if lowered && self.dock && GROUNDED.contains(&self.state) {
            self.enter(Land);
            self.ball = None;
        }
        if hit.is_some() && GROUNDED.contains(&self.state) {
            self.impact = hit;
            self.enter(Startled);
            self.ball = None;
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
                self.ball = None;
            }
        } else if pet {
            self.pet();
        } else if let Some(b) = near {
            self.notice(b);
        }
    }

    fn pet(&mut self) {
        if GROUNDED.contains(&self.state) {
            self.mood.pet(self.now);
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

    fn place(&mut self, x: f64, surface: Surface) {
        let margin = self.timing.edge_margin;
        self.x = surface.anchor(x, margin);
        (self.span, self.dock) = surface.span(self.x, margin);
        let [a, b] = self.span;
        if b - a >= 2. * margin {
            self.x = self.x.clamp(a + margin, b - margin);
        }
    }

    /// Fall from the last displayed position, even if the edge disappeared
    /// during the previous landing's descent or recovery.
    pub fn leave_edge(&mut self, x: f64, surface: Surface, distances: [f64; 2]) {
        if self.state == Land {
            self.support_lost = true;
            self.marker = 0;
        } else {
            self.enter(Land);
        }
        self.place(x, surface);
        self.fall_ms = CatTiming::fall_ms(distances[self.dock as usize]);
        self.clock.reset(self.land_duration());
    }

    pub(super) fn cancel_play(&mut self) {
        if self.state == Crouch {
            if self.stage != Stage::Exit {
                self.exit();
            }
        } else if matches!(self.state, Bat | Pounce | Hug) {
            self.enter(Sit);
        }
        self.ball = None;
    }

    fn notice(&mut self, b: Ball) {
        if self.visiting || self.plow || (self.working && !b.user_thrown) {
            return;
        }
        if !matches!(
            self.state,
            Sit | SitFront | Loaf | Stand | Start | Walk | Stop | Turn | Crouch
        ) {
            return;
        }
        let tracking = self.ball.is_some_and(|ball| ball.id == b.id);
        if !tracking && b.speed < self.timing.notice_speed {
            return;
        }
        if b.speed < self.timing.impact_speed
            && (b.x - self.x - self.walk_offset()).abs() <= self.timing.notice_radius
        {
            // A real throw can land during the 420 ms wind-up. Only keep the
            // pounce option if we actually saw it move into reach.
            let sign = if self.state == Turn && self.next_marker().is_some() {
                -self.facing.sign()
            } else {
                self.facing.sign()
            };
            let [min, max] = self.timing.bat_range;
            self.approached = (min..=max).contains(&((b.x - self.x - self.walk_offset()) * sign))
                && (b.speed >= self.timing.notice_speed || tracking && self.approached);
            self.ball = Some(b);
        } else if tracking {
            self.cancel_play();
        }
    }

    pub(super) fn pursue(&mut self) {
        let Some(b) = self.ball else {
            return;
        };
        let dx = (b.x - self.x) * self.facing.sign();
        let [min, max] = self.timing.bat_range;
        let close = (min..=max).contains(&dx);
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
            Sit if close => self.enter(Bat),
            Sit | Stand => self.enter(Crouch),
            Crouch if self.stage == Stage::Hold && close => {
                let jump = !self.reduced
                    && (b.speed >= self.timing.notice_speed || self.approached)
                    && b.radius <= self.timing.grasp_radius
                    && self.room(self.timing.jump_peak * self.jump_scale())
                    && self.choose(Pounce);
                if jump {
                    self.beats.cancel(self.now, &self.timing);
                    self.stage = Stage::Clip;
                    self.clock.elapsed = CROUCH_HOLD[0] as f64;
                    self.clock.duration = self.timing.clip(Crouch).duration[0];
                } else {
                    self.enter(Bat);
                }
            }
            _ => {}
        }
    }
}
