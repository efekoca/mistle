//! The same walk as a stroll, but away from a burst of snow and back to face it.
use super::*;

const DELAY: Ms = 90;
const COOLDOWN: Ms = 20_000;
const MIN_HOP: f64 = 30.;
const MAX_HOP: f64 = 62.;

#[derive(Default)]
pub(super) struct Retreat {
    pub(super) toward: Option<Facing>,
    ready: Ms,
    needed: f64,
    back: f64,
}

impl CatSchedule {
    pub fn retreating(&self) -> bool {
        self.retreat.toward.is_some()
    }

    pub fn can_startle(&self, x: f64, dock: bool) -> bool {
        let (at, ground) = match self.vault_landing() {
            Some(on) => (on, !self.dock),
            None => (self.x, self.dock),
        };
        let ahead = (x - at) * self.facing.sign();
        (self.state == Sit && self.stage == Stage::Hold
            || self.state == Rub
            || matches!(self.state, Peer | Vault) && self.nap.trip.is_some()
            || self.rub.look
            || matches!(self.state, Stand | StandToSit) && self.now < self.rub.alert_until)
            && !self.nap.inside
            && ground == dock
            && ahead > 0.
            && ahead <= 90.
            && !self.passed()
            && self.guest.is_none()
            && self.ball.is_none()
            && !self.struck
            && self.arrival.is_none()
            && !self.beats.finishing_sit_action()
            && !self.retreating()
    }

    pub(super) fn burst(&mut self, x: f64, dock: bool, radius: f64, ago: Ms) {
        if !self.can_startle(x, dock) {
            return;
        }
        if self.state != Sit || self.rub.look || self.now < self.rub.alert_until {
            self.enter(Startled);
            self.flinch_in_place = true;
            return;
        }
        let ahead = (x - self.x).abs();
        self.retreat.toward = Some(self.facing);
        // The last dust trails off beyond the pile. Keep the planted paws off its slope.
        self.retreat.needed = (0.9 * radius + 12. - ahead).max(MIN_HOP);
        let delay = DELAY.saturating_sub(ago);
        self.clock.duration = self.clock.elapsed as Ms + delay;
        self.beats.lower_gaze(delay);
        self.beats.cancel_snow_watch_pending();
    }

    pub(super) fn interrupt_retreat(&mut self) {
        if self.retreat.toward.take().is_some() {
            if self.state == Sit {
                self.hold();
            }
            self.walk_until = 0;
        }
    }

    fn room_behind(&self) -> f64 {
        let margin = self.timing.edge_margin.max(self.turn_margin);
        let [left, right] = self.span;
        let [a, b] = self.limits;
        match self.retreat.toward.unwrap() {
            Facing::Right => self.x - (left + margin).max(a + NOSE),
            Facing::Left => (right - margin).min(b - NOSE) - self.x,
        }
    }

    pub(super) fn recoil(&mut self) {
        let back = self.room_behind().min(MAX_HOP);
        if self.reduced || self.now < self.retreat.ready || back < self.retreat.needed {
            self.retreat.toward = None;
            self.enter(Startled);
            self.flinch_in_place = true;
            self.rear = false;
            return;
        }
        self.retreat.back = back;
        self.retreat.ready = self.now + COOLDOWN;
        self.enter(Shy);
    }

    pub(super) fn hop_distance(&self) -> f64 {
        -self.retreat.back * ((self.clock.elapsed - 130.) / 290.).clamp(0., 1.)
    }

    pub(super) fn check_retreat(&mut self) {
        let room = self.room_behind();
        if self.state == Shy && room < self.retreat.back {
            // Never change the part of the arc already travelled.
            self.move_by(self.walk_offset());
            self.retreat.back = 0.;
            self.interrupt_retreat();
        } else if matches!(self.state, Start | Walk | Stop)
            && room < self.timing.gait_distance(self.state, 1.)
        {
            self.enter(Stand);
        }
    }

    pub(super) fn turn_away(&mut self) {
        let away = self.retreat.toward != Some(self.facing);
        let steps = self.room_behind() >= self.timing.stroll_distance();
        if self.stand_from == Turn && away && steps {
            self.walk_until = self.now + START[0] + 2 * WALK[0];
            self.enter(Start);
        } else if self.can_turn() && (away || self.stand_from == Shy && steps) {
            self.enter(Turn);
        } else {
            self.enter(StandToSit);
        }
    }
}
