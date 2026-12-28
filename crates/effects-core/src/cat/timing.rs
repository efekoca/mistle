use Cue::SwapFacing;
use State::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[rustfmt::skip]
pub enum State {
    Sit, SitFront, Loaf, LieDown, Sleep, WakeUp, Yawn, SitToStand, Stand, StandToSit,
    Stretch, Start, Walk, Stop, Turn, Crouch, Bat, Pounce, Hug, Shake, Petted, Carried,
    Dangle, Land, Startled, Alarm, Spin, Dash, Leap, Climb, Alight, Shove, Shy, Peer, Hop,
    Settle, HopOut, Rub, Vault,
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
    CatchFlake,
    Wash,
    Scratch,
    Preen,
    Watch,
    Follow,
    LookBack,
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

pub(super) const BEAT_COUNT: usize = Beat::LookBack as usize + 1;

pub(super) const SEATED_BEATS: [(Beat, Ms); 4] = [
    (Beat::Wash, 7600),
    (Beat::Scratch, 4400),
    (Beat::Preen, 4800),
    (Beat::Watch, 5200),
];

/// Longest retreat back to rest when a seated life gesture is cancelled in place.
pub const SEATED_RETREAT_MS: Ms = 650;
pub(super) const LOWER_GAZE: Ms = 570;

pub struct CatTiming {
    pub clips: [Clip; 39],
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
    /// Extra time to finish a step before leaning in for a stroke.
    pub gather: Times,
    /// Milliseconds of unobstructed snowfall at the default density.
    pub snow_fill: Ms,
    pub snow_clear: Ms,
    pub cycle_distance: f64,
    /// Distance covered while accelerating or braking, in screen points.
    pub ramp_distance: f64,
    pub edge_margin: f64,
    pub notice_radius: f64,
    pub notice_speed: f64,
    pub crouch_hold: Range,
    /// Nearest ball centre the paw can bat, and how far the paw itself lands.
    pub bat_range: [f64; 2],
    pub impact_speed: f64,
    pub grasp_radius: f64,
    /// Distance from the root to the ball centre at first contact in a capture.
    pub captured_grasp: f64,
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
                duration: SEATED_TURN_SWAP.map(|ms| 2 * ms),
                markers: &[Marker(SEATED_TURN_SWAP, SwapFacing)],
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
    StandToSit, Stretch, Start, Walk, Stop, Turn, Crouch, Bat, Hug, Shake, Petted, Shove, Shy,
    Peer, Settle, Rub, Vault,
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
const CLIPS: [Clip; 39] = [
    clip(Sit, &[SitFront, Loaf, WakeUp, Yawn, StandToSit, Turn, Crouch, Bat, Pounce,
        Hug, Startled, Shake, Petted, Shove, Settle], [0, 0]),
    Clip {
        exit: [800, 1000],
        markers: &[Marker([800, 1000], Cue::FrontTile)],
        exit_markers: &[Marker([800, 1000], Cue::SeatedTile)],
        ..clip(SitFront, &[Sit], [800, 1000])
    },
    Clip { exit: [1400, 1800], ..clip(Loaf, &[Sit, Petted], [1833, 2400]) },
    Clip { markers: &[Marker([2867, 3600], Cue::CurlTile)], ..clip(LieDown, &[Loaf], [2867, 3600]) },
    clip(Sleep, &[LieDown], [0; 2]),
    Clip { markers: &[Marker([2400, 3000], Cue::TuckedTile)], ..clip(WakeUp, &[Sleep], [4400, 5500]) },
    clip(Yawn, &[Sit], [2100, 2600]),
    clip(SitToStand, &[Sit, Yawn], [700, 924]),
    clip(Stand, &[SitToStand, Stretch, Start, Walk, Stop, Turn, Land, Alight, Shy, HopOut, Rub, Peer, Hop, Vault], [0; 2]),
    clip(StandToSit, &[Stand], [1000, 1320]),
    clip(Stretch, &[Stand], [3550, 2300]),
    clip(Start, &[Stand], START),
    clip(Walk, &[Start], WALK),
    clip(Stop, &[Walk], STOP),
    Clip { markers: &[Marker(TURN_SWAP, SwapFacing)], ..clip(Turn, &[Sit, Stand], [1200; 2]) },
    Clip {
        exit: CROUCH_HOLD,
        markers: &[Marker([154, 238], Cue::FoldingTile)],
        exit_markers: &[Marker([197, 305], Cue::FoldingTile)],
        ..clip(Crouch, &[Sit, Stand, Turn], [980, 650])
    },
    Clip { markers: &[Marker([414, 594], Cue::BallContact)], ..clip(Bat, &[Sit, Crouch], [1152, 1476]) },
    Clip {
        markers: &[Marker([630, 0], Cue::PounceCatch), Marker([720, 0], Cue::HugBranch)],
        ..clip(Pounce, &[Crouch], [1080, 0])
    },
    Clip {
        markers: &[Marker([0, 0], Cue::BallAttach), Marker([840, 0], Cue::HugTile), Marker([6440, 0], Cue::BallRelease)],
        ..clip(Hug, &[Pounce], [9100, 0])
    },
    Clip { markers: &[Marker([PUFF, 0], Cue::SnowPuff)], ..clip(Shake, &[Sit, Startled], [1120, 600]) },
    Clip { exit: [460, 580], ..clip(Petted, &[Sit, SitFront, Loaf], [380, 520]) },
    clip(Carried, GROUNDED, [720, 930]),
    clip(Dangle, &[Carried], [600; 2]),
    Clip {
        markers: &[Marker([160, 460], Cue::LandFore), Marker([210, 496], Cue::LandHind)],
        ..clip(Land, LAND_FROM, [660, 820])
    },
    clip(Startled, GROUNDED, [1150, 950]),
    clip(Alarm, GROUNDED, [500; 2]),
    Clip { markers: &[Marker([200; 2], SwapFacing)], ..clip(Spin, &[Alarm], [400; 2]) },
    clip(Dash, &[Alarm, Spin], [460; 2]),
    clip(Leap, &[Alarm, Spin, Dash], [400; 2]),
    clip(Climb, &[Leap], [0; 2]),
    Clip { markers: &[Marker([230; 2], SwapFacing)], ..clip(Alight, &[Climb], [920; 2]) },
    clip(Shove, &[Sit], [5400, 0]),
    clip(Shy, &[Sit], [2600; 2]),
    clip(Peer, &[Stand], [2250; 2]),
    clip(Hop, &[Peer], [2350; 2]),
    clip(Settle, &[Hop], [3400; 2]),
    Clip {
        markers: &[Marker([2710; 2], Cue::LandFore)],
        ..clip(HopOut, &[Sit, Yawn], [3850; 2])
    },
    clip(Rub, &[Stand], [8800; 2]),
    Clip {
        markers: &[Marker([1510; 2], Cue::LandFore)],
        ..clip(Vault, &[Peer], [2650; 2])
    },
];

impl CatTiming {
    pub fn desktop() -> Self {
        Self::default()
    }

    /// Integral of smoothstep velocity. The same distance law is used when
    /// choosing the exact planted-foot position for a sampled pose.
    pub fn gait_distance(&self, state: State, phase: f64) -> f64 {
        let t = phase.clamp(0., 1.);
        let ramp = |u: f64| self.ramp_distance * u.powi(3) * (2. - u);
        match state {
            Start => ramp(t),
            Walk => self.cycle_distance * t,
            Stop => self.ramp_distance - ramp(1. - t),
            _ => 0.,
        }
    }

    pub(super) fn stroll_distance(&self) -> f64 {
        self.cycle_distance + 2. * self.ramp_distance
    }
}

pub const REACH: f64 = 48.;
/// How far past the cat a guest walks before it turns to look on.
pub(super) const PASSING: f64 = 40.;
/// How far ahead of its root the cat's face is on a walk.
pub const NOSE: f64 = 26.;
pub(super) const JUMP: f64 = 28.;
pub(super) const TAIL_TIP: Ms = 480;
pub(super) const CROUCH_HOLD: Times = [420, 650];
pub const TURN_SWAP: Times = [600, 600];
pub const SEATED_TURN_SWAP: Times = [800, 930];
pub const PUFF: Ms = 175;
pub(super) const START: Times = [667, 1000];
pub(super) const STOP: Times = START;
pub(super) const WALK: Times = [1334, 2000];

const BEATS: [BeatTiming; BEAT_COUNT] = {
    let mut b = [BeatTiming {
        beat: Beat::TailTip,
        states: &[],
        working_states: &[],
        interval: [0; 2],
        working: None,
        reduced: None,
        duration: [TAIL_TIP, 0],
    }; BEAT_COUNT];
    b[Beat::Blink as usize] = BeatTiming {
        beat: Beat::Blink,
        states: &[State::Sit, State::SitFront, State::Loaf, State::Dangle],
        working_states: &[State::Sit, State::SitFront, State::Loaf, State::Dangle],
        interval: [4500, 8500],
        working: Some([6000, 11000]),
        reduced: Some([8000, 14000]),
        duration: [150, 180],
    };
    b[Beat::DreamTwitch as usize] = BeatTiming {
        beat: Beat::DreamTwitch,
        states: &[State::Sleep],
        working_states: &[State::Sleep],
        interval: [35000, 75000],
        working: None,
        reduced: None,
        duration: [340, 0],
    };
    b[Beat::EarTwitch as usize] = BeatTiming {
        beat: Beat::EarTwitch,
        states: &[State::Sit, State::SitFront, State::Loaf, State::Crouch],
        working_states: &[State::Sit, State::SitFront, State::Loaf, State::Crouch],
        interval: [7000, 16000],
        working: Some([12000, 24000]),
        reduced: Some([16000, 30000]),
        duration: [300, 450],
    };
    b[Beat::HeadGlance as usize] = BeatTiming {
        beat: Beat::HeadGlance,
        states: &[State::Sit, State::SitFront],
        working_states: &[],
        interval: [16000, 32000],
        working: None,
        reduced: Some([26000, 48000]),
        duration: [1200, 1600],
    };
    b[Beat::SitSigh as usize] = BeatTiming {
        beat: Beat::SitSigh,
        states: &[State::Sit, State::Loaf],
        working_states: &[State::Loaf],
        interval: [14000, 24000],
        working: None,
        reduced: None,
        duration: [3200, 4800],
    };
    b[Beat::SleepSigh as usize] = BeatTiming {
        beat: Beat::SleepSigh,
        states: &[State::Sleep],
        working_states: &[State::Sleep],
        interval: [10000, 18000],
        working: None,
        reduced: Some([16000, 26000]),
        duration: [3200, 4800],
    };
    b[Beat::SlowBlink as usize] = BeatTiming {
        beat: Beat::SlowBlink,
        states: &[State::Sit, State::SitFront, State::Loaf],
        working_states: &[State::Sit, State::Loaf],
        interval: [18000, 36000],
        working: Some([28000, 50000]),
        reduced: None,
        duration: [1050, 1400],
    };
    b[Beat::TailSwish as usize] = BeatTiming {
        beat: Beat::TailSwish,
        states: &[State::Sit, State::SitFront],
        working_states: &[],
        interval: [12000, 24000],
        working: None,
        reduced: Some([22000, 40000]),
        duration: [2400, 3600],
    };
    b
};

impl Default for CatTiming {
    fn default() -> Self {
        // An opportunity supplied by falling snow, never a random idle beat.
        let mut beats = BEATS;
        beats[Beat::CatchFlake as usize] = BeatTiming {
            beat: Beat::CatchFlake,
            states: &[],
            working_states: &[],
            interval: [90_000; 2],
            working: None,
            reduced: None,
            duration: [8550, 0],
        };
        for (beat, duration) in [(Beat::Follow, LOWER_GAZE), (Beat::LookBack, 2950)] {
            beats[beat as usize] = BeatTiming {
                beat,
                duration: [duration, 0],
                ..beats[Beat::CatchFlake as usize]
            };
        }
        for (beat, duration) in SEATED_BEATS {
            beats[beat as usize] = BeatTiming {
                beat,
                states: &[Sit],
                interval: [10_000, 17_000],
                duration: [duration, 0],
                ..beats[Beat::CatchFlake as usize]
            };
        }
        Self {
            clips: CLIPS,
            beats,
            quiet_ms: 25000,
            beat_gap: 450,
            sit_to_loaf: [45000, 90000],
            loaf_to_lie_down: [60000, 120000],
            sleep_to_wake: [180000, 420000],
            stand_hold: [500, 1000],
            after_stop: [900, 1500],
            after_turn: [250, 500],
            walk_stroll: [3000, 8000],
            front_hold: [12000, 25000],
            pet_sway: 700,
            gather: [660, 840],
            snow_fill: 60_000,
            snow_clear: 600,
            cycle_distance: 32.,
            ramp_distance: 8.,
            edge_margin: REACH,
            notice_radius: 160.,
            notice_speed: 8.,
            crouch_hold: [1200, 2200],
            bat_range: [15., 21.],
            impact_speed: 240.,
            grasp_radius: 10.,
            captured_grasp: 24.,
            jump_distance: JUMP,
            jump_peak: 28.5,
            branch_dx: 28.,
            max_jump: 44.,
            startle_dx: -5.,
            rise_percent: 70,
            stroll_percent: 75,
            pounce_percent: 35,
            loaf_percent: 55,
        }
    }
}
