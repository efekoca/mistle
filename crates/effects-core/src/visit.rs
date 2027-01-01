//! A single visit, timed in active simulation seconds. Only a whole stride
//! reaches the stop pose, so the same foot starts the next stride.

mod meeting;

use crate::lane::{Lane, Track};
use crate::objects::{Desk, shelf};
use crate::star_path::{self, Stage};
use crate::visitor::petting::{self, LANTERN_AT};
use crate::visitor::{Motion, Pose, sample};
use crate::{ObjectLayer, Rect, Window};
use meeting::{LOOKED, Meeting};
use std::cell::Cell;

// Art units to screen points, including the sweeping scarf and raised lantern.
pub const SCALE: f64 = crate::visitor::RIG.scale;
pub const BACK: f64 = 41. * SCALE;
pub const FRONT: f64 = 45. * SCALE;
pub const HEIGHT: f64 = 68. * SCALE;
// Decimal screen coordinates and scaled art can differ by a few ulps at a flush edge.
const FIT_EPSILON: f64 = 1e-9;
const MIN_WIDTH: f64 = 96. * SCALE;
const STEP: f64 = petting::STEP as f64 * SCALE;
const CYCLE: f64 = 2. * STEP;
const SPEED: f64 = 35.2;
const REDUCED_SPEED: f64 = 40. / 1.5;
const BLEND: f64 = 0.25;
const SETTLE: f64 = 1.10;
const LIFT: f64 = 1.48;
const REST: f64 = 0.72;
const PAUSE: f64 = BLEND + SETTLE + LIFT + REST + BLEND;
const BLINK_PERIOD: f64 = 4.28;
const BLINK_DURATION: f64 = 0.12;
const FADE: f64 = 0.45;
// A surprise in front of windows leaves once the pointer moves this far.
const NOTICED: f64 = 3.;
pub(crate) const GAP: f64 = 72.32;
/// How far before its seat the chest of the cat is.
const CHEST: f64 = 20.;
/// How much further away than its head a hand can stroke its chin, and how far that is before its
/// seat.
const CHIN: (f64, f64) = (5.2, 12.5);
/// Hesper needs this much way to change step for a cat that has moved.
const AHEAD: f64 = 3. * CYCLE;

/// How far ahead of the greeting a cat of this size sits that Hesper strokes.
pub(crate) fn gap(size: f64) -> f64 {
    let (away, chest) = if size > petting::HEAD_HIGH.into() {
        CHIN
    } else {
        (0., CHEST)
    };
    GAP + away + chest * (size - 1.)
}

/// How far from the left end of the lane the cat has to sit for Hesper to fit in beside it, and
/// for the visit to begin at a gate.
pub(crate) fn meeting(size: f64) -> f64 {
    BACK + gap(size)
}

pub(crate) fn entrance(size: f64) -> f64 {
    meeting(size) + SPEED
}

/// The cat as a visit finds it.
#[derive(Clone, Copy, Debug)]
pub struct CatPlace {
    /// How many times as large as in its rig it is.
    pub size: f64,
    /// Where it is, with room for the steps it is taking.
    pub space: Rect,
    /// Where it waits for Hesper, unless it is in no position to.
    pub seat: Option<f64>,
}

/// The cat that Hesper has come for, at this moment.
#[derive(Clone, Copy, Debug)]
pub struct Host {
    /// How many times as large as in its rig it is.
    pub size: f64,
    pub seat: f64,
    /// The top of its head above the ground Hesper stands on, once it sits there turned to Hesper.
    pub crown: Option<[f64; 2]>,
    /// How much higher that ground is where the lantern goes, when the snow is known.
    pub ground: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Original art units. The renderer scales these about the ground anchor.
    pub pose: Pose,
    pub anchor: [f32; 2],
    pub clip: [f32; 2],
    pub on_dock: bool,
    /// Two planted sole centres and the fraction of weight on the right.
    pub support: [f32; 3],
    /// World x of a sole landing during this step, never repeated while standing.
    pub footprint: Option<f32>,
}

impl Frame {
    /// Ease in over a stride. Even on the shortest Dock the greeting is fully visible.
    pub fn opacity(&self) -> f32 {
        let x = self.anchor[0];
        let margin = (x - self.clip[0]).min(self.clip[1] - x);
        smooth((margin + 12.) / 34.)
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Lane {
    fn walkable([width, height]: [f64; 2], dock: Option<Rect>) -> Option<Self> {
        if !width.is_finite()
            || !height.is_finite()
            || width + FIT_EPSILON < MIN_WIDTH
            || height < HEIGHT
        {
            return None;
        }
        if let Some(d) = shelf(dock, height) {
            let left = d.x.max(0.);
            let right = (d.x + d.width).min(width);
            if right - left + FIT_EPSILON >= MIN_WIDTH && (HEIGHT..=height).contains(&d.y) {
                return Some(Self {
                    left,
                    right,
                    y: d.y,
                    dock: true,
                    beside: false,
                });
            }
        }
        Some(Self {
            left: 0.,
            right: width,
            y: height,
            dock: false,
            beside: false,
        })
    }

    /// The floor to the left or to the right of the Dock.
    fn beside([width, height]: [f64; 2], dock: Option<Rect>, left: bool) -> Option<Self> {
        let d = shelf(dock, height)?;
        let (left, right) = if left {
            (0., d.x)
        } else {
            (d.x + d.width, width)
        };
        Some(Self {
            left,
            right,
            y: height,
            dock: false,
            beside: true,
        })
    }

    /// The same ground with the Dock as it is now.
    fn now(self, size: [f64; 2], dock: Option<Rect>) -> Option<Self> {
        if self.beside {
            // It keeps its ends when the Dock goes away.
            Some(Self::beside(size, dock, self.left == 0.).unwrap_or(self))
        } else {
            Self::walkable(size, dock)
        }
    }

    fn band(&self) -> Rect {
        // Leave room for the hat even on a full bed of snow. Beside the Dock windows end as low as
        // its top.
        let height = match self {
            Self { beside: true, .. } => HEIGHT,
            Self { dock: true, .. } => HEIGHT + 12.,
            _ => HEIGHT + 22.,
        };
        Rect::new(
            self.left,
            self.y - height + FIT_EPSILON,
            self.length(),
            height - 2. * FIT_EPSILON,
        )
    }

    /// Whether Hesper can stand before a cat of this size that waits there.
    fn meets(&self, seat: f64, size: f64) -> bool {
        seat - meeting(size) >= self.left && seat <= self.right
    }

    fn room_for_cat(&self, seat: f64, size: f64, windows: &[Window], dock: Option<Rect>) -> bool {
        let space = Rect {
            x: seat - meeting(size),
            width: meeting(size),
            ..self.band()
        };
        let mut hidden = windows.iter().map(|w| w.frame).chain(dock);
        self.meets(seat, size) && !hidden.any(|r| r.intersects(&space))
    }

    fn clear(&self, windows: &[Window]) -> bool {
        let band = self.band();
        !windows.iter().any(|w| w.frame.intersects(&band))
    }

    fn address(
        &self,
        desk: &Desk,
        windows: &[Window],
        dock: Option<Rect>,
    ) -> Option<(f64, Destination)> {
        let center = (self.left + self.right) * 0.5;
        desk.settled_stacks(windows)
            .filter_map(|(base, radius, snowman)| {
                if (base.y + base.r - self.y).abs() > 0.01
                    || !(self.left..self.right).contains(&base.x)
                    || dock.is_some_and(|r| r.contains([base.x, base.y]))
                {
                    return None;
                }
                let x = base.x - radius - FRONT - 6.;
                let space = Rect {
                    x: x - BACK,
                    width: BACK + FRONT,
                    ..self.band()
                };
                if space.x < self.left
                    || windows
                        .iter()
                        .map(|w| w.frame)
                        .chain(dock)
                        .any(|r| r.intersects(&space))
                {
                    return None;
                }
                let distance = (base.x - center).abs();
                let (kind, score) = if snowman {
                    (Destination::Snowman, -distance)
                } else {
                    (Destination::Ball, radius)
                };
                Some((x, kind, score, distance))
            })
            .max_by(|a, b| {
                a.1.cmp(&b.1)
                    .then(a.2.total_cmp(&b.2))
                    .then(b.3.total_cmp(&a.3))
            })
            .map(|(x, kind, ..)| (x, kind))
    }

    fn greeting(&self, windows: &[Window], dock: Option<Rect>, cat: Option<Rect>) -> Option<f64> {
        let preferred = ((self.left + self.right) * 0.5 - 8. * SCALE).round();
        let band = self.band();
        let mut occupied: Vec<_> = windows
            .iter()
            .map(|w| w.frame)
            .chain(dock)
            .chain(cat)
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
            if lo <= hi + FIT_EPSILON {
                // Prefer a whole point but allow an exact subpixel fit.
                let x = if lo.ceil() <= hi.floor() {
                    preferred.clamp(lo.ceil(), hi.floor())
                } else {
                    preferred.clamp(lo, hi.max(lo))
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
    track: Track,
    automatic: bool,
    /// An unprompted visit in front of windows, watching for the user's return.
    covered: bool,
    pointer: Option<[f64; 2]>,
    ending: Option<f64>,
    stop: f64,
    /// Signed screen points from the greeting, independent of animation time.
    distance: f64,
    /// Hesper walks back through the same prints after stroking a cat.
    last_print: f32,
    /// Greeting and blink progress in authored seconds.
    pause: f64,
    blink: Option<f64>,
    elapsed: f64,
    staged: bool,
    /// When Hesper had passed the left end of the lane, and the right one.
    arrival: Option<f64>,
    departure: Option<f64>,
    stage: Option<Stage>,
    meeting: Option<Meeting>,
    /// The cat only borrows the visit to say where it is.
    host: Cell<Option<Host>>,
    /// By how much the steps are ahead of the distance, and the way over which that wears off.
    skew: [f64; 2],
}

impl Trip {
    /// The distance that the steps show.
    fn gait(&self) -> f64 {
        let [skew, way] = self.skew;
        self.distance + skew * (self.distance / way).clamp(0., 1.)
    }

    /// How far Hesper has stepped up to the cat.
    fn stepped(&self) -> f64 {
        self.meeting.as_ref().map_or(0., Meeting::stepped) * STEP
    }

    fn x(&self) -> f64 {
        self.stop + self.distance + self.stepped()
    }

    /// Goes where the cat has moved to, as long as there is way enough left.
    fn follow(&mut self, cat: Host) {
        let stop = cat.seat - gap(cat.size);
        let x = self.stop + self.distance;
        if self.distance < 0.
            && (stop - self.stop).abs() > 0.5
            && stop - x >= AHEAD
            && self.track.lane.meets(cat.seat, cat.size)
        {
            let gait = self.gait();
            (self.stop, self.distance) = (stop, x - stop);
            let ahead = (gait - self.distance + CYCLE / 2.).rem_euclid(CYCLE) - CYCLE / 2.;
            self.skew = [ahead, self.distance];
        }
    }

    /// Spends the time that the cat takes. Returns what is left of it.
    fn meet(&mut self, dt: f64, cat: Option<Host>) -> f64 {
        let Some(meeting) = self.meeting.as_mut().filter(|m| !m.over()) else {
            return dt;
        };
        let settling = (BLEND + LOOKED - self.pause).clamp(0., dt);
        self.pause += settling;
        if settling == dt {
            return 0.;
        }
        let from = [self.stop, self.track.lane.y];
        let cat = cat.map(|cat| Host {
            crown: cat
                .crown
                .map(|[x, y]| [(x - from[0]) / SCALE, (y - from[1]) / SCALE]),
            ground: cat.ground.map(|h| h / SCALE),
            ..cat
        });
        let left = meeting.step(dt - settling, cat);
        if meeting.over() && meeting.began() {
            self.pause = BLEND + SETTLE;
        }
        left
    }

    fn advance(&mut self, dt: f64, speed: f64, stretch: f64, cat: Option<Host>) {
        let approach = (-self.distance / speed).max(0.);
        // Predict arrival once. Changing speed must not restart a blink.
        let blink = self.blink.get_or_insert(-approach / stretch - BLEND - 0.42);
        *blink = (*blink + dt / stretch).rem_euclid(BLINK_PERIOD);
        if dt < approach {
            self.distance += dt * speed;
            return;
        }

        let remaining = (dt - approach) / stretch;
        if self.distance < 0. {
            // A mode switch on the approach can move a blink into the smile.
            // Defer it to the open face, including when one tick spans the lift.
            let next = (remaining - *blink).rem_euclid(BLINK_PERIOD);
            let smile = BLEND + SETTLE + 0.30;
            if next + BLINK_DURATION > smile && next < smile + 0.60 {
                *blink = (remaining - (smile + 0.60)).rem_euclid(BLINK_PERIOD);
            }
        }
        let remaining = self.meet(remaining, cat);
        let resting = remaining.min(PAUSE - self.pause);
        self.pause += resting;
        self.distance = self.distance.max(0.) + (remaining - resting) * stretch * speed;
    }

    fn motion(&self, stretch: f64) -> Motion {
        match &self.meeting {
            Some(meeting) if self.pause >= BLEND + LOOKED && !meeting.over() => meeting.motion(),
            _ => motion(self.pause, self.gait(), stretch),
        }
    }
}

/// The render thread owns one of these per display. There is no queued visit.
#[derive(Debug, Default)]
pub struct Visit(Option<Trip>);

/// Prefer open space on another active display to greeting over a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Greeting {
    Clear,
    OverWindow,
    Unavailable,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Destination {
    OverWindow,
    Open,
    Ball,
    Snowman,
    Cat,
}

#[derive(Clone, Copy)]
pub enum Arrival {
    Invited,
    Surprise { preferred: bool },
}

/// Settles the stop before the first step. Only the cat is followed after that.
pub struct Plan {
    size: [f64; 2],
    lane: Lane,
    stop: f64,
    destination: Destination,
    arrival: Arrival,
    covered: bool,
    /// The objects and the cat stand in front of the windows, where none is in Hesper's way.
    front: bool,
}

impl Plan {
    pub fn new(
        size: [f64; 2],
        dock: Option<Rect>,
        windows: &[Window],
        objects: Option<(&Desk, ObjectLayer)>,
        arrival: Arrival,
    ) -> Option<Self> {
        let lane = Lane::walkable(size, dock)?;
        let front = objects.is_some_and(|(_, layer)| layer == ObjectLayer::Front);
        let before = if front { &[] } else { windows };
        let (stop, destination) =
            if let Some(address) = objects.and_then(|(desk, _)| lane.address(desk, before, dock)) {
                address
            } else if let Some(x) = lane.greeting(windows, dock, None) {
                (x, Destination::Open)
            } else if !windows.is_empty() {
                (lane.greeting(&[], dock, None)?, Destination::OverWindow)
            } else {
                return None;
            };
        let mut plan = Self {
            size,
            lane,
            stop,
            destination,
            arrival,
            covered: false,
            front,
        };
        plan.look_for(windows);
        Some(plan)
    }

    /// Only a surprise minds the windows in its way.
    fn look_for(&mut self, windows: &[Window]) {
        self.covered =
            matches!(self.arrival, Arrival::Surprise { .. }) && !self.lane.clear(windows);
    }

    /// Goes to a cat that can wait on the lane or on the floor beside the Dock, and keeps out of
    /// the way of any other.
    pub fn meet(mut self, cat: CatPlace, windows: &[Window], dock: Option<Rect>) -> Self {
        let before = if self.front { &[] } else { windows };
        let left = dock.is_some_and(|d| cat.space.x < d.x);
        let lanes = [Some(self.lane), Lane::beside(self.size, dock, left)];
        let met = cat.seat.and_then(|seat| {
            let waits = |lane: &Lane| {
                (cat.space.y + cat.space.height - lane.y).abs() < 1.
                    && lane.room_for_cat(seat, cat.size, before, dock)
            };
            let lane = lanes.into_iter().flatten().find(waits)?;
            Some((lane, seat - gap(cat.size)))
        });
        let Some((lane, stop)) = met else {
            return self.avoid(cat.space, windows, dock);
        };
        (self.lane, self.stop, self.destination) = (lane, stop, Destination::Cat);
        self.look_for(windows);
        self
    }

    /// Reserve the cat's last stride without treating it as a covering window.
    fn avoid(mut self, cat: Rect, windows: &[Window], dock: Option<Rect>) -> Self {
        let space = Rect {
            x: self.stop - BACK,
            width: BACK + FRONT,
            ..self.lane.band()
        };
        if space.intersects(&cat) {
            let visible = if self.destination == Destination::OverWindow {
                &[][..]
            } else {
                windows
            };
            if let Some(x) = self.lane.greeting(visible, dock, Some(cat)) {
                self.stop = x;
                self.destination = self.destination.min(Destination::Open);
            }
        }
        self
    }

    pub fn priority(&self) -> impl Ord + use<> {
        (
            !self.covered,
            matches!(self.arrival, Arrival::Surprise { preferred: true }),
            self.destination,
        )
    }

    pub fn start(self) -> Visit {
        let Self {
            lane,
            stop,
            destination,
            arrival,
            covered,
            ..
        } = self;
        let automatic = matches!(arrival, Arrival::Surprise { .. });
        // Include the furthest reach of the lantern before the first visible step.
        let distance = ((stop - lane.left + FRONT) / CYCLE).ceil() * CYCLE;
        Visit(Some(Trip {
            automatic,
            covered,
            pointer: None,
            ending: None,
            track: Track::new(lane),
            stop,
            distance: -distance,
            last_print: f32::NEG_INFINITY,
            pause: 0.,
            blink: None,
            elapsed: 0.,
            // The star and gates extend beyond the band checked for windows.
            staged: !automatic
                && (lane.dock || lane.beside)
                && star_path::fits(lane.length(), lane.y)
                && stop - lane.left >= BACK + SPEED
                && lane.right - stop >= FRONT + SPEED,
            arrival: None,
            departure: None,
            stage: None,
            meeting: (destination == Destination::Cat).then(Meeting::default),
            host: Cell::default(),
            skew: [0., -1.],
        }))
    }
}

impl Visit {
    pub fn running(&self) -> bool {
        self.0.is_some()
    }

    pub fn start(&mut self, size: [f64; 2], dock: Option<Rect>, windows: &[Window]) -> Greeting {
        if self.running() {
            return Greeting::Unavailable;
        }
        let Some(plan) = Plan::new(size, dock, windows, None, Arrival::Invited) else {
            return Greeting::Unavailable;
        };
        let covered = plan.destination == Destination::OverWindow;
        *self = plan.start();
        if covered {
            Greeting::OverWindow
        } else {
            Greeting::Clear
        }
    }

    /// Whether Hesper's way leads past `x` on top of the Dock, or on the floor.
    pub fn passes(&self, x: f64, dock: bool) -> bool {
        self.0.as_ref().is_some_and(|t| {
            let lane = t.track.lane;
            lane.dock == dock && (!lane.beside || (lane.left..=lane.right).contains(&x))
        })
    }

    /// Screen-space bounding box of Hesper while visible on the lane.
    pub fn bounds(&self) -> Option<Rect> {
        let trip = self.0.as_ref()?;
        if trip.departure.is_some() {
            return None;
        }
        let x = trip.x();
        let lane = trip.track.lane;
        let x0 = (x - BACK).max(lane.left);
        let x1 = (x + FRONT).min(lane.right);
        let height = HEIGHT + if lane.dock { 12. } else { 22. };
        (x1 > x0).then(|| Rect::new(x0, lane.y - height, x1 - x0, height))
    }

    pub fn lantern_raised(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|t| t.pause >= BLEND + SETTLE + 0.30)
    }

    /// Where Hesper is, if the visit is for the cat.
    pub fn guest(&self) -> Option<f64> {
        let t = self.0.as_ref()?;
        t.meeting.as_ref().map(|_| t.x())
    }

    /// Where Hesper sets the lantern down for the cat.
    pub fn lantern(&self) -> Option<f64> {
        let t = self.0.as_ref()?;
        t.meeting
            .as_ref()
            .map(|_| t.stop + f64::from(LANTERN_AT) * SCALE)
    }

    /// The cat that Hesper has come for, for the next step.
    pub fn welcome(&self, cat: Option<Host>, windows: &[Window], dock: Option<Rect>) {
        if let Some(t) = &self.0 {
            let lane = t.track.lane;
            t.host
                .set(cat.filter(|c| lane.room_for_cat(c.seat, c.size, windows, dock)));
        }
    }

    /// Hesper strokes the cat.
    pub fn strokes(&self) -> bool {
        let meeting = self.0.as_ref().and_then(|t| t.meeting.as_ref());
        meeting.is_some_and(Meeting::strokes)
    }

    /// Hesper's hand is on its way to the cat, on the fur or on its way back.
    pub fn reaches_for_cat(&self) -> bool {
        let meeting = self.0.as_ref().and_then(|t| t.meeting.as_ref());
        meeting.is_some_and(|m| m.began() && !m.over())
    }

    pub fn automatic(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.automatic)
    }

    /// A surprise that began on a clear path and must leave if a window covers it.
    pub fn guarded(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.automatic && !t.covered)
    }

    pub fn covered(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.covered)
    }

    /// Ends a surprise in front of windows as soon as the pointer moves.
    pub fn watch(&mut self, pointer: [f64; 2]) {
        let Some(t) = self.0.as_mut().filter(|t| t.covered) else {
            return;
        };
        let [x, y] = *t.pointer.get_or_insert(pointer);
        if (pointer[0] - x).hypot(pointer[1] - y) > NOTICED {
            self.end();
        }
    }

    /// Whether no window is in the way of the visit under way.
    pub fn clear_path(&self, size: [f64; 2], dock: Option<Rect>, windows: &[Window]) -> bool {
        let lane = self.0.as_ref().and_then(|t| t.track.lane.now(size, dock));
        lane.is_some_and(|lane| lane.clear(windows))
    }

    pub fn end(&mut self) {
        if let Some(t) = &mut self.0
            && t.departure.is_none()
        {
            t.ending.get_or_insert(t.elapsed + FADE);
        }
    }

    pub fn opacity(&self, frame: &Frame) -> f32 {
        let edge = if self.stage().is_some() {
            1.
        } else {
            frame.opacity()
        };
        let Some(t) = &self.0 else { return edge };
        let left = t.ending.map_or(1., |end| (end - t.elapsed) / FADE);
        edge * smooth(left.min(t.track.shown) as f32)
    }

    pub fn cancel(&mut self) {
        self.0 = None;
    }

    /// The farewell continues briefly after the last visible pose.
    pub fn stage(&self) -> Option<Stage> {
        self.0.as_ref()?.stage
    }

    /// A missing pose during the farewell still has a stage. Use running() for the event lock.
    pub fn step(
        &mut self,
        dt: f64,
        size: [f64; 2],
        dock: Option<Rect>,
        reduced: bool,
    ) -> Option<Frame> {
        let trip = self.0.as_mut()?;
        // Follow the surface without restarting the gait.
        let ground = trip.track.lane.now(size, dock);
        let followed = ground.is_some_and(|lane| trip.track.follow(lane, dt));
        let lane = trip.track.lane;
        if !followed
            || trip.stop - BACK < lane.left - 1.
            || trip.stop + FRONT > lane.right + 1.
            || trip.ending.is_some_and(|end| trip.elapsed + dt >= end)
            || !dt.is_finite()
            || dt < 0.
        {
            self.cancel();
            return None;
        }
        let (speed, stretch) = if reduced {
            (REDUCED_SPEED, 1.5)
        } else {
            (SPEED, 1.)
        };
        trip.staged &= !reduced && star_path::fits(lane.length(), lane.y);
        let width = trip.track.began.length();
        // Add only whole strides outside the Dock so the first planted sole
        // and the phase at the greeting remain identical.
        if trip.staged && trip.elapsed == 0. && trip.stop + trip.distance + FRONT > lane.left - 23.
        {
            trip.distance -= CYCLE;
        }
        trip.elapsed += dt;
        let cat = trip.host.take().filter(|_| trip.meeting.is_some());
        if let Some(cat) = cat {
            trip.follow(cat);
        }
        let previous = trip.gait() + trip.stepped();
        if trip.departure.is_none() {
            trip.advance(dt, speed, stretch, cat);
        }
        let ahead = trip.stepped();
        let gait = trip.gait() + ahead;
        let x = trip.stop + trip.distance;
        let clip = [lane.left as f32, lane.right as f32];
        // The gates go on in their own time when Hesper stops beside one.
        let since = |end: f64, at: &mut Option<f64>| {
            let past = (x - BACK - end) / speed;
            if past >= 0. {
                at.get_or_insert(trip.elapsed - past);
            }
            at.map_or(past, |at| trip.elapsed - at)
        };
        let entered = since(lane.left, &mut trip.arrival);
        let departed = since(lane.right, &mut trip.departure);
        trip.stage = if trip.staged {
            Stage::visit(
                clip,
                lane.y as f32,
                trip.track.began.y as f32,
                trip.elapsed,
                [entered, (lane.right - x - FRONT) / speed],
                departed,
                star_path::flight_duration(width),
            )
        } else {
            None
        };
        if trip.departure.is_some() {
            if !trip.staged || departed >= star_path::farewell(width) {
                self.cancel();
            }
            return None;
        }

        let feet = x + ahead;
        let step = (gait / STEP + 1e-8).floor();
        let contact = (feet + (step + 0.5) * STEP - gait) as f32;
        let landed = step > (previous / STEP + 1e-8).floor();
        let inside = (clip[0]..clip[1]).contains(&contact);
        let footprint = if landed && inside && trip.track.landed() && contact > trip.last_print {
            trip.last_print = contact;
            Some(contact)
        } else {
            None
        };
        let mut pose = sample(trip.motion(stretch), reduced);
        if trip.meeting.is_some() {
            pose.tuck((trip.distance / SCALE) as f32);
        }
        if trip.blink.is_some_and(|phase| phase < BLINK_DURATION) {
            pose.blink();
        }
        let centre = feet + (gait / STEP).round() * STEP - gait;
        let weight = (0.5 + (feet - centre) / (6. * SCALE)).clamp(0., 1.);
        Some(Frame {
            pose,
            anchor: [x as f32, lane.y as f32],
            clip,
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
    if distance != 0. || t >= PAUSE {
        return Motion::Walk {
            distance: (distance.rem_euclid(CYCLE) / SCALE) as f32,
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

    fn pass(dock: Option<Rect>, fps: usize, reduced: bool) {
        let (size, start, stop, right, first, count) = if dock.is_some() {
            (SCREEN, -12.2, 181., 343.5, 36.1, 23)
        } else {
            ([384., 216.], -63.4, 185., 384., 12.5, 27)
        };
        let (speed, stretch) = if reduced {
            (40. / 1.5, 1.5)
        } else {
            (35.2, 1.)
        };
        let arrival = (stop - start) / speed;
        let pause = 3.8 * stretch;
        let exit = arrival + pause + (right + 37.72 - stop) / speed;
        let mut visit = Visit::default();
        visit.start(size, dock, &[]);
        let dt = 1. / fps as f64;
        let mut ticks = 0;
        let mut footprints = 0;
        let mut stationary = 0;
        let mut previous = visit.step(0., size, dock, reduced).unwrap().anchor[0];
        assert_eq!(previous, start as f32);
        let mut smiles = 0;
        let mut glints = 0;
        while let Some(frame) = visit.step(dt, size, dock, reduced) {
            ticks += 1;
            assert!(ticks < 30 * fps);
            let x = frame.anchor[0];
            assert!(x >= previous);
            let t = ticks as f64 * dt - arrival;
            let expected = stop + speed * (t - t.clamp(0., pause));
            assert_eq!(x, expected as f32);
            if x == previous {
                stationary += 1;
                assert!(frame.footprint.is_none());
            }
            previous = x;
            assert_eq!(frame.on_dock, dock.is_some());
            assert_eq!(frame.anchor[1], dock.map_or(size[1], |r| r.y) as f32);
            if let Some(sole) = frame.footprint {
                assert!(sole >= frame.clip[0] && sole < frame.clip[1]);
                // A landing crossed between samples belongs at its exact contact x.
                assert!((sole - (x + 6.9)).abs() <= (dt * speed) as f32 + 0.00005);
                assert_eq!(sole, frame.support[1]);
                assert_eq!(sole, (first + footprints as f64 * 13.8) as f32);
                footprints += 1;
            }
            smiles += usize::from(frame.pose.parts[14].tile == 20);
            let phase = (t / stretch - 0.67).rem_euclid(4.28);
            // Either adjacent frame can own a transition exactly on a tick.
            if phase.min(4.28 - phase).min((phase - 0.12).abs()) > 1e-9 {
                assert_eq!(frame.pose.parts[14].tile == 19, phase < 0.12);
            }
            glints += usize::from(frame.pose.parts[17].opacity > 0.);
            if reduced {
                assert_eq!(frame.pose.parts[2].tile, 21);
            }
            if ticks % 7 == 0 {
                visit.start(size, dock, &[]);
            }
        }
        assert_eq!(ticks + 1, (exit * fps as f64).ceil() as usize);
        assert!((stationary as f64 * dt - pause).abs() < dt * 2.1);
        assert!((smiles as f64 * dt - stretch * 0.60).abs() <= dt * 1.1);
        assert_eq!(glints == 0, reduced);
        assert_eq!(footprints, count);
        assert!(!visit.running());
    }

    fn obstacle(x: f64, y: f64, width: f64, height: f64) -> Window {
        Window {
            frame: Rect::new(x, y, width, height),
            id: 1,
            seen: 0.,
        }
    }

    const SURPRISE: Arrival = Arrival::Surprise { preferred: false };

    #[test]
    fn a_surprise_on_a_partly_covered_path_watches_for_the_user() {
        for dock in [None, DOCK] {
            let lane = Lane::walkable(SCREEN, dock).unwrap();
            for edge in [lane.left, lane.right - 1.] {
                let w = obstacle(edge, lane.band().y, 1., 0.1);
                assert_eq!(Visit::default().start(SCREEN, dock, &[w]), Greeting::Clear);
                let plan = Plan::new(SCREEN, dock, &[w], None, SURPRISE).unwrap();
                assert!(plan.start().covered());
            }
            let full = obstacle(0., 0., 384., 144.);
            let plan = Plan::new(SCREEN, dock, &[full], None, SURPRISE).unwrap();
            assert!(plan.start().covered());
            let mut visit = Plan::new(SCREEN, dock, &[], None, SURPRISE)
                .unwrap()
                .start();
            assert!(visit.automatic());
            let frame = visit.step(2., SCREEN, dock, true).unwrap();
            assert_eq!(frame.on_dock, dock.is_some());
            assert!(visit.stage().is_none());
        }
    }

    #[test]
    fn greetings_face_the_nearest_visible_snowman_and_never_chase_it() {
        use crate::objects::Saved;
        let mut desk = Desk::new(
            384.,
            144.,
            &[
                Saved {
                    x: 340.,
                    radii: vec![15., 10.],
                },
                Saved {
                    x: 210.,
                    radii: vec![16., 12., 8.],
                },
                Saved {
                    x: 110.,
                    radii: vec![24.],
                },
            ],
        );
        let plan = |desk: &Desk, windows: &[Window], arrival| {
            Plan::new(
                SCREEN,
                None,
                windows,
                Some((desk, ObjectLayer::Behind)),
                arrival,
            )
            .unwrap()
        };
        let mut visit = plan(&desk, &[], SURPRISE).start();
        let stop = visit.0.as_ref().unwrap().stop;
        assert!((stop - (210. - 16. - FRONT - 6.)).abs() < 1.);
        assert_eq!(plan(&desk, &[], Arrival::Invited).stop, stop);
        let head = obstacle(200., 78., 20., 22.);
        assert!(plan(&desk, &[head], Arrival::Invited).stop > 230.);
        // Nor does a window that they stand in front of keep Hesper away.
        let browser = obstacle(0., 0., 384., 144.);
        let front = Some((&desk, ObjectLayer::Front));
        let over = Plan::new(SCREEN, None, &[browser], front, Arrival::Invited).unwrap();
        assert_eq!(over.stop, stop);
        assert!(desk.grab([210., 128.], 0.));
        assert!(plan(&desk, &[], SURPRISE).stop > 230.);
        desk.drag([270., 50.], 0.5);
        desk.release(0.6);
        assert!(plan(&desk, &[], SURPRISE).stop > 230.);
        visit.step(1., SCREEN, None, false).unwrap();
        assert_eq!(visit.0.as_ref().unwrap().stop, stop);
    }

    #[test]
    fn the_largest_settled_ball_must_share_the_lane_and_leave_room_to_its_left() {
        use crate::objects::Saved;
        let mut desk = Desk::new(
            384.,
            144.,
            &[
                Saved {
                    x: 16.,
                    radii: vec![14., 9.],
                },
                Saved {
                    x: 138.,
                    radii: vec![8.],
                },
                Saved {
                    x: 260.,
                    radii: vec![18.],
                },
            ],
        );
        let plan = |desk: &Desk, dock| {
            Plan::new(
                SCREEN,
                dock,
                &[],
                Some((desk, ObjectLayer::Behind)),
                SURPRISE,
            )
            .unwrap()
        };
        let target = |desk: &Desk| 260. - desk.balls().last().unwrap().axes()[0] - FRONT - 6.;
        assert_eq!(plan(&desk, None).stop, target(&desk));
        assert_eq!(plan(&desk, DOCK).stop, 181.);
        desk.step_on_desktop(0.1, DOCK, &[]);
        assert_eq!(plan(&desk, DOCK).stop, target(&desk));
    }

    #[test]
    fn ending_a_walk_or_greeting_fades_once_without_restarting() {
        for seconds in [4., 8.] {
            let mut visit = Visit::default();
            visit.start(SCREEN, None, &[]);
            visit.step(seconds, SCREEN, None, false).unwrap();
            visit.end();
            let frame = visit.step(FADE / 2., SCREEN, None, false).unwrap();
            assert!((visit.opacity(&frame) - 0.5).abs() < 1e-6);
            visit.end();
            assert!(visit.step(FADE / 2. + 0.01, SCREEN, None, false).is_none());
            assert!(!visit.running());
            assert!(visit.stage().is_none());
        }
    }

    #[test]
    fn the_greeting_uses_the_nearest_clear_space_in_either_direction() {
        let stop = |windows: &[Window]| {
            let mut visit = Visit::default();
            visit.start(SCREEN, None, windows);
            visit.0.map(|trip| trip.stop)
        };
        assert_eq!(stop(&[obstacle(0., 0., 384., 59.44)]), Some(185.));
        let middle = obstacle(140.5, 70., 55., 70.);
        let left = obstacle(-30., 80., 150., 100.);
        let right = obstacle(230., 90., 160., 54.);
        assert_eq!(stop(&[middle]), Some(234.));
        assert_eq!(stop(&[middle, right]), Some(99.));
        assert_eq!(stop(&[right, middle]), Some(99.));
        assert_eq!(stop(&[left, middle, right]), Some(185.));
        // Only the top of the hat overlaps the window on deep snow.
        let mut visit = Visit::default();
        assert_eq!(
            visit.start(SCREEN, None, &[obstacle(0., 0., 384., 59.45)]),
            Greeting::OverWindow
        );
    }

    #[test]
    fn the_greeting_respects_dock_edges_and_the_full_lantern_reach() {
        let mut visit = Visit::default();
        // The remaining 79.12 points leave no room to round the anchor.
        visit.start(SCREEN, DOCK, &[obstacle(32.5, 0., 231.88, 94.)]);
        assert_eq!(visit.0.as_ref().unwrap().stop, 302.1);
        visit.cancel();
        for window in [
            obstacle(32.5, 0., 231.89, 94.),
            obstacle(0., 0., 384., 19.45),
        ] {
            assert_eq!(visit.start(SCREEN, DOCK, &[window]), Greeting::OverWindow);
            assert_eq!(visit.0.as_ref().unwrap().stop, 181.);
            visit.cancel();
        }
        let edges = [obstacle(0., 0., 384., 19.44), obstacle(0., 94., 384., 50.)];
        assert_eq!(visit.start(SCREEN, DOCK, &edges), Greeting::Clear);
        assert_eq!(visit.0.as_ref().unwrap().stop, 181.);
    }

    #[test]
    fn a_dock_too_small_to_walk_on_still_masks_the_floor() {
        let mut visit = Visit::default();
        let dock = Some(Rect::new(148., 76., 88., 68.));
        visit.start(SCREEN, dock, &[]);
        let trip = visit.0.as_ref().unwrap();
        assert!(!trip.track.lane.dock);
        assert_eq!(trip.stop, 106.);
        visit.cancel();

        // Only the gap occupied by the Dock would fit.
        let windows = [obstacle(0., 64., 148., 80.), obstacle(236., 64., 148., 80.)];
        assert_eq!(visit.start(SCREEN, dock, &windows), Greeting::OverWindow);
        assert_eq!(visit.0.as_ref().unwrap().stop, 106.);
        visit.cancel();

        let side = Some(Rect::new(0., 0., 64., 144.));
        visit.start([160., 144.], side, &[]);
        assert_eq!(visit.0.as_ref().unwrap().stop, 102.);
        visit.cancel();
        assert_eq!(
            visit.start([140., 144.], side, &windows),
            Greeting::Unavailable
        );
        assert!(!visit.running());
    }

    #[test]
    fn visits_keep_the_same_footfalls_and_one_greeting_at_all_frame_rates() {
        for dock in [None, DOCK] {
            for fps in [15, 20, 30, 60] {
                for reduced in [true, false] {
                    pass(dock, fps, reduced);
                }
            }
        }
    }

    #[test]
    fn both_soles_stay_over_their_world_contacts_through_the_stride() {
        for (reduced, speed, pause) in [(false, 35.2, 3.8), (true, 40. / 1.5, 5.7)] {
            let mut visit = Visit::default();
            visit.start(SCREEN, None, &[]);
            let mut frame = visit
                .step(248.4 / speed + pause, SCREEN, None, reduced)
                .unwrap();
            for (boot, contact) in [(10, 191.9), (7, 205.7)] {
                assert_eq!(frame.support[1], contact);
                for i in 0..=128 {
                    if i > 0 {
                        frame = visit
                            .step(13.8 / (128. * speed), SCREEN, None, reduced)
                            .unwrap();
                    }
                    // Sole centre (40, 65) relative to the boot tile at (34, 54).
                    let part = frame.pose.parts[boot];
                    let [c, s] = part.rotation;
                    let sole = frame.anchor[0] + 0.92 * (part.origin[0] + 6. * c - 11. * s);
                    // The authored curve deviates by at most 0.34401 art units.
                    assert!((sole - contact).abs() < 0.317, "{boot} at {i}: {sole}");
                    let [left, right, weight] = frame.support;
                    assert!((right - left - 13.8).abs() < 0.00005);
                    assert!(
                        (left == contact && weight <= 0.5) || (right == contact && weight >= 0.5)
                    );
                }
            }
        }
    }

    #[test]
    fn weight_transfers_across_six_scaled_art_units() {
        let mut visit = Visit::default();
        visit.start(SCREEN, None, &[]);
        let mut frame = visit
            .step((248.4 - 1.38) / 35.2, SCREEN, None, false)
            .unwrap();
        assert_eq!(frame.support, [178.1, 191.9, 0.15625]);
        frame = visit.step(1.38 / 35.2 + 1., SCREEN, None, false).unwrap();
        assert_eq!(frame.support, [178.1, 191.9, 0.5]);
        assert_eq!(frame.footprint, Some(191.9));
        frame = visit.step(2.8 + 1.38 / 35.2, SCREEN, None, false).unwrap();
        assert_eq!(frame.support, [178.1, 191.9, 0.84375]);
        assert_eq!(frame.footprint, None);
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
                        let switched = visit.step(0., size, None, !reduced).unwrap();
                        assert_eq!(switched.pose.parts[14].tile, 19);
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
        let mut previous = -63.4;
        let mut last_foot: Option<f32> = None;
        for i in 0..1000 {
            let dt = [1. / 15., 1. / 60., 1. / 20., 1. / 30.][i % 4];
            let reduced = i % 10 < 5;
            let Some(frame) = visit.step(dt, SCREEN, None, reduced) else {
                break;
            };
            let speed = if reduced { 40. / 1.5 } else { 35.2 };
            assert!((0.0..=(dt * speed) as f32 + 0.00005).contains(&(frame.anchor[0] - previous)));
            previous = frame.anchor[0];
            if let Some(foot) = frame.footprint {
                if let Some(last) = last_foot {
                    assert!((foot - last - 13.8).abs() < 0.00005);
                }
                last_foot = Some(foot);
            }
        }
        assert!((421.72 - 35.2 / 15.0..421.72).contains(&previous));
        assert!(!visit.running());
    }

    #[test]
    fn mode_changes_preserve_walk_and_lift_phase_and_carry_time_past_both_boundaries() {
        let mut visit = Visit::default();
        visit.start(SCREEN, None, &[]);
        let mut step = |dt, reduced| visit.step(dt, SCREEN, None, reduced).unwrap();
        let walk = step(2., false);
        let slower = step(0., true);
        assert_eq!(walk.anchor[0], 7.);
        assert_eq!(walk.anchor, slower.anchor);
        assert_eq!(walk.support, slower.support);
        assert_eq!(walk.pose.parts[10].origin, slower.pose.parts[10].origin);

        // 178 points to go, then 1.55 authored seconds into the greeting.
        let lift = step(6.675 + 1.55 * 1.5, true);
        assert_eq!(lift.anchor[0], 185.);
        assert_eq!(lift.footprint, Some(191.9));
        let expected = sample(Motion::Lift { seconds: 0.20 }, false);
        for frame in [lift, step(0., false)] {
            assert_eq!(frame.pose.parts[1].rotation, expected.parts[1].rotation);
        }
        assert_eq!(step(0.2, false).pose.parts[14].tile, 20);
        let leaving = step(2.05 * 1.5 + 0.15, true);
        assert_eq!(leaving.anchor[0], 189.);
        assert_eq!(leaving.footprint, None);

        let mut single = Visit::default();
        single.start(SCREEN, None, &[]);
        let through = single.step(9.315 + 5.7 + 0.15, SCREEN, None, true).unwrap();
        assert_eq!(through.anchor, leaving.anchor);
        assert_eq!(through.support, leaving.support);
        assert_eq!(through.pose.parts[10].origin, leaving.pose.parts[10].origin);
    }

    #[test]
    fn dock_reflow_keeps_the_visit_in_step_until_support_is_lost() {
        let size = [1512., 982.];
        let dock = |left, y| Some(Rect::new(left, y, 1512. - 2. * left, 982. - y));
        let mut visit = Visit::default();
        visit.start(size, dock(62., 897.), &[]);
        for (i, (left, y)) in [(48., 898.), (46., 901.), (48., 898.), (62., 897.)]
            .into_iter()
            .enumerate()
        {
            let frame = visit.step(0.25, size, dock(left, y), false).unwrap();
            assert!(frame.on_dock);
            assert_eq!(frame.anchor[1], y as f32);
            let expected = 3.8 - CYCLE as f32 + (i + 1) as f32 * 8.8;
            assert!((frame.anchor[0] - expected).abs() < 0.001);
        }
        assert!(visit.step(0.25, size, dock(62., 925.), false).is_none());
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
        let sunk = Some(Rect::new(32.5, 100., 311., 44.));
        assert!(visit.step(0.01, SCREEN, sunk, false).is_none());
        assert!(visit.step(0.01, SCREEN, DOCK, false).is_none());
        visit.start(SCREEN, None, &[]);
        visit.cancel();
        assert!(visit.step(0.01, SCREEN, None, false).is_none());
    }

    #[test]
    fn the_floor_and_the_visible_dock_share_the_scaled_minimum_size() {
        let mut visit = Visit::default();
        for size in [[88.31, 100.], [100., 62.55], [f64::NAN, 100.]] {
            visit.start(size, None, &[]);
            assert!(!visit.running());
        }
        visit.start([88.32, 62.56], None, &[]);
        assert!(visit.running());
        for (width, y, supported) in [
            (88.32, 62.56, true),
            (88.31, 62.56, false),
            (88.32, 62.55, false),
        ] {
            let dock = Some(Rect::new(-10., y, width + 10., 144. - y));
            assert_eq!(Lane::walkable(SCREEN, dock).unwrap().dock, supported);
        }
    }

    #[test]
    fn a_surprise_needs_the_band_above_the_dock_free_of_windows() {
        // A 14-inch laptop: menu bar under the notch, Dock along the bottom.
        let size = [1512., 982.];
        let dock = Some(Rect::new(456., 912., 600., 70.));
        let window = |x, y, width, height| Window {
            id: 1,
            frame: Rect::new(x, y, width, height),
            seen: 0.,
        };
        let zoomed = window(0., 33., 1512., 879.);
        let left_half = window(0., 33., 756., 879.);
        let near_dock = window(300., 120., 900., 742.);
        let above = window(200., 100., 800., 500.);
        let beside = window(0., 33., 450., 879.);
        let clear = |dock, windows: &[Window]| {
            let mut visit = Visit::default();
            visit.start(size, dock, &[]);
            visit.clear_path(size, dock, windows)
        };
        assert!(!clear(dock, &[zoomed]));
        assert!(!clear(dock, &[left_half]));
        assert!(!clear(dock, &[near_dock]));
        assert!(clear(dock, &[above]));
        assert!(clear(dock, &[beside]));
        assert!(!clear(None, &[above, zoomed]));
    }

    #[test]
    fn a_covered_surprise_walks_in_front_and_leaves_when_the_pointer_moves() {
        let surprise = Arrival::Surprise { preferred: false };
        let window = Window {
            id: 1,
            frame: Rect::new(0., 0., 384., 94.),
            seen: 0.,
        };
        let covered = Plan::new(SCREEN, DOCK, &[window], None, surprise).unwrap();
        let open = Plan::new(SCREEN, DOCK, &[], None, surprise).unwrap();
        assert!(open.priority() > covered.priority());
        assert!(open.start().guarded());
        let mut visit = covered.start();
        assert!(visit.covered() && !visit.guarded());
        visit.watch([10., 10.]);
        visit.watch([12., 11.]);
        for _ in 0..20 {
            assert!(visit.step(0.1, SCREEN, DOCK, false).is_some());
        }
        visit.watch([20., 10.]);
        let mut steps = 0;
        while visit.step(0.1, SCREEN, DOCK, false).is_some() {
            steps += 1;
            assert!(steps < 5);
        }
        assert!(!visit.running());
    }
}
