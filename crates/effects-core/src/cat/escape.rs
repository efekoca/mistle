//! Away from the snowplow: a coil, a run in whole bounds, a leap at an upright edge and a climb.
//! The run may go off the end of the Dock on its way. Once the plow has gone, a slide back down and
//! a jump off.
use super::*;
use crate::objects::GRAVITY;

/// A way off the ground, as the renderer found it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refuge {
    /// Where on the lane the leap starts. A cat that is there already springs from its coil.
    pub leap: f64,
    /// Points from there to the edge.
    pub reach: f64,
    /// The way it faces the edge.
    pub side: Facing,
    /// Strokes up the edge after the forepaws have caught hold of it.
    pub strokes: u8,
    /// The end of the Dock, if the leap starts from the floor beyond it.
    pub drop: Option<Drop>,
    /// The run starts in the Cozy Box. That is open to the right only.
    pub boxed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub end: f64,
    /// Points down to the floor.
    pub height: f64,
}

impl Refuge {
    fn route(self, from: f64) -> Option<(f64, Route)> {
        let way = (self.leap - from).abs();
        let first = if self.boxed {
            First::Burst
        } else {
            First::Bolt
        };
        match self.drop {
            _ if self.boxed && self.leap < from => None,
            Some(drop) => Route::over(first, way, (drop.end - from).abs(), drop.height),
            None if !self.boxed && way <= THERE => Some((0., Route::default())),
            None => {
                let route = Route::new(first, way);
                STRETCH
                    .contains(&route.stretch)
                    .then_some(((route.stretch - 1.).abs(), route))
            }
        }
    }

    /// How far a run from here is from the cat's natural stride. `None` when it has no room to get
    /// up speed.
    pub fn strain(self, from: f64) -> Option<f64> {
        self.route(from).map(|(strain, _)| strain)
    }

    /// The bound off the end of the Dock, on a run from here.
    pub fn dive(self, from: f64) -> Option<Dive> {
        let (_, route) = self.route(from)?;
        let (i, air) = route.dive?;
        let sign = (self.leap - from).signum();
        let at = |ms: f64| from + sign * (route.start(i) + route.at(i, ms).1);
        let off = AIR[usize::from(i > 0)][0] as f64;
        Some(Dive {
            height: self.drop?.height,
            start: at(0.),
            air: [at(off), at(off + air as f64)],
            seconds: air as f64 / 1000.,
        })
    }

    /// When the leap gets to this point of its clip.
    fn leap_ms(self, ms: Ms) -> Ms {
        later(LEAP_MS, leap_airtime(self.reach), ms)
    }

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
/// The leap at an edge and the jump off it are in the air between these milliseconds of their
/// clips, or longer if they go far.
pub const LEAP_MS: Range = [120, 300];
pub const JUMP_MS: Range = [150, 420];
/// Points that the leap covers before the hind paws have left the lane.
pub const PUSH: f64 = 18.;
/// Points per second. The cat leaps no faster than that, some four metres a second to its size.
const FASTEST: f64 = 450.;
/// Points covered by the first bound out of the coil, and by each one after it.
const BOLT: f64 = 86.;
const BOUND: f64 = 90.;
const BOLT_MS: Ms = 460;
/// The same out of the Cozy Box: the points to where its forepaws land and to the next bound.
const BURST: [f64; 2] = [108.7, 160.];
pub const BURST_MS: Ms = 721;

/// Milliseconds until a cat at rest is ready to run.
pub mod rouse {
    /// Into the coil from its sleep, from a loaf and from sitting.
    pub const JOLT: f64 = 1000.;
    pub const PERK: f64 = 650.;
    pub const COIL: f64 = 500.;
    /// From the end of a curl back to the loaf, of a loaf back to sitting, and from the start of a
    /// wake up to that.
    pub const UNCURL: f64 = 400.;
    pub const UNFOLD: f64 = 230.;
    pub const WAKE: f64 = 1050.;
}
/// This close to its leap the cat doesn't run. It may still have been walking.
const THERE: f64 = 6.;
/// How much shorter or longer than usual the bounds may be.
const STRETCH: std::ops::RangeInclusive<f64> = 0.72..=1.3;
/// The milliseconds of the first and of a later bound in which the body is stretched out in the air.
const AIR: [Range; 2] = [[187, 257], [81, 126]];
/// The planted hind paws reach from here to here past the start of a bound, and in the air the cat
/// draws them up by this much.
const HEEL: f64 = 0.;
const TOES: f64 = 14.;
const TUCK: f64 = 4.5;
/// The rounded end of the Dock is no place to take off from.
const ROUND: f64 = 8.;
/// How fast upwards the cat can hop without breaking its run, in points per second.
const HOP: f64 = 300.;
/// How far its body tips forward in a dive, in radians, and the points of its run in which it
/// comes level again.
const PITCH: f64 = 0.3;
const LEVEL: f64 = 42.;

#[derive(Clone, Copy, Default)]
pub(super) struct Run {
    refuge: Option<Refuge>,
    route: Route,
    /// The bound it is in, from 0.
    bound: u32,
    /// Of the jump off the edge, see `jump_airtime`.
    airtime: f64,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum First {
    #[default]
    Bolt,
    Burst,
}

impl First {
    fn points(self) -> f64 {
        match self {
            Self::Bolt => BOLT,
            Self::Burst => BURST[1],
        }
    }

    fn ms(self) -> Ms {
        match self {
            Self::Bolt => BOLT_MS,
            Self::Burst => BURST_MS,
        }
    }

    fn at(self, ms: f64) -> f64 {
        match self {
            Self::Bolt => BOLT * bolt_phase(ms / BOLT_MS as f64),
            Self::Burst => {
                let [_, lands] = nap::BURST.air;
                let run = ((ms - lands) / (BURST_MS as f64 - lands)).clamp(0., 1.);
                BURST[0] * nap::BURST.flown(ms) + (BURST[1] - BURST[0]) * run
            }
        }
    }
}

/// Whole bounds that end exactly at the leap. None at all have no `stretch`.
#[derive(Clone, Copy, Default)]
struct Route {
    first: First,
    /// After the first one out of the coil.
    bounds: u32,
    /// How much longer than usual they are.
    stretch: f64,
    /// Which one goes off the end of the Dock, and for how long it is in the air.
    dive: Option<(u32, Ms)>,
}

impl Route {
    fn new(first: First, way: f64) -> Self {
        let bounds = ((way - first.points()) / BOUND).round().max(0.);
        Self {
            first,
            bounds: bounds as u32,
            stretch: way / (first.points() + BOUND * bounds),
            dive: None,
        }
    }

    /// The way over the end of a Dock this far `ahead` that is closest to the natural stride, and
    /// how far from it that is.
    fn over(first: First, way: f64, ahead: f64, height: f64) -> Option<(f64, Self)> {
        let near = |points: f64| (points / BOUND) as u32;
        let all = near(way).saturating_sub(3)..=near(way) + 1;
        let before = near(ahead).saturating_sub(2)..=near(ahead) + 1;
        all.flat_map(|bounds| before.clone().map(move |i| (bounds, i)))
            .filter(|(bounds, i)| i <= bounds && (*i > 0 || first == First::Bolt))
            .filter_map(|(bounds, i)| {
                let mut hop = 0.;
                let mut route = Self {
                    first,
                    bounds,
                    stretch: 1.,
                    dive: Some((i, 0)),
                };
                // The farther from the end it takes off, the higher it has to hop to get its hind
                // paws past that, and the farther it flies.
                for _ in 0..8 {
                    let clear = (ahead - route.start(i) - HEEL) / route.speed(i);
                    hop = (0.5 * GRAVITY * clear - TUCK / clear).max(0.);
                    let air = (hop + (hop * hop + 2. * GRAVITY * height).sqrt()) / GRAVITY;
                    route.dive = Some((i, (1000. * air).round() as Ms));
                    route.stretch *= way / route.start(bounds + 1);
                }
                let fits = hop <= HOP
                    && STRETCH.contains(&route.stretch)
                    && route.start(i) + TOES + ROUND <= ahead;
                fits.then(|| ((route.stretch - 1.).abs() + hop / 1000., route))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Points a second in the air.
    fn speed(&self, i: u32) -> f64 {
        let [a, b] = AIR[usize::from(i > 0)].map(|ms| ms as f64);
        1000. * self.stretch * (self.usual(i, b) - self.usual(i, a)) / (b - a)
    }

    /// Where a bound starts.
    fn start(&self, i: u32) -> f64 {
        let Some(before) = i.checked_sub(1) else {
            return 0.;
        };
        let farther = match self.dive {
            Some((dive, air)) if dive < i => {
                let [a, b] = AIR[usize::from(dive > 0)];
                self.speed(dive) * (air as f64 - (b - a) as f64) / 1000.
            }
            _ => 0.,
        };
        self.stretch * (self.first.points() + BOUND * f64::from(before)) + farther
    }

    fn total(&self) -> Ms {
        if self.is_run() {
            (0..=self.bounds).map(|i| self.duration(i)).sum()
        } else {
            0
        }
    }

    fn is_run(&self) -> bool {
        self.stretch > 0.
    }

    fn duration(&self, i: u32) -> Ms {
        let ms = if i == 0 { self.first.ms() } else { BOUND_MS };
        match self.dive {
            Some((dive, air)) if dive == i => {
                let [a, b] = AIR[usize::from(i > 0)];
                ms - (b - a) + air
            }
            _ => ms,
        }
    }

    /// The point of a usual bound that this one has got to, and how far the cat is by then.
    fn at(&self, i: u32, elapsed: f64) -> (f64, f64) {
        let elapsed = elapsed.min(self.duration(i) as f64);
        match self.dive {
            Some((dive, air)) if dive == i => {
                let [a, b] = AIR[usize::from(i > 0)].map(|ms| ms as f64);
                let flown = (elapsed - a).clamp(0., air as f64);
                let longer = flown * (1. - (b - a) / air as f64);
                let ms = elapsed - longer;
                (
                    ms,
                    self.stretch * self.usual(i, ms) + self.speed(i) * longer / 1000.,
                )
            }
            _ => (elapsed, self.stretch * self.usual(i, elapsed)),
        }
    }

    /// How far a bound of the usual length has got.
    fn usual(&self, i: u32, ms: f64) -> f64 {
        if i == 0 {
            self.first.at(ms)
        } else {
            BOUND * ms / BOUND_MS as f64
        }
    }
}

/// The bound off the end of a Dock and down to the floor, by where the cat is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dive {
    height: f64,
    start: f64,
    /// Where it takes off and touches down.
    air: [f64; 2],
    seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    /// Points over the floor.
    pub height: f64,
    /// The share of the way down.
    pub down: f64,
    pub flying: bool,
    /// Radians by which the body tips forward.
    pub pitch: f64,
}

impl Dive {
    /// `None` before that bound and once the cat runs on level again.
    pub fn at(&self, x: f64) -> Option<Fall> {
        let [off, down] = self.air;
        let sign = (down - off).signum();
        let t = (x - off) / (down - off);
        let level = (x - down) * sign / LEVEL;
        if (x - self.start) * sign < 0. || level >= 1. {
            return None;
        }
        let flown = t.clamp(0., 1.);
        let arc = 0.5 * GRAVITY * self.seconds.powi(2);
        let height = self.height * (1. - flown) + arc * flown * (1. - flown);
        // With a hop the nose goes up first.
        let hop = (arc / self.height - 1.).clamp(0., 1.);
        let pitch = PITCH * (smooth(flown) - 0.5 * hop * (std::f64::consts::PI * flown).sin());
        Some(Fall {
            height,
            down: (1. - height / self.height).clamp(0., 1.),
            flying: (0. ..1.).contains(&t),
            pitch: pitch * (1. - smooth(level)),
        })
    }
}

pub(super) fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl CatSchedule {
    pub(super) fn fleeing(&self) -> bool {
        matches!(self.state, Alarm | Spin | Dash | Leap | Climb | Alight)
    }

    /// The share of `gather` it takes to get up on all four paws from here.
    pub(super) fn rouse(&self) -> f64 {
        use rouse::*;
        let phase = self.clock.elapsed / self.clock.duration.max(1) as f64;
        let ms = match (self.state, self.stage) {
            (Sleep, _) => JOLT,
            (LieDown, _) => PERK + UNCURL * phase,
            (Loaf, Stage::Hold) => PERK,
            (Loaf, Stage::Exit) => COIL + UNFOLD * (1. - phase),
            (Loaf, _) => COIL + UNFOLD * phase,
            (WakeUp, _) => COIL + WAKE * (1. - phase),
            (Stand | Rub, _) => return 0.,
            (Sit, _) if self.beats.current().is_none() => return 0.,
            (Hug, _) => return 1.6,
            (SitFront | Turn | Crouch | Stretch | Shove, _) => return 0.8,
            _ => return 0.45,
        };
        (ms - COIL) / self.timing.gather[0] as f64
    }

    /// Milliseconds until the cat runs, and from there until it is up the edge.
    pub fn escape_ms(&self, refuge: Refuge) -> Option<[Ms; 2]> {
        let x = self.x + self.walk_offset();
        let gather = self.timing.gather[0] as f64 * self.rouse();
        let [a, b] = self.span;
        if self.reduced
            || self.plow_reacted
            || self.nap.inside && !self.nap.rests
            || x < a
            || refuge.drop.is_none() && !(a..=b).contains(&refuge.leap)
            || self.vault_airborne()
            || !GROUNDED.contains(&self.state)
        {
            return None;
        }
        let ms = |state| self.timing.clip(state).duration[0];
        let (_, route) = refuge.route(x)?;
        let mut alarm = ms(Alarm) + gather as Ms;
        if refuge.side != self.facing {
            alarm += ms(Spin);
        }
        let run = route.total() + refuge.leap_ms(ms(Leap)) + refuge.climb_ms();
        Some([alarm, run])
    }

    pub(super) fn flee(&mut self, refuge: Refuge) {
        self.enter(Alarm);
        self.plow_reacted = true;
        self.plow_watch = false;
        (self.struck, self.rear) = (false, false);
        self.ball = None;
        self.chase = None;
        self.run.refuge = Some(refuge);
    }

    pub(super) fn run_off(&mut self) {
        let refuge = self.run.refuge;
        if self.state == Alarm && refuge.is_some_and(|refuge| refuge.side != self.facing) {
            self.enter(Spin);
        } else {
            let route = refuge.and_then(|refuge| refuge.route(self.x));
            self.run.route = route.map_or_else(Route::default, |(_, route)| route);
            self.run.bound = 0;
            if !self.springs() {
                self.enter(Dash);
            } else if !self.nap.inside {
                self.enter(Leap);
            } else {
                // Somebody has moved the box, and the way out no longer leads there.
                self.enter(Startled);
                self.flinch_in_place = true;
            }
        }
        if matches!(self.state, Spin | Dash | Leap) {
            self.snow = false;
        }
    }

    pub(super) fn bursts(&self) -> bool {
        self.state == Dash && self.run.bound == 0 && self.run.route.first == First::Burst
    }

    /// Leaps from where it is.
    pub(super) fn springs(&self) -> bool {
        !self.run.route.is_run()
    }

    pub(super) fn bound(&mut self) {
        if self.run.bound == self.run.route.bounds {
            self.enter(Leap);
        } else {
            self.move_by(self.walk_offset());
            self.run.bound += 1;
            self.stage = Stage::Hold;
            self.clock.reset(self.bound_ms());
        }
    }

    pub(super) fn bound_ms(&self) -> Ms {
        self.run.route.duration(self.run.bound)
    }

    /// The point of the usual bound that this one has got to, and how far the cat is by then.
    pub(super) fn bound_at(&self) -> (f64, f64) {
        self.run.route.at(self.run.bound, self.clock.elapsed)
    }

    /// Off the end of the Dock on purpose.
    pub(super) fn diving(&self) -> bool {
        let dive = self.run.route.dive;
        self.state == Dash && dive.is_some_and(|(i, _)| i <= self.run.bound)
    }

    pub(super) fn leap_ms(&self, ms: Ms) -> Ms {
        self.run.refuge.map_or(ms, |refuge| refuge.leap_ms(ms))
    }

    /// The point of its clip that the leap has got to.
    pub(super) fn leap_phase(&self) -> f64 {
        let reach = self.run.refuge.map_or(0., |refuge| refuge.reach);
        phase(LEAP_MS, leap_airtime(reach), self.clock.elapsed)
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
        self.run.airtime = jump_airtime(self.x - edge);
    }

    /// When the jump off the edge gets to this point of its clip.
    pub(super) fn jump_ms(&self, ms: Ms) -> Ms {
        later(JUMP_MS, self.run.airtime, ms)
    }

    /// The point of the clip it has got to, on the same side of the turn as the way it faces.
    pub(super) fn jump_phase(&self) -> f64 {
        let phase = phase(JUMP_MS, self.run.airtime, self.clock.elapsed);
        let turn = self.timing.clip(Alight).markers[0].0[0] as f64;
        if self.marker == 0 {
            phase.min(turn * (1. - f64::EPSILON))
        } else {
            phase.max(turn)
        }
    }
}

/// How much longer than in `LEAP_MS` the cat is in the air on a leap over this distance.
pub fn leap_airtime(reach: f64) -> f64 {
    let [off, on] = LEAP_MS.map(|ms| ms as f64 / 1000.);
    ((reach - PUSH) / (FASTEST * (on - off))).max(1.)
}

/// How much longer than in `JUMP_MS` it is there on a jump over this distance.
pub fn jump_airtime(distance: f64) -> f64 {
    (distance.abs() / 52.).clamp(1., 4.).powf(0.4)
}

/// When a clip gets to `ms` if the cat is in the air for that many times as long.
fn later([off, on]: Range, airtime: f64, ms: Ms) -> Ms {
    ms + ((ms.clamp(off, on) - off) as f64 * (airtime - 1.)) as Ms
}

/// The point that such a clip has got to by then.
fn phase(air: Range, airtime: f64, elapsed: f64) -> f64 {
    let [off, on] = air.map(|ms| ms as f64);
    let flown = (elapsed - off).clamp(0., (on - off) * airtime);
    elapsed - flown * (1. - 1. / airtime)
}

/// The share of the first bound covered by this share of its time.
pub fn bolt_phase(t: f64) -> f64 {
    t.powf(1.6)
}
