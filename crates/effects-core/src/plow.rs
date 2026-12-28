//! One left-to-right snowplow pass on the bottom Dock or the screen floor.

use crate::Rect;
use crate::lane::{Lane, Track};
use crate::objects::shelf;
use crate::star_path::{self, Stage};
use std::cell::Cell;

/// Rigid parts use point coordinates relative to the centre of the two ground contacts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub anchor: [f32; 2],
    pub clip: [f32; 2],
    pub wheel: f32,
    pub lift: f32,
    pub bob: f32,
    pub beacon: f32,
    pub opacity: f32,
    pub reduced: bool,
}

const TIP: f64 = 100.0;
const REAR: f64 = 60.0;
const RADIUS: f64 = 17.0;
const REAR_AXLE: f64 = 33.0;
const INTERVAL: f64 = 12.0 * 60.0;
/// The longest it holds off for a cat in its way, in seconds, and the points of it that hardly
/// show as it comes in.
const PATIENCE: f64 = 3.0;
const UNSEEN: f64 = 12.0;

/// Keep pushing until the curved face (9 pt behind the tip) and its load clear the edge.
pub const BLADE_RUNOUT: f32 = 16.0;

/// Distance in points over which the plow and the snow it carries appear together.
pub const BLADE_FADE: f64 = 76.0;

/// The last of it hardly shows. It has faded, or the fir at the end of the Dock hides it.
const REMNANT: f64 = 26.0;

/// One frame of the vehicle, including the blade's path beyond the last snow column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub pose: Pose,
    pub sweep: Option<[f32; 2]>,
    /// Back wheel contact across this step, independent of the blade lift.
    pub tire: Option<[f32; 2]>,
    pub on_dock: bool,
    pub stage: Option<Stage>,
}

fn lane([width, height]: [f64; 2], dock: Option<Rect>) -> Lane {
    if let Some(d) = shelf(dock, height).filter(|d| d.width >= TIP + REAR && d.y >= 90.0) {
        Lane {
            left: d.x.max(0.0),
            right: (d.x + d.width).min(width),
            y: d.y,
            dock: true,
            beside: false,
        }
    } else {
        Lane {
            left: 0.0,
            right: width,
            y: height,
            dock: false,
            beside: false,
        }
    }
}

fn speed(lane: Lane) -> f64 {
    ((lane.length() + TIP + REAR) / 10.0).clamp(120.0, 175.0)
}

#[derive(Debug)]
struct Trip {
    automatic: bool,
    track: Track,
    travelled: f64,
    /// Points it holds back by. The cat asks for that, and only borrows the plow.
    held: Cell<f64>,
    elapsed: f64,
    staged: bool,
    exit_right: Option<f64>,
}

impl Trip {
    fn tip(&self) -> f64 {
        self.track.began.left + self.travelled - self.held.get()
    }

    fn unseen(&self, tip: f64) -> bool {
        tip <= self.track.lane.left + UNSEEN
    }
}

/// Per-display clock. Only active simulation frames advance it; sleep never builds up a queue.
#[derive(Debug)]
pub struct Plow {
    idle: f64,
    trip: Option<Trip>,
    scale: f64,
}

impl Default for Plow {
    fn default() -> Self {
        Self::with_scale(1.)
    }
}

impl Plow {
    /// The vehicle scales about the blade tip.
    pub fn with_scale(scale: f32) -> Self {
        Self {
            idle: 0.,
            trip: None,
            scale: f64::from(scale),
        }
    }

    /// From the tip of the blade to the tail.
    pub fn length(&self) -> f64 {
        (TIP + REAR) * self.scale
    }

    pub fn running(&self) -> bool {
        self.trip.is_some()
    }

    pub fn on_dock(&self) -> Option<bool> {
        self.trip.as_ref().map(|t| t.track.lane.dock)
    }

    /// Screen-space bounding box of the visible plow vehicle, if it is on screen.
    pub fn bounds(&self) -> Option<Rect> {
        let trip = self.trip.as_ref()?;
        let lane = trip.track.lane;
        let tip = trip.tip();
        let rear = tip - self.length();
        let right = trip.exit_right.unwrap_or(lane.right);
        if tip <= lane.left || rear >= right {
            return None;
        }
        let x0 = rear.max(lane.left);
        let x1 = (tip + f64::from(BLADE_RUNOUT)).min(lane.right);
        let height = 90.0 * self.scale;
        (x1 > x0).then(|| Rect::new(x0, lane.y - height, x1 - x0, height))
    }

    /// Where the blade is, even on its way to the lane, and how fast it goes.
    pub fn approach(&self) -> Option<[f64; 2]> {
        let trip = self.trip.as_ref().filter(|t| t.elapsed > 0.0)?;
        Some([trip.tip(), speed(trip.track.began)])
    }

    /// The seconds by which it can still hold off. None are left once it shows.
    pub fn patience(&self) -> f64 {
        let hidden = self.trip.as_ref().filter(|t| t.unseen(t.tip()));
        // Rounding must not leave less than nothing.
        hidden.map_or(0., |t| {
            (PATIENCE - t.held.get() / speed(t.track.began)).max(0.)
        })
    }

    /// Come in this many seconds later.
    pub fn hold_off(&self, seconds: f64) {
        if let Some(trip) = &self.trip {
            let points = speed(trip.track.began) * seconds.min(self.patience());
            trip.held.set(trip.held.get() + points);
        }
    }

    /// The middle of what shows of it, or the end of the lane where it is about to come in.
    /// `None` once it is out of sight.
    pub fn sight(&self) -> Option<f64> {
        let [tip, _] = self.approach()?;
        let trip = self.trip.as_ref()?;
        let Lane { left, right, .. } = trip.track.lane;
        let rear = tip - self.length();
        let shows = trip.exit_right.is_none() && rear < right - self.remnant();
        shows.then(|| 0.5 * (tip.clamp(left, right) + rear.clamp(left, right)))
    }

    /// Seconds until it is out of sight, and where the middle of the rest shows last.
    pub fn leaves(&self) -> Option<[f64; 2]> {
        self.sight()?;
        let [tip, speed] = self.approach()?;
        let end = self.trip.as_ref()?.track.lane.right - self.remnant();
        Some([
            (end + self.length() - tip) / speed,
            end + 0.5 * self.remnant(),
        ])
    }

    fn remnant(&self) -> f64 {
        REMNANT * self.scale
    }

    pub fn start(&mut self, size: [f64; 2], dock: Option<Rect>) {
        self.begin(lane(size, dock), false);
    }

    fn begin(&mut self, lane: Lane, automatic: bool) {
        if self.running() || lane.length() < TIP + REAR || lane.y < 90.0 {
            return;
        }
        self.idle = 0.0;
        self.trip = Some(Trip {
            automatic,
            track: Track::new(lane),
            travelled: 0.0,
            held: Cell::new(0.0),
            elapsed: 0.0,
            staged: lane.dock && star_path::fits(lane.length(), lane.y),
            exit_right: None,
        });
    }

    /// A pause can last indefinitely. Never leave Home waiting for a hidden vehicle.
    pub fn cancel(&mut self) {
        self.trip = None;
    }

    /// Another event owns the lane. Freeze elapsed time but still honour a
    /// user opt-out, power saving or Reduce Motion during that event.
    pub fn hold(&mut self, automatic: bool, reduced: bool) {
        if !automatic || reduced {
            self.idle = 0.;
        }
    }

    /// `automatic` includes the user's schedule preference and the current power budget.
    pub fn step(
        &mut self,
        dt: f64,
        size: [f64; 2],
        dock: Option<Rect>,
        automatic: bool,
        reduced: bool,
    ) -> Option<Frame> {
        let scheduled = automatic && !reduced;
        if !scheduled {
            self.idle = 0.0;
            if self.trip.as_ref().is_some_and(|t| t.automatic) {
                self.cancel();
            }
        } else if !self.running() {
            self.idle += dt;
            if self.idle >= INTERVAL {
                self.begin(lane(size, dock), true);
            }
        }
        let length = self.length();
        let trip = self.trip.as_mut()?;
        // A changing Dock length just moves the vehicle's clip edges.
        if !trip.track.follow(lane(size, dock), dt) {
            self.cancel();
            return None;
        }
        let lane = trip.track.lane;

        let speed = speed(trip.track.began);
        trip.staged &= !reduced && star_path::fits(lane.length(), lane.y);
        // After launch even negative travel can be on the snow if the Dock widens.
        if trip.elapsed == 0. {
            let delay = if trip.staged { star_path::GROW } else { 0. };
            trip.travelled = lane.left - trip.track.began.left - speed * delay;
        }
        let previous = trip.tip();
        trip.travelled += speed * dt;
        trip.elapsed += dt;
        let tip = trip.tip();
        let rear = tip - length;
        // Only the closing fir follows the Dock once the vehicle has left.
        let right = trip.exit_right.unwrap_or(lane.right);
        if rear >= right {
            if !trip.staged || rear >= right + speed * star_path::GROW {
                self.cancel();
                return None;
            }
            trip.exit_right = Some(right);
        }

        // It can still be held off until it shows, so the snow up to there waits for it.
        let previous = if trip.unseen(previous) {
            lane.left
        } else {
            previous
        };
        // The bucket still holds snow when the tip crosses the edge. The tire,
        // however, can only leave a track on the lane itself.
        let blade_end = right + f64::from(BLADE_RUNOUT);
        let landed = trip.track.landed();
        let contact = |behind: f64, end: f64| {
            let from = (previous - behind).max(lane.left) as f32;
            let to = (tip - behind).min(end) as f32;
            (landed && to > from).then_some([from, to])
        };
        let lift = smooth((tip - blade_end) / 40.0);
        let phase = trip.elapsed * std::f64::consts::TAU;
        let wheel = trip.travelled / RADIUS;
        let (bob, beacon) = if reduced {
            (0.0, 0.0)
        } else {
            (
                0.42 * (1.0 - (wheel * 0.8).cos()),
                0.5 - 0.5 * (phase / 2.4).cos(),
            )
        };
        let clip = [lane.left as f32, lane.right as f32];
        let stage = if trip.staged {
            let shift = lane.right - right;
            Stage::plow(
                clip,
                lane.y as f32,
                trip.elapsed,
                tip + shift,
                rear + shift,
                speed,
            )
        } else {
            None
        };
        Some(Frame {
            stage,
            pose: Pose {
                anchor: [(tip - TIP) as f32, lane.y as f32],
                clip,
                wheel: wheel as f32,
                lift,
                bob: bob as f32,
                beacon: beacon as f32,
                // Only the firs remain after the rear clears the original exit.
                opacity: trip.track.shown as f32
                    * if stage.is_some() {
                        f32::from(tip > lane.left && rear < right)
                    } else {
                        smooth((tip - lane.left).min(right - rear) / BLADE_FADE)
                    },
                reduced,
            },
            sweep: contact(0.0, blade_end).filter(|_| !trip.unseen(tip)),
            tire: contact((TIP + REAR_AXLE) * self.scale, right),
            on_dock: lane.dock,
        })
    }
}

fn smooth(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f64; 2] = [1512., 982.];
    const DOCK: Option<Rect> = Some(Rect::new(126., 897., 1260., 85.));
    const WIDE_DOCK: Option<Rect> = Some(Rect::new(46., 897., 1420., 85.));

    #[test]
    fn every_frame_rate_clears_the_same_dock_section_exactly_once() {
        for fps in [15, 20, 30, 60] {
            let mut plow = Plow::default();
            plow.start(SIZE, DOCK);
            let mut end = 126.0;
            let mut tire_end = 126.0;
            let mut samples = 0;
            let mut previous = (26. - 142. * star_path::GROW) as f32;
            let mut on_lane = 0;
            let duration = (10. + 2. * star_path::GROW) * f64::from(fps);
            while let Some(f) = plow.step(1. / f64::from(fps), SIZE, DOCK, false, false) {
                let p = f.pose;
                assert_eq!(p.clip, [126., 1386.]);
                assert_eq!(p.anchor[1], 897.);
                assert!(f.on_dock && p.anchor[0] > previous);
                assert!((p.anchor[0] - 26. - p.wheel * 17.).abs() < 0.001);
                assert!((0.0..=1.5).contains(&p.bob));
                if p.anchor[0] - 33. >= p.clip[0] && p.anchor[0] + 33. <= p.clip[1] {
                    assert_eq!(p.opacity, 1.);
                }
                if let Some([x0, x1]) = f.sweep {
                    assert_eq!(x0, end);
                    assert!(x1 > x0 && x1 <= 1386. + BLADE_RUNOUT);
                    if x1 < 1386. + BLADE_RUNOUT {
                        assert_eq!(p.lift, 0.);
                    }
                    end = x1;
                }
                if let Some([x0, x1]) = f.tire {
                    assert_eq!(x0, tire_end);
                    assert!(x1 > x0 && x1 <= 1386.);
                    assert!(x1 <= p.anchor[0] - 33.0 + 0.001);
                    tire_end = x1;
                }
                previous = p.anchor[0];
                samples += 1;
                on_lane += usize::from((26.0..1446.0).contains(&p.anchor[0]));
                assert!(samples <= duration.ceil() as usize);
            }
            assert_eq!(end, 1386. + BLADE_RUNOUT);
            assert_eq!(tire_end, 1386.);
            assert!((samples as f64 - duration).abs() <= 1.001);
            assert_eq!(on_lane, 10 * fps as usize);
            assert!(!plow.running());
        }
    }

    #[test]
    fn the_scaled_rear_wheel_leaves_a_track_from_the_start_of_the_lane() {
        const SCALE: f32 = 0.58;
        for dock in [None, DOCK] {
            let mut plow = Plow::with_scale(SCALE);
            plow.start(SIZE, dock);
            let lane = lane(SIZE, dock);
            let mut end = lane.left as f32;
            while let Some(f) = plow.step(1. / 30., SIZE, dock, false, false) {
                let [left, right] = f.pose.clip;
                if let Some([from, to]) = f.tire {
                    assert_eq!(from, end);
                    end = to;
                }
                let axle = f.pose.anchor[0] + 100. - 133. * SCALE;
                assert!(
                    (end - axle.clamp(left, right)).abs() < 0.001,
                    "{end} vs {axle}"
                );
            }
            assert_eq!(end, lane.right as f32);
        }
    }

    #[test]
    fn fractional_lane_clears_the_last_column_before_the_rear_wheel_leaves() {
        let size = [2560.5, 1080.];
        for dock in [None, Some(Rect::new(83.5, 1000., 1200.75, 80.))] {
            let lane = lane(size, dock);
            let mut plow = Plow::default();
            plow.start(size, dock);
            let mut blade = lane.left as f32;
            let mut wheel = blade;
            let mut wheel_only = false;
            for dt in [1. / 15., 1. / 60., 1. / 30.].into_iter().cycle().take(600) {
                let Some(f) = plow.step(dt, size, dock, false, false) else {
                    break;
                };
                if let Some([from, to]) = f.sweep {
                    assert_eq!(from, blade);
                    blade = to;
                }
                if let Some([from, to]) = f.tire {
                    assert_eq!(from, wheel);
                    assert!(to <= blade);
                    wheel = to;
                    wheel_only |= f.sweep.is_none() && f.pose.lift > 0.;
                }
            }
            assert!(wheel_only && !plow.running());
            assert_eq!(blade, lane.right as f32 + BLADE_RUNOUT);
            assert_eq!(wheel, lane.right as f32);
        }
    }

    #[test]
    fn floor_pass_does_not_restart_or_queue_and_reduced_lamps_stay_steady() {
        let mut plow = Plow::default();
        let side = Some(Rect::new(0., 20., 84., 923.));
        plow.start(SIZE, side);
        for i in 1..300 {
            plow.start(SIZE, side);
            let f = plow.step(1. / 30., SIZE, side, false, true).unwrap();
            assert!(!f.on_dock);
            let p = f.pose;
            assert!(p.reduced);
            assert_eq!((p.bob, p.beacon), (0., 0.));
            assert_eq!(p.anchor[1], 982.);
            assert!((p.anchor[0] + 100. - i as f32 * 1672. / 300.).abs() < 0.001);
        }
        for _ in 0..3 {
            plow.step(1. / 30., SIZE, side, false, true);
        }
        assert!(!plow.running());
    }

    #[test]
    fn the_approach_tells_where_the_blade_will_be_before_it_shows() {
        for dock in [DOCK, None] {
            let mut plow = Plow::default();
            plow.start(SIZE, dock);
            assert_eq!(plow.approach(), None);
            plow.step(0.01, SIZE, dock, false, false);
            let [from, speed] = plow.approach().unwrap();
            assert_eq!(plow.bounds().is_none(), dock.is_some());
            for _ in 0..300 {
                plow.step(0.01, SIZE, dock, false, false);
            }
            let bounds = plow.bounds().unwrap();
            let tip = from + 3.0 * speed;
            assert!((plow.approach().unwrap()[0] - tip).abs() < 1e-6);
            assert!((bounds.x + bounds.width - tip - f64::from(BLADE_RUNOUT)).abs() < 1e-6);
        }
    }

    #[test]
    fn it_holds_off_for_a_while_but_only_out_of_sight() {
        for dock in [DOCK, None] {
            let mut plow = Plow::default();
            assert_eq!(plow.patience(), 0.);
            plow.start(SIZE, dock);
            let first = plow.step(0.01, SIZE, dock, false, false).unwrap();
            assert_eq!((first.sweep, plow.patience()), (None, PATIENCE));
            let [tip, speed] = plow.approach().unwrap();
            plow.hold_off(1.2);
            assert_eq!(plow.approach().unwrap()[0], tip - 1.2 * speed);
            // Asked for more than it has left.
            plow.hold_off(9.);
            assert_eq!(plow.patience(), 0.);
            assert!((plow.approach().unwrap()[0] - (tip - PATIENCE * speed)).abs() < 1e-9);
            assert_eq!(plow.bounds(), None);

            let mut waited = 0.01;
            while plow.bounds().is_none() {
                // The firs are up all the while.
                let stage = plow.step(0.01, SIZE, dock, false, false).unwrap().stage;
                waited += 0.01;
                assert_eq!(stage.is_some(), dock.is_some());
            }
            let grow = if dock.is_some() { star_path::GROW } else { 0. };
            assert!((waited - PATIENCE - grow).abs() < 0.02, "{waited}");
            while plow.approach().unwrap()[0] < 200. {
                plow.step(0.01, SIZE, dock, false, false);
            }
            let here = plow.approach();
            assert_eq!(plow.patience(), 0.);
            plow.hold_off(1.);
            assert_eq!(plow.approach(), here);
        }
    }

    #[test]
    fn it_never_has_less_than_no_patience_left() {
        for width in 800..2600 {
            let size = [f64::from(width), 982.];
            let mut plow = Plow::default();
            plow.start(size, None);
            plow.step(1. / 15., size, None, false, false);
            plow.hold_off(PATIENCE);
            assert!((0. ..1e-9).contains(&plow.patience()), "{width}");
        }
    }

    #[test]
    fn an_onlooker_never_sees_it_beyond_the_lane() {
        let lanes = [(DOCK, [126., 1386.]), (None, [0., SIZE[0]])];
        for (scale, (dock, [left, right])) in
            [1., 0.58].into_iter().flat_map(|s| lanes.map(|l| (s, l)))
        {
            let mut plow = Plow::with_scale(scale);
            let remnant = REMNANT * f64::from(scale);
            assert_eq!(plow.sight(), None);
            plow.start(SIZE, dock);
            let (mut seen, mut left_at) = (vec![], vec![]);
            let (mut gone, mut tail) = (0., 0.);
            while plow.step(0.01, SIZE, dock, false, false).is_some() {
                let Some(x) = plow.sight() else {
                    assert_eq!(plow.leaves(), None);
                    gone += 0.01;
                    continue;
                };
                let [wait, end] = plow.leaves().unwrap();
                left_at.push((0.01 * left_at.len() as f64 + wait, end));
                assert_eq!(gone, 0., "back again");
                if let Some(r) = plow
                    .bounds()
                    .filter(|r| r.x > left && r.x + r.width < right)
                {
                    let middle = r.x + 0.5 * (r.width - f64::from(BLADE_RUNOUT));
                    assert!((x - middle).abs() < 1e-6);
                }
                seen.push(x);
                tail = plow.approach().unwrap()[0] - 160. * f64::from(scale);
            }
            assert!(seen.is_sorted() && (seen[0] - left).abs() < 1.);
            assert!((right - seen.last().unwrap() - 0.5 * remnant).abs() < 1.);
            assert!((tail - right + remnant).abs() < 2.);
            // It knew all the time when and where that would be.
            for (at, end) in left_at {
                assert!((at - 0.01 * seen.len() as f64).abs() < 0.011, "{at}");
                assert!((end - seen.last().unwrap()).abs() < 1.);
            }
            // The fir takes a while to close behind it.
            assert_eq!(gone > star_path::GROW, dock.is_some());
        }
    }

    #[test]
    fn the_pass_is_over_when_the_drawn_tail_has_left() {
        for scale in [1., 0.58] {
            for (dock, right) in [(None, SIZE[0]), (DOCK, 1386.)] {
                let mut plow = Plow::with_scale(scale);
                plow.start(SIZE, dock);
                let (mut rear, mut opacity) = (0., 0.);
                while let Some(frame) = plow.step(0.01, SIZE, dock, false, false) {
                    if opacity > 0. && frame.pose.opacity == 0. {
                        break;
                    }
                    rear = f64::from(frame.pose.anchor[0]) + TIP - plow.length();
                    opacity = frame.pose.opacity;
                }
                assert!((right - rear - 1.).abs() < 1.1, "{scale}: {rear}");
                assert!(dock.is_some() || opacity < 0.01, "{scale}: {opacity}");
            }
        }
    }

    #[test]
    fn dock_reflow_keeps_the_blade_on_the_same_pass() {
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        let before = plow.step(2., SIZE, DOCK, false, false).unwrap();
        let dock = Some(Rect::new(46., 901., 1420., 81.));
        let after = plow.step(0.05, SIZE, dock, false, false).unwrap();
        assert!(after.on_dock);
        assert_eq!(after.pose.anchor[1], 901.);
        assert_eq!(after.sweep.unwrap()[0], before.sweep.unwrap()[1]);
        assert!(after.pose.wheel > before.pose.wheel);
    }

    #[test]
    fn dock_reflow_before_the_first_frame_starts_at_the_new_edge() {
        for reduced in [false, true] {
            let mut plow = Plow::default();
            plow.start(SIZE, DOCK);
            if !reduced {
                let entry = plow
                    .step(star_path::GROW, SIZE, WIDE_DOCK, false, false)
                    .unwrap();
                assert_eq!(entry.sweep, None);
                assert_eq!(entry.pose.opacity, 0.);
            }
            let mut sweep = || plow.step(0.05, SIZE, WIDE_DOCK, false, reduced)?.sweep;
            assert_eq!([sweep(), sweep()], [None, Some([46., 60.2])]);
        }
    }

    #[test]
    fn reduce_motion_preserves_blade_and_wheel_travel_after_early_contact() {
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        let entry = plow.step(0.1, SIZE, DOCK, false, false).unwrap();
        assert_eq!(entry.sweep, None);
        let before = plow.step(0.4, SIZE, WIDE_DOCK, false, false).unwrap();
        let after = plow.step(0.05, SIZE, WIDE_DOCK, false, true).unwrap();
        assert_eq!(before.sweep.unwrap()[0], 46.);
        assert_eq!(after.sweep.unwrap()[0], before.sweep.unwrap()[1]);
        assert!((after.pose.anchor[0] - before.pose.anchor[0] - 7.1).abs() < 0.001);
        assert!(((after.pose.wheel - before.pose.wheel) * 17. - 7.1).abs() < 0.001);
        assert!(after.stage.is_none());
    }

    #[test]
    fn widening_the_dock_during_fir_closure_cannot_restart_contact() {
        let narrow = Some(Rect::new(326., 897., 860., 85.));
        let mut plow = Plow::default();
        plow.start(SIZE, narrow);
        let exit_time = star_path::GROW + (860. + TIP + REAR) / 120.;
        let exited = plow
            .step(exit_time + 0.01, SIZE, narrow, false, false)
            .unwrap();
        assert_eq!(exited.pose.opacity, 0.);
        let mut fir = exited.stage.unwrap().firs[1];
        for _ in 0..14 {
            let frame = plow.step(0.05, SIZE, DOCK, false, false).unwrap();
            assert_eq!((frame.sweep, frame.tire), (None, None));
            assert_eq!(frame.pose.opacity, 0.);
            let stage = frame.stage.unwrap();
            assert_eq!(stage.clip, [126., 1386.]);
            assert!(stage.firs[1] < fir);
            fir = stage.firs[1];
        }
        assert!(plow.step(0.02, SIZE, DOCK, false, false).is_none());
    }

    #[test]
    fn a_dock_that_sinks_ends_the_pass_without_sweeping_below() {
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        let first = plow.step(0.9, SIZE, DOCK, false, false).unwrap();
        assert!(first.sweep.is_some());
        let sunk = Some(Rect::new(126., 925., 1260., 57.));
        assert_eq!(plow.step(0.04, SIZE, sunk, false, false), None);
        assert_eq!(plow.step(0.04, SIZE, DOCK, false, false), None);
    }

    #[test]
    fn a_dock_that_leaves_takes_the_pass_to_the_floor_and_back() {
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        let mut last = plow.step(3., SIZE, DOCK, false, false).unwrap();
        let mut step = |dock| {
            let frame = plow.step(1. / 60., SIZE, dock, false, false).unwrap();
            let speed = (frame.pose.anchor[0] - last.pose.anchor[0]) * 60.;
            assert!((speed - 142.).abs() < 0.1, "{speed}");
            assert_eq!((frame.pose.clip, frame.pose.opacity), ([126., 1386.], 1.));
            last = frame;
            frame
        };
        let mut airborne = 0;
        loop {
            let frame = step(None);
            assert!(!frame.on_dock);
            if frame.pose.anchor[1] == 982. {
                let tip = frame.pose.anchor[0] + 100.;
                assert!((frame.sweep.unwrap()[1] - tip).abs() < 0.001);
                break;
            }
            assert_eq!((frame.sweep, frame.tire), (None, None));
            airborne += 1;
        }
        assert!((15..20).contains(&airborne), "{airborne}");
        let back = step(DOCK);
        assert!(back.on_dock && back.sweep.is_some());
        assert_eq!(back.pose.anchor[1], 897.);
    }

    #[test]
    fn a_dock_that_comes_up_lets_a_floor_pass_fade() {
        let mut plow = Plow::default();
        plow.start(SIZE, None);
        assert_eq!(
            plow.step(3., SIZE, None, false, false)
                .unwrap()
                .pose
                .opacity,
            1.
        );
        let mut shown = 1.;
        while let Some(frame) = plow.step(1. / 60., SIZE, DOCK, false, false) {
            assert!(frame.pose.opacity < shown && frame.pose.anchor[1] == 982.);
            shown = frame.pose.opacity;
        }
        assert!(shown < 0.1 && !plow.running());
    }

    #[test]
    fn an_intervening_visit_only_preserves_a_continuously_enabled_timer() {
        for (automatic, reduced) in [(true, false), (false, false), (true, true)] {
            let mut plow = Plow::default();
            assert!(plow.step(INTERVAL - 1., SIZE, DOCK, true, false).is_none());
            plow.hold(automatic, reduced);
            plow.hold(true, false);
            assert_eq!(
                plow.step(1., SIZE, DOCK, true, false).is_some(),
                automatic && !reduced
            );
        }
    }

    #[test]
    fn the_launch_decides_whether_a_pass_is_manual() {
        let mut plow = Plow::default();
        plow.start(SIZE, DOCK);
        for automatic in [true, false, true] {
            assert!(plow.step(0.5, SIZE, DOCK, automatic, false).is_some());
            assert!(!plow.trip.as_ref().unwrap().automatic);
        }
        while plow.step(0.5, SIZE, DOCK, true, false).is_some() {
            assert!(!plow.trip.as_ref().unwrap().automatic);
        }

        assert!(plow.step(INTERVAL - 0.5, SIZE, DOCK, true, false).is_none());
        assert!(plow.step(0.5, SIZE, DOCK, true, false).is_some());
        assert!(plow.trip.as_ref().unwrap().automatic);
        plow.start(SIZE, DOCK);
        assert!(plow.step(0.5, SIZE, DOCK, true, false).is_some());
        assert!(plow.trip.as_ref().unwrap().automatic);
        assert!(plow.step(0.5, SIZE, DOCK, false, false).is_none());
    }

    #[test]
    fn automatic_runs_count_only_active_time_and_never_catch_up() {
        let mut plow = Plow::default();
        for &(auto, reduced) in &[(false, false), (true, true)] {
            for _ in 0..24_000 {
                assert_eq!(plow.step(1. / 30., SIZE, DOCK, auto, reduced), None);
            }
        }
        for _ in 0..21_599 {
            assert_eq!(plow.step(1. / 30., SIZE, DOCK, true, false), None);
        }
        // As with sleep there are no steps until the next active frame.
        plow.cancel();
        plow.step(1. / 30., SIZE, DOCK, true, false);
        assert!(plow.step(1. / 30., SIZE, DOCK, true, false).is_some());
        assert!(plow.step(1. / 30., SIZE, DOCK, true, true).is_none());
        assert!(plow.step(1. / 30., SIZE, DOCK, true, false).is_none());
        plow.start(SIZE, DOCK);
        plow.cancel();
        assert!(plow.step(1. / 30., SIZE, DOCK, false, false).is_none());
    }
}
