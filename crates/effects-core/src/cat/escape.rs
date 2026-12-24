//! Away from the snowplow: a coil, a run in whole bounds, a leap at an upright edge and a climb.
//! Once it has gone, a slide back down and a jump off.
use super::*;

/// A way off the ground, as the renderer found it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refuge {
    /// Where on the lane the leap starts.
    pub leap: f64,
    /// Strokes up the edge after the forepaws have caught hold of it.
    pub strokes: u8,
}

impl Refuge {
    fn climb_ms(self) -> Ms {
        STROKE_MS * Ms::from(self.strokes)
    }

    fn slide_ms(self) -> Ms {
        320 + 160 * Ms::from(self.strokes)
    }
}

pub const STROKE_MS: Ms = 260;
pub const BOUND_MS: Ms = 300;
/// The slide's `local_ms` runs up to this from any height.
pub const SLIDE_MS: Ms = 800;
/// The jump off an edge is in the air between these milliseconds, or longer if it goes far.
pub const JUMP_MS: Range = [150, 420];
/// Points covered by the first bound out of the coil, and by each one after it.
const BOLT: f64 = 86.;
const BOUND: f64 = 90.;

#[derive(Clone, Copy, Default)]
pub(super) struct Run {
    refuge: Option<Refuge>,
    bounds: u32,
    stretch: f64,
    /// See `airtime`.
    airtime: f64,
}

/// Whole bounds that end exactly at the leap, and how much longer than usual each one is.
fn bounds(distance: f64) -> (u32, f64) {
    let bounds = ((distance - BOLT) / BOUND).round().max(0.);
    (bounds as u32, distance / (BOLT + BOUND * bounds))
}

/// How far the bounds towards a leap this far away are from the cat's natural stride.
/// `None` when it has no room to get up speed.
pub fn strain(distance: f64) -> Option<f64> {
    let (_, stretch) = bounds(distance);
    (0.72..=1.3)
        .contains(&stretch)
        .then_some((stretch - 1.).abs())
}

impl CatSchedule {
    pub(super) fn fleeing(&self) -> bool {
        matches!(self.state, Alarm | Spin | Dash | Leap | Climb | Alight)
    }

    /// The share of `gather` it takes to get up on all four paws from here.
    pub(super) fn rouse(&self) -> f64 {
        match self.state {
            Stand => 0.,
            Sit if self.beats.current().is_none() => 0.,
            Sleep | LieDown | WakeUp | Hug => 1.6,
            SitFront | Turn | Loaf | Crouch | Stretch => 0.8,
            _ => 0.45,
        }
    }

    /// Milliseconds until the cat runs, and from there until it is up the edge.
    pub fn escape_ms(&self, refuge: Refuge) -> Option<[Ms; 2]> {
        let x = self.x + self.walk_offset();
        let [a, b] = self.span;
        if self.reduced
            || self.plow_reacted
            || x < a
            || !(a..=b).contains(&refuge.leap)
            || !GROUNDED.contains(&self.state)
        {
            return None;
        }
        let ms = |state| self.timing.clip(state).duration[0];
        let way = refuge.leap - x;
        let mut alarm = ms(Alarm) + (self.timing.gather[0] as f64 * self.rouse()) as Ms;
        if way * self.facing.sign() < 0. {
            alarm += ms(Spin);
        }
        let run = ms(Dash) + BOUND_MS * Ms::from(bounds(way.abs()).0) + ms(Leap);
        Some([alarm, run + refuge.climb_ms()])
    }

    pub(super) fn flee(&mut self, refuge: Refuge) {
        self.enter(Alarm);
        self.plow_reacted = true;
        self.plow_watch = false;
        (self.struck, self.rear, self.snow) = (false, false, false);
        self.ball = None;
        self.chase = None;
        self.run.refuge = Some(refuge);
    }

    fn way(&self) -> f64 {
        self.run
            .refuge
            .map_or(0., |refuge| (refuge.leap - self.x) * self.facing.sign())
    }

    pub(super) fn run_off(&mut self) {
        if self.state == Alarm && self.way() < 0. {
            self.enter(Spin);
        } else {
            (self.run.bounds, self.run.stretch) = bounds(self.way().max(0.));
            self.enter(Dash);
        }
    }

    pub(super) fn bound(&mut self) {
        if self.run.bounds == 0 {
            self.enter(Leap);
        } else {
            self.move_by(self.walk_offset());
            self.run.bounds -= 1;
            self.stage = Stage::Hold;
            self.clock.reset(BOUND_MS);
        }
    }

    /// The first bound pushes off from a standstill and ends at the speed of the ones after it.
    pub(super) fn bound_offset(&self, phase: f64) -> f64 {
        let distance = if self.stage == Stage::Clip {
            BOLT * bolt_phase(phase)
        } else {
            BOUND * phase
        };
        distance * self.run.stretch
    }

    pub(super) fn climb_ms(&self) -> Ms {
        self.run.refuge.map_or(0, Refuge::climb_ms)
    }

    /// Down again, now that the way is clear: slide to the first hold at `edge` and jump off to `x`.
    /// Call it on the way as well while the edge moves.
    pub fn climb_down(&mut self, edge: f64, x: f64, surface: Surface) {
        if self.state != Climb || self.stage == Stage::Clip {
            return;
        }
        if self.stage == Stage::Hold {
            self.stage = Stage::Exit;
            self.clock
                .reset(self.run.refuge.map_or(SLIDE_MS, Refuge::slide_ms));
        }
        self.place(x, surface);
        self.run.airtime = airtime(self.x - edge);
    }

    /// When the jump off the edge gets to this point of its clip.
    pub(super) fn jump_ms(&self, ms: Ms) -> Ms {
        let [push, land] = JUMP_MS;
        let air = ms.clamp(push, land) - push;
        ms + (air as f64 * (self.run.airtime - 1.)) as Ms
    }

    /// The point of the clip it has got to, on the same side of the turn as the way it faces.
    pub(super) fn jump_phase(&self) -> f64 {
        let elapsed = self.clock.elapsed;
        let [push, land] = JUMP_MS.map(|ms| ms as f64);
        let air = (elapsed - push).clamp(0., (land - push) * self.run.airtime);
        let phase = elapsed - air * (1. - 1. / self.run.airtime);
        let turn = self.timing.clip(Alight).markers[0].0[0] as f64;
        if self.marker == 0 {
            phase.min(turn * (1. - f64::EPSILON))
        } else {
            phase.max(turn)
        }
    }
}

/// How much longer than `JUMP_MS` a jump over this distance takes.
pub fn airtime(distance: f64) -> f64 {
    (distance.abs() / 52.).clamp(1., 3.).powf(0.4)
}

/// The share of the first bound covered by this share of its time.
pub fn bolt_phase(t: f64) -> f64 {
    t.powf(1.6)
}
