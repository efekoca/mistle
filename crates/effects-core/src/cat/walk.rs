//! Plant the paws at a chosen spot, for a cheek rub or a leap.
use super::*;

/// Half the distance between successive walking captures, plus rounding.
pub(super) const SLACK: f64 = 0.201;

impl CatSchedule {
    pub(super) fn walk_goal(&self) -> Option<f64> {
        self.rub
            .goal
            .map(|man| man.spot(self.x))
            .or_else(|| self.nap.trip.map(|trip| trip.spot()))
    }

    pub(super) fn start_walk(&mut self, left: f64) {
        self.enter(Start);
        if left < self.timing.ramp_distance {
            self.brake(left);
        }
    }

    /// Keep whole cycles and the captured stop where they fit. Otherwise slow the last
    /// part of the stride and plant the paws from that phase, without scaling the stride.
    pub(super) fn step_to(&mut self, spot: f64) {
        if self.last_step.is_some() {
            self.enter(Stand);
            return;
        }
        if self.state == Start {
            self.enter(Walk);
        } else {
            self.move_by(self.walk_offset());
            self.clock.elapsed = 0.;
        }
        let left = (spot - self.x) * self.facing.sign();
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
        self.last_step = Some(ms);
        self.clock.reset((ms + ms.min(140.)).ceil() as Ms);
    }

    pub(super) fn last_step_ms(&self) -> Option<f64> {
        let end = self.last_step?;
        let slow = end.min(140.);
        let left = self.clock.duration as f64 - self.clock.elapsed;
        Some(if left > 2. * slow {
            self.clock.elapsed
        } else {
            end - left.powi(2) / (4. * slow)
        })
    }
}
