//! A nap in the Cozy Box: to its left side, a look at it, a leap over the rim, and in the end
//! another one out to the right.
use super::*;
use crate::objects::LEAP;
mod crossing;
use crossing::Trip;
pub(crate) use crossing::box_room;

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

/// In the Cozy Box, or on the way over its rim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxed {
    /// Points over the ground of the box.
    pub rise: f64,
    /// She is in the air on her way down from the Dock.
    pub descends: bool,
    /// The front of the box is before her.
    pub behind: bool,
    /// From 0 on the lane to 1 in the box.
    pub within: f64,
}

/// A leap within its clip, in milliseconds.
pub(super) struct Flight {
    pub(super) air: [f64; 2],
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
/// Out on the run from the plow, which it is the first bound of.
pub(super) const BURST: Flight = Flight {
    air: [185., 535.],
    crosses: 285.,
};

impl Flight {
    pub(super) fn flown(&self, ms: f64) -> f64 {
        let [off, on] = self.air;
        ((ms - off) / (on - off)).clamp(0., 1.)
    }

    /// How far she is above the straight way across.
    fn arc(&self, flown: f64) -> f64 {
        let seconds = (self.air[1] - self.air[0]) / 1000.;
        0.5 * PULL * seconds.powi(2) * flown * (1. - flown)
    }
}

/// A leap into the box from above.
#[derive(Clone, Copy)]
struct Descent {
    /// Points over the ground of the box where she leaps off.
    from: f64,
    arc: f64,
}

#[derive(Default)]
pub(super) struct Nap {
    offer: Option<Trip>,
    pub(super) trip: Option<Trip>,
    pub(super) after_landing: Option<Event>,
    /// The middle of the box.
    pub(super) x: Option<f64>,
    /// It is neither held nor on its way.
    pub(super) rests: bool,
    pub(super) inside: bool,
    /// She is on her way to sleep in it.
    pub(super) sleepy: bool,
    /// When a nap that a busy user makes last is over the next time.
    ends: Ms,
    /// Let go of now, she comes down in it.
    over: bool,
    pub(super) leap: f64,
    descent: Option<Descent>,
}

impl CatSchedule {
    /// The middle of the Cozy Box: while it stands on her lane, or wherever it goes with her in it.
    /// It `rests` unless it is held or on its way.
    pub fn set_box(&mut self, x: Option<f64>, rests: bool) {
        (self.nap.x, self.nap.rests) = (x, rests);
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

    /// On the way to sleep in the box, or in the air over an end of the Dock.
    pub fn heads_for_box(&self) -> bool {
        self.nap.sleepy && !self.nap.inside || self.vault_airborne()
    }

    /// The leap over the rim that she is in, and whether it takes her into the box.
    fn flight(&self) -> Option<(Flight, bool)> {
        match self.state {
            _ if !self.nap.inside => None,
            Hop => Some((IN, true)),
            HopOut => Some((OUT, false)),
            Dash => Some((BURST, false)),
            _ => None,
        }
    }

    /// Only a part of her is in the box, or none yet.
    pub fn over_rim(&self) -> bool {
        self.boxed().is_some_and(|boxed| boxed.within < 1.)
    }

    /// Her paws are still on the ground before a leap into the box.
    pub(super) fn winds_up(&self) -> bool {
        self.state == Hop && IN.flown(self.local_ms()) == 0.
    }

    /// She thinks better of the leap into the box, if it isn't too late.
    pub(super) fn stay_out(&mut self) {
        if self.winds_up() {
            self.nap.inside = false;
            self.nap.sleepy = false;
            self.enter(Stand);
        }
    }

    /// She would leap into a box that she doesn't get out of again.
    pub(super) fn closes_in(&self) -> bool {
        self.winds_up() && self.nap.descent.is_none() && self.landing().is_none()
    }

    /// The box is taken away under her paws or before her eyes, or the ground that she would come
    /// down on, and she isn't in the air yet.
    pub(super) fn misses_leap(&self) -> bool {
        let waits = match self.flight() {
            Some((flight, _)) => flight.flown(self.local_ms()) == 0.,
            None => matches!(self.state, Alarm | Spin),
        };
        let lands = self.state != HopOut || self.landing().is_some();
        self.nap.inside && waits && !(self.nap.rests && lands)
    }

    pub(super) fn boxed(&self) -> Option<Boxed> {
        if !self.nap.inside {
            return None;
        }
        let Some((flight, into)) = self.flight() else {
            return Some(Boxed {
                rise: SEAT[1],
                descends: false,
                behind: true,
                within: 1.,
            });
        };
        let ms = self.local_ms();
        let flown = flight.flown(ms);
        let within = if into { flown } else { 1. - flown };
        let descent = self.nap.descent.filter(|_| into);
        let over = descent.map_or(flight.arc(flown), |down| {
            (1. - flown) * (down.from + down.arc * flown)
        });
        Some(Boxed {
            rise: SEAT[1] * within + over,
            descends: descent.is_some() && flown > 0. && flown < 1.,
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
        self.nap.descent = self.nap.trip.map(|trip| trip.descent());
        if self.nap.trip.is_some() {
            self.clock.reset(self.flight_ms());
        }
    }

    /// As far as there is room. An app that opens can still move the end of the Dock before she
    /// takes off.
    pub(super) fn aim_out_of_box(&mut self) {
        if self.state == HopOut
            && OUT.flown(self.local_ms()) == 0.
            && let Some(out) = self.landing()
        {
            self.nap.leap = out - SEAT[0];
        }
    }

    /// Where she comes down if she was held over the box.
    pub(super) fn drop_into_box(&mut self) -> Option<f64> {
        self.nap.inside = false;
        let over = std::mem::take(&mut self.nap.over);
        let x = self.nap.x.filter(|_| over)?;
        self.nap.inside = true;
        Some(x + SEAT[0])
    }

    /// Whether she can leap out of the box that she is in.
    pub(super) fn can_leave_box(&self) -> bool {
        self.nap.inside && self.way_out().is_some()
    }

    fn way_out(&self) -> Option<f64> {
        self.landing().filter(|_| self.nap.rests && !self.reduced)
    }

    /// How far from the middle of the box she lands on the way out, if there is room.
    fn landing(&self) -> Option<f64> {
        let last = (self.span[1] - self.timing.edge_margin).min(self.limits[1] - NOSE);
        let out = LEAP[1].min(last - self.nap.x?);
        (out >= CLEAR).then_some(out)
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

    /// The same, if she can also get out of the box again.
    fn steps(&self) -> Option<f64> {
        self.to_spot().filter(|_| self.way_out().is_some())
    }

    /// Whether the box that she can set out for from here is close by.
    fn box_in_reach(&self) -> Option<bool> {
        if self.nap.inside || self.passed() || self.reduced {
            return None;
        }
        let (right, close) = match (self.steps(), self.nap.offer) {
            (Some(way), _) => (way >= -SLACK, true),
            (None, offer) => (offer?.start(self.x).1, offer?.close),
        };
        let faces_it = right == (self.facing == Facing::Right);
        (faces_it || self.can_turn()).then_some(close)
    }

    /// Close to the box she lies down nowhere else.
    pub(super) fn has_box(&self) -> bool {
        self.box_in_reach() == Some(true)
    }

    /// From further off she goes there for about every third nap, and only gets up from a rest.
    pub(super) fn prefers_box(&mut self) -> bool {
        let goes = match self.box_in_reach() {
            Some(true) => true,
            Some(false) => self.state != Sit && self.rng.draw([0, 2]) == 0,
            None => false,
        };
        if goes {
            let near = self.steps().is_some();
            self.nap.trip = self.nap.offer.take().filter(|_| !near);
            self.nap.sleepy = true;
        }
        goes
    }

    /// Until the nap of a cat beside a busy user is over. Only the box can get her up then.
    pub(super) fn nap_left(&self) -> Ms {
        if self.nap.inside || self.nap.x.is_none() && self.nap.offer.is_none() {
            return Ms::MAX;
        }
        let first = self.clock.until(self.clock.duration);
        first.max(self.nap.ends.saturating_sub(self.now))
    }

    /// Beside a busy user one nap follows another, and she gets up only for one in the box.
    pub(super) fn nap_again(&mut self) {
        if self.prefers_box() {
            self.enter(WakeUp);
        } else {
            self.nap.ends = self.now + self.rest_duration(self.timing.sleep_to_wake);
        }
    }

    /// On to the box from a standstill.
    pub(super) fn approach_box(&mut self) {
        if let Some(trip) = self.nap.trip {
            return self.approach_edge(trip);
        }
        let way = self.steps();
        let there = way.is_some_and(|way| way.abs() <= SLACK);
        self.enter(match way {
            None => StandToSit,
            Some(way) if (there || way > 0.) != (self.facing == Facing::Right) => Turn,
            _ if there => Peer,
            _ => Start,
        });
    }

    /// Whether she has to stop to come to a stand at that spot, or because the box is gone.
    pub(super) fn nears_box(&self) -> bool {
        let near = 1.5 * self.timing.cycle_distance + self.timing.ramp_distance;
        let ahead = |x: f64| (x - LEAP[0] - self.x) * self.facing.sign();
        self.nap.sleepy && self.nap.x.is_none_or(|x| ahead(x) < near)
    }

    /// The box moved or went away while she looked at it, or she wouldn't get out of it anymore.
    pub(super) fn lost_box(&self) -> bool {
        self.steps().is_none_or(|way| way.abs() > SLACK)
    }
}

#[cfg(test)]
mod tests;
