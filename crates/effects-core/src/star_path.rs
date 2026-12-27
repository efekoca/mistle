//! Dock-end choreography, timed by the physical crossing rather than wall time.

use crate::Rect;
use crate::objects::{shelf, support_moved};

/// Keep enough space for both ends and the crown of the fir.
pub(crate) fn fits(width: f64, ground: f64) -> bool {
    width >= 200. && ground >= 114.
}

pub(crate) const GROW: f64 = 0.72;
const GATE: f64 = 0.82;
const HOLD: f64 = 0.38;

/// A stage only exists while at least one end is visible. Coordinates
/// follow the current Dock, including changes to its height and length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub clip: [f32; 2],
    pub ground: f32,
    original_ground: f32,
    pub gates: [f32; 2],
    pub firs: [f32; 2],
    /// Seconds since the star left the far gate, and its flight duration.
    pub flight: Option<[f32; 2]>,
    /// Time since contact at each end, for flex and snow falling from branches.
    pub pressure: [f32; 2],
}

fn ramp(seconds: f64, duration: f64) -> f32 {
    (seconds / duration).clamp(0., 1.) as f32
}

pub(crate) fn flight_duration(width: f64) -> f64 {
    // Avoid a whip across wide displays without making a long visit wait twice.
    (1.48 * (width / 288.).sqrt()).clamp(1.4, 3.4)
}

pub(crate) fn farewell(width: f64) -> f64 {
    flight_duration(width) + 0.16
}

impl Stage {
    /// Bounding boxes of the visible entrance/exit firs and gates on this lane.
    pub fn bounds(&self) -> [Option<Rect>; 2] {
        let width = 34.0;
        let height = 114.0;
        let y = f64::from(self.ground) - height;
        [
            (self.firs[0] > 0. || self.gates[0] > 0.)
                .then(|| Rect::new(f64::from(self.clip[0]), y, width, height)),
            (self.firs[1] > 0. || self.gates[1] > 0.)
                .then(|| Rect::new(f64::from(self.clip[1]) - width, y, width, height)),
        ]
    }

    pub(crate) fn visit(
        clip: [f32; 2],
        ground: f32,
        original_ground: f32,
        time: f64,
        [past_left, until_right]: [f64; 2],
        departed: f64,
        duration: f64,
    ) -> Option<Self> {
        let left = ramp(time.min(1. - past_left), GATE);
        let right = ramp((1. - until_right).min(GATE - departed), GATE);
        if left == 0. && right == 0. && departed < 0. {
            return None;
        }
        let fir = ramp(departed - duration + GROW + 0.08, GROW);
        Some(Self {
            clip,
            ground,
            original_ground,
            gates: [left, right],
            firs: [fir, 0.],
            flight: (departed >= 0.).then_some([departed as f32, duration as f32]),
            pressure: [-1.; 2],
        })
    }

    /// Release the event lock when the star lands. The fir can finish settling
    /// on its own, or stay up if a separately requested pass has just begun.
    pub fn follow(
        mut self,
        next: Option<Self>,
        dt: f32,
        dock: Option<Rect>,
        screen: [f32; 2],
    ) -> Option<Self> {
        if let Some(mut new) = next {
            if self.firs[0] > 0.
                && !support_moved(true, f64::from(new.ground - self.original_ground))
            {
                if new.gates[0] > 0. {
                    new.firs[0] = (self.firs[0] - dt / GROW as f32).max(0.);
                } else if new.pressure[0] < 0. && new.flight.is_none() && new.firs[0] > 0. {
                    new.firs[0] = new.firs[0].max(self.firs[0]);
                }
            }
            return Some(new);
        }
        let [elapsed, duration] = self.flight?;
        // The floor beside the Dock stays where it is.
        if self.original_ground < screen[1] {
            let dock = shelf(dock, screen[1].into())?;
            self.clip = [dock.x.max(0.) as f32, (dock.x + dock.width) as f32];
            self.clip[1] = self.clip[1].min(screen[0]);
            self.ground = dock.y as f32;
        }
        let [left, right] = self.clip.map(f64::from);
        let ground = f64::from(self.ground);
        if elapsed < duration
            || support_moved(true, ground - f64::from(self.original_ground))
            || !fits(right - left, ground)
        {
            return None;
        }
        let age = elapsed + dt - duration;
        self.flight = Some([elapsed + dt, duration]);
        self.firs[0] = ramp(HOLD + GROW - f64::from(age), GROW);
        (self.firs[0] > 0.).then_some(self)
    }

    pub(crate) fn plow(
        clip: [f32; 2],
        ground: f32,
        time: f64,
        tip: f64,
        rear: f64,
        speed: f64,
    ) -> Option<Self> {
        let [left, right] = clip.map(f64::from);
        let entry = ramp(time.min(GROW + 0.26 - (rear - left) / speed), GROW);
        // Leave room for the bank ahead of the blade.
        let exit = ramp(
            GROW + ((tip - right) / speed + 0.64).min((right - rear) / speed),
            GROW,
        );
        (entry > 0. || exit > 0.).then_some(Self {
            clip,
            ground,
            original_ground: ground,
            gates: [0.; 2],
            firs: [entry, exit],
            flight: None,
            pressure: [
                ((tip - left) / speed) as f32,
                ((tip - right) / speed + 0.34) as f32,
            ],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plow::Plow;
    use crate::visit::{BACK, FRONT, Visit};

    const SIZE: [f64; 2] = [400., 144.];
    const DOCK: Option<Rect> = Some(Rect::new(56., 115., 288., 29.));

    #[test]
    fn open_rims_cover_the_entire_crossing_without_moving_a_single_footfall() {
        for fps in [15, 20, 30, 60] {
            let run = |reduced| {
                let mut visit = Visit::default();
                visit.start(SIZE, DOCK, &[]);
                let mut soles = Vec::new();
                let mut ticks = 0;
                let mut phases = [false; 3];
                while visit.running() {
                    ticks += 1;
                    assert!(ticks < 30 * fps);
                    let frame = visit.step(1. / f64::from(fps), SIZE, DOCK, reduced);
                    if reduced {
                        assert!(visit.stage().is_none());
                    }
                    if let Some(frame) = frame {
                        soles.extend(frame.footprint);
                        if !reduced {
                            let x = f64::from(frame.anchor[0]);
                            if x + FRONT >= 56. && x - BACK <= 56. {
                                assert_eq!(visit.stage().unwrap().gates[0], 1.);
                                phases[0] = true;
                            } else if x + FRONT >= 344. {
                                assert_eq!(visit.stage().unwrap().gates[1], 1.);
                                phases[1] = true;
                            } else if (155.0..235.0).contains(&x) {
                                assert!(visit.stage().is_none());
                            }
                        }
                    } else if visit.running() {
                        let stage = visit.stage().unwrap();
                        assert!(stage.flight.is_some());
                        phases[2] |= stage.firs[0] == 1.;
                    }
                }
                assert_eq!(phases, [!reduced; 3]);
                soles
            };
            let soles = run(false);
            assert_eq!(soles.len(), 21);
            assert_eq!(soles, run(true));
        }
    }

    #[test]
    fn a_landed_star_recedes_or_hands_the_same_fir_to_an_independent_pass() {
        let mut visit = Visit::default();
        visit.start(SIZE, DOCK, &[]);
        let mut last = None;
        for _ in 0..1200 {
            visit.step(1. / 60., SIZE, DOCK, false);
            if !visit.running() {
                break;
            }
            last = visit.stage();
        }
        assert!(!visit.running());
        let tree = last.unwrap();
        let dt = 1. / 60.;
        let screen = SIZE.map(|x| x as f32);
        assert_eq!(tree.firs, [1., 0.]);
        assert!(tree.follow(None, dt, None, screen).is_none());
        let mut idle = Some(tree);
        let mut next = tree;
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        for n in 1..=66 {
            idle = idle.and_then(|s| s.follow(None, dt, DOCK, screen));
            let pass = plow.step(f64::from(dt), SIZE, DOCK, false, false).unwrap();
            assert_eq!(pass.pose.opacity > 0., n > 43);
            next = next.follow(pass.stage, dt, DOCK, screen).unwrap();
            assert_eq!(next.firs[0], 1., "second growth at frame {n}");
        }
        assert!(idle.is_none());
    }

    fn landed() -> Stage {
        let mut visit = Visit::default();
        visit.start(SIZE, DOCK, &[]);
        for _ in 0..1200 {
            visit.step(1. / 60., SIZE, DOCK, false);
            if let Some(stage) = visit.stage()
                && stage.flight.is_some_and(|[age, duration]| age >= duration)
            {
                return stage;
            }
        }
        panic!("missing landing");
    }

    #[test]
    fn a_new_pass_inherits_the_fir_even_when_the_dock_changes_by_a_point() {
        let tree = landed();
        let dock = Some(Rect::new(55., 116., 290., 28.));
        let mut plow = Plow::default();
        plow.start(SIZE, dock);
        let next = plow.step(1. / 60., SIZE, dock, false, false).unwrap();
        let path = tree
            .follow(next.stage, 1. / 60., dock, [400., 144.])
            .unwrap();
        assert_eq!(path.firs, [1., 0.]);
        assert_eq!(path.ground, 116.);
    }

    #[test]
    fn the_fir_folds_behind_a_second_invitation() {
        let mut tree = landed();
        let mut visit = Visit::default();
        visit.start(SIZE, DOCK, &[]);
        for _ in 0..50 {
            visit.step(1. / 60., SIZE, DOCK, false);
            let next = tree
                .follow(visit.stage(), 1. / 60., DOCK, [400., 144.])
                .unwrap();
            assert!((tree.firs[0] - next.firs[0]).abs() < 0.03);
            tree = next;
        }
        assert_eq!(tree.firs, [0.; 2]);
        assert_eq!(tree.gates, [1., 0.]);
    }

    #[test]
    fn a_retracting_dock_cannot_take_the_fir_with_it() {
        let shift = |y| Some(Rect::new(56., y, 288., 144. - y));
        let first = landed()
            .follow(None, 1. / 60., shift(118.), [400., 144.])
            .unwrap();
        assert!(
            first
                .follow(None, 1. / 60., shift(121.), [400., 144.])
                .is_none()
        );
    }

    #[test]
    fn narrow_low_floor_and_reduced_passes_keep_the_original_fade() {
        for (dock, reduced) in [
            (None, false),
            (Some(Rect::new(100., 115., 187., 29.)), false),
            (Some(Rect::new(56., 105., 288., 39.)), false),
            (DOCK, true),
        ] {
            let mut plow = Plow::default();
            let mut visit = Visit::default();
            plow.start(SIZE, dock);
            visit.start(SIZE, dock, &[]);
            let pass = plow.step(1. / 30., SIZE, dock, false, reduced).unwrap();
            assert!((0.001..0.1).contains(&pass.pose.opacity) && pass.stage.is_none());
            let actor = visit.step(1. / 30., SIZE, dock, reduced).unwrap();
            assert!(actor.opacity() < 0.1 && visit.stage().is_none());
        }
    }
}
