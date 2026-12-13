//! A single visit, timed in active simulation seconds. Only a whole stride
//! reaches the stop pose, so the same foot starts the next stride.

use crate::objects::shelf;
use crate::visitor::{Motion, Pose, sample};
use crate::{Rect, Window};

// Horizontal reach of the sweeping scarf and raised lantern, in points.
const BACK: f64 = 41.;
const FRONT: f64 = 45.;
const STEP: f64 = 15.;
const CYCLE: f64 = 2. * STEP;
const SPEED: f64 = 40.;
const BLEND: f64 = 0.25;
const SETTLE: f64 = 1.10;
const LIFT: f64 = 1.48;
const REST: f64 = 0.72;
const PAUSE: f64 = BLEND + SETTLE + LIFT + REST + BLEND;

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub pose: Pose,
    pub anchor: [f32; 2],
    pub clip: [f32; 2],
    pub on_dock: bool,
    /// Two planted sole centres and the fraction of weight on the right.
    pub support: [f32; 3],
    /// World x of a sole landing during this step, never repeated while standing.
    pub footprint: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
struct Lane {
    left: f64,
    right: f64,
    ground: f64,
    dock: bool,
}

impl Lane {
    fn new([width, height]: [f64; 2], dock: Option<Rect>) -> Option<Self> {
        if !width.is_finite() || !height.is_finite() || width < 96. || height < 68. {
            return None;
        }
        if let Some(d) = shelf(dock, height) {
            let left = d.x.max(0.);
            let right = (d.x + d.width).min(width);
            if right - left >= 96. && (68.0..=height).contains(&d.y) {
                return Some(Self {
                    left,
                    right,
                    ground: d.y,
                    dock: true,
                });
            }
        }
        Some(Self {
            left: 0.,
            right: width,
            ground: height,
            dock: false,
        })
    }

    /// Choose once, at the invitation. Moving a window later must never
    /// teleport the character or change the length of a stride.
    fn greeting(&self, windows: &[Window], dock: Option<Rect>) -> Option<f64> {
        let preferred = ((self.left + self.right) * 0.5 - 8.).round();
        // Leave room for the hat even on a full bed of snow.
        let height = 68. + if self.dock { 12. } else { 22. };
        let band = Rect::new(
            self.left,
            self.ground - height,
            self.right - self.left,
            height,
        );
        let mut occupied: Vec<_> = windows
            .iter()
            .map(|w| w.frame)
            .chain(dock)
            .filter(|r| r.intersects(&band))
            .collect();
        occupied.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
        let mut best = None;
        let mut nearest = f64::INFINITY;
        let mut left = self.left;
        for (right, end) in occupied
            .iter()
            .map(|r| (r.x, r.x + r.width))
            .chain([(self.right, self.right)])
        {
            let lo = left + BACK;
            let hi = right - FRONT;
            if lo <= hi {
                // Prefer a whole point but allow an exact subpixel fit.
                let x = if lo.ceil() <= hi.floor() {
                    preferred.clamp(lo.ceil(), hi.floor())
                } else {
                    preferred.clamp(lo, hi)
                };
                let d = (x - preferred).abs();
                if d < nearest {
                    nearest = d;
                    best = Some(x);
                }
            }
            left = left.max(end);
        }
        best
    }
}

#[derive(Debug)]
struct Trip {
    lane: Lane,
    stop: f64,
    approach: f64,
    elapsed: f64,
}

/// The render thread owns one of these per display. There is no queued visit.
#[derive(Debug, Default)]
pub struct Visit(Option<Trip>);

impl Visit {
    pub fn running(&self) -> bool {
        self.0.is_some()
    }

    pub fn start(&mut self, size: [f64; 2], dock: Option<Rect>, windows: &[Window]) {
        if self.running() {
            return;
        }
        let Some(lane) = Lane::new(size, dock) else {
            return;
        };
        let Some(stop) = lane.greeting(windows, dock) else {
            return;
        };
        // Include the furthest reach of the lantern before the first visible step.
        let distance = ((stop - lane.left + FRONT) / CYCLE).ceil() * CYCLE;
        self.0 = Some(Trip {
            lane,
            stop,
            approach: distance / SPEED,
            elapsed: 0.,
        });
    }

    pub fn cancel(&mut self) {
        self.0 = None;
    }

    pub fn step(
        &mut self,
        dt: f64,
        size: [f64; 2],
        dock: Option<Rect>,
        reduced: bool,
    ) -> Option<Frame> {
        let trip = self.0.as_mut()?;
        let Some(lane) = Lane::new(size, dock) else {
            self.cancel();
            return None;
        };
        // A new surface ends the visit. A one-point change in Dock height
        // should move both boots with the surface, without restarting the gait.
        if lane.dock != trip.lane.dock
            || (lane.ground - trip.lane.ground).abs() > 2.
            || trip.stop - BACK < lane.left - 1.
            || trip.stop + FRONT > lane.right + 1.
            || !dt.is_finite()
            || dt < 0.
        {
            self.cancel();
            return None;
        }
        let stretch = if reduced { 1.5 } else { 1. };
        let previous = trip.elapsed - trip.approach;
        trip.elapsed += dt / stretch;
        let t = trip.elapsed - trip.approach;
        let travel = |time: f64| (time - time.clamp(0., PAUSE)) * SPEED;
        let distance = travel(t);
        let x = trip.stop + distance;
        if x - BACK >= lane.right {
            self.cancel();
            return None;
        }

        let step = (distance / STEP + 1e-8).floor();
        let contact = trip.stop + (step + 0.5) * STEP;
        let landed = step > (travel(previous) / STEP + 1e-8).floor();
        let footprint =
            (landed && (lane.left..lane.right).contains(&contact)).then_some(contact as f32);
        let mut pose = sample(motion(t, distance, stretch), reduced);
        // Anchor the whole cadence to the blink 420 ms into settling.
        if (t - (BLEND + 0.42)).rem_euclid(4.28) < 0.12 {
            pose.blink();
        }
        let centre = trip.stop + (distance / STEP).round() * STEP;
        let weight = (0.5 + (x - centre) / 6.).clamp(0., 1.);
        Some(Frame {
            pose,
            anchor: [x as f32, lane.ground as f32],
            clip: [lane.left as f32, lane.right as f32],
            on_dock: lane.dock,
            support: [
                (centre - 0.5 * STEP) as f32,
                (centre + 0.5 * STEP) as f32,
                (weight * weight * (3. - 2. * weight)) as f32,
            ],
            footprint,
        })
    }
}

fn motion(t: f64, distance: f64, stretch: f64) -> Motion {
    if !(0.0..PAUSE).contains(&t) {
        return Motion::Walk {
            distance: distance.rem_euclid(CYCLE) as f32,
        };
    }
    if t < BLEND {
        return Motion::Blend {
            walk: (1. - t / BLEND) as f32,
        };
    }
    let rest = |elapsed: f64, duration: f64| {
        // Return the breathing torso to neutral before the next keyed pose.
        let fade = ((duration - elapsed) / 0.32).clamp(0., 1.);
        Motion::Stand {
            seconds: (elapsed * fade * fade * (3. - 2. * fade)) as f32,
            blink: false,
        }
    };
    let t = t - BLEND;
    if t < SETTLE {
        return rest(t, SETTLE);
    }
    let t = t - SETTLE;
    if t < LIFT {
        return Motion::Lift {
            seconds: (t * stretch) as f32,
        };
    }
    let t = t - LIFT;
    if t < REST {
        return rest(t, REST);
    }
    Motion::Blend {
        walk: ((t - REST) / BLEND) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [f64; 2] = [384., 144.];
    const DOCK: Option<Rect> = Some(Rect::new(32.5, 94., 311., 50.));

    fn pass(dock: Option<Rect>, fps: usize, reduced: bool) -> (Vec<f32>, f64) {
        let mut visit = Visit::default();
        visit.start(SCREEN, dock, &[]);
        let dt = 1. / fps as f64;
        let mut ticks = 0;
        let mut footprints = Vec::new();
        let mut stationary = 0;
        let mut previous = -100.;
        let mut smiles = 0;
        let mut glints = 0;
        let mut blinks = 0;
        while let Some(frame) = visit.step(dt, SCREEN, dock, reduced) {
            ticks += 1;
            assert!(ticks < 30 * fps);
            let x = frame.anchor[0];
            assert!(x >= previous);
            if ticks > 1 {
                assert!(x - previous <= (dt * SPEED) as f32 + 0.001);
            }
            if x == previous {
                stationary += 1;
                assert!(frame.footprint.is_none());
            }
            previous = x;
            assert_eq!(frame.on_dock, dock.is_some());
            assert_eq!(frame.anchor[1], dock.map_or(144., |r| r.y as f32));
            if let Some(sole) = frame.footprint {
                assert!(sole >= frame.clip[0] && sole < frame.clip[1]);
                // A landing crossed between samples belongs at its exact contact x.
                assert!((sole - (x + 7.5)).abs() <= (dt * SPEED) as f32 + 0.001);
                if let Some(&last) = footprints.last() {
                    assert_eq!(sole - last, STEP as f32);
                }
                footprints.push(sole);
            }
            smiles += usize::from(frame.pose.parts[14].tile == 20);
            blinks += usize::from(frame.pose.parts[14].tile == 19);
            glints += usize::from(frame.pose.parts[17].opacity > 0.);
            if reduced {
                assert_eq!(frame.pose.parts[2].tile, 21);
            }
            if ticks % 7 == 0 {
                visit.start(SCREEN, dock, &[]);
            }
        }
        let stretch = if reduced { 1.5 } else { 1. };
        assert!((stationary as f64 * dt - stretch * PAUSE).abs() < dt * 2.1);
        assert!((smiles as f64 * dt - stretch * 0.60).abs() <= dt * 1.1);
        assert_eq!(glints == 0, reduced);
        assert!(blinks > 0 && footprints.len() >= 18);
        assert!(!visit.running());
        (footprints, ticks as f64 * dt)
    }

    fn obstacle(x: f64, y: f64, width: f64, height: f64) -> Window {
        Window {
            frame: Rect::new(x, y, width, height),
            id: 1,
            seen: 0.,
        }
    }

    #[test]
    fn the_greeting_uses_the_nearest_clear_space_in_either_direction() {
        let stop = |windows: &[Window]| {
            let mut visit = Visit::default();
            visit.start(SCREEN, None, windows);
            visit.0.map(|trip| trip.stop)
        };
        assert_eq!(stop(&[obstacle(0., 0., 384., 54.)]), Some(184.));
        let middle = obstacle(140.5, 70., 55., 70.);
        let left = obstacle(-30., 80., 150., 100.);
        let right = obstacle(230., 90., 160., 54.);
        assert_eq!(stop(&[middle]), Some(237.));
        assert_eq!(stop(&[middle, right]), Some(95.));
        assert_eq!(stop(&[right, middle]), Some(95.));
        assert_eq!(stop(&[left, middle, right]), None);
        // Only the top of the hat on deep snow would be hidden.
        assert_eq!(stop(&[obstacle(0., 0., 384., 55.)]), None);
    }

    #[test]
    fn the_greeting_respects_dock_edges_and_the_full_lantern_reach() {
        let mut visit = Visit::default();
        visit.start(SCREEN, DOCK, &[obstacle(32.5, 0., 225., 94.)]);
        // The only remaining opening is exactly 86 points on a half-pixel edge.
        assert_eq!(visit.0.as_ref().unwrap().stop, 298.5);
        visit.cancel();
        visit.start(SCREEN, DOCK, &[obstacle(32.5, 0., 225.25, 94.)]);
        assert!(!visit.running());
        visit.start(SCREEN, DOCK, &[obstacle(0., 94., 384., 50.)]);
        assert!(visit.running());
    }

    #[test]
    fn a_dock_too_small_to_walk_on_still_masks_the_floor() {
        let mut visit = Visit::default();
        let dock = Some(Rect::new(148., 76., 88., 68.));
        visit.start(SCREEN, dock, &[]);
        let trip = visit.0.as_ref().unwrap();
        assert!(!trip.lane.dock);
        assert_eq!(trip.stop, 148. - FRONT);
        visit.cancel();

        // Only the gap occupied by the Dock would fit.
        let windows = [obstacle(0., 64., 148., 80.), obstacle(236., 64., 148., 80.)];
        visit.start(SCREEN, dock, &windows);
        assert!(!visit.running());

        let side = Some(Rect::new(0., 0., 64., 144.));
        visit.start([160., 144.], side, &[]);
        assert_eq!(visit.0.as_ref().unwrap().stop, 64. + BACK);
    }

    #[test]
    fn visits_keep_the_same_footfalls_and_one_greeting_at_all_frame_rates() {
        for dock in [None, DOCK] {
            let (expected, duration) = pass(dock, 60, false);
            for fps in [15, 20, 30, 60] {
                for reduced in [true, false] {
                    let (steps, seconds) = pass(dock, fps, reduced);
                    assert_eq!(steps, expected);
                    let stretch = if reduced { 1.5 } else { 1. };
                    assert!((seconds - duration * stretch).abs() < 0.08);
                }
            }
        }
    }

    #[test]
    fn blinks_keep_the_authored_interval_through_the_stop_and_restart() {
        for width in [300., 384., 536., 1512.] {
            let size = [width, 144.];
            for fps in [15, 60] {
                let mut visit = Visit::default();
                visit.start(size, None, &[]);
                let mut elapsed = 0.;
                let mut starts = Vec::new();
                let mut closed = false;
                for tick in 0..fps * 90 {
                    let reduced = tick / (fps * 2) % 2 == 1;
                    let dt = 1. / f64::from(fps);
                    let Some(frame) = visit.step(dt, size, None, reduced) else {
                        break;
                    };
                    elapsed += if reduced { dt / 1.5 } else { dt };
                    let blink = frame.pose.parts[14].tile == 19;
                    if blink && !closed {
                        starts.push(elapsed);
                    } else if !blink && closed {
                        let duration = elapsed - starts.last().unwrap();
                        assert!((duration - 0.12).abs() <= dt + 1e-6, "{duration}");
                    }
                    closed = blink;
                }
                assert!(starts.len() >= 3 && !visit.running());
                for pair in starts.windows(2) {
                    let gap = pair[1] - pair[0];
                    assert!((3.0..=6.).contains(&gap), "width {width}, gap {gap}");
                }
            }
        }
    }

    #[test]
    fn changing_speed_or_display_budget_never_restarts_the_visit() {
        let mut visit = Visit::default();
        visit.start(SCREEN, None, &[]);
        let mut previous = -56.;
        let mut last_foot = None;
        for i in 0..1000 {
            let dt = [1. / 15., 1. / 60., 1. / 20., 1. / 30.][i % 4];
            let Some(frame) = visit.step(dt, SCREEN, None, i % 10 < 5) else {
                break;
            };
            assert!((0.0..=2.667).contains(&(frame.anchor[0] - previous)));
            previous = frame.anchor[0];
            if let Some(foot) = frame.footprint {
                if let Some(last) = last_foot {
                    assert_eq!(foot - last, 15.);
                }
                last_foot = Some(foot);
            }
        }
        assert!(previous > 420. && !visit.running());
    }

    #[test]
    fn one_point_dock_jitter_is_safe_but_lost_support_cancels() {
        let mut visit = Visit::default();
        visit.start(SCREEN, DOCK, &[]);
        let first = visit.step(0.01, SCREEN, DOCK, false).unwrap();
        let raised = Some(Rect::new(32.5, 93., 311., 51.));
        let next = visit.step(0.01, SCREEN, raised, false).unwrap();
        assert!(next.anchor[0] > first.anchor[0]);
        assert_eq!(next.anchor[1] - first.anchor[1], -1.);
        assert!(visit.step(0.01, SCREEN, None, false).is_none());
        assert!(visit.step(0.01, SCREEN, DOCK, false).is_none());
        visit.start(SCREEN, None, &[]);
        visit.cancel();
        assert!(visit.step(0.01, SCREEN, None, false).is_none());
        for size in [[90., 100.], [100., 67.], [f64::NAN, 100.]] {
            visit.start(size, None, &[]);
            assert!(!visit.running());
        }
    }
}
