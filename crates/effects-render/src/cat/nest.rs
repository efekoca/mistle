//! The cat in the Cozy Box: how she is let down into it, and how she goes along with it.
use super::*;
use effects_core::{cat::SEAT, objects::Desk};

/// Like SLOTS, but she sinks into the snow with the box. Matches piles_near_cat.
const BOXED: u32 = SLOTS as u32 + 2;
/// Points from the middle of the box to either side within which she can be let down into it, and
/// how high over its foot the paws have to be to get there.
const OPENING: f64 = 40.;
const RIM: f64 = 28.;

/// Where the desk shows the box.
#[derive(Clone, Copy)]
pub(super) struct Nest {
    base: [f64; 2],
    /// It is neither held nor on its way.
    pub(super) rests: bool,
    /// How far the hand has taken it since she was in the middle of her leap over its rim. `base`
    /// stays behind then.
    taken: [f64; 2],
}

impl Nest {
    fn new(desk: &Desk, size: f64) -> Option<Self> {
        desk.cozy_box_base().map(|base| Self {
            base: base.map(|v| v / size),
            rests: desk.resting_cozy_box().is_some(),
            taken: [0.; 2],
        })
    }

    /// Both ends of a leap keep to their places, on the lane and in the box. The further she is
    /// `within`, the more she goes along with it.
    pub(super) fn drift(&self, within: f64) -> [f64; 2] {
        self.taken.map(|d| within * d)
    }

    fn foot(&self, within: f64) -> [f64; 2] {
        let drift = self.drift(within);
        [0, 1].map(|i| self.base[i] + drift[i])
    }

    pub(super) fn x(&self) -> f64 {
        self.base[0]
    }

    pub(super) fn y(&self, rise: f64) -> f64 {
        self.base[1] - rise
    }

    /// The ground under her in the box.
    pub(super) fn seat(&self) -> f64 {
        self.y(SEAT[1])
    }
}

impl Cat {
    /// Whether the front of the Cozy Box is drawn before her.
    pub fn behind_box(&self) -> bool {
        self.behind_box
    }

    pub(super) fn see_box(&mut self, desk: &Desk, between_frames: bool) {
        let nest = Nest::new(desk, self.size());
        let was = std::mem::replace(&mut self.nest, nest);
        if let (Some(was), Some(now)) = (was, &mut self.nest) {
            // A whole drag can fit between frames. Keep the lane end of the leap where it was.
            let moved = between_frames && now.base != was.base;
            now.rests &= !moved;
            if self.schedule.over_rim()
                && (moved || desk.dragging_cozy_box() || was.taken != [0.; 2])
            {
                now.taken = [0, 1].map(|i| now.base[i] - was.base[i]);
                now.base = was.base;
            }
        }
    }

    /// The box as the schedule may use it: on her lane, or anywhere once she is in it.
    pub(super) fn nest(&self, floor: f64) -> Option<Nest> {
        let lane = self.dock_y.unwrap_or(floor);
        let held = matches!(self.state, State::Carried | State::Dangle);
        self.nest.filter(|nest| {
            let there = nest.rests && self.perch.is_none() && (nest.base[1] - lane).abs() < 0.5;
            self.schedule.in_box() || self.over_box || held || there
        })
    }

    /// The ground in the box if she is in it or over it.
    pub(super) fn seat_in_box(&self) -> Option<f64> {
        let there = self.over_box || self.schedule.in_box();
        self.nest.filter(|_| there).map(|nest| nest.seat())
    }

    /// Keeps track of whether she is held over the box. She gets there from above only, so that she
    /// never changes sides with the front of it while they overlap.
    pub(super) fn hold_over_box(&mut self, [x, y]: [f64; 2]) {
        let paws = self.drawing.carried_paws.iter().flatten();
        let lowest = paws.fold(0., |low: f32, paw| low.max(paw[1]));
        self.over_box = self.nest.is_some_and(|nest| {
            let above = y + f64::from(lowest) <= nest.y(RIM);
            (x - nest.base[0]).abs() <= OPENING && (above || self.behind_box)
        });
    }

    /// The box has moved on since she was drawn.
    pub(super) fn ride_along(&mut self, desk: &Desk) {
        let was = self.nest;
        self.see_box(desk, false);
        let Some((was, now)) = was.zip(self.nest).filter(|_| self.schedule.in_box()) else {
            return;
        };
        self.schedule.set_box(Some(now.base[0]), now.rests);
        let [was, now] = [was, now].map(|nest| nest.foot(self.within_box));
        for i in 0..2 {
            let by = (now[i] - was[i]) as f32;
            self.drawing.uniforms.anchor[i] += by;
            if let Some(land) = &mut self.landing {
                land.from[i] += by;
            }
        }
    }
}

impl Uniforms {
    /// The snow of her lane lets go of her as she leaps into the box, and takes her again.
    pub(super) fn boxed(&mut self, within: f64, landing: bool) {
        if within >= 1. {
            self.slot = BOXED;
            if !landing {
                self.from_slot = BOXED;
            }
        } else if within > 0. {
            self.from_slot = BOXED;
            self.land_t = 1. - within as f32;
        }
    }
}
