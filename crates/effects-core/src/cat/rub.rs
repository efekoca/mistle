//! A stroll that ends with a single cheek rub against a snowman.
use super::*;
use walk::SLACK;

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

    pub(super) fn spot(self, from: f64) -> f64 {
        self.x - (self.x - from).signum() * self.distance()
    }
}

#[derive(Default)]
pub(super) struct Visit {
    near: Option<Snowman>,
    pub(super) goal: Option<Snowman>,
    ready: Ms,
    return_from: f64,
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

    pub(super) fn approach_snowman(&mut self) {
        let left = (self.rub.goal.unwrap().spot(self.x) - self.x) * self.facing.sign();
        if left <= SLACK {
            self.enter(Rub);
        } else {
            self.start_walk(left);
        }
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
        if !matches!(next, Stand | Start | Walk | Stop | Turn | Rub) {
            self.rub.goal = None;
        }
        self.rub.look &=
            matches!(next, Stand | StandToSit | Sit | SitFront) && self.state != SitFront;
    }
}
