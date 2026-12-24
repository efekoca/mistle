//! Out of the snowplow's way: up the tree, the side of a window or of the screen.
//! The schedule times the run, the climb and the way down. Where the edge is comes from here, and
//! what the cat does up there until the plow has gone.
use super::{
    frames::{Pose, jump},
    *,
};
use effects_core::{
    cat::{JUMP_MS, Refuge, SLIDE_MS, STROKE_MS, airtime, strain},
    objects::Flank,
};

/// Heights over the lane at which to catch hold, best first.
const HOLDS: [f64; 3] = [60., 46., 32.];
/// Hanging this high, the cat clears the plow's roof even while its claws slip, as long as they
/// have caught again at the second height.
const CLEAR: f64 = 109.;
const ROOF: f64 = 99.;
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
/// Up on the edge the cat pulls its paws in and looks for the plow. Until that comes it sags and
/// hauls itself up again, in rounds of about this long.
const SETTLE_MS: f64 = 540.;
const ROUND_MS: f64 = 3200.;
/// A plow this share of the way behind what the cat is looking at is another one. The cat hauls
/// itself back up for it.
const NEXT: f64 = 0.7;
const BACK_MS: f64 = 700.;
/// How the eyes come to rest when the plow drives out of sight, in shares of the way per ms².
const HASTE: f64 = 4e-6;
const BRAKE: f64 = 1.6e-6;
/// Points out from the edge to its head, and from there to the middle of the plow when the cat
/// starts to follow it by eye. Beyond the edge it looks after it for this far.
const EYES: f64 = 18.;
const NEAR: f64 = 200.;
const GONE: f64 = 220.;
/// From the tip of the blade back to the middle of the plow, and how far that is below its head.
const MIDDLE: f64 = 80.;
const BELOW_HEAD: f64 = 107.;
/// The share of a stroke by which its claws have slipped by then, and the most they may slip.
const SLIP: f64 = 0.5;
const SLACK: f64 = 0.9;
/// The cat lands this far from the edge.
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
    /// How far the claws slip up there, in strokes.
    slip: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Flight {
    wall: Wall,
    leap: f64,
    /// The lane it leaps from, which can go away under it.
    takeoff: f64,
    /// The edge as last seen, to follow it.
    origin: [f64; 2],
    watch: Option<Watch>,
}

/// Waiting for the plow and following it by eye, in milliseconds.
#[derive(Clone, Copy)]
struct Watch {
    /// Since the cat has settled, and since it waits for this plow.
    now: f64,
    waited: f64,
    round: f64,
    until: f64,
    /// It won't come after all.
    missed: bool,
    /// The share of its way past that the cat has followed, and how fast that changes.
    seen: f64,
    speed: f64,
    /// Where the eyes come to rest once it is out of sight.
    stop: Option<f64>,
}

/// The tracks up on an edge, for a cat that faces it this way.
struct Tracks {
    settle: &'static str,
    cling: &'static str,
    pass: &'static str,
    /// The slides, by the share of `pass` that they start from. Halfway down the ones in between
    /// join the last.
    slides: &'static [(f64, &'static str)],
}

const IN: Tracks = Tracks {
    settle: "settleOut",
    cling: "clingOut",
    pass: "passIn",
    slides: &[
        (0., "slideOut"),
        (38. / 84., "slideIn45"),
        (52. / 84., "slideIn62"),
        (66. / 84., "slideIn79"),
        (1., "slideIn"),
    ],
};
const OUT: Tracks = Tracks {
    settle: "settleIn",
    cling: "clingIn",
    pass: "passOut",
    slides: &[(0., "slideIn"), (72. / 84., "slideOut86"), (1., "slideOut")],
};

impl Tracks {
    fn new(side: Facing) -> &'static Self {
        match side {
            Facing::Right => &IN,
            Facing::Left => &OUT,
        }
    }

    /// The slide from the pose at this share of `pass`, `t` of the way down.
    fn slide(&self, seen: f64, t: f64) -> Pose {
        let last = self.slides.len() - 1;
        let i = self.first(seen);
        let (_, track) = self.slides[i];
        if i == 0 || i == last {
            (track, t)
        } else if t < 0.5 {
            (track, 2. * t)
        } else {
            (self.slides[last].1, t)
        }
    }

    /// The next share of `pass` at which a slide can start.
    fn stop(&self, seen: f64) -> f64 {
        self.slides[self.first(seen)].0
    }

    fn first(&self, seen: f64) -> usize {
        let before = self.slides.partition_point(|&(at, _)| at < seen);
        before.min(self.slides.len() - 1)
    }
}

/// What has become of the edge that the cat is on or runs for.
pub(super) enum Way {
    /// It is gone. The cat comes down here.
    Lost(f64),
    /// The plow is gone. The cat climbs down to the first hold at this edge and lands here.
    Down(f64, f64),
}

/// What the drawing needs to turn the pose upright on the edge.
#[derive(Clone, Copy)]
pub(super) struct Grip {
    hold: [f32; 2],
    up: [f32; 2],
    strokes: f32,
    /// How much further than in the poses the claws slip.
    slack: f32,
    side: f32,
    turn: f32,
    takeoff: f32,
    /// The pose, where it depends on the plow.
    pub(super) pose: Option<Pose>,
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
            let top = height + strokes * stroke;
            let over_lane = (lane.span[0]..=lane.span[1]).contains(&x);
            (low <= height + BELOW && strokes >= 1. && (!over_lane || top >= CLEAR)).then_some(
                Self {
                    edge,
                    side,
                    hold: [x, lane.y - height],
                    slope,
                    strokes: strokes as u8,
                    slip: ((top - ROOF) / stroke).clamp(SLIP, SLACK),
                },
            )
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
    /// `travel` tells how far the claws have slipped in a pose, in strokes.
    pub(super) fn grip(
        &mut self,
        f: &Frame<'_>,
        plow: &Plow,
        travel: impl Fn(Pose) -> f32,
    ) -> Grip {
        let wall = self.wall;
        let side = wall.side.sign();
        let top = f64::from(wall.strokes);
        let tracks = Tracks::new(wall.side);
        let hang = (f.state == State::Climb && f.stage == Stage::Hold)
            .then(|| self.hang(f.local_ms, plow));
        let seen = self.watch.map_or(0., |w| w.seen);
        let slack = if seen > 0. { wall.slip / SLIP } else { 1. };
        let (strokes, pose) = match (f.state, f.stage) {
            (State::Climb, Stage::Clip) => ((f.local_ms / STROKE_MS as f64).floor(), None),
            (State::Climb, Stage::Hold) => (top, hang),
            (State::Climb, _) => {
                let t = (f.local_ms / SLIDE_MS as f64).min(1.);
                let from = top - slack * f64::from(travel((tracks.pass, seen)));
                (from * (1. - slid(t)), Some(tracks.slide(seen, t)))
            }
            _ => (0., None),
        };
        Grip {
            hold: wall.hold.map(|v| v as f32),
            up: wall.up().map(|v| v as f32),
            strokes: strokes as f32,
            slack: slack as f32,
            side: side as f32,
            turn: (side * (wall.slope.atan().to_degrees() - 90.)) as f32,
            takeoff: self.takeoff as f32,
            pose,
        }
    }

    /// The pose this long after the climb.
    fn hang(&mut self, ms: f64, plow: &Plow) -> Pose {
        let side = self.wall.side;
        let tracks = Tracks::new(side);
        let now = ms - SETTLE_MS;
        if now < 0. {
            return (tracks.settle, ms / SETTLE_MS);
        }
        // The share of its way past at which the eyes find the plow, the one that it has really
        // covered, and what it adds per millisecond.
        let way = plow
            .sight()
            .zip(plow.approach())
            .map(|(middle, [tip, speed])| {
                let eyes = self.wall.top()[0] - side.sign() * EYES;
                let before = if side == Facing::Right { NEAR } else { GONE };
                let share = |out: f64| (out + before) / (NEAR + GONE);
                // On a slope the whole pose leans, and the gaze with it.
                let lean = side.sign() * self.wall.slope.atan();
                let bearing = ((middle - eyes) / BELOW_HEAD).atan() + lean;
                let out = BELOW_HEAD * bearing.clamp(-1.2, 1.2).tan();
                let pace = speed / 1000. / (NEAR + GONE);
                [share(out), share(tip - MIDDLE - eyes), pace]
            });
        let w = self.watch.get_or_insert_with(|| {
            let wait = way.map_or(0., |[_, past, pace]| (-past / pace).max(0.));
            let rounds = (wait / ROUND_MS).round();
            Watch {
                now,
                waited: 0.,
                round: wait / rounds.max(1.),
                until: if rounds > 0. { wait } else { 0. },
                missed: way.is_none(),
                seen: 0.,
                speed: 0.,
                stop: None,
            }
        });
        let passed = now - std::mem::replace(&mut w.now, now);
        w.waited += passed;
        let rounds = w.waited / w.round;
        if way.is_none() && w.seen == 0. && !w.missed {
            w.missed = true;
            w.until = w.until.min(rounds.ceil() * w.round);
        }
        if w.waited < w.until {
            return (tracks.cling, rounds.fract());
        }
        if let Some([target, past, pace]) = way {
            w.stop = None;
            w.speed = if w.missed || past < w.seen - NEXT {
                -(0.2 + 4. * w.seen * (1. - w.seen)) / BACK_MS
            } else {
                pace * (1. + 8. * (target - w.seen)).clamp(0.3, 5.)
            };
            w.seen = (w.seen + w.speed * passed).min(1.);
            if w.seen <= 0. && w.speed < 0. {
                self.watch = None;
                return (tracks.cling, 0.);
            }
        } else {
            // It has driven out of sight. The eyes go on for a moment, to where a slide can start.
            let speed = w.speed.max(0.);
            let ahead = w.seen + speed * speed / (4. * BRAKE);
            let stop = *w.stop.get_or_insert_with(|| tracks.stop(ahead));
            w.speed = (speed + HASTE * passed).min((2. * BRAKE * (stop - w.seen)).sqrt());
            w.seen = (w.seen + w.speed * passed).min(stop);
        }
        if w.seen == 0. {
            return (tracks.cling, 0.);
        }
        (tracks.pass, w.seen)
    }

    /// Whether the cat has seen enough.
    fn seen_off(&self) -> bool {
        self.watch
            .is_some_and(|w| w.seen >= 1. || w.stop == Some(w.seen))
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
                    watch: None,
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

    /// Follow the edge and wait for the plow to pass.
    pub(super) fn keep_hold(
        &mut self,
        snow: &Snow,
        view: View<'_>,
        plow: &Plow,
        lane: Lane,
    ) -> Option<Way> {
        let hanging = matches!(self.state, State::Leap | State::Climb);
        let jumping = self.state == State::Alight;
        let here = f64::from(self.drawing.uniforms.anchor[0]);
        let Some(mut flight) = self.flight else {
            return hanging.then_some(Way::Lost(here));
        };
        if !hanging && !jumping {
            flight.takeoff = lane.y;
        }
        let sign = flight.wall.side.sign();
        let landing = |x: f64| x.max(lane.span[0]).min(lane.span[1]);
        let fall = landing(if hanging {
            flight.wall.top()[0] - sign * LANDING
        } else if self.state == State::Dash {
            here + sign * 40.
        } else {
            here
        });
        let Some((origin, [low, high])) = self.edge(flight.wall, snow, view) else {
            return (!jumping).then_some(Way::Lost(fall));
        };
        for (i, at) in flight.wall.hold.iter_mut().enumerate() {
            *at += origin[i] - flight.origin[i];
        }
        flight.origin = origin;
        self.flight = Some(flight);
        if jumping {
            return None;
        }
        let reach = (flight.wall.hold[0] - flight.leap) * sign;
        let lost = !flight.wall.fits([low.min(lane.y), high])
            || !self.in_sight(snow, view, flight.wall)
            || self.state != State::Climb && !(50. ..=120.).contains(&reach);
        let edge = flight.wall.hold[0].max(flight.wall.top()[0]);
        let clear = plow.on_dock() != Some(lane.dock)
            || plow.sight().is_none()
            || plow.bounds().is_some_and(|b| b.x > edge + LANDING);
        if lost {
            return Some(Way::Lost(fall));
        }
        let down = self.stage == Stage::Exit || clear && flight.seen_off();
        let edge = flight.wall.hold[0];
        (self.state == State::Climb && down)
            .then(|| Way::Down(edge, landing(edge - sign * LANDING)))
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

/// The share of the way down: the claws hardly give at first, and catch again at the end.
fn slid(t: f64) -> f64 {
    let (t2, t3) = (t * t, t * t * t);
    0.1 * (t3 - 2. * t2 + t) + 3. * t2 - 2. * t3 + 0.3 * (t3 - t2)
}

/// Turns a point as a picture is turned.
fn turned(degrees: f32, [x, y]: [f32; 2]) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [cos * x - sin * y, sin * x + cos * y]
}

fn sum(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    std::array::from_fn(|i| a[i] + b[i])
}

impl Grip {
    /// The share of its way up or down the edge to which the pose is turned. The rig turned its
    /// light by the same share.
    fn share(state: State, ms: f64) -> f32 {
        let share = match state {
            State::Leap => smooth((ms - PUSH) / (290. - PUSH)),
            State::Alight => 1. - smooth((ms - 50.) / 365.),
            _ => 1.,
        };
        share as f32
    }

    /// Degrees by which to turn the pose.
    pub(super) fn turned(self, f: &Frame<'_>) -> f32 {
        self.turn * Self::share(f.state, f.local_ms)
    }

    /// In the air from the lane to the edge or back, between these milliseconds.
    fn flight(state: State) -> [f64; 2] {
        if state == State::Alight {
            JUMP_MS.map(|ms| ms as f64)
        } else {
            [PUSH, GRAB]
        }
    }

    /// The share of that flight, or 1 while the cat holds on.
    pub(super) fn flown(f: &Frame<'_>) -> f32 {
        if !matches!(f.state, State::Leap | State::Alight) {
            return 1.;
        }
        let [off, on] = Self::flight(f.state);
        ((f.local_ms - off) / (on - off)).clamp(0., 1.) as f32
    }

    /// The poses in which the cat takes off and touches down, and the way it faces then.
    pub(super) fn contacts(self, state: State) -> [(Pose, f32); 2] {
        let [off, on] = Self::flight(state);
        if state == State::Alight {
            [(jump(off), self.side), (jump(on), -self.side)]
        } else {
            [off, on].map(|ms| (("leap", ms / LEAP), self.side))
        }
    }

    /// The anchor that puts the pose on the edge or on its way between that and the `lane`. It
    /// turns around the `chest`. What flies on a parabola is the `middle`, now and at both contacts.
    pub(super) fn anchor(
        self,
        f: &Frame<'_>,
        lane: [f32; 2],
        travel: f32,
        [chest, middle]: [[f32; 2]; 2],
        [off, on]: [[f32; 2]; 2],
    ) -> [f32; 2] {
        let angle = self.turned(f);
        let flown = Self::flown(f);
        let jumping = f.state == State::Alight;
        if flown == if jumping { 0. } else { 1. } {
            let strokes = match (f.state, f.stage) {
                (State::Climb, Stage::Clip) => self.strokes + travel,
                (State::Climb, Stage::Hold) => self.strokes - travel * self.slack,
                _ => self.strokes,
            };
            let at = turned(angle, chest);
            return std::array::from_fn(|i| {
                self.hold[i] + self.up[i] * STROKE as f32 * strokes + at[i] - chest[i]
            });
        }
        let [start, end] = Self::flight(f.state);
        let seconds = (end - start) / 1000.;
        let (from, to, seconds) = if jumping {
            let from = turned(self.turn * Self::share(f.state, start), off);
            let far = f64::from(lane[0] - self.hold[0]);
            (sum(self.hold, from), sum(lane, on), seconds * airtime(far))
        } else {
            let push = [lane[0] + self.side * 18. * travel, self.takeoff];
            if flown == 0. {
                return push;
            }
            (
                sum(push, off),
                sum(self.hold, turned(self.turn, on)),
                seconds,
            )
        };
        let gravity = effects_core::objects::GRAVITY;
        let arc = (0.5 * gravity * seconds.powi(2)) as f32 * flown * (1. - flown);
        let at = turned(angle, [middle[0] - chest[0], middle[1] - chest[1]]);
        std::array::from_fn(|i| {
            from[i] + (to[i] - from[i]) * flown - [0., arc][i] - chest[i] - at[i]
        })
    }
}
