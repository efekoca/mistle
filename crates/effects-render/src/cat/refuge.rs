//! Out of the snowplow's way: up the tree, the side of a window or of the screen. From the Dock the
//! cat also jumps down to the floor for that, or takes a far leap, and it runs from the floor when
//! the plow comes close.
//! The schedule times the run, the climb and the way down. Where the edge is comes from here, and
//! what the cat does up there until the plow has gone.
use super::{
    frames::{Pose, jump},
    *,
};
use effects_core::{
    cat::{
        Dive, Drop, Fall, JUMP_MS, LEAP_MS, PUSH, Refuge, SLIDE_MS, STROKE_MS, jump_airtime,
        leap_airtime,
    },
    objects::Flank,
};

/// Heights over the lane at which to catch hold, best first.
const HOLDS: [f64; 3] = [60., 46., 32.];
/// How high the plow's roof is on the screen.
pub(super) const ROOF: f64 = 90.;
/// Hanging this far over it, the cat clears it even while its claws slip, as long as they have
/// caught again at the second height.
const CLEAR: f64 = 19.;
const CAUGHT: f64 = 9.;
/// Points up the edge per stroke, and what the cat takes up above and out from its last hold.
const STROKE: f64 = 26.;
const HEAD: f64 = 24.;
const BODY: f64 = 40.;
/// The first hold may be this far below the lower end of the edge.
const BELOW: f64 = 8.;
/// Distances of the leap from the edge, best first, and those from which the cat springs at it
/// right where it is.
const REACHES: [f64; 9] = [85., 78., 92., 71., 99., 64., 106., 57., 112.];
const SPRING: std::ops::RangeInclusive<f64> = 24. ..=118.;
/// If there is no other way off the Dock, the cat leaps up to this far.
const FAR: f64 = 240.;
/// At the foot of the tree the cat leaps this far, onto the front of the branches, and past the
/// trunk by no more than this.
const FRONT: f64 = 48.;
const TRUNK: f64 = 32.;
/// The hind paws push off this far from the end of the lane at the latest. The round end of a Dock
/// falls away under them there.
const TAKEOFF: f64 = 14.;
/// The farthest run to a tree or a window, the farthest one towards the plow, and that from the
/// floor beside the Dock.
const RUN: f64 = 900.;
const TOWARDS: f64 = 540.;
const BACK: f64 = 175.;
/// The plow's distance when a cat that is up on its paws at last starts to run, and when one in the
/// Cozy Box does.
const NOTICE: [f64; 2] = [140., 250.];
/// How closely the plow may miss the cat, and the room that is worth holding it off for. The cat
/// needs `COIL` more at the start of its run, before it gets up speed.
const NARROW: f64 = 20.;
const ROOM: [f64; 2] = [60., 150.];
const COIL: f64 = 10.;
/// From the floor beside the Dock the cat runs when the plow on that is this close, or later so
/// that it still sees it for this many seconds from up there.
const BESIDE: f64 = 440.;
const WATCH: f64 = 1.6;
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
/// The least share of its way past that the plow has to cover for the eyes to follow it at all, and
/// how long they stay on the empty spot otherwise.
const FAINT: f64 = 0.2;
const GONE_MS: f64 = 250.;
/// Strokes per millisecond by which the claws creep down while the cat only stares.
const CREEP: f64 = 2.4e-4;
/// Points out from the edge to its head, and from there to the middle of the plow when the cat
/// starts to follow it by eye. Beyond the edge it looks after it for this far.
const EYES: f64 = 18.;
const NEAR: f64 = 200.;
const GONE: f64 = 220.;
/// How high its head is over the lane then.
const LOOKOUT: f64 = 152.;
/// The share of a stroke by which its claws have slipped by then, and the most they may slip.
const SLIP: f64 = 0.5;
const SLACK: f64 = 0.9;
/// The cat lands this far from the edge.
const LANDING: f64 = 52.;
/// The leap's clip in milliseconds.
const LEAP: f64 = 400.;

/// What the cat runs along to its leap.
#[derive(Clone, Copy)]
pub(super) struct Lane {
    pub(super) span: [f64; 2],
    pub(super) y: f64,
    /// How much of its ends is round.
    pub(super) round: f64,
    pub(super) dock: bool,
    /// The plow drives here.
    pub(super) plowed: bool,
    /// How high its roof is.
    pub(super) roof: f64,
}

/// The ways off a Dock on which there is nothing to climb.
#[derive(Clone, Copy)]
enum Off {
    /// Down to the floor beyond its end, and up an edge from there.
    Down(Drop),
    /// With a far leap at an edge or at the side of the screen.
    Across,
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
    /// How far that was from the edge when it set off.
    reach: f64,
    /// Height of the lane it leaps from, which can go away under it.
    takeoff: f64,
    /// The edge as last seen, to follow it.
    origin: [f64; 2],
    /// The way it hangs on when the plow stays on one side of it.
    beside: Option<&'static Tracks>,
    /// Off the end of this Dock on the way there.
    dive: Option<(Dive, Rect)>,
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
    /// Too short for a round: how long it has stared.
    stared: Option<f64>,
    /// It won't come after all, or not close enough to follow it.
    missed: bool,
    /// The share of its way past that the cat has followed, and how fast that changes.
    seen: f64,
    speed: f64,
    /// Where the eyes come to rest once it is out of sight.
    stop: Option<f64>,
}

/// The tracks up on an edge.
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
/// A plow that never passes stays on the open side of the edge, or on the other one.
const OPEN: Tracks = Tracks {
    slides: &[(0., "slideOut")],
    ..IN
};
const BEHIND: Tracks = Tracks {
    slides: &[(0., "slideIn")],
    ..OUT
};

impl Tracks {
    /// For a cat that faces the edge this way while the plow passes from left to right.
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
            let over_plow = lane.plowed && (lane.span[0]..=lane.span[1]).contains(&x);
            (low <= height + BELOW && strokes >= 1. && (!over_plow || top >= lane.roof + CLEAR))
                .then_some(Self {
                    edge,
                    side,
                    hold: [x, lane.y - height],
                    slope,
                    strokes: strokes as u8,
                    slip: ((top - lane.roof - CAUGHT) / stroke).clamp(SLIP, SLACK),
                })
        })
    }

    fn tree(flank: Flank, side: Facing, lane: Lane, from: f64) -> impl Iterator<Item = Self> {
        let [x, base] = flank.base;
        let half = flank.half - flank.slope * (base - lane.y);
        // Points out from the trunk. All ways up the branches meet at the top.
        let out = half.min((x - from) * side.sign() - FRONT).max(-TRUNK);
        Self::holds(
            Edge::Tree,
            side,
            x - side.sign() * out,
            flank.slope * out / half,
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
        (plow, size): (&Plow, f64),
        travel: impl Fn(Pose) -> f32,
    ) -> Grip {
        let wall = self.wall;
        let side = wall.side.sign();
        let tracks = self.tracks();
        let hang = (f.state == State::Climb && f.stage == Stage::Hold)
            .then(|| self.hang(f.local_ms, plow, size));
        let stared = self.watch.and_then(|w| w.stared).unwrap_or(0.);
        let top = f64::from(wall.strokes) - (CREEP * stared).min(SLIP);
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

    fn tracks(&self) -> &'static Tracks {
        self.beside.unwrap_or_else(|| Tracks::new(self.wall.side))
    }

    /// The pose this long after the climb.
    fn hang(&mut self, ms: f64, plow: &Plow, size: f64) -> Pose {
        let side = self.wall.side;
        let tracks = self.tracks();
        let now = ms - SETTLE_MS;
        if now < 0. {
            return (tracks.settle, ms / SETTLE_MS);
        }
        let eyes = self.wall.top()[0] - side.sign() * EYES;
        let before = if side == Facing::Right { NEAR } else { GONE };
        let share = |out: f64| (out + before) / (NEAR + GONE);
        // The share of its way past at which the eyes find the plow when its middle is here. On a
        // slope the whole pose leans, and the gaze with it.
        let below = LOOKOUT - 0.5 * ROOF / size;
        let gaze = |middle: f64| {
            let lean = side.sign() * self.wall.slope.atan();
            let bearing = ((middle - eyes) / below).atan() + lean;
            share(below * bearing.clamp(-1.2, 1.2).tan())
        };
        // That share, the one that the plow has really covered, and what it adds per millisecond.
        let way = plow
            .sight()
            .zip(plow.approach())
            .map(|(middle, [tip, speed])| {
                let pace = speed / size / 1000. / (NEAR + GONE);
                let covered = (tip - 0.5 * plow.length()) / size;
                [gaze(middle / size), share(covered - eyes), pace]
            });
        let w = self.watch.get_or_insert_with(|| {
            // How long it stays in sight, if it never gets close enough to pass.
            let faint = plow
                .leaves()
                .filter(|&[_, end]| self.beside.is_some() || gaze(end / size) < FAINT)
                .map(|[seconds, _]| 1000. * seconds + GONE_MS);
            let comes = way.map_or(0., |[_, past, pace]| (-past / pace).max(0.));
            let wait = faint.unwrap_or(comes);
            let rounds = (wait / ROUND_MS).round();
            let stares = rounds == 0. && faint.is_some();
            Watch {
                now,
                waited: 0.,
                round: wait / rounds.max(1.),
                until: if rounds > 0. || stares { wait } else { 0. },
                stared: stares.then_some(0.),
                missed: way.is_none() || faint.is_some(),
                seen: 0.,
                speed: 0.,
                stop: None,
            }
        });
        let passed = now - std::mem::replace(&mut w.now, now);
        w.waited += passed;
        let rounds = w.waited / w.round;
        if way.is_none() && w.seen == 0. {
            w.missed = true;
            w.until = w.until.min(rounds.ceil() * w.round);
        }
        if w.waited < w.until {
            let Some(stared) = &mut w.stared else {
                return (tracks.cling, rounds.fract());
            };
            *stared += passed;
            return (tracks.cling, 0.);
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

    /// On the run off the end of the Dock.
    pub(super) fn diving(&self, f: &Frame<'_>) -> Option<Fall> {
        let (dive, _) = self.dive.filter(|_| f.state == State::Dash)?;
        dive.at(f.x)
    }

    /// Whether the cat has seen enough.
    fn seen_off(&self) -> bool {
        self.watch
            .is_some_and(|w| w.seen >= 1. || w.stop == Some(w.seen))
    }
}

/// A way up as the search finds it: what it costs, and once it is time to go, the seconds that the
/// plow has to hold off for it.
type Found = (f64, Option<f64>, Refuge, Flight);

impl Cat {
    /// The best edge to run for from that spot once it is time to go, and how long the plow has to
    /// hold off.
    pub(super) fn find_refuge(
        &self,
        world: World<'_>,
        view: View<'_>,
        plow: &Plow,
        [lane, beyond]: [Lane; 2],
        from: f64,
    ) -> Option<(Refuge, Flight, f64)> {
        self.drawing.preview_frame()?;
        let [tip, speed] = plow.approach()?.map(|v| v / world.size);
        let found = if !lane.plowed {
            let dock = view.dock?;
            let near = [dock.x - from, from - dock.x - dock.width];
            // To the left of the Dock it is the closest as it comes in.
            let shows = near[0] < 0. || (8. ..240.).contains(&(tip - dock.x));
            if !shows || near[0].max(near[1]) > BESIDE {
                return None;
            }
            let [gone, _] = plow.leaves()?;
            self.best_edge(world, view, (lane, None), from, |_, leap, [alarm, run]| {
                let away = leap == from || (leap > from) == (near[0] < 0.);
                let left = gone - alarm - run;
                let ok = left > 0.3 && (away || (leap - from).abs() <= BACK);
                ok.then_some((away, (near[0] > 0. || left <= WATCH).then_some(0.)))
            })
        } else {
            let boxed = usize::from(self.schedule.in_box());
            let (notice, room) = (NOTICE[boxed], ROOM[boxed]);
            let reserve = speed * plow.patience();
            let time = |lane: Lane| {
                move |wall: Wall, leap: f64, [alarm, run]: [f64; 2]| {
                    let spare = if lane.plowed && lane.span[1] >= wall.hold[0] {
                        wall.hold[0] - tip - speed * (alarm + run)
                    } else {
                        f64::INFINITY
                    };
                    let away = leap >= from;
                    let left = from - tip - speed * alarm;
                    let far = !away && from - leap > TOWARDS;
                    let miss = if away { spare.min(left - COIL) } else { spare };
                    let held = (room - miss).clamp(0., reserve);
                    let now = !away || left <= notice || spare < room;
                    let ok = !far && miss + held >= NARROW;
                    ok.then_some((away, now.then_some(held / speed)))
                }
            };
            // It takes less than three seconds more to get going.
            let close = from - tip <= 3. * speed + notice;
            let down = Off::Down(Drop {
                end: lane.span[1],
                height: beyond.y - lane.y,
            });
            let search = |lane, off| self.best_edge(world, view, (lane, off), from, time(lane));
            search(lane, None).or_else(|| {
                if !lane.dock || beyond.dock || !close {
                    return None;
                }
                search(beyond, Some(down)).or_else(|| search(lane, Some(Off::Across)))
            })
        };
        let (_, held, refuge, flight) = found?;
        Some((refuge, flight, held?))
    }

    /// The cheapest way up that `time` agrees to. That tells whether it leads away from the plow
    /// and, if it is time to go now, how long the plow has to hold off.
    fn best_edge(
        &self,
        world: World<'_>,
        view: View<'_>,
        (lane, off): (Lane, Option<Off>),
        from: f64,
        time: impl Fn(Wall, f64, [f64; 2]) -> Option<(bool, Option<f64>)>,
    ) -> Option<Found> {
        let boxed = self.schedule.in_box();
        let mut best: Option<Found> = None;
        let mut consider = |holds: &mut dyn Iterator<Item = Wall>| {
            let Some((wall, refuge)) = holds
                .filter(|&wall| self.in_sight(world, view, wall))
                .find_map(|wall| Some((wall, leap(wall, lane, off, from, boxed)?)))
            else {
                return;
            };
            let Some(ms) = self.schedule.escape_ms(refuge) else {
                return;
            };
            let Some((away, now)) = time(wall, refuge.leap, ms.map(|ms| ms as f64 / 1000.)) else {
                return;
            };
            let cost = (refuge.leap - from).abs() * if wall.edge == Edge::Tree { 0.62 } else { 1. }
                + if away { 0. } else { 2. * RUN };
            if best.is_none_or(|(least, ..)| cost < least) {
                let beside = view.dock.filter(|_| !lane.plowed).map(|dock| {
                    let left = dock.x + 0.5 * dock.width < wall.hold[0];
                    if left == (wall.side == Facing::Right) {
                        &OPEN
                    } else {
                        &BEHIND
                    }
                });
                let flight = Flight {
                    wall,
                    leap: refuge.leap,
                    reach: refuge.reach,
                    takeoff: lane.y,
                    origin: self.edge(wall, world, view).unwrap_or_default().0,
                    beside,
                    dive: refuge.dive(from).zip(view.dock),
                    watch: None,
                };
                best = Some((cost, now, refuge, flight));
            }
        };
        for side in [Facing::Right, Facing::Left] {
            if let Some(flank) = self.tree {
                consider(&mut Wall::tree(flank, side, lane, from));
            }
            for window in view.windows {
                let f = window.frame;
                if world.snow.fade_window != Some(window.id) && self.climbable(world, window) {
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
            // The plow comes in on the left.
            let end = usize::from(side == Facing::Right);
            let x = [0., world.screen[0]][end];
            let ends = (lane.span[end] - x).abs() < 1. || matches!(off, Some(Off::Across));
            if ends && !(lane.plowed && side == Facing::Left) {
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
        best
    }

    fn climbable(&self, world: World<'_>, window: &effects_core::Window) -> bool {
        world.catches_snow(&window.frame)
            && self
                .window_perches
                .as_ref()
                .is_some_and(|limits| !limits.excludes(window.id))
    }

    /// Nothing may cover the edge. Behind the windows, nothing may cover the cat on it either.
    fn in_sight(&self, world: World<'_>, view: View<'_>, wall: Wall) -> bool {
        let behind = !world.in_front();
        let above = match wall.edge {
            Edge::Window(id) => view.windows.iter().position(|w| w.id == id).unwrap_or(0),
            _ => 0,
        };
        let [edge, body] = [0., BODY].map(|out| wall.strip(out));
        let [width, _] = world.screen;
        let own = |id| wall.edge == Edge::Window(id);
        (wall.edge == Edge::Screen || body.y >= 0. && body.x >= 0. && body.x + body.width <= width)
            && !view.dock.is_some_and(|d| d.intersects(&edge))
            && !view.windows.iter().enumerate().any(|(i, w)| {
                !own(w.id)
                    && (i < above && w.frame.intersects(&edge)
                        || behind && w.frame.intersects(&body))
            })
    }

    /// The point the hold moves with, and the lower and the upper end of the edge.
    fn edge(&self, wall: Wall, world: World<'_>, view: View<'_>) -> Option<([f64; 2], [f64; 2])> {
        match wall.edge {
            Edge::Tree => self.tree.map(|t| {
                let [x, y] = t.base;
                let foot = x - wall.side.sign() * t.half;
                ([foot, y], t.branches.map(|h| y - h))
            }),
            Edge::Window(id) => view
                .windows
                .iter()
                .find(|w| w.id == id && self.climbable(world, w))
                .map(|w| {
                    let f = w.frame;
                    let right = f64::from(u8::from(wall.side == Facing::Left)) * f.width;
                    ([f.x + right, f.y], [f.y + f.height, f.y])
                }),
            Edge::Screen => {
                let [width, height] = world.screen;
                Some(([width, height], [height, 0.]))
            }
        }
    }

    /// Follow the edge and wait for the plow to pass.
    pub(super) fn keep_hold(
        &mut self,
        world: World<'_>,
        view: View<'_>,
        plow: &Plow,
        lane_at: impl Fn(f64) -> Lane,
    ) -> Option<Way> {
        let hanging = matches!(self.state, State::Leap | State::Climb);
        let jumping = self.state == State::Alight;
        // Once the paws have left the edge, the jump starts where it was.
        if jumping && self.drawing.uniforms.land_t > 0. {
            return None;
        }
        let here = f64::from(self.drawing.uniforms.anchor[0]);
        let Some(mut flight) = self.flight else {
            return Some(Way::Lost(here));
        };
        let lane = lane_at(flight.leap);
        if !hanging && !jumping {
            flight.takeoff = lane.y;
        }
        let sign = flight.wall.side.sign();
        let landing = |x: f64, lane: Lane| x.max(lane.span[0]).min(lane.span[1]);
        let fall = if hanging {
            landing(flight.wall.top()[0] - sign * LANDING, lane)
        } else {
            let on = if self.state == State::Dash { 40. } else { 0. };
            landing(here + sign * on, lane_at(here))
        };
        let Some((origin, [low, high])) = self.edge(flight.wall, world, view) else {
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
        // The Dock has changed while the cat was still on its way to the end of it.
        let moved = flight.dive.is_some_and(|(dive, dock)| {
            self.dock_y.is_some() && dive.at(here).is_none() && view.dock != Some(dock)
        });
        // Or a Dock has come up between it and its leap, or gone from under it.
        let sunk = self.dock_y.is_some() && !lane.dock;
        let apart = !hanging && flight.dive.is_none() && (sunk || lane.dock != lane_at(here).dock);
        let reach = (flight.wall.hold[0] - flight.leap) * sign;
        let farthest = flight.reach.max(*SPRING.end()) + 4.;
        let lost = moved
            || apart
            || !flight.wall.fits([low.min(lane.y), high])
            || !self.in_sight(world, view, flight.wall)
            || self.state != State::Climb && !(20. ..=farthest).contains(&reach);
        let edge = flight.wall.hold[0].max(flight.wall.top()[0]);
        let clear = plow.on_dock() != Some(lane.dock)
            || plow.sight().is_none()
            || plow
                .bounds()
                .is_some_and(|b| b.x / world.size > edge + LANDING);
        if lost {
            return Some(Way::Lost(fall));
        }
        let down = self.stage == Stage::Exit || clear && flight.seen_off();
        let edge = flight.wall.hold[0];
        (self.state == State::Climb && down)
            .then(|| Way::Down(edge, landing(edge - sign * LANDING, lane)))
    }
}

/// Where to leap from: right here, or for whole bounds as close as possible to the natural stride.
fn leap(wall: Wall, lane: Lane, off: Option<Off>, from: f64, boxed: bool) -> Option<Refuge> {
    let sign = wall.side.sign();
    let [a, b] = lane.span;
    let (drop, far) = match off {
        None => (None, 0.),
        Some(Off::Down(drop)) => (Some(drop), 0.),
        Some(Off::Across) => (None, FAR),
    };
    let end = |leap: f64| if sign > 0. { b - leap } else { leap - a };
    let to = |leap: f64| {
        (end(leap) >= TAKEOFF).then_some(Refuge {
            leap,
            reach: (wall.hold[0] - leap) * sign,
            side: wall.side,
            strokes: wall.strokes,
            drop,
            boxed,
        })
    };
    let ahead = (wall.hold[0] - from) * sign;
    if drop.is_none() && !boxed && SPRING.contains(&ahead) {
        return to(from);
    }
    // The way along a taskbar or off a Dock to the edge of the screen may be long. The cat is
    // faster than the plow, and whoever asks checks the time.
    let farthest = if wall.edge == Edge::Screen {
        f64::INFINITY
    } else {
        RUN
    };
    let farther = (17..).map(|i| 7. * f64::from(i));
    REACHES
        .into_iter()
        .chain(farther.take_while(|&reach| reach <= far))
        .filter_map(|reach| {
            let refuge = to(wall.hold[0] - sign * reach)?;
            let way = (refuge.leap - from) * sign;
            let strain = (0. ..=farthest)
                .contains(&way)
                .then(|| refuge.strain(from))
                .flatten()?;
            let over = (TAKEOFF + lane.round - end(refuge.leap)).max(0.);
            Some((
                strain + (reach - REACHES[0]).abs() / 100. + over / 20.,
                refuge,
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, refuge)| refuge)
        // Too close to the end of the Dock to get up speed.
        .or_else(|| to(from).filter(|_| !boxed && ahead > *SPRING.end() && ahead <= far))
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
            State::Leap => smooth((ms - LEAP_MS[0] as f64) / 170.),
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
        let air = if state == State::Alight {
            JUMP_MS
        } else {
            LEAP_MS
        };
        air.map(|ms| ms as f64)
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
        let far = f64::from((lane[0] - self.hold[0]).abs());
        let (from, to, airtime) = if jumping {
            let from = turned(self.turn * Self::share(f.state, start), off);
            (sum(self.hold, from), sum(lane, on), jump_airtime(far))
        } else {
            let push = [lane[0] + self.side * PUSH as f32 * travel, self.takeoff];
            if flown == 0. {
                return push;
            }
            let to = sum(self.hold, turned(self.turn, on));
            (sum(push, off), to, leap_airtime(far))
        };
        let seconds = airtime * (end - start) / 1000.;
        let gravity = effects_core::objects::GRAVITY;
        let arc = (0.5 * gravity * seconds.powi(2)) as f32 * flown * (1. - flown);
        let at = turned(angle, [middle[0] - chest[0], middle[1] - chest[1]]);
        std::array::from_fn(|i| {
            from[i] + (to[i] - from[i]) * flown - [0., arc][i] - chest[i] - at[i]
        })
    }
}
