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
    CatchFlake,
    Wash,
    Scratch,
    Preen,
    Watch,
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

pub(super) const BEAT_COUNT: usize = Beat::Watch as usize + 1;

pub(super) const SEATED_BEATS: [(Beat, Ms); 4] = [
    (Beat::Wash, 7600),
    (Beat::Scratch, 4400),
    (Beat::Preen, 4800),
    (Beat::Watch, 5200),
];

/// Longest retreat back to rest when a seated life gesture is cancelled in place.
pub const SEATED_RETREAT_MS: Ms = 650;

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
    pub bat_range: [f64; 2],
    pub impact_speed: f64,
    pub grasp_radius: f64,
    /// Distance from the root to the ball centre at first contact in a capture.
    pub captured_grasp: Option<f64>,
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

impl CatTiming {
    pub fn desktop() -> Self {
        let mut timing = Self {
            // Two 16-point strides per capture loop. Each speed ramp
            // takes one stride's time at half the average cruising speed.
            cycle_distance: 32.,
            ramp_distance: 8.,
            gather: [660, 840],
            captured_grasp: Some(24.),
            ..Self::default()
        };
        timing.beats[Beat::CatchFlake as usize].duration = [8550, 0];
        for (beat, duration) in SEATED_BEATS {
            timing.beats[beat as usize].duration = [duration, 0];
        }
        for state in DESKTOP_CLIPS {
            let clip = &mut timing.clips[state as usize];
            match state {
                SitFront => {
                    // Seat the second pair of paws before the front hold.
                    const PIVOT: Times = [800, 1000];
                    clip.duration = PIVOT;
                    clip.exit = PIVOT;
                    clip.markers = &[Marker(PIVOT, Cue::FrontTile)];
                    clip.exit_markers = &[Marker(PIVOT, Cue::SeatedTile)];
                }
                Start | Stop => clip.duration = [667, 1000],
                Walk => clip.duration = [1334, 2000],
                // Preserve the marker fractions across style changes.
                Pounce => {
                    clip.duration = [1080, 0];
                    clip.markers = &[
                        Marker([630, 0], Cue::PounceCatch),
                        Marker([720, 0], Cue::HugBranch),
                    ];
                }
                Bat => {
                    clip.duration = [1152, 1476];
                    clip.markers = &[Marker([414, 594], Cue::BallContact)];
                }
                Land => {
                    // The quiet glide needs time to reach the floor before
                    // the knees bend. Keep the rear contact 10% into recovery.
                    clip.markers = &[
                        Marker([160, 460], Cue::LandFore),
                        Marker([210, 496], Cue::LandHind),
                    ];
                }
                Startled => clip.duration = [1150, 950],
                Hug => {
                    // The 3D roll has a longer hold and follow-through. Keep
                    // every cue at the same phase when switching styles.
                    clip.duration = [9100, 0];
                    clip.markers = &[
                        Marker([0, 0], Cue::BallAttach),
                        Marker([840, 0], Cue::HugTile),
                        Marker([6440, 0], Cue::BallRelease),
                    ];
                }
                Loaf => {
                    clip.duration = [1833, 2400];
                    clip.exit = [1400, 1800];
                }
                LieDown => {
                    clip.duration = [2867, 3600];
                    clip.markers = &[Marker([2867, 3600], Cue::CurlTile)];
                }
                WakeUp => {
                    clip.duration = [4400, 5500];
                    clip.markers = &[Marker([2400, 3000], Cue::TuckedTile)];
                }
                _ => unreachable!(),
            }
        }
        timing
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

const DESKTOP_CLIPS: [State; 12] = [
    SitFront, Loaf, LieDown, WakeUp, Start, Walk, Stop, Pounce, Bat, Hug, Startled, Land,
];

impl super::CatSchedule {
    pub(super) fn desktop_motion(&self) -> bool {
        self.timing.captured_grasp.is_some()
    }

    /// Changing styles mid-stride must preserve the phase and screen position.
    pub fn set_desktop_motion(&mut self, enabled: bool) {
        if self.desktop_motion() == enabled {
            return;
        }
        let before = self.walk_offset();
        let profile = if enabled {
            CatTiming::desktop()
        } else {
            CatTiming::default()
        };
        self.timing.cycle_distance = profile.cycle_distance;
        self.timing.ramp_distance = profile.ramp_distance;
        self.timing.gather = profile.gather;
        if self.gathering && self.stage == super::Stage::Clip {
            self.retime();
        }
        self.timing.captured_grasp = profile.captured_grasp;
        let flake = Beat::CatchFlake as usize;
        self.timing.beats[flake] = profile.beats[flake];
        for (beat, _) in SEATED_BEATS {
            self.timing.beats[beat as usize].duration = profile.beats[beat as usize].duration;
        }
        if !enabled {
            self.beats.stop_flake(self.now, &self.timing);
        }
        self.plan_seated();
        let contact = (self.state == Land).then(|| self.contact_ms());
        for state in DESKTOP_CLIPS {
            self.timing.clips[state as usize] = *profile.clip(state);
            if self.state == state && matches!(self.stage, super::Stage::Clip | super::Stage::Exit)
            {
                if let Some(contact) = contact {
                    self.retime_drop(contact);
                } else {
                    self.retime();
                }
            }
        }
        let after = self.walk_offset();
        self.x += before - after;
        self.travel += before.abs() - after.abs();
    }
}

impl Default for CatTiming {
    fn default() -> Self {
        // An opportunity supplied by falling snow, never a random idle beat.
        let mut beats = art::BEATS;
        beats[Beat::CatchFlake as usize] = BeatTiming {
            beat: Beat::CatchFlake,
            states: &[],
            working_states: &[],
            interval: [90_000; 2],
            working: None,
            reduced: None,
            duration: [0; 2],
        };
        for (beat, _) in SEATED_BEATS {
            beats[beat as usize] = BeatTiming {
                beat,
                states: &[Sit],
                interval: [10_000, 17_000],
                ..beats[Beat::CatchFlake as usize]
            };
        }
        Self {
            clips: CLIPS,
            beats,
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
            gather: [0; 2],
            snow_fill: 60_000,
            snow_clear: art::CLEAR,
            cycle_distance: art::CYCLE,
            ramp_distance: 0.,
            edge_margin: art::REACH,
            notice_radius: 160.,
            notice_speed: 8.,
            crouch_hold: [1200, 2200],
            bat_range: [36., 64.],
            impact_speed: 240.,
            grasp_radius: art::GRASP,
            captured_grasp: None,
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
