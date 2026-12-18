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
        if self.state == Crouch
            && (self.stage == Stage::Hold
                || self.clock.duration == art::CROUCH_HOLD[self.reduced as usize])
        {
            self.timing.jump_distance = ((x - self.x - art::grasp_offset(self.facing))
                * self.facing.sign())
            .clamp(0., self.timing.max_jump);
        }
    }

    // Lane occupancy can change even while the active clock is frozen.
    pub(super) fn signals(&mut self, events: &[Event]) {
        for &event in events {
            match event {
                Event::Pause => self.paused = true,
                Event::Resume => self.paused = false,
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
                Event::PlowPassing(active) => self.plow = active,
                _ => {}
            }
        }
    }

    pub(super) fn direct(&mut self, events: &[Event], surface: Surface) {
        let mut pickup = false;
        let mut lowered = false;
        let mut pet = false;
        let mut drop = None;
        let mut hit = None;
        let mut near = None;
        for &event in events {
            match event {
                Event::Pressed => self.cancel_play(),
                Event::PickedUp => {
                    pickup = true;
                    self.snow = false;
                }
                Event::Dropped { x } => drop = Some(x),
                Event::SupportLowered => lowered = true,
                Event::Petted => pet = true,
                Event::SnowAccumulated => self.snow = true,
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
        if pickup && GROUNDED.contains(&self.state) {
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
        } else if pet {
            self.pet();
        } else if let Some(b) = near {
            self.notice(b);
        }
    }

    fn pet(&mut self) {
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
            self.x = surface.anchor(x, self.timing.edge_margin);
            (self.span, self.dock) = surface.span(self.x, self.timing.edge_margin);
            let [a, b] = self.span;
            let margin = self.timing.edge_margin;
            if b - a >= 2. * margin {
                self.x = self.x.clamp(a + margin, b - margin);
            }
            self.enter(Land);
        }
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
            let [min, max] = self.timing.bat_range;
            self.approached = (min..=max).contains(&((b.x - self.x) * self.facing.sign()))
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
                    && self.rng.chance(self.timing.pounce_percent);
                if jump {
                    self.beats.cancel(self.now, &self.timing);
                    self.stage = Stage::Clip;
                    self.clock.elapsed = art::CROUCH_HOLD[0] as f64;
                    self.clock.duration = self.timing.clip(Crouch).duration[0];
                } else {
                    self.enter(Bat);
                }
            }
            _ => {}
        }
    }
}
