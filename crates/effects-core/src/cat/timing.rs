use super::art;
use Beat::*;
use Cue::*;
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    FrontTile,
    CurlTile,
    HugTile,
    RigTile,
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

pub struct CatTiming {
    pub clips: [Clip; 25],
    pub beats: [BeatTiming; 8],
    pub quiet_ms: Ms,
    pub beat_gap: Ms,
    pub sit_to_loaf: Range,
    pub loaf_to_lie_down: Range,
    pub sleep_to_wake: Range,
    pub walk_stroll: Range,
    pub front_hold: Range,
    pub pet_sway: Ms,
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

impl CatTiming {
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
        Hug, Startled, Shake, Petted, Land], [0, 0]),
    Clip { exit: [360, 540], markers: &[Marker([160, 240], FrontTile)],
        exit_markers: &[Marker([200, 300], RigTile)], ..clip(SitFront, &[Sit], [360, 540]) },
    Clip { exit: [440, 640], ..clip(Loaf, &[Sit, Petted], [880, 1200]) },
    Clip { markers: &[Marker([440, 620], CurlTile)], ..clip(LieDown, &[Loaf], [760, 1050]) },
    clip(Sleep, &[LieDown], [0, 0]),
    Clip { markers: &[Marker([320, 430], RigTile)], ..clip(WakeUp, &[Sleep], [760, 1050]) },
    clip(Yawn, &[Sit], [2100, 2600]),
    clip(SitToStand, &[Sit, Yawn], [220, 330]),
    clip(Stand, &[SitToStand, Stretch, Stop, Turn], [0, 0]),
    clip(StandToSit, &[Stand], [220, 330]),
    clip(Stretch, &[Stand], [3200, 2100]),
    clip(Start, &[Stand], art::START),
    clip(Walk, &[Start], art::WALK),
    clip(Stop, &[Walk], art::STOP),
    Clip { markers: &[Marker([150, 220], SwapFacing)], ..clip(Turn, &[Sit, Stand], [320, 440]) },
    clip(Crouch, &[Sit, Stand, Turn], [980, 650]),
    Clip { markers: &[Marker([230, 330], BallContact)], ..clip(Bat, &[Sit, Crouch], [640, 820]) },
    Clip { markers: &[Marker([420, 0], PounceCatch), Marker([480, 0], HugBranch)],
        ..clip(Pounce, &[Crouch], [720, 0]) },
    Clip { markers: &[Marker([0, 0], BallAttach), Marker([240, 0], HugTile),
        Marker([2200, 0], BallRelease), Marker([2340, 0], RigTile)], ..clip(Hug, &[Pounce], [2600, 0]) },
    Clip { markers: &[Marker([180, 0], SnowPuff)], ..clip(Shake, &[Sit, Startled], [1020, 0]) },
    Clip { exit: [460, 580], ..clip(Petted, &[Sit, SitFront, Loaf], [380, 520]) },
    clip(Carried, GROUNDED, [340, 440]),
    clip(Dangle, &[Carried], [600, 600]),
    Clip { markers: &[Marker([80, 80], LandFore), Marker([140, 140], LandHind)],
        ..clip(Land, LAND_FROM, [500, 620]) },
    clip(Startled, GROUNDED, [920, 760]),
]);

const fn beat(
    beat: Beat,
    states: &'static [State],
    working_states: &'static [State],
) -> BeatTiming {
    BeatTiming {
        beat,
        states,
        working_states,
        interval: [0; 2],
        working: None,
        reduced: None,
        duration: [0; 2],
    }
}

#[rustfmt::skip]
const BEATS: [BeatTiming; 8] = art::beats([
    beat(Blink, &[Sit, SitFront, Loaf, Dangle], &[Sit, SitFront, Loaf, Dangle]),
    beat(SlowBlink, &[Sit, SitFront, Loaf], &[Sit, Loaf]),
    beat(EarTwitch, &[Sit, SitFront, Loaf, Crouch], &[Sit, SitFront, Loaf, Crouch]),
    beat(TailSwish, &[Sit, SitFront], &[]),
    beat(HeadGlance, &[Sit, SitFront], &[]),
    beat(SitSigh, &[Sit, Loaf], &[Loaf]),
    BeatTiming { beat: SleepSigh, states: &[Sleep], working_states: &[Sleep],
        interval: [10000, 18000], working: None, reduced: Some([16000, 26000]), duration: [3200, 4800] },
    BeatTiming { beat: DreamTwitch, states: &[Sleep], working_states: &[Sleep],
        interval: [35000, 75000], working: None, reduced: None, duration: [340, 0] },
]);

impl Default for CatTiming {
    fn default() -> Self {
        Self {
            clips: CLIPS,
            beats: BEATS,
            quiet_ms: 25000,
            beat_gap: art::GAP,
            sit_to_loaf: [45000, 90000],
            loaf_to_lie_down: [60000, 120000],
            sleep_to_wake: [180000, 420000],
            walk_stroll: [3000, 8000],
            front_hold: [12000, 25000],
            pet_sway: 700,
            snow_clear: 600,
            cycle_distance: art::CYCLE,
            edge_margin: 48.,
            notice_radius: 160.,
            notice_speed: 8.,
            crouch_hold: [1200, 2200],
            bat_range: [36., 64.],
            impact_speed: 240.,
            grasp_radius: 10.,
            jump_distance: 28.,
            jump_peak: 28.5,
            // The 480 ms branch is halfway between the 420 and 540 ms root keys.
            branch_dx: 27. + 1.5 * f64::from(crate::rig::ease_out_cubic(0.5)),
            max_jump: 44.,
            startle_dx: -5.,
            rise_percent: 70,
            stroll_percent: 75,
            pounce_percent: 35,
            loaf_percent: 55,
        }
    }
}
