//! A stroll that ends with a single cheek rub against a snowman.
use super::*;

// Half the distance between successive walking captures, plus rounding.
const SLACK: f64 = 0.201;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snowman {
    pub id: u64,
    pub x: f64,
    pub radius: f64,
    pub ground: f64,
}

impl Snowman {
    pub(crate) fn fits(self, x: f64) -> bool {
        let away = (self.x - x).abs();
        (24. ..=30.).contains(&self.radius) && (self.distance() - SLACK..=500.).contains(&away)
    }

    /// The outer fur reaches 32 pt past the root, including the tilt of the temple. The cheek
    /// presses into the snow by one of them.
    pub fn distance(self) -> f64 {
        self.radius + 31.
    }

    fn spot(self, from: f64) -> f64 {
        self.x - (self.x - from).signum() * self.distance()
    }
}

#[derive(Default)]
pub(super) struct Visit {
    near: Option<Snowman>,
    pub(super) goal: Option<Snowman>,
    ready: Ms,
    return_from: f64,
    /// Where the last step ends, in milliseconds of its original track.
    last: Option<f64>,
    pub(super) look: bool,
    pub(super) alert_until: Ms,
}

impl CatSchedule {
    /// Look from the continuous position. The last drawn stride may round past the spot.
    pub fn snowman_from(&self) -> Option<f64> {
        (self.rub.goal.is_some() || self.state == Stand && self.now >= self.rub.ready)
            .then(|| self.x + self.walk_offset())
    }

    pub fn set_snowman(&mut self, near: Option<Snowman>) {
        self.rub.near = near;
    }

    pub(super) fn visit_snowman(&mut self) -> bool {
        let Some(man) = self.rub.near else {
            return false;
        };
        let spot = man.spot(self.x);
        let turn = self.behind(man.x);
        if self.now < self.rub.ready.max(60_000)
            || self.blocked()
            || self.reduced
            || self.snow
            || self.ball.is_some()
            || self.guest.is_some()
            || self.nap.sleepy
            || self.nap.inside
            || !man.fits(self.x)
            || turn && !self.can_turn()
            || !self.room((spot - self.x) * self.facing.sign())
        {
            return false;
        }
        self.rub.goal = Some(man);
        if turn {
            self.enter(Turn);
        } else {
            self.approach_snowman();
        }
        true
    }

    fn left_to_walk(&self) -> f64 {
        (self.rub.goal.unwrap().spot(self.x) - self.x) * self.facing.sign()
    }

    pub(super) fn approach_snowman(&mut self) {
        let left = self.left_to_walk();
        if left <= SLACK {
            self.enter(Rub);
            return;
        }
        self.enter(Start);
        if left < self.timing.ramp_distance {
            self.brake(left);
        }
    }

    /// Keep whole cycles and the captured stop where they fit. Otherwise slow the last
    /// part of the stride and plant the paws from that phase, without scaling the stride.
    pub(super) fn rub_step(&mut self) {
        if self.rub.last.is_some() {
            self.enter(Stand);
            return;
        }
        if self.state == Start {
            self.enter(Walk);
        } else {
            self.move_by(self.walk_offset());
            self.clock.elapsed = 0.;
        }
        let left = self.left_to_walk();
        if (left - self.timing.ramp_distance).abs() <= SLACK {
            self.enter(Stop);
        } else if left <= SLACK {
            self.enter(Stand);
        } else if left <= self.timing.cycle_distance {
            self.brake(left);
        }
    }

    fn brake(&mut self, left: f64) {
        // Stop on a captured footfall. Otherwise the root snaps back from the nearest
        // picture to the continuous position when the feet plant.
        let (steps, duration) = if self.state == Start {
            (40, START)
        } else {
            (80, WALK)
        };
        let error = |t| (self.timing.gait_distance(self.state, t) - left).abs();
        let phase = (1..=steps)
            .map(|i| f64::from(i) / f64::from(steps))
            .min_by(|&a, &b| error(a).total_cmp(&error(b)))
            .unwrap();
        let ms = phase * duration[0] as f64;
        self.rub.last = Some(ms);
        self.clock.reset((ms + ms.min(140.)).ceil() as Ms);
    }

    pub(super) fn last_step_ms(&self) -> Option<f64> {
        let end = self.rub.last?;
        let slow = end.min(140.);
        let left = self.clock.duration as f64 - self.clock.elapsed;
        Some(if left > 2. * slow {
            self.clock.elapsed
        } else {
            end - left.powi(2) / (4. * slow)
        })
    }

    pub(super) fn check_rub(&mut self) {
        if self.blocked() || self.reduced || self.ball.is_some() || self.snow {
            self.rub.look = false;
        }
        let Some(man) = self.rub.goal else { return };
        let lost = self.rub.near != Some(man);
        if !lost
            && !self.passed()
            && !self.reduced
            && !self.snow
            && self.ball.is_none()
            && (!self.working || self.state == Rub)
        {
            return;
        }
        self.rub.goal = None;
        match self.state {
            Rub => {
                if lost {
                    self.rub.alert_until = self.now + 1800;
                }
                // Retrace to the closer standing endpoint at four times the normal pace.
                let ms = self.clock.elapsed;
                let end = self.clock.duration as f64;
                let to = if ms < end / 2. { 0. } else { end };
                self.stage = Stage::Exit;
                self.clock.reset(((to - ms).abs() / 4.).ceil() as Ms);
                self.rub.return_from = ms;
            }
            Turn | Stand => self.stopping = true,
            Start | Walk | Stop => {
                self.stopping = true;
                self.enter(Stand);
            }
            _ => {}
        }
    }

    pub(super) fn rub_return(&self) -> f64 {
        let from = self.rub.return_from;
        let end = self.timing.clip(Rub).duration[0] as f64;
        if from < end / 2. {
            (from - 4. * self.clock.elapsed).max(0.)
        } else {
            (from + 4. * self.clock.elapsed).min(end)
        }
    }

    pub(super) fn leave_rub(&mut self, next: State) {
        if self.state == Rub {
            self.rub.ready = self.now + self.rng.draw([300_000, 600_000]);
            self.rub.look = next == Stand && self.stage == Stage::Clip && !self.blocked();
            self.rub.goal = None;
        }
        self.rub.last = None;
        if !matches!(next, Stand | Start | Walk | Stop | Turn | Rub) {
            self.rub.goal = None;
        }
        self.rub.look &=
            matches!(next, Stand | StandToSit | Sit | SitFront) && self.state != SitFront;
    }
}
