//! One cat on a monotonic active clock. Positions and spans are in points of her rig: a cat drawn
//! twice as large goes twice as far on the screen with each step.

mod beats;
mod behavior;
mod escape;
mod interaction;
mod name;
mod nap;
pub mod purr;
mod retreat;
mod rub;
mod shove;
mod size;
#[cfg(test)]
mod tests;
mod timing;
mod walk;

use crate::visit;
use State::*;
use beats::Beats;
pub use beats::{SNOW_START_COOLDOWN_MS, SNOW_START_DELAY};
use behavior::Mood;
use escape::Run;
pub use escape::{
    BOUND_MS, BURST_MS, Dive, Drop, Fall, JUMP_MS, LEAP_MS, PUSH, Refuge, SLIDE_MS, STROKE_MS,
    bolt_phase, jump_airtime, leap_airtime, rouse,
};
use interaction::RISE_MS;
pub use name::{CAT_NAME_LIMIT, CatName, DEFAULT_CAT_NAME};
pub(crate) use nap::box_room;
pub use nap::{Boxed, SEAT};
pub use rub::Snowman;
pub use shove::strain;
pub use size::{SIZES, valid_size};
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
    pub fn span(self, x: f64, margin: f64) -> ([f64; 2], bool) {
        let [left, right] = self.floor;
        // A cat on its way in from beyond an edge walks on what that edge offers.
        let x = x.max(left).min(right);
        match self.dock_span().filter(|[a, b]| b - a >= 2. * margin) {
            Some([a, b]) if (a..=b).contains(&x) => ([a, b], true),
            Some([a, _]) if x < a => ([left, a], false),
            Some([_, b]) => ([b, right], false),
            None => (self.floor, false),
        }
    }

    /// Where a Dock that has grown into the `beside` part of the floor leaves a cat at `x`: it
    /// pushes her along instead of coming up under her, as long as there is room.
    fn beside_dock(self, x: f64, beside: [f64; 2]) -> f64 {
        let [left, right] = self.floor;
        match self.dock_span() {
            Some([_, b]) if beside[0] > left && b > beside[0] && right - b >= 2. * NOSE => {
                x.max(b + NOSE)
            }
            Some([a, _]) if beside[1] < right && a < beside[1] && a - left >= 2. * NOSE => {
                x.min(a - NOSE)
            }
            _ => x,
        }
    }

    /// Where a cat that comes down to the floor at `x` is clear of the Dock, if there is room.
    fn clear_of_dock(self, x: f64) -> f64 {
        let [left, right] = self.floor;
        match self.dock_span() {
            Some([_, b]) if x > b && right - b >= 2. * NOSE => x.max(b + NOSE),
            Some([a, _]) if x < a && a - left >= 2. * NOSE => x.min(a - NOSE),
            _ => x,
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
    /// Centre of a carried snowman's base, measured up from the cat's lane.
    Lifted {
        x: f64,
        height: f64,
    },
    /// A heap forming on the floor or Dock. Contact was `ago` milliseconds before this sample.
    Shattered {
        x: f64,
        dock: bool,
        radius: f64,
        ago: Ms,
    },
    /// `rear` is a hit from behind, out of the cat's sight.
    BallContact {
        id: u64,
        speed: f64,
        rear: bool,
    },
    /// Physics confirmed the catch requested by PounceCatch.
    Caught(u64),
    BallGone(u64),
    HesperStart,
    /// Hesper has come for the cat, is this near and strokes it or not.
    HesperNear {
        x: f64,
        strokes: bool,
    },
    LanternRaised,
    HesperEnd,
    PlowPassing(bool),
    /// The snowplow is approaching the cat on the same lane.
    PlowNear,
    /// The snowplow is coming and there is somewhere to get out of its way.
    Flee(Refuge),
    SnowAccumulated,
    /// Unobstructed snowfall at the seated cat's position.
    FallingSnow,
    /// Snowfall transitioned from off to falling snow.
    SnowfallStarted,
    /// Snowfall stopped before a delayed start glance played.
    SnowfallStopped,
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
    /// Forward distance within the current start, walk or stop clip.
    pub stride: f64,
    /// Horizontal travel only. Registration offsets stay in artwork units.
    pub root_scale: f32,
    /// The ball she pushes is right before her face, or the edge that she leaps at.
    pub close: bool,
    /// The run starts out of the Cozy Box, and this is its first bound.
    pub bursts: bool,
    /// One signed fraction of the authored head range per glance.
    pub glance: f32,
    pub x: f64,
    pub on_dock: bool,
    pub boxed: Option<Boxed>,
    pub reduced: bool,
    pub beat: Option<(Beat, f64)>,
    /// How many breaths are over, counted from the one in which a purr began.
    pub purr: Option<f64>,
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
    /// How many times as large as in her rig she is drawn. The world has to be that much smaller.
    size: f64,
    resized: bool,
    seed: u64,
    rng: Random,
    local_hour: u8,
    mood: Mood,
    purr: purr::Purr,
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
    /// Where a ball stops her: too heavy, or with nowhere left to roll.
    limits: [f64; 2],
    turn_margin: f64,
    on_lane: bool,
    dock: bool,
    turn_from: State,
    stand_from: State,
    fall_ms: Ms,
    walk_until: Ms,
    last_step: Option<f64>,
    /// Where a cat walking in from beyond the screen edge is headed.
    arrival: Option<f64>,
    pet_until: Ms,
    /// The share of the extra time a pickup or a stroke takes from another posture.
    gathering: f64,
    /// Until then the cat may still be sitting up from a hug it let go of.
    rising_until: Ms,
    stopping: bool,
    visiting: bool,
    watch: bool,
    lantern: bool,
    /// Where Hesper is, who has come for the cat, and whether the cat has been stroked yet.
    guest: Option<f64>,
    greeted: bool,
    plow: bool,
    plow_reacted: bool,
    plow_watch: bool,
    run: Run,
    retreat: retreat::Retreat,
    rub: rub::Visit,
    nap: nap::Nap,
    flinch_in_place: bool,
    snow: bool,
    /// A snowball hit the cat, from behind if `rear`. It shakes itself even beside a busy user,
    /// who has just thrown it.
    struck: bool,
    rear: bool,
    after_snow: Option<AfterSnow>,
    ball: Option<Ball>,
    /// The thrown ball the cat gets up and walks to.
    chase: Option<u64>,
    caught: bool,
    attached: bool,
    /// She pushes a ball from where she sits instead of leaning across to it.
    close: bool,
    impact: Option<u64>,
}

impl CatSchedule {
    pub fn new(seed: u64, x: f64, timing: CatTiming) -> Self {
        Self {
            timing,
            size: 1.,
            resized: false,
            seed,
            rng: Random(seed),
            local_hour: 12,
            mood: Mood::default(),
            purr: purr::Purr::default(),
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
            limits: [f64::NEG_INFINITY, f64::INFINITY],
            turn_margin: 0.,
            on_lane: false,
            dock: false,
            turn_from: Sit,
            stand_from: Sit,
            fall_ms: 0,
            walk_until: 0,
            last_step: None,
            arrival: None,
            pet_until: 0,
            gathering: 0.,
            rising_until: 0,
            stopping: false,
            visiting: false,
            watch: false,
            lantern: false,
            guest: None,
            greeted: false,
            plow: false,
            plow_reacted: false,
            plow_watch: false,
            run: Run::default(),
            retreat: retreat::Retreat::default(),
            rub: rub::Visit::default(),
            nap: nap::Nap::default(),
            flinch_in_place: false,
            snow: false,
            struck: false,
            rear: false,
            after_snow: None,
            ball: None,
            chase: None,
            caught: false,
            attached: false,
            close: false,
            impact: None,
        }
    }

    /// Start beyond the left edge and walk in, before the first update.
    /// Returns the start, or `None` when a Dock leaves no room beside it for strolls and a visitor.
    pub fn arrive(&mut self, surface: Surface) -> Option<f64> {
        let margin = self.timing.edge_margin;
        let ([left, right], dock) = surface.span(surface.floor[0], margin);
        let last = right - margin;
        let stroll = self.timing.stroll_distance();
        let beside = !dock && right < surface.floor[1];
        let room = if beside {
            self.visitors(visit::meeting) + stroll
        } else {
            margin
        };
        if last - left - room < stroll {
            return None;
        }
        let quarter = surface.floor[0] * 0.75 + surface.floor[1] * 0.25;
        let goal = quarter.min(left + 8. * self.timing.cycle_distance);
        self.arrival = Some(goal.max(left + margin).min(last));
        self.x = left - REACH;
        self.state = Stand;
        Some(self.x)
    }

    /// The host supplies local wall time. The active clock stays monotonic.
    pub fn set_local_hour(&mut self, hour: u8) {
        self.local_hour = hour % 24;
    }

    pub fn cancel_pending_snow_watch(&mut self) {
        self.beats.cancel_snow_watch_pending();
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
        self.update_with_attention(now_ms, input, events, drop, None)
    }

    /// One-shot normalized horizontal screen direction from the cat's head (`-1..=1`).
    pub fn update_with_attention(
        &mut self,
        now_ms: Ms,
        input: Input,
        events: &[Event],
        drop: Option<[f64; 2]>,
        attention: Option<f32>,
    ) -> Frame<'_> {
        self.events.clear();
        let last = self.last.replace(now_ms);
        if last.is_none() {
            if self.arrival.is_none() {
                self.x = input.surface.anchor(self.x, self.timing.edge_margin);
            }
            (self.span, self.dock) = input.surface.span(self.x, self.timing.edge_margin);
            self.working = input.working(&self.timing);
            self.reduced = input.reduced;
            match self.state {
                Sit => self.hold(),
                Land => self.clock.reset(self.land_duration()),
                _ => {}
            }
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
            let was_landing = self.state == Land
                && !(self.catching_fall() && events.iter().any(|e| matches!(e, Event::PickedUp)));
            let env_fell = self.environment(input, events);
            let direct_fell = self.direct(events, input.surface);
            if (!was_landing || env_fell || direct_fell)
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
            // The hand stays free for a real ball, a stroke or a pickup.
            // Wait for a settled sit and leave the next rest deadline intact.
            if self.state == Sit
                && self.stage == Stage::Hold
                && !self.blocked()
                && !self.snow
                && self.ball.is_none()
                && !self.beats.snow_watch_pending()
                && !self.nap.inside
                && self.clock.elapsed >= 3250.
                && events.iter().any(|e| matches!(e, Event::FallingSnow))
            {
                self.beats
                    .catch_flake(self.now, &self.timing, self.state_delay());
            }
            if events.iter().any(|e| matches!(e, Event::SnowfallStarted))
                && !events
                    .iter()
                    .any(|e| matches!(e, Event::SnowfallStopped | Event::Pause))
            {
                self.schedule_snow_watch(events);
            }
            if let Some(direction) = attention {
                self.attend(direction, events);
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
                Startled if self.flinch_in_place || !self.room(self.startle_dx()) => 0.,
                Startled if self.rear => -1.,
                _ => 1.,
            },
            close: self.state == Shove && self.close || self.state == Leap && self.springs(),
            bursts: self.bursts(),
            on_dock: self.dock,
            boxed: self.boxed(),
            reduced: self.reduced,
            beat: self.beats.current().or_else(|| {
                (self.state == Crouch
                    && self.stage == Stage::Hold
                    && !self.reduced
                    && self.clock.elapsed < TAIL_TIP as f64)
                    .then_some((Beat::TailTip, self.clock.elapsed))
            }),
            purr: self.breath(),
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

    /// A busy user doesn't keep the cat from coming in, nor from going to bed in the box.
    fn blocked(&self) -> bool {
        self.working && self.arrival.is_none() && !self.nap.sleepy || self.passed()
    }

    /// A visitor or the plow is on the cat's lane.
    fn passed(&self) -> bool {
        self.visiting || self.plow
    }

    fn land_duration(&self) -> Ms {
        let clip = self.timing.clip(Land);
        if self.reduced {
            clip.duration[1]
        } else {
            self.fall_ms + (clip.duration[0] - clip.markers[0].0[0])
        }
    }

    fn contact_ms(&self) -> Ms {
        if self.reduced {
            self.timing.clip(Land).markers[0].0[1]
        } else {
            self.fall_ms
        }
    }

    // The descent stretches with release height, while compression and
    // recovery have their own clock. Change speed or style on the same side of contact.
    fn retime_drop(&mut self, previous_contact: Ms) {
        let from = previous_contact as f64;
        let to = self.contact_ms() as f64;
        let duration = self.land_duration();
        let t = self.clock.elapsed;
        self.clock.elapsed = if t < from {
            to * (t / from)
        } else {
            to + (duration as f64 - to) * ((t - from) / (self.clock.duration as f64 - from))
        };
        self.clock.duration = duration;
    }

    fn gather_ms(&self) -> Ms {
        let extra = (self.timing.gather[self.reduced as usize] as f64 * self.gathering) as Ms;
        // The pointer takes the weight immediately during a pickup.
        if self.state == Carried {
            extra / 2
        } else {
            extra
        }
    }

    fn local_ms(&self) -> f64 {
        if (self.state, self.stage) == (Rub, Stage::Exit) {
            return self.rub_return();
        }
        let elapsed = self.last_step_ms().unwrap_or(self.clock.elapsed);
        // Input at a deadline wins over the marker. Keep the visible pose
        // on the same side as the still-pending cue without moving the clock.
        if self.paused
            && self.state == Turn
            && let Some(Marker(at, Cue::SwapFacing)) = self.next_marker()
        {
            return elapsed.min(at[self.reduced as usize] as f64 * (1. - f64::EPSILON));
        }
        // Keep the authored phase in sync across a style or speed change.
        // Hold and exit retain their usual clocks, including repeated pets.
        if self.stage == Stage::Clip && (self.gather_ms() != 0 || self.state == StandToSit) {
            let duration = self.timing.clip(self.state).duration[self.reduced as usize];
            return elapsed * duration as f64 / self.clock.duration as f64;
        }
        if (self.state, self.stage) == (Climb, Stage::Exit) {
            return elapsed * SLIDE_MS as f64 / self.clock.duration as f64;
        }
        match self.state {
            Hop | Vault => return self.flight_time(),
            Dash => return self.bound_at().0,
            Leap => return self.leap_phase(),
            Alight => return self.jump_phase(),
            _ => {}
        }
        // Only stretch the airborne interval. Recovery keeps its cue spacing.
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
        if self.state == Dash {
            // Only the bound out of the Cozy Box has one.
            let lands = [nap::BURST.air[1] as Ms; 2];
            return self.nap.inside.then_some(Marker(lands, Cue::LandFore));
        }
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
        if self.state == Vault {
            marker.0 = [self.clock.duration - self.recovery(); 2];
        } else if self.state == Land {
            marker.0[0] = self.fall_ms + (marker.0[0] - clip.markers[0].0[0]);
        } else if self.state == Alight {
            marker.0 = marker.0.map(|ms| self.jump_ms(ms));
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
        if let Some(Marker(times, cue)) = self.next_marker()
            && self.clock.until(times[self.reduced as usize]) == 0
        {
            self.marker += 1;
            self.fire(cue);
            return;
        }
        if self.state_delay() == 0 {
            self.finish();
            self.respond();
        } else {
            self.step_beat();
        }
    }

    fn state_delay(&self) -> Ms {
        match (self.state, self.stage) {
            (Sleep, Stage::Hold) if self.passed() => Ms::MAX,
            (Sleep, Stage::Hold) if self.working => self.nap_left(),
            (Sit | Loaf, Stage::Hold) if self.visiting || self.plow => Ms::MAX,
            (SitFront, Stage::Hold) if self.plow && self.plow_reacted => Ms::MAX,
            (Stand, _) if self.stand_from == Rub && self.plow && !self.plow_reacted => Ms::MAX,
            _ => self.clock.until(self.clock.duration),
        }
    }

    fn hold(&mut self) {
        let duration = match self.state {
            Stand if self.stand_from == Rub => 420,
            Stand if self.rub.goal.is_some() && self.stand_from == Stop => 280,
            Stand if self.rub.goal.is_some() && matches!(self.stand_from, Start | Walk) => 600,
            Sit if self.rub.look => 380,
            SitFront if self.rub.look => 1850,
            Sit if self.nap.sleepy => self.rng.draw(if self.nap.inside {
                [3000, 7000]
            } else {
                [300, 600]
            }),
            Loaf if self.nap.sleepy => self.rng.draw([6000, 14_000]),
            Sit => match self.after_snow {
                Some(AfterSnow::Sit(left)) => left,
                _ => self.rest_duration(self.timing.sit_to_loaf),
            },
            Stand if self.retreating() => match self.stand_from {
                Shy => 350,
                Turn if self.retreat.toward != Some(self.facing) => 0,
                Turn => 200,
                _ => 300,
            },
            Stand => self.rng.draw(match self.stand_from {
                Stop => self.timing.after_stop,
                Turn => self.timing.after_turn,
                _ => self.timing.stand_hold,
            }),
            SitFront => self.rng.draw(self.timing.front_hold),
            Loaf => match self.after_snow.take() {
                Some(AfterSnow::Loaf(left)) => left,
                _ => self.rest_duration(self.timing.loaf_to_lie_down),
            },
            Sleep => self.rest_duration(self.timing.sleep_to_wake),
            Crouch => self.rng.draw(self.timing.crouch_hold),
            _ => Ms::MAX,
        };
        self.stage = Stage::Hold;
        self.clock.reset(duration);
        self.plan_beats();
    }

    fn plan_beats(&mut self) {
        if self.rub.look {
            if self.state == SitFront {
                self.beats.blink_once(self.now + 350);
            }
            return;
        }
        self.beats.plan(
            self.now,
            &self.timing,
            &mut self.rng,
            self.state,
            self.working,
            self.reduced,
        );
        self.plan_seated();
    }

    fn exit(&mut self) {
        self.beats.cancel(self.now, &self.timing);
        self.purr.cut(self.now);
        self.stage = Stage::Exit;
        self.marker = 0;
        self.clock
            .reset(self.timing.clip(self.state).exit[self.reduced as usize]);
    }

    fn enter(&mut self, state: State) {
        let clip = self.timing.clip(state).for_posture(self.state == Sit);
        debug_assert!(
            clip.from.contains(&self.state)
                || state == Petted && GROUNDED.contains(&self.state)
                || state == Land && matches!(self.state, Startled | Pounce)
                || state == Carried && self.catching_fall()
                || state == Land && matches!(self.state, Hop | HopOut)
                || state == Startled && matches!(self.state, Alarm | Spin | Dash | Hop | HopOut)
                || matches!(state, Land | Carried) && self.fleeing(),
            "{:?} -> {state:?}",
            self.state
        );
        if self.retreating()
            && matches!(
                state,
                Land | Carried | Petted | Alarm | Crouch | Bat | Shove | Shake | Startled
            )
        {
            self.interrupt_retreat();
        }
        let rouse = self.rouse();
        self.beats.cancel(self.now, &self.timing);
        if self.attached {
            self.fire(Cue::BallRelease);
        }
        if matches!(
            self.state,
            Start | Walk | Stop | Dash | Shy | Hop | HopOut | Vault
        ) {
            self.move_by(self.walk_offset());
        } else if self.state == Pounce && state == Land {
            let cut = self.timing.clip(Pounce).markers.last().unwrap().0[0] as f64;
            let progress = (self.clock.elapsed / cut).clamp(0., 1.);
            let dx = self.facing.sign() * self.timing.branch_dx * self.jump_scale() * progress;
            let [a, b] = self.span;
            let margin = self.timing.edge_margin;
            let target = if b - a >= 2. * margin {
                (self.x + dx).clamp(a + margin, b - margin)
            } else {
                self.x
            };
            self.move_by(target - self.x);
        }
        self.last_step = None;
        self.leave_rub(state);
        if state == Carried
            || !matches!(state, Stand | Start | Walk | Stop)
                && self.x >= self.span[0] + self.timing.edge_margin
        {
            self.arrival = None;
        }
        if state == Turn {
            self.turn_from = self.state;
            self.stopping = false;
        } else if state == Stand {
            self.stand_from = self.state;
            if self.state == Stop {
                self.stopping |= self.now >= self.walk_until;
            }
        }
        if !matches!(state, Sit | Loaf | Shake) {
            self.after_snow = None;
        }
        self.struck &= matches!(state, Startled | Sit | Turn);
        self.nap.sleepy &= matches!(
            state,
            SitToStand
                | Stand
                | Start
                | Walk
                | Stop
                | Turn
                | Peer
                | Hop
                | Vault
                | Settle
                | Sit
                | Loaf
                | Shake
                | WakeUp
                | Yawn
        );
        if !self.nap.sleepy || state == Settle || state == Hop && !self.at_edge() {
            self.nap.trip = None;
        }
        if state != Vault {
            self.nap.after_landing = None;
        }
        if state == Carried {
            self.nap.inside = false;
        }
        self.gathering = match self.state {
            _ if state == Alarm => rouse,
            _ if !matches!(state, Petted | Carried) => 0.,
            SitToStand | Stand | StandToSit | Stretch | Start | Walk | Stop | Turn | SitFront
            | Hug | Shove | Shy | Peer | Settle | Rub | Vault => 1.,
            // Most of the way is over by half time, then a stroke needs less and less.
            _ => (self.rising_until.saturating_sub(self.now) as f64 * 2. / RISE_MS as f64).min(1.),
        };
        self.state = state;
        self.mood.enter(state, self.now);
        self.purr.cut(self.now);
        self.stage = Stage::Clip;
        self.marker = 0;
        self.clock
            .reset(clip.duration[self.reduced as usize] + self.gather_ms());
        match state {
            Land => {
                self.walk_until = 0;
                self.fall_ms = clip.markers[0].0[0];
            }
            Stand => self.hold(),
            StandToSit if self.rub.look => self.clock.reset(950),
            Sit | Sleep => {
                self.walk_until = 0;
                self.hold();
                self.drift_off();
            }
            Walk => {
                if self.walk_until == 0 {
                    self.walk_until = self.now + self.rng.draw(self.timing.walk_stroll);
                }
                self.stopping = false;
            }
            Startled => {
                self.rear = false;
                self.flinch_in_place = false;
            }
            Crouch => self.clock.reset(CROUCH_HOLD[self.reduced as usize]),
            Pounce => self.caught = false,
            Dash => self.clock.reset(self.bound_ms()),
            Leap => self.clock.reset(self.leap_ms(clip.duration[0])),
            Climb => self.clock.reset(self.climb_ms()),
            Alight => self.clock.reset(self.jump_ms(clip.duration[0])),
            Vault => self.clock.reset(self.flight_ms()),
            Hop => self.leap_into_box(),
            HopOut => self.aim_out_of_box(),
            _ => {}
        }
    }

    fn jump_scale(&self) -> f64 {
        self.timing.jump_distance.clamp(0., self.timing.max_jump) / JUMP
    }

    fn walk_offset(&self) -> f64 {
        if let Some(ms) = self.last_step_ms() {
            let duration = self.timing.clip(self.state).duration[0] as f64;
            return self.facing.sign() * self.timing.gait_distance(self.state, ms / duration);
        }
        let phase = self.clock.elapsed / self.clock.duration as f64;
        let distance = match self.state {
            Start | Walk | Stop => self.timing.gait_distance(self.state, phase),
            Dash => self.bound_at().1,
            Shy => self.hop_distance(),
            Vault => return self.vault_offset(),
            Hop | HopOut => self.leap_distance(),
            _ => return 0.,
        };
        self.facing.sign() * distance
    }

    fn move_by(&mut self, dx: f64) {
        self.x += dx;
        self.travel += dx.abs();
    }

    pub fn resize_floor(&mut self, previous_width: f64, width: f64) {
        let margin = self.timing.edge_margin.min(width * 0.5);
        if self.state == HopOut && self.nap.inside && self.x + self.nap.leap > width - margin {
            // The box will move inside the screen, but there is no longer room beyond it.
            self.enter(Startled);
            self.flinch_in_place = true;
        }
        let dx = self.walk_offset();
        let x = (self.x + dx) * width / previous_width;
        let left = if self.arrival.is_some() {
            -REACH
        } else {
            margin
        };
        self.x = x.clamp(left, width - margin) - dx;
    }

    /// Draws her `size` times as large from now on, in the same place.
    pub fn resize(&mut self, size: f64) {
        let by = self.size / size;
        self.size = size;
        let dx = self.walk_offset();
        self.x = (self.x + dx) * by - dx;
        self.arrival = self.arrival.map(|x| x * by);
        self.resized = true;
    }

    /// Brings a cat that has just grown away from the ends of her ground, along with the steps
    /// that she still has to take. Ground that is too narrow beside a wide Dock only has to keep
    /// her on the screen.
    fn fit_in(&mut self, [left, right]: [f64; 2], screen: [f64; 2]) {
        let margin = self.timing.edge_margin;
        let x = self.x + self.walk_offset();
        let to = self.x + self.facing.sign() * self.way(self.steps_left());
        let [low, high] = [left + margin - x.min(to), right - margin - x.max(to)];
        self.x += if low <= high {
            0_f64.clamp(low, high)
        } else if left > screen[0] {
            high.min(0.).max(left + 1. - x.min(to))
        } else {
            low.max(0.).min(right - 1. - x.max(to))
        };
    }

    /// Whether she may grow or shrink to `size` right now. A leap, a fall or a game is aimed at the
    /// world around her, so it ends first. On her way in she has to clear the edge at both sizes.
    pub fn resizable(&self, size: f64) -> bool {
        let reach = REACH * (size / self.size).max(1.);
        let outside = self.arrival.is_some() && self.x + self.walk_offset() < reach;
        !outside
            && !self.over_rim()
            && !matches!(
                self.state,
                Crouch
                    | Bat
                    | Pounce
                    | Hug
                    | Shove
                    | Carried
                    | Dangle
                    | Land
                    | Startled
                    | Shy
                    | Alarm
                    | Spin
                    | Dash
                    | Leap
                    | Climb
                    | Alight
                    | Hop
                    | HopOut
                    | Vault
                    | Rub
            )
    }

    /// Carry the current stride with its support, without counting it as a step.
    /// A newly shortened edge must still fit the steps needed to plant the paws.
    pub fn follow_edge(&mut self, dx: f64, span: [f64; 2]) -> bool {
        let x = self.x + dx;
        let stop = self.steps_left();
        let margin = self.timing.edge_margin.max(REACH);
        if !fits(span, x + self.walk_offset(), margin)
            || !fits(span, x + self.facing.sign() * self.way(stop), margin)
        {
            return false;
        }
        self.x = x;
        self.span = span;
        true
    }

    /// From the start of the current stride to where her paws can rest.
    fn steps_left(&self) -> f64 {
        match self.state {
            Start => 2. * self.timing.ramp_distance,
            Walk => self.timing.cycle_distance + self.timing.ramp_distance,
            Stop => self.timing.ramp_distance,
            _ => 0.,
        }
    }

    fn room(&self, distance: f64) -> bool {
        let margin = self.timing.edge_margin;
        let [mut a, mut b] = self.span;
        let entering = self.arrival.is_some() && self.x < a + margin;
        if self.arrival.is_some() {
            // It has to clear the edge it comes in over, even if a Dock turns up right there.
            b = b.max(a + 2. * margin + self.timing.cycle_distance);
            a = f64::NEG_INFINITY;
        }
        let to = self.x + self.facing.sign() * self.way(distance);
        (entering && to >= self.x || self.clear_path(to))
            && !self.nap.inside
            && fits([a, b], to, margin)
    }

    fn clear_path(&self, to: f64) -> bool {
        let [left, right] = self.limits;
        if to < self.x {
            to - NOSE >= left
        } else {
            to + NOSE <= right
        }
    }

    /// Whether visitors pass along her ground.
    pub fn set_on_lane(&mut self, on_lane: bool) {
        self.on_lane = on_lane;
    }

    /// Room for a stroll of her own. Hesper comes from the left, so there it ends early enough for
    /// a visit, unless that would leave her too little ground.
    fn room_to_stroll(&self, distance: f64) -> bool {
        let to = self.x + self.facing.sign() * distance;
        let [left, right] = self.span;
        let spare = right - left - self.timing.edge_margin - 2. * self.timing.stroll_distance();
        let visited = self.on_lane && !self.retreating() && to < self.x;
        let entrance = self.visitors(visit::entrance);
        self.room(distance) && !(visited && to - left < entrance.min(spare))
    }

    /// The room that a visitor needs beside her.
    fn visitors(&self, room: fn(f64) -> f64) -> f64 {
        room(self.size) / self.size
    }

    fn still_arriving(&self) -> bool {
        self.arrival.is_some() && !self.passed() && self.room(self.timing.stroll_distance())
    }

    /// The cat shies away from what startled it.
    fn startle_dx(&self) -> f64 {
        if self.rear {
            -self.timing.startle_dx
        } else {
            self.timing.startle_dx
        }
    }

    /// Where the ground has been cut short before her, her tail may hang over its end in a turn.
    /// Otherwise she could never leave that place.
    fn can_turn(&self) -> bool {
        let edge = self.timing.edge_margin;
        let room = edge.max(self.turn_margin);
        let [left, right] = self.span;
        let [behind, ahead] = match self.facing {
            Facing::Right => [self.x - left, right - self.x],
            Facing::Left => [right - self.x, self.x - left],
        };
        !self.nap.inside && behind >= room && (ahead >= room || ahead < edge)
    }

    /// Whether a guest has got behind her.
    fn behind(&self, x: f64) -> bool {
        (x - self.x) * self.facing.sign() < -PASSING
    }

    /// Hesper is on the way to her.
    fn expects_guest(&self) -> bool {
        self.guest.is_some() && !self.greeted
    }

    /// She can still shake off her snow before Hesper is there.
    fn has_time_before_guest(&self) -> bool {
        let far = |x: f64| (x - self.x).abs() > PASSING + self.visitors(visit::gap);
        self.expects_guest() && self.guest.is_some_and(far)
    }

    /// Where she waits for Hesper. `None` while she is held, in the air or on the run.
    pub fn seat(&self) -> Option<f64> {
        let further = match self.state {
            _ if self.nap.inside => return None,
            Carried | Dangle | Startled | Pounce | Shy | Hop | HopOut => return None,
            Vault if self.marker == 0 => return None,
            Alarm | Spin | Dash | Leap | Climb | Alight => return None,
            Start => 2. * self.timing.ramp_distance,
            Walk => self.timing.cycle_distance + self.timing.ramp_distance,
            Stop => self.timing.ramp_distance,
            _ => 0.,
        };
        let turns = self.facing == Facing::Left || self.can_turn();
        turns.then(|| self.x + self.facing.sign() * further)
    }

    /// She sits there turned to her guest.
    pub fn receives(&self) -> bool {
        let sits = matches!(
            (self.state, self.stage),
            (Sit, Stage::Hold) | (Petted, Stage::Clip | Stage::Hold)
        );
        let turned = |x| (x - self.x) * self.facing.sign() > 0.;
        sits && !self.beats.finishing_sit_action() && self.guest.is_some_and(turned)
    }

    fn finish(&mut self) {
        match (self.state, self.stage) {
            (_, Stage::ClearSnow) | (Shake, _) => self.finish_snow(),
            (SitFront | Loaf | Crouch, Stage::Exit) => self.enter(Sit),
            (Petted, Stage::Exit) => {
                // The cat looks after a guest who leaves.
                let settles = self.arrival.is_none() && self.guest.is_none() && self.ball.is_none();
                let loaf = settles && !self.has_box() && self.choose(Loaf);
                self.enter(if loaf { Loaf } else { Sit });
            }
            (Sit, _) if self.rub.look => self.enter(SitFront),
            (Sit, _) if self.retreating() => self.recoil(),
            (Sit, _) if self.nap.sleepy && !self.nap.inside => {
                if self.blocked() {
                    self.nap.sleepy = false;
                    self.hold();
                } else {
                    self.enter(SitToStand);
                }
            }
            (Sit, _) if self.prefers_box() => self.hold(),
            (Sit, _) => self.enter(Loaf),
            (Crouch, Stage::Clip) if self.clock.duration > CROUCH_HOLD[self.reduced as usize] => {
                self.enter(Pounce)
            }
            (SitFront | Loaf | Crouch, Stage::Clip) | (Dangle, _) => self.hold(),
            (Petted, Stage::Clip) if self.purrs() => self.purr_in_seat(),
            (Petted, Stage::Clip) if self.pet_until > self.now => {
                self.stage = Stage::Hold;
                self.clock.reset(self.pet_until - self.now);
            }
            (SitFront | Petted, _) => self.exit(),
            (Loaf, _) if self.prefers_box() => self.exit(),
            (Loaf, _) => self.enter(LieDown),
            (LieDown, _) => self.enter(Sleep),
            (Sleep, _) if self.working => self.nap_again(),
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
                let rise = !self.blocked() && (self.nap.sleepy || self.choose(SitToStand));
                self.enter(match rise {
                    true if self.can_leave_box() => HopOut,
                    true if !self.nap.inside => SitToStand,
                    _ => Sit,
                });
            }
            (SitToStand | Stretch | Stop | Land | Alight | Shy | Rub, _) => self.enter(Stand),
            (Peer, _) if self.at_edge() => self.leap_off(),
            (Vault, _) => self.enter(Stand),
            (Peer, _) if self.lost_box() => {
                self.enter(Startled);
                self.flinch_in_place = true;
            }
            (Peer, _) => self.enter(Hop),
            (Hop, _) => self.enter(Settle),
            (Settle, _) => self.enter(Sit),
            (HopOut, _) => {
                self.enter(Stand);
                self.nap.inside = false;
            }
            (Stand, _) if self.retreating() => self.turn_away(),
            (Stand, _) if self.nap.inside => self.enter(match self.facing {
                Facing::Left => Turn,
                Facing::Right => StandToSit,
            }),
            (Stand, _) if self.blocked() || self.snow || self.ball.is_some() => {
                self.enter(StandToSit)
            }
            (Stand, _) if self.still_arriving() => self.enter(Start),
            (Stand, _) if self.rub.goal.is_some() => self.approach_snowman(),
            (Stand, _) if self.nap.sleepy => self.approach_box(),
            (Stand, _) => match self.stand_from {
                SitToStand | HopOut => self.enter(Stretch),
                Stretch | Land | Alight => {
                    if self.choose(Walk) {
                        self.stroll();
                    } else {
                        self.enter(StandToSit);
                    }
                }
                Stop if !self.stopping && !self.room_to_stroll(self.timing.stroll_distance()) => {
                    self.stroll()
                }
                Turn if !self.stopping && self.room_to_stroll(self.timing.stroll_distance()) => {
                    self.enter(Start)
                }
                _ => self.enter(StandToSit),
            },
            (Start | Walk, _) if self.walk_goal().is_some() => {
                self.step_to(self.walk_goal().unwrap())
            }
            (Start, _) => self.enter(Walk),
            (Walk, _) => {
                if self
                    .arrival
                    .is_some_and(|goal| goal - self.x < self.timing.stroll_distance())
                {
                    self.arrival = None;
                    self.stopping = true;
                }
                let headed = self.arrival.is_some() || self.chasing() || self.nap.sleepy;
                let on = 2. * self.timing.cycle_distance + self.timing.ramp_distance;
                if self.stopping
                    || self.nears_box()
                    || !headed && (self.now >= self.walk_until || !self.room_to_stroll(on))
                    || !self.room(on)
                {
                    self.enter(Stop);
                } else {
                    self.move_by(self.walk_offset());
                    self.clock.elapsed = 0.;
                }
            }
            (Turn, _) => {
                self.enter(if self.ball.is_some() {
                    Crouch
                } else {
                    self.turn_from
                });
                if self.struck {
                    self.shake_off();
                }
            }
            (Pounce, _) => {
                self.move_by(self.facing.sign() * JUMP * self.jump_scale());
                self.cancel_play();
            }
            (Crouch, _) if self.can_chase() => {
                self.chase = self.ball.map(|b| b.id);
                self.exit();
            }
            (Crouch | Bat | Hug | Shove, _) => self.cancel_play(),
            (Carried, _) => self.enter(Dangle),
            (Startled, _) => {
                let dx = self.startle_dx();
                if !self.flinch_in_place && !self.reduced && self.room(dx) {
                    self.move_by(self.facing.sign() * dx);
                }
                self.enter(Sit);
                if std::mem::take(&mut self.rear) && !self.passed() && self.can_turn() {
                    self.enter(Turn);
                } else {
                    self.shake_off();
                }
            }
            (StandToSit, _) => {
                self.enter(Sit);
                if self.retreat.toward.take() == Some(self.facing) {
                    self.beats.attention(
                        Beat::LookBack,
                        None,
                        self.now,
                        &self.timing,
                        self.state_delay(),
                    );
                }
            }
            (Alarm | Spin, _) => self.run_off(),
            (Dash, _) => self.bound(),
            (Leap, _) => self.enter(Climb),
            (Climb, Stage::Exit) => self.enter(Alight),
            (Climb, _) => self.hold(),
        }
    }

    fn shake_off(&mut self) {
        let struck = std::mem::take(&mut self.struck);
        let free = !self.blocked() || struck && !self.passed();
        if self.snow && free {
            self.lose_snow();
        }
    }

    fn lose_snow(&mut self) {
        self.snow = false;
        if self.reduced {
            self.clear_snow();
        } else {
            self.enter(Shake);
        }
    }

    fn stroll(&mut self) {
        if self.visit_snowman() {
            return;
        }
        let stride = self.timing.stroll_distance();
        self.enter(if self.room_to_stroll(stride) {
            Start
        } else if self.can_turn() && self.room_to_stroll(-stride) {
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
            Cue::LandFore if self.state == Vault => self.touch_down(),
            // From here on the box can go its own way.
            Cue::LandFore if matches!(self.state, HopOut | Dash) => self.nap.inside = false,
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
            Some(AfterSnow::Yawn) if !self.blocked() => self.enter(Yawn),
            _ => self.after_snow = None,
        }
    }

    fn clear_snow(&mut self) {
        self.beats.cancel(self.now, &self.timing);
        self.stage = Stage::ClearSnow;
        self.clock.reset(self.timing.snow_clear);
    }

    pub(super) fn fall(&mut self) -> bool {
        if self.nap.inside || matches!(self.state, Carried | Dangle | Leap | Climb) {
            return false;
        }
        if self.state == Land {
            self.marker = 0;
            self.fall_ms = self.timing.clip(Land).markers[0].0[0];
            self.clock.reset(self.land_duration());
        } else {
            self.enter(Land);
        }
        self.ball = None;
        self.chase = None;
        true
    }

    /// How far a Dock that has grown up to her pushes her along the floor.
    fn pushed(&self, surface: Surface) -> f64 {
        let x = self.x + self.walk_offset();
        let stands = !self.dock
            && (!self.nap.inside || self.winds_up())
            && !self.fleeing()
            && !matches!(self.state, Carried | Dangle);
        if stands {
            surface.beside_dock(x, self.span) - x
        } else {
            0.
        }
    }

    fn environment(&mut self, input: Input, events: &[Event]) -> bool {
        let working = input.working(&self.timing);
        if working && !self.working && input.idle.is_some_and(|sample| !sample.stale) {
            self.mood.movement(self.now);
        }
        if self.working != working || self.reduced != input.reduced {
            self.working = working;
            if self.state == Land {
                let contact = self.contact_ms();
                self.reduced = input.reduced;
                self.retime_drop(contact);
            } else {
                self.reduced = input.reduced;
                self.retime();
            }
        }
        self.turn_margin = input.surface.turn_margin;
        if self.vault_airborne() {
            return false;
        }
        let aside = self.pushed(input.surface);
        if aside != 0. {
            self.stay_out();
            self.x += aside;
        }
        let (span, dock) = {
            let x = self.x + self.walk_offset();
            input.surface.span(x, self.timing.edge_margin)
        };
        if std::mem::take(&mut self.resized) && self.arrival.is_none() && !self.nap.inside {
            self.fit_in(span, input.surface.floor);
        }
        let x = self.x + self.walk_offset();
        self.span = span;
        if self.misses_leap() {
            self.nap.inside = self.state != Hop;
            self.enter(Startled);
            self.flinch_in_place = true;
        } else if self.closes_in() {
            self.stay_out();
        }
        self.aim_out_of_box();
        // A complete pickup and drop can change supports between two samples.
        let fell = self.dock
            && !dock
            && !events.iter().any(|e| matches!(e, Event::PickedUp))
            && !self.diving()
            && self.fall();
        if self.retreating() && self.dock != dock {
            self.interrupt_retreat();
        }
        self.dock = dock;
        if fell {
            self.x = input.surface.clear_of_dock(self.x);
        }
        let ahead = match self.facing {
            Facing::Left => x - span[0],
            Facing::Right => span[1] - x,
        };
        // An end of the Dock that has come up in her way stops her.
        let strolls = self.arrival.is_none() && matches!(self.state, Start | Walk | Stop);
        if strolls && ahead < NOSE {
            self.enter(Stand);
        }
        if self.retreating() {
            if self.passed() || self.guest.is_some() || self.reduced && self.state != Sit {
                self.interrupt_retreat();
            } else {
                self.check_retreat();
            }
        }
        if self.passed() || self.working && self.ball.is_some_and(|b| !b.user_thrown) {
            self.lose_ball();
        }
        fell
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
            _ if self.fleeing()
                || matches!(self.state, Hop | HopOut | Rub | Vault)
                || self.last_step_ms().is_some() => {}
            Stage::Exit => self.clock.retime(clip.exit[mode]),
            Stage::ClearSnow => {}
            Stage::Clip if self.state == Crouch => {
                if self.clock.duration > CROUCH_HOLD[0] && self.clock.duration == clip.duration[0] {
                    if self.reduced {
                        if self.within_paw() {
                            self.enter(Bat);
                        } else {
                            self.cancel_play();
                        }
                    }
                } else {
                    self.clock.retime(CROUCH_HOLD[mode]);
                }
            }
            Stage::Clip if self.reduced && self.state == Shake => {
                let phase = self.clock.elapsed / self.clock.duration as f64;
                self.enter(Sit);
                self.clear_snow();
                self.clock.elapsed = phase * self.clock.duration as f64;
            }
            // Lying around the ball or up against it, there is no way into a seated swat.
            Stage::Clip if self.reduced && matches!(self.state, Hug | Shove) => self.cancel_play(),
            // Finish an already airborne leap without branching into a hug.
            Stage::Clip if self.state == Pounce => {
                if self.reduced {
                    self.caught = false;
                    self.ball = None;
                    self.marker = clip.markers.len();
                }
            }
            Stage::Clip => self.clock.retime(clip.duration[mode] + self.gather_ms()),
        }
    }

    fn respond(&mut self) {
        if (self.state == Peer || self.nap.trip.is_some() && self.state != Hop)
            && (self.passed()
                || self.reduced
                || self.ball.is_some()
                || self.snow && matches!(self.state, Start | Walk | Stop | Stand | Peer | Vault))
        {
            self.give_up_trip();
        }
        if self.reduced {
            self.stay_out();
        }
        self.check_rub();
        if self.lantern && matches!(self.state, SitFront | Sit | Loaf) && self.stage == Stage::Hold
        {
            self.beats.request(Beat::SlowBlink, self.now);
            self.lantern = false;
        }
        if matches!(self.state, Start | Walk)
            && self.chasing()
            && self.before_ball() <= self.walk_offset().abs()
        {
            self.enter(Stand);
        } else if self.state == Walk && self.rub.goal.is_none() && self.nap.trip.is_none() {
            self.stopping |= if self.chasing() {
                self.within_leap(self.timing.ramp_distance)
            } else {
                self.blocked() && !self.retreating()
                    || self.snow
                    || self.ball.is_some()
                    || self.nap.sleepy && self.reduced
            };
            if self.clock.elapsed == 0.
                && (self.stopping
                    || !self.room(self.timing.cycle_distance + self.timing.ramp_distance))
            {
                self.enter(Stop);
            }
        } else if matches!(self.state, Loaf | SitFront)
            && self.stage != Stage::Exit
            && (self.ball.is_some()
                || self.state == Loaf && self.watch && !self.working && !self.plow
                || self.expects_guest()
                || self.state == SitFront
                    && !self.rub.look
                    && !self.visiting
                    && !(self.plow && self.plow_reacted))
        {
            self.exit();
        } else if self.ball.is_some() {
            self.pursue();
        } else if self.state == Loaf && self.stage == Stage::Hold && self.snow && !self.blocked() {
            self.after_snow = Some(AfterSnow::Loaf(self.clock.until(self.clock.duration)));
            self.exit();
        } else if self.state == Sleep && self.expects_guest() && self.beats.current().is_none() {
            self.enter(WakeUp);
        } else if self.state == Sit
            && self.stage == Stage::Hold
            && !self.beats.finishing_sit_action()
        {
            if self.nap.inside && self.facing == Facing::Left
                || self.guest.is_some_and(|x| self.behind(x)) && self.can_turn()
            {
                self.enter(Turn);
            } else if self.watch && !self.plow && !self.working {
                self.watch = false;
                self.enter(SitFront);
            } else if self.plow_watch && self.plow {
                self.plow_watch = false;
                self.enter(SitFront);
            } else if self.snow && (!self.blocked() || self.has_time_before_guest()) {
                self.after_snow
                    .get_or_insert(AfterSnow::Sit(self.clock.until(self.clock.duration)));
                self.lose_snow();
            } else if self.still_arriving() {
                self.enter(SitToStand);
            }
        }
    }
}
