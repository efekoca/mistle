use super::art;
use Cue::SwapFacing;
use State::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[rustfmt::skip]
pub enum State {
    Sit, SitFront, Loaf, LieDown, Sleep, WakeUp, Yawn, SitToStand, Stand, StandToSit,
    Stretch, Start, Walk, Stop, Turn, Crouch, Bat, Pounce, Hug, Shake, Petted, Carried,
    Dangle, Land, Startled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beat {
    Blink,
    SlowBlink,
    EarTwitch,
    TailSwish,
    HeadGlance,
    SitSigh,
    SleepSigh,
    DreamTwitch,
    TailTip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    FoldingTile,
    FrontTile,
    CurlTile,
    HugTile,
    SeatedTile,
    TuckedTile,
    SwapFacing,
    BallContact,
    PounceCatch,
    HugBranch,
    BallAttach,
    BallRelease,
    SnowPuff,
    LandFore,
    LandHind,
}

pub type Ms = u64;
pub type Range = [Ms; 2];
/// Normal and Reduce Motion milliseconds. Zero means no clip in that mode.
pub type Times = [Ms; 2];

#[derive(Clone, Copy)]
pub struct Marker(pub Times, pub Cue);

#[derive(Clone, Copy)]
pub struct Clip {
    pub state: State,
    pub from: &'static [State],
    pub duration: Times,
    pub exit: Times,
    pub markers: &'static [Marker],
    pub exit_markers: &'static [Marker],
}

#[derive(Clone, Copy)]
pub struct BeatTiming {
    pub beat: Beat,
    pub states: &'static [State],
    pub working_states: &'static [State],
    pub interval: Range,
    pub working: Option<Range>,
    pub reduced: Option<Range>,
    pub duration: Times,
}

impl BeatTiming {
    pub(super) fn interval(&self, state: State, working: bool, reduced: bool) -> Option<Range> {
        let states = if working {
            self.working_states
        } else {
            self.states
        };
        if !states.contains(&state) || self.duration[reduced as usize] == 0 {
            return None;
        }
        let range = if working {
            self.working.unwrap_or(self.interval)
        } else {
            self.interval
        };
        Some(if reduced {
            self.reduced.unwrap_or(range)
        } else {
            range
        })
    }
}

pub(super) const BEAT_COUNT: usize = Beat::TailTip as usize + 1;

pub struct CatTiming {
    pub clips: [Clip; 25],
    pub beats: [BeatTiming; BEAT_COUNT],
    pub quiet_ms: Ms,
    pub beat_gap: Ms,
    pub sit_to_loaf: Range,
    pub loaf_to_lie_down: Range,
    pub sleep_to_wake: Range,
    pub stand_hold: Range,
    pub after_stop: Range,
    pub after_turn: Range,
    pub walk_stroll: Range,
    pub front_hold: Range,
    pub pet_sway: Ms,
    /// Milliseconds of unobstructed snowfall at the default density.
    pub snow_fill: Ms,
    pub snow_clear: Ms,
    pub cycle_distance: f64,
    pub edge_margin: f64,
    pub notice_radius: f64,
    pub notice_speed: f64,
    pub crouch_hold: Range,
    pub bat_range: [f64; 2],
    pub impact_speed: f64,
    pub grasp_radius: f64,
    pub jump_distance: f64,
    pub jump_peak: f64,
    pub branch_dx: f64,
    pub max_jump: f64,
    pub startle_dx: f64,
    pub rise_percent: u64,
    pub stroll_percent: u64,
    pub pounce_percent: u64,
    pub loaf_percent: u64,
}

impl Clip {
    /// The two turn tracks share a state but have independent clocks.
    pub fn for_posture(self, seated: bool) -> Self {
        if self.state == Turn && seated {
            Self {
                duration: art::SEATED_TURN_SWAP.map(|ms| 2 * ms),
                markers: &[Marker(art::SEATED_TURN_SWAP, SwapFacing)],
                ..self
            }
        } else {
            self
        }
    }
}

impl CatTiming {
    pub fn fall_ms(height: f64) -> Ms {
        // Allow five frames at 30 Hz (matching Land's 160 ms airborne window) to right even on a low release.
        let seconds = (2. * height.max(0.) / crate::objects::GRAVITY).sqrt();
        (seconds * 1000.).ceil().max(160.) as Ms
    }

    pub fn clip(&self, state: State) -> &Clip {
        &self.clips[state as usize]
    }
}

#[rustfmt::skip]
const LAND_FROM: &[State] = &[
    Dangle, Sit, SitFront, Loaf, LieDown, Sleep, WakeUp, Yawn, SitToStand, Stand,
    StandToSit, Stretch, Start, Walk, Stop, Turn, Crouch, Bat, Hug, Shake, Petted,
];
pub(super) const GROUNDED: &[State] = LAND_FROM.split_at(1).1;

const fn clip(state: State, from: &'static [State], duration: Times) -> Clip {
    Clip {
        state,
        from,
        duration,
        exit: [0; 2],
        markers: &[],
        exit_markers: &[],
    }
}

#[rustfmt::skip]
const CLIPS: [Clip; 25] = art::clips([
    clip(Sit, &[SitFront, Loaf, WakeUp, Yawn, StandToSit, Turn, Crouch, Bat, Pounce,
        Hug, Startled, Shake, Petted], [0, 0]),
    clip(SitFront, &[Sit], [0; 2]),
    clip(Loaf, &[Sit, Petted], [0; 2]),
    clip(LieDown, &[Loaf], [0; 2]),
    clip(Sleep, &[LieDown], [0; 2]),
    clip(WakeUp, &[Sleep], [0; 2]),
    clip(Yawn, &[Sit], [0; 2]),
    clip(SitToStand, &[Sit, Yawn], [0; 2]),
    clip(Stand, &[SitToStand, Stretch, Stop, Turn, Land], [0; 2]),
    clip(StandToSit, &[Stand], [0; 2]),
    clip(Stretch, &[Stand], [0; 2]),
    clip(Start, &[Stand], art::START),
    clip(Walk, &[Start], art::WALK),
    clip(Stop, &[Walk], art::STOP),
    Clip { markers: &[Marker(art::TURN_SWAP, SwapFacing)], ..clip(Turn, &[Sit, Stand], [0; 2]) },
    clip(Crouch, &[Sit, Stand, Turn], [0; 2]),
    clip(Bat, &[Sit, Crouch], [0; 2]),
    clip(Pounce, &[Crouch], [0; 2]),
    clip(Hug, &[Pounce], [0; 2]),
    clip(Shake, &[Sit, Startled], [0; 2]),
    clip(Petted, &[Sit, SitFront, Loaf], [0; 2]),
    clip(Carried, GROUNDED, [0; 2]),
    clip(Dangle, &[Carried], [0; 2]),
    clip(Land, LAND_FROM, [0; 2]),
    clip(Startled, GROUNDED, [0; 2]),
]);

impl Default for CatTiming {
    fn default() -> Self {
        Self {
            clips: CLIPS,
            beats: art::BEATS,
            quiet_ms: 25000,
            beat_gap: art::GAP,
            sit_to_loaf: [45000, 90000],
            loaf_to_lie_down: [60000, 120000],
            sleep_to_wake: [180000, 420000],
            stand_hold: [500, 1000],
            after_stop: [900, 1500],
            after_turn: [250, 500],
            walk_stroll: [3000, 8000],
            front_hold: [12000, 25000],
            pet_sway: art::SWAY,
            snow_fill: 60_000,
            snow_clear: art::CLEAR,
            cycle_distance: art::CYCLE,
            edge_margin: art::REACH,
            notice_radius: 160.,
            notice_speed: 8.,
            crouch_hold: [1200, 2200],
            bat_range: [36., 64.],
            impact_speed: 240.,
            grasp_radius: art::GRASP,
            jump_distance: art::JUMP,
            jump_peak: art::JUMP_PEAK,
            branch_dx: art::BRANCH_DX,
            max_jump: art::MAX_JUMP,
            startle_dx: art::STARTLE_DX,
            rise_percent: 70,
            stroll_percent: 75,
            pounce_percent: 35,
            loaf_percent: 55,
        }
    }
}
