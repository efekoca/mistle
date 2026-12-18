//! One cat on a monotonic active clock. Positions and spans are in screen points.

pub mod art;
mod beats;
mod interaction;
#[cfg(test)]
mod tests;
mod timing;

use State::*;
use beats::Beats;
pub use timing::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    Left,
    Right,
}

impl Facing {
    pub fn sign(self) -> f64 {
        if self == Self::Left { -1. } else { 1. }
    }

    pub fn reverse(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub floor: [f64; 2],
    /// The supporting horizontal Dock, if any.
    pub dock: Option<[f64; 2]>,
    /// Swept half-width supplied by the art, including any extra turn clearance.
    pub turn_margin: f64,
}

impl Surface {
    fn anchor(self, x: f64, margin: f64) -> f64 {
        let [a, b] = self.floor;
        if a + margin <= b - margin {
            x.clamp(a + margin, b - margin)
        } else {
            (a + b) * 0.5
        }
    }

    fn dock_span(self) -> Option<[f64; 2]> {
        let [left, right] = self.floor;
        let [a, b] = self.dock?;
        let span = [a.max(left), b.min(right)];
        (span[0] < span[1]).then_some(span)
    }

    /// A cat above a Dock that can host it stands on it, even near an end after the
    /// Dock shrinks; a floor cat only walks beside it, so it can't step up onto it.
    fn span(self, x: f64, margin: f64) -> ([f64; 2], bool) {
        let [left, right] = self.floor;
        match self.dock_span().filter(|[a, b]| b - a >= 2. * margin) {
            Some([a, b]) if (a..=b).contains(&x) => ([a, b], true),
            Some([a, _]) if x < a => ([left, a], false),
            Some([_, b]) => ([b, right], false),
            None => (self.floor, false),
        }
    }
}

fn fits([a, b]: [f64; 2], x: f64, margin: f64) -> bool {
    a + margin <= x && x <= b - margin
}

#[derive(Clone, Copy, Debug)]
pub struct IdleSample {
    pub idle_ms: Ms,
    pub stale: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub surface: Surface,
    pub reduced: bool,
    pub idle: Option<IdleSample>,
}

impl Input {
    pub fn working(self, timing: &CatTiming) -> bool {
        self.idle
            .is_none_or(|s| s.stale || s.idle_ms < timing.quiet_ms)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ball {
    pub id: u64,
    pub x: f64,
    pub speed: f64,
    pub radius: f64,
    pub user_thrown: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Pressed,
    Petted,
    PickedUp,
    Dropped {
        x: f64,
    },
    /// Only single, free balls qualify. Never report a snowman segment.
    BallNear(Ball),
    BallContact {
        id: u64,
        speed: f64,
    },
    /// Physics confirmed the catch requested by PounceCatch.
    Caught(u64),
    BallGone(u64),
    HesperStart,
    LanternRaised,
    HesperEnd,
    PlowPassing(bool),
    SnowAccumulated,
    /// The supporting Dock dropped enough to require a landing onto its new top.
    SupportLowered,
    Pause,
    Resume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Clip,
    Hold,
    Exit,
    ClearSnow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OneShot {
    pub at_ms: Ms,
    pub cue: Cue,
    pub ball: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame<'a> {
    pub state: State,
    pub stage: Stage,
    /// Clip, hold or exit time. Walk loops at one cycle.
    pub local_ms: f64,
    pub facing: Facing,
    pub seated_turn: bool,
    /// Accumulated path length, excluding drag and clip-local root motion.
    pub travel: f64,
    /// Distance from walk[0] within this stride, for Rig::walk.
    pub stride: f64,
    /// Horizontal travel only. Registration offsets stay in artwork units.
    pub root_scale: f32,
    /// One signed fraction of the authored head range per glance.
    pub glance: f32,
    pub x: f64,
    pub on_dock: bool,
    pub reduced: bool,
    pub beat: Option<(Beat, f64)>,
    pub next_change_ms: Option<Ms>,
    pub events: &'a [OneShot],
}

struct Random(u64);

impl Random {
    fn draw(&mut self, [min, max]: Range) -> Ms {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        min + (z ^ (z >> 31)) % (max - min + 1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.draw([0, 99]) < percent
    }
}

#[derive(Default)]
struct Clock {
    elapsed: f64,
    duration: Ms,
}

impl Clock {
    fn reset(&mut self, duration: Ms) {
        self.elapsed = 0.;
        self.duration = duration;
    }

    fn retime(&mut self, duration: Ms) {
        self.elapsed = self.elapsed * duration as f64 / self.duration as f64;
        self.duration = duration;
    }

    fn until(&self, at: Ms) -> Ms {
        if at == Ms::MAX {
            return Ms::MAX;
        }
        (at as f64 - self.elapsed).ceil() as Ms
    }
}

// Frequent snow must not restart the rest cycle or skip the post-nap stroll.
#[derive(Clone, Copy)]
enum AfterSnow {
    Sit(Ms),
    Loaf(Ms),
    Yawn,
}

pub struct CatSchedule {
    timing: CatTiming,
    rng: Random,
    last: Option<Ms>,
    now: Ms,
    paused: bool,
    reduced: bool,
    working: bool,
    state: State,
    stage: Stage,
    clock: Clock,
    marker: usize,
    beats: Beats,
    events: Vec<OneShot>,
    facing: Facing,
    x: f64,
    travel: f64,
    span: [f64; 2],
    turn_margin: f64,
    dock: bool,
    turn_from: State,
    stand_from: State,
    fall_ms: Ms,
    walk_until: Ms,
    pet_until: Ms,
    stopping: bool,
    visiting: bool,
    watch: bool,
    lantern: bool,
    plow: bool,
    snow: bool,
    after_snow: Option<AfterSnow>,
    ball: Option<Ball>,
    approached: bool,
    caught: bool,
    attached: bool,
    impact: Option<u64>,
}

impl CatSchedule {
    pub fn new(seed: u64, x: f64, timing: CatTiming) -> Self {
        Self {
            timing,
            rng: Random(seed),
            last: None,
            now: 0,
            paused: false,
            reduced: false,
            working: true,
            state: Sit,
            stage: Stage::Hold,
            clock: Clock::default(),
            marker: 0,
            beats: Beats::default(),
            events: Vec::with_capacity(8),
            facing: Facing::Right,
            x,
            travel: 0.,
            span: [0.; 2],
            turn_margin: 0.,
            dock: false,
            turn_from: Sit,
            stand_from: Sit,
            fall_ms: 0,
            walk_until: 0,
            pet_until: 0,
            stopping: false,
            visiting: false,
            watch: false,
            lantern: false,
            plow: false,
            snow: false,
            after_snow: None,
            ball: None,
            approached: false,
            caught: false,
            attached: false,
            impact: None,
        }
    }

    /// The first update starts the clock. Later inputs take priority at their timestamp.
    /// Call at each event or deadline, and between deadlines to sample moving poses.
    pub fn update(&mut self, now_ms: Ms, input: Input, events: &[Event]) -> Frame<'_> {
        self.update_with_drop(now_ms, input, events, None)
    }

    /// Distances to the floor and Dock in points, measured from the last displayed anchor.
    pub fn update_with_drop(
        &mut self,
        now_ms: Ms,
        input: Input,
        events: &[Event],
        drop: Option<[f64; 2]>,
    ) -> Frame<'_> {
        self.events.clear();
        let last = self.last.replace(now_ms);
        if last.is_none() {
            self.x = input.surface.anchor(self.x, self.timing.edge_margin);
            (self.span, self.dock) = input.surface.span(self.x, self.timing.edge_margin);
            self.working = input.working(&self.timing);
            self.reduced = input.reduced;
            self.hold();
        }
        let delta = if self.paused {
            0
        } else {
            now_ms.saturating_sub(last.unwrap_or(now_ms))
        };
        let end = self.now + delta;
        loop {
            let next = self.next();
            if next >= end {
                break;
            }
            self.advance(next);
            self.step();
        }
        self.advance(end);
        self.signals(events);
        if self.paused {
            if self.attached {
                self.cancel_play();
            }
            if matches!(self.state, Carried | Dangle) {
                self.drop_at(self.x, input.surface);
            }
        } else {
            let was_landing = self.state == Land;
            self.environment(input);
            self.direct(events, input.surface);
            if !was_landing
                && self.state == Land
                && let Some(heights) = drop
            {
                self.fall_ms = CatTiming::fall_ms(heights[self.dock as usize]);
                self.clock.reset(self.land_duration());
            }
            self.respond();
            while self.next() == self.now {
                self.step();
            }
        }
        for event in &mut self.events {
            event.at_ms += now_ms - self.now;
        }
        let next = self.next();
        let dx = self.walk_offset();
        Frame {
            state: self.state,
            stage: self.stage,
            local_ms: self.local_ms(),
            facing: self.facing,
            seated_turn: self.state == Turn && self.turn_from == Sit,
            x: self.x + dx,
            travel: self.travel + dx.abs(),
            stride: dx.abs(),
            glance: self.beats.glance,
            root_scale: match self.state {
                Pounce => self.jump_scale() as f32,
                Startled if !self.room(self.timing.startle_dx) => 0.,
                _ => 1.,
            },
            on_dock: self.dock,
            reduced: self.reduced,
            beat: self.beats.current().or_else(|| {
                (self.state == Crouch
                    && self.stage == Stage::Hold
                    && !self.reduced
                    && self.clock.elapsed < art::TAIL_TIP as f64)
                    .then_some((Beat::TailTip, self.clock.elapsed))
            }),
            next_change_ms: (!self.paused && next != Ms::MAX).then(|| now_ms + (next - self.now)),
            events: &self.events,
        }
    }

    fn advance(&mut self, to: Ms) {
        let dt = to - self.now;
        self.clock.elapsed += dt as f64;
        self.beats.advance(dt);
        self.now = to;
    }

    fn blocked(&self) -> bool {
        self.working || self.visiting || self.plow
    }

    fn land_duration(&self) -> Ms {
        let clip = self.timing.clip(Land);
        if self.reduced {
            clip.duration[1]
        } else {
            self.fall_ms + (clip.duration[0] - clip.markers[0].0[0])
        }
    }

    // Only stretch the airborne interval. Recovery and its cues keep their authored spacing.
    fn local_ms(&self) -> f64 {
        let elapsed = self.clock.elapsed;
        if self.state != Land || self.reduced {
            return elapsed;
        }
        let contact = self.timing.clip(Land).markers[0].0[0] as f64;
        let fall = self.fall_ms as f64;
        if elapsed < fall {
            elapsed * contact / fall
        } else {
            contact + (elapsed - fall)
        }
    }

    fn next_marker(&self) -> Option<Marker> {
        let clip = self
            .timing
            .clip(self.state)
            .for_posture(self.turn_from == Sit);
        let markers = match self.stage {
            Stage::Clip => clip.markers,
            Stage::Exit => clip.exit_markers,
            _ => return None,
        };
        let mut marker = *markers.get(self.marker)?;
        if self.state == Land {
            marker.0[0] = self.fall_ms + (marker.0[0] - clip.markers[0].0[0]);
        }
        Some(marker)
    }

    fn next(&self) -> Ms {
        let mut delay = self.state_delay();
        if let Some(Marker(times, _)) = self.next_marker() {
            delay = delay.min(self.clock.until(times[self.reduced as usize]));
        }
        self.now
            .saturating_add(delay)
            .min(self.beats.next(self.now))
    }

    fn step(&mut self) {
        if let Some(Marker(times, cue)) = self.next_marker() {
            if self.clock.until(times[self.reduced as usize]) == 0 {
                self.marker += 1;
                self.fire(cue);
                return;
            }
        }
        if self.state_delay() == 0 {
            self.finish();
            self.respond();
        } else {
            self.beats.step(self.now, &self.timing, &mut self.rng);
        }
    }

    fn state_delay(&self) -> Ms {
        match (self.state, self.stage) {
            (Sleep, Stage::Hold) if self.blocked() => Ms::MAX,
            (Sit | Loaf, Stage::Hold) if self.visiting || self.plow => Ms::MAX,
            _ => self.clock.until(self.clock.duration),
        }
    }

    fn hold(&mut self) {
        let duration = match self.state {
            Sit => self.rng.draw(self.timing.sit_to_loaf),
            Stand => self.rng.draw(match self.stand_from {
                Stop => self.timing.after_stop,
                Turn => self.timing.after_turn,
                _ => self.timing.stand_hold,
            }),
            SitFront => self.rng.draw(self.timing.front_hold),
            Loaf => match self.after_snow.take() {
                Some(AfterSnow::Loaf(left)) => left,
                _ => self.rng.draw(self.timing.loaf_to_lie_down),
            },
            Sleep => self.rng.draw(self.timing.sleep_to_wake),
            Crouch => self.rng.draw(self.timing.crouch_hold),
            _ => Ms::MAX,
        };
        self.stage = Stage::Hold;
        self.clock.reset(duration);
        self.plan_beats();
    }

    fn plan_beats(&mut self) {
        self.beats.plan(
            self.now,
            &self.timing,
            &mut self.rng,
            self.state,
            self.working,
            self.reduced,
        );
    }

    fn exit(&mut self) {
        self.beats.cancel(self.now, &self.timing);
        self.stage = Stage::Exit;
        self.marker = 0;
        self.clock
            .reset(self.timing.clip(self.state).exit[self.reduced as usize]);
    }

    fn enter(&mut self, state: State) {
        let clip = self.timing.clip(state).for_posture(self.state == Sit);
        debug_assert!(
            clip.from.contains(&self.state) || state == Petted && GROUNDED.contains(&self.state),
            "{:?} -> {state:?}",
            self.state
        );
        self.beats.cancel(self.now, &self.timing);
        if self.attached {
            self.fire(Cue::BallRelease);
        }
        if self.state == Walk {
            self.move_by(self.walk_offset());
        }
        if state == Turn {
            self.turn_from = self.state;
        } else if state == Stand {
            self.stand_from = self.state;
            if self.state == Stop {
                self.stopping |= self.now >= self.walk_until;
            }
        }
        if !matches!(state, Sit | Loaf | Shake) {
            self.after_snow = None;
        }
        self.state = state;
        self.stage = Stage::Clip;
        self.marker = 0;
        self.clock.reset(clip.duration[self.reduced as usize]);
        match state {
            Land => {
                self.walk_until = 0;
                self.fall_ms = clip.markers[0].0[0];
            }
            Stand => self.hold(),
            Sit | Sleep => {
                self.walk_until = 0;
                self.hold();
            }
            Walk => {
                if self.walk_until == 0 {
                    self.walk_until = self.now + self.rng.draw(self.timing.walk_stroll);
                }
                self.stopping = false;
            }
            Crouch => self.clock.reset(art::CROUCH_HOLD[self.reduced as usize]),
            Pounce => self.caught = false,
            _ => {}
        }
    }

    fn jump_scale(&self) -> f64 {
        self.timing.jump_distance.clamp(0., self.timing.max_jump) / art::JUMP
    }

    fn walk_offset(&self) -> f64 {
        if self.state != Walk {
            return 0.;
        }
        let phase = (self.clock.elapsed / self.clock.duration as f64).min(1.);
        self.facing.sign() * self.timing.cycle_distance * phase
    }

    fn move_by(&mut self, dx: f64) {
        self.x += dx;
        self.travel += dx.abs();
    }

    fn room(&self, distance: f64) -> bool {
        fits(
            self.span,
            self.x + self.facing.sign() * distance,
            self.timing.edge_margin,
        )
    }

    fn can_turn(&self) -> bool {
        fits(
            self.span,
            self.x,
            self.turn_margin.max(self.timing.edge_margin),
        )
    }

    fn finish(&mut self) {
        match (self.state, self.stage) {
            (_, Stage::ClearSnow) | (Shake, _) => self.finish_snow(),
            (SitFront | Loaf | Crouch, Stage::Exit) => self.enter(Sit),
            (Petted, Stage::Exit) => {
                let loaf = self.rng.chance(self.timing.loaf_percent);
                self.enter(if loaf { Loaf } else { Sit });
            }
            (Sit, _) => self.enter(Loaf),
            (Crouch, Stage::Clip)
                if self.clock.duration > art::CROUCH_HOLD[self.reduced as usize] =>
            {
                self.enter(Pounce)
            }
            (SitFront | Loaf | Crouch, Stage::Clip) | (Dangle, _) => self.hold(),
            (Petted, Stage::Clip) if self.pet_until > self.now => {
                self.stage = Stage::Hold;
                self.clock.reset(self.pet_until - self.now);
            }
            (SitFront | Petted, _) => self.exit(),
            (Loaf, _) => self.enter(LieDown),
            (LieDown, _) => self.enter(Sleep),
            (Sleep, _) => self.enter(WakeUp),
            (WakeUp, _) => {
                self.enter(Sit);
                if self.snow && !self.blocked() {
                    self.after_snow = Some(AfterSnow::Yawn);
                } else if !self.blocked() {
                    self.enter(Yawn);
                }
            }
            (Yawn, _) => {
                let rise = !self.blocked() && self.rng.chance(self.timing.rise_percent);
                self.enter(if rise { SitToStand } else { Sit });
            }
            (SitToStand | Stretch | Stop | Land, _) => self.enter(Stand),
            (Stand, _) if self.blocked() || self.snow => self.enter(StandToSit),
            (Stand, _) => match self.stand_from {
                SitToStand => self.enter(Stretch),
                Stretch | Land if self.rng.chance(self.timing.stroll_percent) => self.stroll(),
                Stop if !self.stopping && !self.room(self.timing.cycle_distance) => self.stroll(),
                Turn if self.room(self.timing.cycle_distance) => self.enter(Start),
                _ => self.enter(StandToSit),
            },
            (Start, _) => self.enter(Walk),
            (Walk, _) => {
                if self.stopping
                    || self.now >= self.walk_until
                    || !self.room(2. * self.timing.cycle_distance)
                {
                    self.enter(Stop);
                } else {
                    self.move_by(self.walk_offset());
                    self.clock.elapsed = 0.;
                }
            }
            (Turn, _) => self.enter(if self.ball.is_some() {
                Crouch
            } else {
                self.turn_from
            }),
            (Pounce, _) => {
                self.move_by(self.facing.sign() * art::JUMP * self.jump_scale());
                self.cancel_play();
            }
            (Crouch | Bat | Hug, _) => self.cancel_play(),
            (Carried, _) => self.enter(Dangle),
            (Startled, _) => {
                if !self.reduced && self.room(self.timing.startle_dx) {
                    self.move_by(self.facing.sign() * self.timing.startle_dx);
                }
                if self.snow && !self.blocked() && !self.reduced {
                    self.snow = false;
                    self.enter(Shake);
                } else {
                    self.enter(Sit);
                }
            }
            (StandToSit, _) => self.enter(Sit),
        }
    }

    fn stroll(&mut self) {
        let stride = self.timing.cycle_distance;
        self.enter(if self.room(stride) {
            Start
        } else if self.can_turn() && self.room(-stride) {
            Turn
        } else {
            StandToSit
        });
    }

    fn fire(&mut self, cue: Cue) {
        if cue == Cue::HugBranch && !self.caught
            || matches!(cue, Cue::PounceCatch | Cue::BallContact) && self.ball.is_none()
        {
            return;
        }
        self.events.push(OneShot {
            at_ms: self.now,
            cue,
            ball: match cue {
                Cue::BallContact
                | Cue::PounceCatch
                | Cue::HugBranch
                | Cue::BallAttach
                | Cue::BallRelease => self.ball.map(|b| b.id),
                _ => None,
            },
        });
        match cue {
            Cue::SwapFacing => self.facing = self.facing.reverse(),
            Cue::BallAttach => self.attached = true,
            Cue::BallRelease => self.attached = false,
            Cue::HugBranch => {
                let dx = self.timing.branch_dx * self.jump_scale();
                self.move_by(self.facing.sign() * dx);
                self.enter(Hug);
            }
            _ => {}
        }
    }

    fn finish_snow(&mut self) {
        if self.state == Shake {
            self.enter(Sit);
        } else {
            self.hold();
        }
        match self.after_snow {
            Some(AfterSnow::Loaf(_)) => self.enter(Loaf),
            Some(AfterSnow::Sit(left)) => {
                self.clock.duration = left;
                self.after_snow = None;
            }
            Some(AfterSnow::Yawn) if !self.blocked() => self.enter(Yawn),
            _ => self.after_snow = None,
        }
    }

    fn clear_snow(&mut self) {
        self.beats.cancel(self.now, &self.timing);
        self.stage = Stage::ClearSnow;
        self.clock.reset(self.timing.snow_clear);
    }

    fn environment(&mut self, input: Input) {
        let working = input.working(&self.timing);
        if self.working != working || self.reduced != input.reduced {
            self.working = working;
            self.reduced = input.reduced;
            self.retime();
        }
        self.turn_margin = input.surface.turn_margin;
        let (span, dock) = input
            .surface
            .span(self.x + self.walk_offset(), self.timing.edge_margin);
        self.span = span;
        if self.dock && !dock && GROUNDED.contains(&self.state) {
            self.enter(Land);
            self.ball = None;
        }
        self.dock = dock;
        if self.plow || self.visiting || self.working && self.ball.is_some_and(|b| !b.user_thrown) {
            self.cancel_play();
        }
    }

    fn retime(&mut self) {
        let clip = self
            .timing
            .clip(self.state)
            .for_posture(self.turn_from == Sit);
        let mode = self.reduced as usize;
        match self.stage {
            Stage::Hold if self.state != Petted => self.plan_beats(),
            Stage::Hold => {}
            Stage::Exit => self.clock.retime(clip.exit[mode]),
            Stage::ClearSnow => {}
            Stage::Clip if self.state == Land => self.clock.retime(self.land_duration()),
            Stage::Clip if self.state == Crouch => {
                if self.clock.duration > art::CROUCH_HOLD[0]
                    && self.clock.duration == clip.duration[0]
                {
                    if self.reduced {
                        self.enter(Bat);
                    }
                } else {
                    self.clock.retime(art::CROUCH_HOLD[mode]);
                }
            }
            Stage::Clip if self.reduced && self.state == Shake => {
                let phase = self.clock.elapsed / self.clock.duration as f64;
                self.enter(Sit);
                self.clear_snow();
                self.clock.elapsed = phase * self.clock.duration as f64;
            }
            Stage::Clip if self.reduced && matches!(self.state, Pounce | Hug) => {
                let phase = self.clock.elapsed / self.clock.duration as f64;
                let contacted = self.state == Hug || self.marker > 0;
                self.enter(Sit);
                self.enter(Bat);
                self.clock.elapsed = phase * self.clock.duration as f64;
                if contacted {
                    self.marker = self.timing.clip(Bat).markers.len();
                }
            }
            Stage::Clip => self.clock.retime(clip.duration[mode]),
        }
    }

    fn respond(&mut self) {
        if self.lantern && matches!(self.state, SitFront | Sit | Loaf) && self.stage == Stage::Hold
        {
            self.beats.request(Beat::SlowBlink, self.now);
            self.lantern = false;
        }
        if self.state == Walk {
            self.stopping |= self.blocked() || self.snow || self.ball.is_some();
            if self.clock.elapsed == 0. && (self.stopping || !self.room(self.timing.cycle_distance))
            {
                self.enter(Stop);
            }
        } else if matches!(self.state, Loaf | SitFront)
            && self.stage != Stage::Exit
            && (self.ball.is_some()
                || self.state == Loaf && self.watch && !self.working && !self.plow
                || self.state == SitFront && !self.visiting)
        {
            self.exit();
        } else if self.ball.is_some() {
            self.pursue();
        } else if self.state == Loaf && self.stage == Stage::Hold && self.snow && !self.blocked() {
            self.after_snow = Some(AfterSnow::Loaf(self.clock.until(self.clock.duration)));
            self.exit();
        } else if self.state == Sit && self.stage == Stage::Hold {
            if self.watch && !self.plow && !self.working {
                self.watch = false;
                self.enter(SitFront);
            } else if self.snow && !self.blocked() {
                self.after_snow
                    .get_or_insert(AfterSnow::Sit(self.clock.until(self.clock.duration)));
                self.snow = false;
                if self.reduced {
                    self.clear_snow();
                } else {
                    self.enter(Shake);
                }
            }
        }
    }
}
