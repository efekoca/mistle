//! Out of the snowplow's way: up the tree, the side of a window or of the screen.
//! The schedule times the run and the climb. Where the edge is comes from here.
use super::*;
use effects_core::{
    cat::{Refuge, STROKE_MS, strain},
    objects::Flank,
};

/// Heights over the lane at which to catch hold, best first.
const HOLDS: [f64; 3] = [60., 46., 32.];
/// Hanging this high, the cat clears the plow's roof.
const CLEAR: f64 = 100.;
/// Points up the edge per stroke, and what the cat takes up above and out from its last hold.
const STROKE: f64 = 26.;
const HEAD: f64 = 24.;
const BODY: f64 = 40.;
/// The first hold may be this far below the lower end of the edge.
const BELOW: f64 = 8.;
/// Distances of the leap from the edge, best first.
const REACHES: [f64; 9] = [85., 78., 92., 71., 99., 64., 106., 57., 112.];
/// The hind paws push off this far from the end of the lane at the latest.
const TAKEOFF: f64 = 14.;
/// The farthest run, and the farthest one towards the plow.
const RUN: f64 = 900.;
const TOWARDS: f64 = 350.;
/// The plow's distance when a cat that is up on its paws at last starts to run.
const NOTICE: f64 = 140.;
const NARROW: f64 = 30.;
/// The cat waits this long after the plow has gone past, then lands this far from the edge.
const WAIT_MS: u64 = 600;
const LANDING: f64 = 52.;
/// The leap in milliseconds: the push ends, the forepaws catch hold, the clip ends.
const PUSH: f64 = 120.;
const GRAB: f64 = 300.;
pub(super) const LEAP: f64 = 400.;

#[derive(Clone, Copy)]
pub(super) struct Lane {
    pub(super) span: [f64; 2],
    pub(super) y: f64,
    pub(super) dock: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Tree,
    Window(u32),
    Screen,
}

#[derive(Clone, Copy)]
struct Wall {
    edge: Edge,
    /// The way the cat faces it.
    side: Facing,
    hold: [f64; 2],
    slope: f64,
    strokes: u8,
}

#[derive(Clone, Copy)]
pub(super) struct Flight {
    wall: Wall,
    leap: f64,
    /// The lane it leaps from, which can go away under it.
    takeoff: f64,
    /// The edge as last seen, to follow it.
    origin: [f64; 2],
    plow_seen: bool,
    clear_since: Option<u64>,
}

/// What the drawing needs to turn the pose upright on the edge.
#[derive(Clone, Copy)]
pub(super) struct Grip {
    hold: [f32; 2],
    up: [f32; 2],
    strokes: f32,
    turn: f32,
    takeoff: f32,
}

impl Wall {
    /// The holds on an edge that crosses the lane at `foot` and can be climbed between `low` and
    /// `high`, heights over the lane.
    fn holds(
        edge: Edge,
        side: Facing,
        foot: f64,
        slope: f64,
        [low, high]: [f64; 2],
        lane: Lane,
    ) -> impl Iterator<Item = Self> {
        let stroke = STROKE * slope.atan().cos();
        HOLDS.into_iter().filter_map(move |height| {
            let x = foot + side.sign() * slope * height;
            let strokes = ((high - HEAD - height) / stroke).floor().min(3.);
            let over_lane = (lane.span[0]..=lane.span[1]).contains(&x);
            (low <= height + BELOW
                && strokes >= 1.
                && (!over_lane || height + strokes * stroke >= CLEAR))
                .then_some(Self {
                    edge,
                    side,
                    hold: [x, lane.y - height],
                    slope,
                    strokes: strokes as u8,
                })
        })
    }

    fn tree(flank: Flank, side: Facing, lane: Lane) -> impl Iterator<Item = Self> {
        let [x, base] = flank.base;
        let half = flank.half - flank.slope * (base - lane.y);
        Self::holds(
            Edge::Tree,
            side,
            x - side.sign() * half,
            flank.slope,
            flank.branches.map(|h| lane.y - base + h),
            lane,
        )
    }

    fn up(self) -> [f64; 2] {
        let (sin, cos) = self.slope.atan().sin_cos();
        [self.side.sign() * sin, -cos]
    }

    fn top(self) -> [f64; 2] {
        let up = self.up();
        std::array::from_fn(|i| self.hold[i] + up[i] * STROKE * f64::from(self.strokes))
    }

    /// Whether an edge that ends at these heights on the screen still has every hold, give or
    /// take a point.
    fn fits(self, [low, high]: [f64; 2]) -> bool {
        self.hold[1] <= low + BELOW + 1. && self.top()[1] - HEAD >= high - 1.
    }

    /// The strip along the edge from the last hold down to the first, `out` points wide.
    fn strip(self, out: f64) -> Rect {
        let [a, b] = [self.hold[0], self.top()[0]];
        let near = a.min(b).min(a - self.side.sign() * out);
        let far = a.max(b).max(a - self.side.sign() * out);
        let y = self.top()[1] - HEAD;
        Rect::new(near - 1., y, far - near + 2., self.hold[1] - y)
    }
}

impl Flight {
    pub(super) fn grip(self) -> Grip {
        let wall = self.wall;
        let lean = wall.slope.atan().to_degrees();
        Grip {
            hold: wall.hold.map(|v| v as f32),
            up: wall.up().map(|v| v as f32),
            strokes: wall.strokes.into(),
            turn: (wall.side.sign() * (lean - 90.)) as f32,
            takeoff: self.takeoff as f32,
        }
    }
}

impl Cat {
    /// The best edge to run for, once it is time to run.
    pub(super) fn find_refuge(
        &self,
        snow: &Snow,
        view: View<'_>,
        plow: &Plow,
        lane: Lane,
        from: f64,
    ) -> Option<(Refuge, Flight)> {
        self.drawing.preview_frame()?;
        let [tip, speed] = plow.approach()?;
        let ahead = from - tip;
        let mut best: Option<(f64, bool, Refuge, Flight)> = None;
        let mut consider = |holds: &mut dyn Iterator<Item = Wall>| {
            let Some((wall, leap)) = holds
                .filter(|&wall| self.in_sight(snow, view, wall))
                .find_map(|wall| Some((wall, leap(wall, lane, from)?)))
            else {
                return;
            };
            let refuge = Refuge {
                leap,
                strokes: wall.strokes,
            };
            let Some([alarm, run]) = self.schedule.escape_ms(refuge) else {
                return;
            };
            let [alarm, run] = [alarm, run].map(|ms| ms as f64 / 1000.);
            let up = tip + speed * (alarm + run);
            let spare = wall.hold[0] - up;
            let spare = if lane.span[1] < wall.hold[0] {
                f64::INFINITY
            } else {
                spare
            };
            let way = (leap - from).abs();
            let away = leap > from;
            let left = ahead - speed * alarm;
            if spare < 20. || (away && left < NARROW) || (!away && way > TOWARDS) {
                return;
            }
            let now = !away || left <= NOTICE || spare < 60.;
            let cost = way * if wall.edge == Edge::Tree { 0.62 } else { 1. }
                + if away { 0. } else { 2. * RUN };
            if best.is_none_or(|(least, ..)| cost < least) {
                let flight = Flight {
                    wall,
                    leap,
                    takeoff: lane.y,
                    origin: self.edge(wall, snow, view).unwrap_or_default().0,
                    plow_seen: false,
                    clear_since: None,
                };
                best = Some((cost, now, refuge, flight));
            }
        };
        for side in [Facing::Right, Facing::Left] {
            if let Some(flank) = self.tree {
                consider(&mut Wall::tree(flank, side, lane));
            }
            for window in view.windows {
                let f = window.frame;
                if self.climbable(snow, window) {
                    let x = if side == Facing::Right {
                        f.x
                    } else {
                        f.x + f.width
                    };
                    let range = [lane.y - f.y - f.height, lane.y - f.y];
                    let edge = Edge::Window(window.id);
                    consider(&mut Wall::holds(edge, side, x, 0., range, lane));
                }
            }
            // The floor ends at the sides of the screen, and so does a taskbar. A Dock does not.
            let end = usize::from(side == Facing::Right);
            let x = [0., f64::from(snow.params().screen[0])][end];
            if (lane.span[end] - x).abs() < 1. {
                consider(&mut Wall::holds(
                    Edge::Screen,
                    side,
                    x,
                    0.,
                    [0., lane.y],
                    lane,
                ));
            }
        }
        best.filter(|&(_, now, ..)| now)
            .map(|(_, _, refuge, flight)| (refuge, flight))
    }

    fn climbable(&self, snow: &Snow, window: &effects_core::Window) -> bool {
        crate::catches_snow(&window.frame)
            && snow.fade_window != Some(window.id)
            && self
                .window_perches
                .as_ref()
                .is_some_and(|limits| !limits.excludes(window.id))
    }

    /// Nothing may cover the edge. Behind the windows, nothing may cover the cat on it either.
    fn in_sight(&self, snow: &Snow, view: View<'_>, wall: Wall) -> bool {
        let behind = snow.params().foreground_balls & (1 << 31) == 0;
        let above = match wall.edge {
            Edge::Window(id) => view.windows.iter().position(|w| w.id == id).unwrap_or(0),
            _ => 0,
        };
        let [edge, body] = [0., BODY].map(|out| wall.strip(out));
        let [width, _] = snow.params().screen.map(f64::from);
        let own = |id| wall.edge == Edge::Window(id);
        (wall.edge == Edge::Screen || body.x >= 0. && body.x + body.width <= width)
            && !view.dock.is_some_and(|d| d.intersects(&edge))
            && !view.windows.iter().enumerate().any(|(i, w)| {
                !own(w.id)
                    && (i < above && w.frame.intersects(&edge)
                        || behind && w.frame.intersects(&body))
            })
    }

    /// The point the hold moves with, and the lower and the upper end of the edge.
    fn edge(&self, wall: Wall, snow: &Snow, view: View<'_>) -> Option<([f64; 2], [f64; 2])> {
        match wall.edge {
            Edge::Tree => self.tree.map(|t| {
                let [x, y] = t.base;
                let foot = x - wall.side.sign() * t.half;
                ([foot, y], t.branches.map(|h| y - h))
            }),
            Edge::Window(id) => view.windows.iter().find(|w| w.id == id).map(|w| {
                let f = w.frame;
                let right = f64::from(u8::from(wall.side == Facing::Left)) * f.width;
                ([f.x + right, f.y], [f.y + f.height, f.y])
            }),
            Edge::Screen => {
                let [width, height] = snow.params().screen.map(f64::from);
                Some(([width, height], [height, 0.]))
            }
        }
    }

    /// Follow the edge and wait for the plow to pass. Returns where on the lane to land once
    /// the edge is gone or the way is clear.
    pub(super) fn keep_hold(
        &mut self,
        now: u64,
        snow: &Snow,
        view: View<'_>,
        plow: &Plow,
        lane: Lane,
    ) -> Option<f64> {
        let hanging = matches!(self.state, State::Leap | State::Climb);
        let here = f64::from(self.drawing.uniforms.anchor[0]);
        let Some(mut flight) = self.flight else {
            return hanging.then_some(here);
        };
        if !hanging {
            flight.takeoff = lane.y;
        }
        let sign = flight.wall.side.sign();
        let landing = if hanging {
            flight.wall.top()[0] - sign * LANDING
        } else if self.state == State::Dash {
            here + sign * 40.
        } else {
            here
        };
        let landing = landing.max(lane.span[0]).min(lane.span[1]);
        let Some((origin, [low, high])) = self.edge(flight.wall, snow, view) else {
            return Some(landing);
        };
        for (i, at) in flight.wall.hold.iter_mut().enumerate() {
            *at += origin[i] - flight.origin[i];
        }
        flight.origin = origin;
        let reach = (flight.wall.hold[0] - flight.leap) * sign;
        let lost = !flight.wall.fits([low.min(lane.y), high])
            || !self.in_sight(snow, view, flight.wall)
            || self.state != State::Climb && !(50. ..=120.).contains(&reach);
        flight.plow_seen |= plow.bounds().is_some();
        let edge = flight.wall.hold[0].max(flight.wall.top()[0]);
        let clear = !plow.running()
            || plow.on_dock() != Some(lane.dock)
            || edge + LANDING < lane.span[1]
                && flight.plow_seen
                && plow.bounds().is_none_or(|b| b.x > edge + LANDING);
        flight.clear_since = clear.then(|| flight.clear_since.unwrap_or(now));
        let done = self.state == State::Climb
            && self.stage == Stage::Hold
            && flight.clear_since.is_some_and(|at| now >= at + WAIT_MS);
        self.flight = Some(flight);
        (lost || done).then_some(landing)
    }
}

/// Where to leap from, for whole bounds as close as possible to the natural stride.
fn leap(wall: Wall, lane: Lane, from: f64) -> Option<f64> {
    let sign = wall.side.sign();
    let [a, b] = lane.span;
    REACHES
        .into_iter()
        .filter_map(|reach| {
            let leap = wall.hold[0] - sign * reach;
            let way = (leap - from) * sign;
            let end = if sign > 0. { b - leap } else { leap - a };
            let strain = strain(way).filter(|_| end >= TAKEOFF && way <= RUN)?;
            Some((strain + (reach - REACHES[0]).abs() / 100., leap))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, leap)| leap)
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Grip {
    /// Degrees by which to turn the pose. The rig turned its light by the same share.
    pub(super) fn turned(self, f: &Frame<'_>) -> f32 {
        let share = if f.state == State::Leap {
            smooth((f.local_ms - PUSH) / (290. - PUSH))
        } else {
            1.
        };
        self.turn * share as f32
    }

    /// The share of the flight from the lane to the edge.
    pub(super) fn flown(f: &Frame<'_>) -> f32 {
        if f.state == State::Leap {
            ((f.local_ms - PUSH) / (GRAB - PUSH)).clamp(0., 1.) as f32
        } else {
            1.
        }
    }

    /// The leap's phases at which the cat leaves the lane and touches the edge.
    pub(super) const CONTACTS: [f64; 2] = [PUSH / LEAP, GRAB / LEAP];

    /// The anchor that puts the pose on the lane at `x`, on its way or on the edge. `chest` is
    /// what the pose turns around, now and at both contacts.
    pub(super) fn anchor(
        self,
        f: &Frame<'_>,
        x: f32,
        travel: f32,
        chest: [f32; 2],
        [off, on]: [[f32; 2]; 2],
    ) -> [f32; 2] {
        let sign = f.facing.sign() as f32;
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let turned = |[x, y]: [f32; 2]| [cos * x - sin * y, sin * x + cos * y];
        let flown = Self::flown(f);
        if flown >= 1. {
            let strokes = match (f.state, f.stage) {
                (State::Leap, _) => 0.,
                (_, Stage::Clip) => (f.local_ms / STROKE_MS as f64).floor() as f32 + travel,
                _ => self.strokes,
            };
            let at = turned(chest);
            return std::array::from_fn(|i| {
                self.hold[i] + self.up[i] * STROKE as f32 * strokes + at[i] - chest[i]
            });
        }
        let push = [x + sign * 18. * travel, self.takeoff];
        if f.local_ms < PUSH {
            return push;
        }
        let end = turned(on);
        let seconds = ((GRAB - PUSH) / 1000.) as f32;
        let arc =
            0.5 * effects_core::objects::GRAVITY as f32 * seconds.powi(2) * flown * (1. - flown);
        std::array::from_fn(|i| {
            let from = push[i] + off[i];
            let to = self.hold[i] + end[i];
            from + (to - from) * flown - [0., arc][i] - chest[i]
        })
    }
}
