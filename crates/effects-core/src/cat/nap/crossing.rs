//! The way to a box that is far off, beyond an end of the Dock or with little room beside it.
use super::*;
use crate::{
    Rect,
    objects::{Desk, support_moved},
};

/// The longest way, which takes her a minute and a half.
const FAR: f64 = 2600.;
/// How much closer to the box than usual she can leap in from, and how close to an end of the
/// ground she can turn there. Her tail may hang over it.
const NEARER: f64 = SLACK - 0.5;
const CRAMPED: f64 = 34.;
/// How high she passes over the Dock, and on her way from there into the box.
const CLEARANCE: f64 = 12.;
const CLEARANCE_IN: f64 = 20.;
/// How far from its end she lands on the Dock.
const UP: f64 = 52.;

/// A leap over an end of the Dock.
#[derive(Clone, Copy)]
struct Bound {
    off: f64,
    on: f64,
    span: [f64; 2],
    /// There is no room for her between the Dock and the box, so she comes down in it.
    into_box: bool,
}

#[derive(Clone, Copy)]
pub(in crate::cat) struct Trip {
    screen: [f64; 2],
    dock: Rect,
    box_x: f64,
    /// It is not far, with no more than one end of the Dock on the way.
    pub(super) close: bool,
    /// Where she leaps into the box from its own ground.
    beside: f64,
    next: Option<Bound>,
    last: Option<Bound>,
}

fn no_dock([_, floor]: [f64; 2]) -> Rect {
    Rect::new(0., floor, 0., 0.)
}

fn surface(width: f64, dock: Rect) -> Surface {
    Surface {
        floor: [0., width],
        dock: Some([dock.x, dock.x + dock.width]),
        turn_margin: REACH,
    }
}

/// A larger cat takes a lower Dock in her stride too.
fn climbs(dock: Rect, floor: f64, size: f64) -> bool {
    dock.width >= 2. * REACH && (40. / size.max(1.)..=100.).contains(&(floor - dock.y))
}

/// How far from an end of the Dock she comes down beside it. Her tail trails low on the way, so
/// there is a little more room at tall Docks.
fn down(height: f64) -> f64 {
    if height > 85. { 61. } else { 56. }
}

/// How far the middle of the box has to be from both ends of its ground for a cat of this `size` to
/// use it from wherever she is, all in screen points.
pub(crate) fn box_room(ground: [f64; 2], dock: Option<Rect>, floor: f64, size: f64) -> [f64; 2] {
    let before = LEAP[0] - NEARER;
    let ends = dock.map(|dock| [dock.x, dock.x + dock.width]);
    let step = dock.map(|dock| (dock.scaled(1. / size), floor / size));
    let step = step.filter(|&(dock, floor)| climbs(dock, floor, size));
    let room = match step.zip(ends) {
        None => [before + CRAMPED, CLEAR + REACH],
        Some((_, ends)) if ground == ends => [before + REACH, CLEAR + UP],
        // From the end of the Dock she can come down in it.
        Some((_, ends)) if ground[0] == ends[1] => [0., CLEAR + REACH],
        Some(((dock, floor), _)) => [before + REACH, CLEAR + down(floor - dock.y)],
    };
    room.map(|v| v * size)
}

/// How far she would fall in the time that a leap over a step of this height takes.
fn arc(height: f64, clearance: f64) -> f64 {
    (clearance.sqrt() + (height + clearance).sqrt()).powi(2)
}

fn seconds(arc: f64) -> f64 {
    (2. * arc / PULL).sqrt()
}

impl Trip {
    pub(super) fn plan(
        screen: [f64; 2],
        dock: Option<Rect>,
        x: f64,
        [box_x, y]: [f64; 2],
        size: f64,
    ) -> Option<Self> {
        let [width, floor] = screen;
        let dock = dock.unwrap_or(no_dock(screen));
        let height = floor - dock.y;
        let [a, b] = [dock.x, dock.x + dock.width];
        let surface = surface(width, dock);
        let (from, above) = surface.span(x, REACH);
        let (to, on_dock) = surface.span(box_x, REACH);
        if (y - if on_dock { dock.y } else { floor }).abs() >= 0.5 || box_x + CLEAR + REACH > to[1]
        {
            return None;
        }
        let usual = box_x - LEAP[0];
        let beside = usual.max(to[0] + REACH).min(usual + NEARER);
        let mut trip = Self {
            screen,
            dock,
            box_x,
            close: from == to && (x - beside).abs() < NEAR,
            beside,
            next: None,
            last: None,
        };
        if from == to && beside >= to[0] + CRAMPED {
            return ((x - beside).abs() <= FAR).then_some(trip);
        }
        if !climbs(dock, floor, size) {
            return None;
        }
        let lands = |span, on: f64| fits(span, on, REACH) && (on - box_x).abs() >= CLEAR;
        let mut travel = 0.;
        let mut at = x;
        if !above {
            let right = from[0] < a;
            let (edge, sign) = if right { (a, 1.) } else { (b, -1.) };
            // At tall Docks her nose reaches the corner before the forepaws clear it.
            let back = 64. + 0.6 * (height - 80.).max(0.);
            let off = edge - sign * back;
            let on = edge + sign * UP;
            if !fits(from, off, REACH) || !lands([a, b], on) {
                return None;
            }
            trip.next = Some(Bound {
                off,
                on,
                span: [a, b],
                into_box: false,
            });
            travel += (at - off).abs() + (off - on).abs();
            at = on;
        }
        let mut into_box = false;
        if !on_dock {
            let right = to[0] >= b;
            let (edge, sign) = if right { (b, 1.) } else { (a, -1.) };
            let far = down(height);
            into_box = right && usual + NEARER < edge + far;
            let on = if into_box {
                box_x + SEAT[0]
            } else if right && beside - edge <= 90. {
                edge + (beside - edge).clamp(far, 73.)
            } else {
                edge + sign * far
            };
            // Up there only to get into a box that leaves no room beside it.
            let off = if from == to { at } else { edge - sign * 40. };
            if !into_box && !lands(to, on) || !fits([a, b], off, 40.) {
                return None;
            }
            let down = Some(Bound {
                off,
                on,
                span: to,
                into_box,
            });
            if trip.next.is_some() {
                trip.last = down;
            } else {
                trip.next = down;
            }
            travel += (at - off).abs() + (off - on).abs();
            at = on;
        }
        if !into_box {
            if !fits(to, beside, REACH) {
                return None;
            }
            travel += (at - beside).abs();
        }
        trip.close |= trip.last.is_none() && travel < NEAR;
        (travel <= FAR).then_some(trip)
    }

    /// The Dock and the screen are still as she knew them.
    fn holds(&self, screen: [f64; 2], dock: Option<Rect>) -> bool {
        let dock = dock.unwrap_or(no_dock(screen));
        screen == self.screen
            && [dock.x, dock.width] == [self.dock.x, self.dock.width]
            && !support_moved(true, dock.y - self.dock.y)
    }

    pub(in crate::cat) fn spot(self) -> f64 {
        self.next.map_or(self.beside, |bound| bound.off)
    }

    /// Whether a cat at `x` is there, and whether she faces right on her way or for the leap.
    pub(super) fn start(&self, x: f64) -> (bool, bool) {
        let dx = self.spot() - x;
        let there = match self.next {
            Some(_) => dx.abs() <= walk::SLACK,
            None => (self.box_x - LEAP[0] - x).abs() <= SLACK,
        };
        let right = if there {
            self.next.is_none_or(|bound| bound.on > bound.off)
        } else {
            dx > 0.
        };
        (there, right)
    }

    fn height(&self) -> f64 {
        self.screen[1] - self.dock.y
    }

    /// Her next leap ends in the box.
    fn ends_in_box(&self) -> bool {
        self.next.is_some_and(|bound| bound.into_box)
    }

    fn arc(&self) -> f64 {
        if self.ends_in_box() {
            arc(self.height() - SEAT[1], CLEARANCE_IN)
        } else {
            arc(self.height(), CLEARANCE)
        }
    }

    /// The leap over the rim from the end of the Dock.
    pub(super) fn descent(&self) -> Descent {
        Descent {
            from: self.height(),
            arc: self.arc(),
        }
    }
}

impl Frame<'_> {
    /// The airborne part of a leap across a Dock end, on the clock of the inward hop.
    pub fn vault_progress(&self) -> Option<f64> {
        let f = IN.flown(self.local_ms);
        (self.state == Vault && f > 0. && f < 1.).then_some(f)
    }

    /// The two takes share their poses in flight.
    pub fn vault_pose(&self) -> (State, f64) {
        let f = IN.flown(self.local_ms);
        if f < 0.45 {
            (Hop, self.local_ms)
        } else {
            let recovery = (self.local_ms - IN.air[1]).max(0.);
            (
                HopOut,
                OUT.air[0] + (OUT.air[1] - OUT.air[0]) * f + recovery,
            )
        }
    }

    pub fn vault_height(&self, height: f64) -> Option<f64> {
        let f = self.vault_progress()?;
        let along = if self.on_dock { 1. - f } else { f };
        Some(height * along + arc(height, CLEARANCE) * f * (1. - f))
    }
}

impl CatSchedule {
    /// Offers her a resting box, and looks after the way to it once she is on it.
    pub fn look_for_box(&mut self, desk: &Desk, screen: [f64; 2], dock: Option<Rect>, free: bool) {
        self.nap.offer = None;
        let base = desk.resting_cozy_box().map(|at| at.map(|v| v / self.size));
        let plan = || {
            let ground = surface(screen[0], dock.unwrap_or(no_dock(screen)));
            Trip::plan(screen, dock, self.x + self.pushed(ground), base?, self.size)
        };
        if let Some(was) = self.nap.trip {
            if self.state == Hop {
                if !was.holds(screen, dock) {
                    self.stay_out();
                }
                return;
            }
            let flying = self.vault_airborne();
            // An app that opens on the way moves the ends of the Dock.
            let trip = if flying || was.holds(screen, dock) {
                Some(was)
            } else {
                plan()
            };
            let trip = trip.filter(|trip| free && base.is_some_and(|[x, _]| x == trip.box_x));
            let Some(trip) = trip else {
                return self.give_up_trip();
            };
            // She goes on looking if it is still the same leap from there.
            let leap = |trip: Trip| trip.next.map(|bound| bound.into_box);
            let there = trip.start(self.x) == (true, self.facing == Facing::Right);
            if self.takes_aim() && !flying && !(there && leap(trip) == leap(was)) {
                self.enter(Stand);
            }
            self.nap.trip = Some(trip);
        } else if free
            && !self.nap.sleepy
            && !self.nap.inside
            && matches!(self.state, Sit | Petted | Loaf | LieDown | Sleep)
        {
            self.nap.offer = plan();
        }
    }

    /// The support changes under a leap. The ordinary fall takes over where she is drawn then.
    pub fn lost_crossing(&self, screen: [f64; 2], dock: Option<Rect>) -> bool {
        let trip = self.nap.trip.filter(|_| self.vault_airborne());
        trip.is_some_and(|trip| !trip.holds(screen, dock))
    }

    pub fn vault_airborne(&self) -> bool {
        self.state == Vault && self.marker == 0 && self.clock.elapsed > IN.air[0]
    }

    pub(in crate::cat) fn vault_landing(&self) -> Option<f64> {
        self.vault_airborne().then_some(self.nap.trip?.next?.on)
    }

    pub(in crate::cat) fn give_up_trip(&mut self) {
        self.nap.sleepy = false;
        if self.vault_airborne() {
            return;
        }
        self.nap.trip = None;
        self.stopping = true;
        if matches!(self.state, Start | Walk) || self.takes_aim() {
            self.enter(Stand);
        }
    }

    /// At an end of the Dock, until her paws leave the ground.
    fn takes_aim(&self) -> bool {
        self.state == Peer || self.state == Vault && self.marker == 0
    }

    pub(in crate::cat) fn approach_edge(&mut self, trip: Trip) {
        let (there, right) = trip.start(self.x);
        if trip.next.is_none() && self.way_out().is_none() {
            self.enter(StandToSit);
        } else if right != (self.facing == Facing::Right) {
            // At the end of the Dock her tail may hang over it.
            let turns = self.can_turn() || there && !self.nap.inside;
            self.enter(if turns { Turn } else { StandToSit });
        } else if there {
            self.enter(Peer);
        } else {
            self.start_walk((trip.spot() - self.x).abs());
        }
    }

    pub(in crate::cat) fn at_edge(&self) -> bool {
        self.nap.trip.is_some_and(|trip| trip.next.is_some())
    }

    pub(in crate::cat) fn leap_off(&mut self) {
        let trip = self.nap.trip.unwrap();
        if trip.ends_in_box() {
            self.set_box(Some(trip.box_x), true);
            self.enter(Hop);
        } else {
            self.enter(Vault);
        }
    }

    /// What comes after the flight in the clip of a leap.
    pub(in crate::cat) fn recovery(&self) -> Ms {
        self.timing.clip(self.state).duration[0] - IN.air[1] as Ms
    }

    /// The clip with its flight as long as this leap takes.
    pub(in crate::cat) fn flight_ms(&self) -> Ms {
        let air = 1000. * seconds(self.nap.trip.unwrap().arc());
        IN.air[0] as Ms + air.round() as Ms + self.recovery()
    }

    pub(in crate::cat) fn flight_time(&self) -> f64 {
        let elapsed = self.clock.elapsed;
        let contact = (self.clock.duration - self.recovery()) as f64;
        if elapsed <= IN.air[0] {
            elapsed
        } else if elapsed >= contact {
            IN.air[1] + elapsed - contact
        } else {
            IN.air[0] + (IN.air[1] - IN.air[0]) * (elapsed - IN.air[0]) / (contact - IN.air[0])
        }
    }

    pub(in crate::cat) fn vault_offset(&self) -> f64 {
        self.vault_landing()
            .map_or(0., |on| (on - self.x) * IN.flown(self.flight_time()))
    }

    pub(in crate::cat) fn touch_down(&mut self) {
        let mut trip = self.nap.trip.unwrap();
        let bound = trip.next.unwrap();
        self.move_by(bound.on - self.x);
        self.span = bound.span;
        self.dock = !self.dock;
        self.limits = [f64::NEG_INFINITY, f64::INFINITY];
        trip.next = trip.last.take();
        if trip.next.is_none() && self.nap.sleepy {
            self.set_box(Some(trip.box_x), true);
        }
        if let Some(event) = self.nap.after_landing.take() {
            self.direct(&[event], surface(trip.screen[0], trip.dock));
        }
        self.nap.trip = self.nap.sleepy.then_some(trip);
    }
}

#[cfg(test)]
mod tests;
