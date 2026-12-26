//! A nap in the Cozy Box: to its left side, a look at it, a leap over the rim, and in the end
//! another one out to the right.
use super::*;
use crate::objects::LEAP;

/// Where she sits in the box, from its middle on the ground.
pub const SEAT: [f64; 2] = [5.5, 16.9];
/// The box is worth a walk from this far.
const NEAR: f64 = 600.;
/// How far from the usual spot she may leap from. Whole steps end no closer to it.
const SLACK: f64 = 18.;
/// The least distance from the middle of the box at which she lands clear of it.
const CLEAR: f64 = 70.;
/// Points per second squared.
const PULL: f64 = 1130.;
/// In a hurry she lowers herself twice as fast and leaves out the wiggle after that.
const LOWERED: Ms = 1250;
const WIGGLED: Ms = 2000;
const SAVED: Ms = WIGGLED - LOWERED / 2;

/// In the Cozy Box, or on the way over its rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxed {
    /// Points over the ground of the box.
    pub rise: f64,
    /// The front of the box is before her.
    pub behind: bool,
    /// From 0 on the lane to 1 in the box.
    pub within: f64,
}

/// A leap within its clip, in milliseconds.
struct Flight {
    air: [f64; 2],
    /// When she crosses the front of the box. All of her is over it then.
    crosses: f64,
}

const IN: Flight = Flight {
    air: [1060., 1510.],
    crosses: 1260.,
};
const OUT: Flight = Flight {
    air: [2290., 2710.],
    crosses: 2460.,
};

impl Flight {
    fn flown(&self, ms: f64) -> f64 {
        let [off, on] = self.air;
        ((ms - off) / (on - off)).clamp(0., 1.)
    }

    /// How far she is above the straight way across.
    fn arc(&self, flown: f64) -> f64 {
        let seconds = (self.air[1] - self.air[0]) / 1000.;
        0.5 * PULL * seconds.powi(2) * flown * (1. - flown)
    }
}

#[derive(Default)]
pub(super) struct Nap {
    /// The middle of the box.
    x: Option<f64>,
    pub(super) inside: bool,
    /// She is on her way to sleep in it.
    pub(super) sleepy: bool,
    /// She wants out at once.
    pub(super) hurry: bool,
    /// Let go of now, she comes down in it.
    over: bool,
    leap: f64,
}

impl CatSchedule {
    /// The middle of the Cozy Box: while it stands on her lane, or wherever it goes with her in it.
    pub fn set_box(&mut self, x: Option<f64>) {
        self.nap.x = x;
        if let Some(x) = x.filter(|_| self.nap.inside) {
            let left = if self.state == Hop { self.nap.leap } else { 0. };
            self.x = x + SEAT[0] - left;
        }
    }

    /// Whether the user holds her over the box.
    pub fn hold_over_box(&mut self, over: bool) {
        self.nap.over = over;
    }

    /// In the box, on the way into it or out again.
    pub fn in_box(&self) -> bool {
        self.nap.inside
    }

    pub(super) fn boxed(&self) -> Option<Boxed> {
        let (flight, into) = match self.state {
            _ if !self.nap.inside => return None,
            Hop => (IN, true),
            HopOut => (OUT, false),
            _ => {
                return Some(Boxed {
                    rise: SEAT[1],
                    behind: true,
                    within: 1.,
                });
            }
        };
        let ms = self.local_ms();
        let flown = flight.flown(ms);
        let within = if into { flown } else { 1. - flown };
        Some(Boxed {
            rise: SEAT[1] * within + flight.arc(flown),
            behind: (ms >= flight.crosses) == into,
            within,
        })
    }

    pub(super) fn leap_distance(&self) -> f64 {
        let flight = if self.state == Hop { IN } else { OUT };
        self.nap.leap * flight.flown(self.local_ms())
    }

    pub(super) fn leap_into_box(&mut self) {
        self.nap.leap = self.nap.x.map_or(0., |x| x + SEAT[0] - self.x);
        self.nap.inside = true;
    }

    pub(super) fn leap_out_of_box(&mut self) {
        self.nap.leap = self.way_out().unwrap_or(LEAP[1]) - SEAT[0];
        self.clock.duration = self.hurried_ms(self.clock.duration);
    }

    /// The point of the usual clip that a hurried leap out has got to.
    pub(super) fn hurried(&self, elapsed: f64) -> f64 {
        if !self.nap.hurry {
            elapsed
        } else if 2. * elapsed < LOWERED as f64 {
            2. * elapsed
        } else {
            elapsed + SAVED as f64
        }
    }

    /// When it gets to `ms` of the usual clip, once she is over the wiggle.
    pub(super) fn hurried_ms(&self, ms: Ms) -> Ms {
        if self.nap.hurry { ms - SAVED } else { ms }
    }

    pub(super) fn leave_box(&mut self) {
        self.nap.inside = false;
        self.nap.hurry = false;
    }

    /// Where she comes down if she was held over the box.
    pub(super) fn drop_into_box(&mut self) -> Option<f64> {
        self.leave_box();
        let over = std::mem::take(&mut self.nap.over);
        let x = self.nap.x.filter(|_| over)?;
        self.nap.inside = true;
        Some(x + SEAT[0])
    }

    /// Whether she can leap out of the box that she is in.
    pub(super) fn can_leave_box(&self) -> bool {
        self.nap.inside && self.way_out().is_some()
    }

    /// How far from the middle of the box she lands on the way out, if there is room.
    fn way_out(&self) -> Option<f64> {
        let last = (self.span[1] - self.timing.edge_margin).min(self.limits[1] - NOSE);
        let out = LEAP[1].min(last - self.nap.x?);
        (out >= CLEAR && !self.reduced).then_some(out)
    }

    /// Points to the spot she leaps in from, if she can get there.
    fn to_spot(&self) -> Option<f64> {
        let spot = self.nap.x? - LEAP[0];
        let way = spot - self.x;
        if way.abs() <= SLACK {
            return Some(way);
        }
        let [left, right] = self.limits;
        let clear = if way < 0. {
            left <= spot - SLACK - NOSE
        } else {
            spot + SLACK + NOSE <= right
        };
        let near = (self.timing.cycle_distance..NEAR).contains(&way.abs());
        (clear && near && fits(self.span, spot, SLACK + self.timing.edge_margin)).then_some(way)
    }

    /// About every third nap is in the box, if she can get in and out again.
    pub(super) fn prefers_box(&mut self) -> bool {
        !self.nap.inside
            && !self.blocked()
            && !self.snow
            && self.can_turn()
            && self.to_spot().is_some()
            && self.way_out().is_some()
            && self.rng.draw([0, 2]) == 0
    }

    /// On to the box from a standstill.
    pub(super) fn approach_box(&mut self) {
        let way = self.to_spot().filter(|_| self.way_out().is_some());
        let there = way.is_some_and(|way| way.abs() <= SLACK);
        self.enter(match way {
            None => StandToSit,
            Some(way) if (there || way > 0.) != (self.facing == Facing::Right) => Turn,
            _ if there => Peer,
            _ => Start,
        });
    }

    /// Whether she has to stop to come to a stand at that spot.
    pub(super) fn nears_box(&self) -> bool {
        let Some(x) = self.nap.x.filter(|_| self.nap.sleepy) else {
            return false;
        };
        let ahead = (x - LEAP[0] - self.x) * self.facing.sign();
        ahead < 1.5 * self.timing.cycle_distance + self.timing.ramp_distance
    }

    /// The box moved or went away while she looked at it.
    pub(super) fn lost_box(&self) -> bool {
        self.to_spot().is_none_or(|way| way.abs() > SLACK)
    }

    /// Where a run from the plow starts, and the seconds until then: where she is, or beside the
    /// box that she is in.
    pub fn runs_from(&self, x: f64) -> Option<(f64, f64)> {
        if self.nap.inside {
            self.hurry_out().map(|(x, ms)| (x, ms as f64 / 1000.))
        } else {
            Some((x, 0.))
        }
    }

    /// Where she stands once she is out of the box in a hurry, and when.
    pub(super) fn hurry_out(&self) -> Option<(f64, Ms)> {
        if self.nap.hurry || !timing::GROUNDED.contains(&self.state) {
            return None;
        }
        let x = self.nap.x? + self.way_out()?;
        let ms = |state| self.timing.clip(state).duration[0];
        let mut wait = ms(HopOut) - SAVED;
        if !self.sits_still() {
            wait += ms(Startled);
        }
        if self.facing == Facing::Left {
            wait += 2 * SEATED_TURN_SWAP[0];
        }
        Some((x, wait))
    }

    fn sits_still(&self) -> bool {
        (self.state, self.stage) == (Sit, Stage::Hold) && self.beats.current().is_none()
    }

    /// The plow is coming, and she can still get out and away.
    pub(super) fn rush_out(&mut self) {
        if self.hurry_out().is_none() {
            return;
        }
        if !self.sits_still() {
            self.enter(Startled);
            self.flinch_in_place = true;
        }
        (self.struck, self.rear, self.snow) = (false, false, false);
        self.nap.hurry = true;
    }
}

#[cfg(test)]
mod tests;
