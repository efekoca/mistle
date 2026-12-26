//! The recording is the clock for the sound and for the body: its breaths are the ones she takes.
use super::{CatSchedule, Ms, Stage, State::*};

mod output;
pub use output::{Output, Player};

pub const WAV: &[u8] = include_bytes!("../../../../assets/purr.wav");
pub const RATE: usize = 24_000;

/// Where the breaths of the recording begin and where they turn, in milliseconds.
#[rustfmt::skip]
const BREATHS: [[Ms; 2]; 15] = [
    [0, 814], [1604, 2354], [3057, 3930], [4654, 5385], [6066, 6792],
    [7489, 8212], [8899, 9669], [10400, 11440], [12291, 13024], [13629, 14527],
    [15371, 16272], [17014, 17791], [18600, 19324], [20054, 20833], [21626, 22324],
];
const LENGTH: Ms = 22981;

/// The share of a drawn breath that goes in.
const INHALE: f64 = 0.4375;
/// How long she purrs after a stroke and as she falls asleep, at least, and how long it fades.
const STROKED: [Ms; 2] = [4000, 1500];
const DRIFTING: [Ms; 2] = [18_000, 8000];
/// The breath she falls asleep on, or settles on after a sigh, has gone out by then.
const SETTLED: Ms = 1483;
const RISE: Ms = 1500;
const CUT: Ms = 150;
const ASLEEP: f32 = 0.6;
/// The first small motion of a sleep waits this long after a purr.
const STILL: Ms = 4000;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub gain: f32,
    /// Seconds into the recording.
    pub position: f64,
}

#[derive(Default)]
pub(super) struct Purr {
    on: bool,
    /// How much of the breath she is drawn in is over.
    drawn: f64,
    first: usize,
    since: Ms,
    until: Ms,
    /// The gain she had at `risen`, on the way to `level`.
    from: f32,
    risen: Ms,
    level: f32,
    fade: Ms,
}

impl Purr {
    pub(super) fn lasts(&self, now: Ms) -> bool {
        now < self.until
    }

    fn sounds(&self, now: Ms) -> bool {
        (self.since..self.until).contains(&now)
    }

    fn gain(&self, now: Ms) -> f32 {
        if !self.sounds(now) {
            return 0.;
        }
        let share = |ms: Ms, of: Ms| (ms as f32 / of as f32).min(1.);
        let rise = share(now.saturating_sub(self.risen), RISE);
        let fall = 1. - share(self.until - now, self.fade);
        (self.from + (self.level - self.from) * rise * (2. - rise)) * (1. - fall * fall)
    }

    /// The laps through the recording and the time within this one.
    fn position(&self, now: Ms) -> (Ms, Ms) {
        let ms = BREATHS[self.first][0] + now - self.since;
        (ms / LENGTH, ms % LENGTH)
    }

    /// Breaths since it began.
    fn breath(&self, now: Ms) -> f64 {
        let (lap, at) = self.position(now);
        let i = BREATHS.partition_point(|b| b[0] <= at) - 1;
        let [start, turn] = BREATHS[i];
        let share = |from: Ms, to: Ms| (at - from) as f64 / (to - from) as f64;
        let phase = if at < turn {
            INHALE * share(start, turn)
        } else {
            INHALE + (1. - INHALE) * share(turn, end(i))
        };
        (lap as usize * BREATHS.len() + i - self.first) as f64 + phase
    }

    /// When the breath that is under way at this time is over.
    fn breath_out(&self, at: Ms) -> Ms {
        let (_, ms) = self.position(at);
        at + end(BREATHS.partition_point(|b| b[0] <= ms) - 1) - ms
    }

    /// Begins with so much of a breath already over.
    fn begin(&mut self, at: Ms, first: usize, over: f64) {
        let [start, turn] = BREATHS[first];
        let [goes_in, goes_out] = [turn - start, end(first) - turn].map(|ms| ms as f64);
        let ms = if over < INHALE {
            goes_in * over / INHALE
        } else {
            goes_in + goes_out * (over - INHALE) / (1. - INHALE)
        };
        (self.first, self.since, self.until) = (first, at - ms as Ms, 0);
    }

    /// Go on for this long at least, up to the end of a breath.
    fn go_on(&mut self, now: Ms, level: f32, [ms, fade]: [Ms; 2]) {
        let now = now.max(self.since);
        self.from = self.gain(now);
        self.risen = now;
        self.level = level;
        self.until = self.until.max(self.breath_out(now + ms));
        self.fade = fade;
    }

    pub(super) fn cut(&mut self, now: Ms) {
        if self.until > now + CUT {
            self.from = self.gain(now);
            self.level = self.from;
            self.until = if self.from == 0. { now } else { now + CUT };
            self.fade = CUT;
        }
    }
}

fn end(breath: usize) -> Ms {
    BREATHS.get(breath + 1).map_or(LENGTH, |b| b[0])
}

impl CatSchedule {
    pub fn set_purr(&mut self, on: bool) {
        self.purr.on = on;
        if !on {
            self.hush();
        }
    }

    /// How much of the breath she is drawn in is over. Stroked asleep she purrs from there.
    pub fn set_breath(&mut self, over: f64) {
        self.purr.drawn = over;
    }

    pub fn purr(&self) -> Sample {
        if self.paused {
            return Sample::default();
        }
        let gain = self.purr.gain(self.now);
        let position = if gain > 0. {
            self.purr.position(self.now).1 as f64 / 1000.
        } else {
            0.
        };
        Sample { gain, position }
    }

    pub(super) fn purrs(&self) -> bool {
        self.purr.on && !self.plow
    }

    pub(super) fn breath(&self) -> Option<f64> {
        let poses = self.stage == Stage::Hold && matches!(self.state, Petted | Sleep);
        (poses && self.purrs() && self.purr.sounds(self.now)).then(|| self.purr.breath(self.now))
    }

    /// Something else has her attention.
    pub(super) fn hush(&mut self) {
        if (self.state, self.stage) == (Petted, Stage::Hold) && self.purr.lasts(self.now) {
            self.exit();
        } else if self.purr.lasts(self.now) {
            self.purr.cut(self.now);
            self.beats.quiet = 0;
        }
    }

    /// Petted in her seat, with her eyes closed, she purrs until this hold is over.
    pub(super) fn purr_in_seat(&mut self) {
        self.purr_from(self.now, 0., 1., STROKED);
        self.stage = Stage::Hold;
        self.clock.reset(self.purr.until - self.now);
    }

    pub(super) fn drift_off(&mut self) {
        if self.state == Sleep && self.purrs() {
            self.purr_from(self.now + SETTLED, 0., ASLEEP, DRIFTING);
            self.sleep_on();
        }
    }

    /// Whether a stroke finds her purring or about to.
    pub(super) fn purr_on(&mut self) -> bool {
        if !self.purrs() {
            return false;
        }
        match (self.state, self.stage) {
            // She will once she lies there.
            (LieDown, _) => {}
            (Petted, Stage::Hold) if self.purr.lasts(self.now) => {
                self.purr.go_on(self.now, 1., STROKED);
                let left = self.purr.until - self.now;
                self.clock.duration = self.clock.elapsed as Ms + left;
            }
            (Sleep, _) => {
                let (from, over) = if self.beats.current().is_some() {
                    (self.beats.next(self.now) + SETTLED, 0.)
                } else {
                    (self.now, self.purr.drawn)
                };
                self.purr_from(from, over, ASLEEP, STROKED);
                self.sleep_on();
            }
            _ => return false,
        }
        true
    }

    fn purr_from(&mut self, at: Ms, over: f64, level: f32, long: [Ms; 2]) {
        if !self.purr.lasts(self.now) {
            let first = self.rng.draw([0, BREATHS.len() as Ms - 1]);
            self.purr.begin(at, first as usize, over);
        }
        self.purr.go_on(self.now, level, long);
    }

    /// She neither wakes nor stirs in the middle of it.
    fn sleep_on(&mut self) {
        let left = self.purr.until - self.now;
        self.clock.duration = self.clock.duration.max(self.clock.elapsed as Ms + left);
        self.beats.quiet = self.purr.until + STILL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::{Ball, Beat, CatTiming, Event, IdleSample, Input, Random, State, Surface};

    const INPUT: Input = Input {
        surface: Surface {
            floor: [0., 1000.],
            dock: None,
            turn_margin: 48.,
        },
        reduced: false,
        idle: Some(IdleSample {
            idle_ms: 30_000,
            stale: false,
        }),
    };
    const BALL: Ball = Ball {
        id: 1,
        x: 525.,
        speed: 80.,
        radius: 8.,
        user_thrown: true,
    };
    const STROKE: Event = Event::HesperNear {
        x: 460.,
        strokes: true,
    };

    #[derive(Clone, Copy)]
    struct Shown {
        now: Ms,
        pose: (State, Stage),
        beat: Option<Beat>,
        breath: Option<f64>,
        heard: Sample,
    }

    impl Shown {
        fn poses(&self) -> bool {
            matches!(self.pose, (Petted | Sleep, Stage::Hold))
        }
    }

    fn resident(seed: u64) -> CatSchedule {
        let timing = CatTiming {
            loaf_percent: 0,
            ..CatTiming::default()
        };
        let mut cat = CatSchedule::new(seed, 500., timing);
        cat.set_purr(true);
        cat
    }

    fn sleeper() -> CatSchedule {
        let mut cat = resident(1);
        cat.timing = CatTiming {
            sit_to_loaf: [1000; 2],
            loaf_to_lie_down: [1000; 2],
            sleep_to_wake: [5000; 2],
            rise_percent: 0,
            ..CatTiming::default()
        };
        cat
    }

    fn step(cat: &mut CatSchedule, now: Ms, events: &[Event]) -> Shown {
        let f = cat.update(now, INPUT, events);
        let (pose, beat, breath) = ((f.state, f.stage), f.beat.map(|(b, _)| b), f.purr);
        Shown {
            now,
            pose,
            beat,
            breath,
            heard: cat.purr(),
        }
    }

    /// Runs until the state changes to `to`.
    fn until(cat: &mut CatSchedule, from: Ms, to: State) -> Vec<Shown> {
        let mut shown = Vec::new();
        for now in from.. {
            shown.push(step(cat, now, &[]));
            if shown.last().unwrap().pose.0 == to {
                return shown;
            }
            assert!(now < from + 120_000, "never {to:?}");
        }
        unreachable!()
    }

    /// The times of the first and the last thing heard, which must be whole breaths.
    fn whole_breaths(shown: &[Shown]) -> [Ms; 2] {
        let heard: Vec<_> = shown.iter().filter(|s| s.heard.gain > 0.).collect();
        let [first, last] = [heard[0], heard[heard.len() - 1]];
        assert_eq!(last.now - first.now + 1, heard.len() as Ms);
        // The gain is zero at either end itself.
        let at = |s: &Shown, dt: i64| (s.heard.position * 1000.).round() as i64 + dt;
        let marks: Vec<_> = (0..BREATHS.len()).map(|i| end(i) as i64).collect();
        let start = at(first, -1);
        assert!(start == 0 || marks.contains(&start), "{start}");
        assert!(marks.contains(&at(last, 1)), "{}", at(last, 1));
        for s in &heard {
            assert!(s.poses() && s.beat.is_none());
            let breath = s.breath.unwrap();
            // Drawn and heard, the breath turns in the same millisecond.
            let ms = (s.heard.position * 1000.).round() as Ms;
            let i = BREATHS.partition_point(|b| b[0] <= ms) - 1;
            assert_eq!(breath.fract() < INHALE, ms < BREATHS[i][1]);
        }
        [first.now, last.now + 1]
    }

    #[test]
    fn a_stroke_brings_whole_breaths_with_closed_eyes() {
        for seed in 0..20 {
            let mut cat = resident(seed);
            let closed = cat.timing.clip(Petted).duration[0];
            step(&mut cat, 0, &[Event::Petted]);
            let shown = until(&mut cat, 1, Sit);
            let [start, over] = whole_breaths(&shown);
            assert_eq!(start, closed + 1);
            assert!((STROKED[0]..STROKED[0] + 2000).contains(&(over - closed)));
            let peak = shown.iter().map(|s| s.heard.gain).fold(0., f32::max);
            assert_eq!(peak, 1.);
            // Her eyes open as soon as it is over.
            assert_eq!(shown[over as usize - 1].pose, (Petted, Stage::Exit));
        }
    }

    #[test]
    fn without_the_setting_a_stroke_is_short_and_silent() {
        let mut cat = resident(1);
        cat.set_purr(false);
        let clip = cat.timing.clip(Petted);
        let long = clip.duration[0] + clip.exit[0];
        step(&mut cat, 0, &[Event::Petted]);
        let shown = until(&mut cat, 1, Sit);
        assert_eq!(shown.last().unwrap().now, long);
        assert!(
            shown
                .iter()
                .all(|s| s.heard.gain == 0. && s.breath.is_none())
        );
    }

    #[test]
    fn more_strokes_keep_her_purring_without_a_step() {
        for again in [600, 2500, 4300] {
            let mut cat = resident(1);
            step(&mut cat, 0, &[Event::Petted]);
            let mut shown: Vec<_> = (1..again).map(|t| step(&mut cat, t, &[])).collect();
            assert!(shown.last().unwrap().poses(), "{again}");
            shown.push(step(&mut cat, again, &[Event::Petted]));
            shown.extend(until(&mut cat, again + 1, Sit));
            let [_, over] = whole_breaths(&shown);
            assert!((STROKED[0]..STROKED[0] + 2000).contains(&(over - again)));
            for s in shown.windows(2) {
                let change = (s[1].heard.gain - s[0].heard.gain).abs();
                assert!(change <= 2.01 / 1500., "{} {change}", s[1].now);
            }
        }
    }

    #[test]
    fn she_purrs_herself_to_sleep_and_stirs_and_wakes_only_after_it() {
        let mut cat = sleeper();
        let mut shown = until(&mut cat, 0, Sleep);
        assert!(shown.iter().all(|s| s.heard.gain == 0.));
        let asleep = shown.last().unwrap().now;
        shown = until(&mut cat, asleep, WakeUp);
        let [start, over] = whole_breaths(&shown);
        assert_eq!(start, asleep + SETTLED + 1);
        assert!((DRIFTING[0]..DRIFTING[0] + 2000).contains(&(over - asleep - SETTLED)));
        assert_eq!(shown.last().unwrap().now, over);
        let peak = shown.iter().map(|s| s.heard.gain).fold(0., f32::max);
        assert_eq!(peak, ASLEEP);

        // With time left she sleeps on and stirs again later.
        let mut cat = sleeper();
        cat.timing.sleep_to_wake = [60_000; 2];
        until(&mut cat, 0, Sleep);
        let shown = until(&mut cat, asleep, WakeUp);
        let [_, over] = whole_breaths(&shown);
        let stirs = shown.iter().find(|s| s.beat.is_some()).unwrap().now;
        assert!(stirs >= over + STILL, "{stirs} {over}");
    }

    #[test]
    fn a_stroke_on_the_sleeping_cat_starts_a_purr_after_any_sigh() {
        // Falling asleep she will purr anyway.
        let mut cat = sleeper();
        until(&mut cat, 0, LieDown);
        let down = cat.now + 1;
        assert_eq!(step(&mut cat, down, &[Event::Petted]).pose.0, LieDown);
        let asleep = until(&mut cat, down, Sleep).last().unwrap().now;
        assert_eq!(asleep, down - 1 + cat.timing.clip(LieDown).duration[0]);

        cat.timing.beats[Beat::SleepSigh as usize].interval = [30_000; 2];
        cat.clock.duration = Ms::MAX;
        for sighs in [false, true] {
            let mut now = cat.now;
            while cat.purr.lasts(now) || cat.beats.current().is_some() != sighs {
                now += 1;
                step(&mut cat, now, &[]);
            }
            let from = if sighs {
                cat.beats.next(now) + SETTLED
            } else {
                now
            };
            let mut shown = vec![step(&mut cat, now, &[Event::Petted])];
            shown.extend((now + 1..now + 14_000).map(|t| step(&mut cat, t, &[])));
            assert!(shown.iter().all(|s| s.pose.0 == Sleep));
            let [start, over] = whole_breaths(&shown);
            assert_eq!(start, from + 1);
            assert!((STROKED[0]..STROKED[0] + 2000).contains(&(over - from)));
        }
    }

    #[test]
    fn a_stroke_joins_the_breath_that_is_under_way() {
        for over in (0..100).map(|i| f64::from(i) / 100.) {
            let mut cat = sleeper();
            cat.timing.sleep_to_wake = [60_000; 2];
            until(&mut cat, 0, Sleep);
            let now = cat.purr.until + STILL / 2;
            step(&mut cat, now, &[]);
            cat.set_breath(over);
            let breath = step(&mut cat, now, &[Event::Petted]).breath.unwrap();
            assert!((over - 0.002..=over).contains(&breath), "{over} {breath}");
        }
    }

    #[test]
    fn whatever_else_happens_silences_her_at_once() {
        for event in [
            Event::PickedUp,
            Event::PlowPassing(true),
            Event::PlowNear,
            Event::BallNear(BALL),
            Event::BallContact {
                id: 1,
                speed: 300.,
                rear: true,
            },
        ] {
            for t in [100, 800, 1500, 3000] {
                let mut cat = resident(1);
                step(&mut cat, 0, &[Event::Petted]);
                let gain = step(&mut cat, t, &[]).heard.gain;
                let shown = step(&mut cat, t, &[event]);
                assert_eq!(shown.heard.gain, gain);
                assert!(!shown.poses() && shown.breath.is_none(), "{event:?}");
                let mut last = gain;
                for ms in 1..=CUT {
                    let next = step(&mut cat, t + ms, &[]).heard.gain;
                    assert!(next <= last && last - next < 0.015, "{event:?}");
                    last = next;
                }
                assert_eq!(last, 0.);
            }
        }
        // For a ball she opens her eyes and plays.
        let mut cat = resident(1);
        cat.timing.loaf_percent = 100;
        step(&mut cat, 0, &[Event::Petted]);
        let states = (2000..4000).map(|t| step(&mut cat, t, &[Event::BallNear(BALL)]).pose.0);
        let mut states: Vec<_> = states.collect();
        states.dedup();
        assert_eq!(states[..2], [Petted, Bat]);
        // One that lies there or rolls far away doesn't matter.
        for ball in [Ball { speed: 0., ..BALL }, Ball { x: 900., ..BALL }] {
            let mut cat = resident(1);
            step(&mut cat, 0, &[Event::Petted]);
            step(&mut cat, 1500, &[]);
            assert!(step(&mut cat, 1500, &[Event::BallNear(ball)]).poses());
        }
    }

    #[test]
    fn switched_off_or_with_the_plow_about_she_stops_but_sleeps_on() {
        for off in [true, false] {
            let mut cat = sleeper();
            until(&mut cat, 0, Sleep);
            let now = cat.now + 6000;
            assert!(step(&mut cat, now, &[]).heard.gain > 0.5);
            if off {
                cat.set_purr(false);
            }
            let events: &[_] = if off {
                &[]
            } else {
                &[Event::PlowPassing(true)]
            };
            let shown = step(&mut cat, now, events);
            assert!(shown.pose.0 == Sleep && shown.breath.is_none() && shown.heard.gain > 0.5);
            assert_eq!(step(&mut cat, now + CUT, &[]).heard.gain, 0.);
            assert_eq!(cat.beats.quiet, 0);
        }
        let mut cat = resident(1);
        step(&mut cat, 0, &[Event::Petted]);
        step(&mut cat, 2000, &[]);
        cat.set_purr(false);
        assert_eq!(step(&mut cat, 2000, &[]).pose, (Petted, Stage::Exit));
    }

    #[test]
    fn a_pause_holds_the_breath() {
        let mut cat = resident(1);
        step(&mut cat, 0, &[Event::Petted]);
        let before = step(&mut cat, 2000, &[]);
        assert_eq!(step(&mut cat, 2000, &[Event::Pause]).heard.gain, 0.);
        let after = step(&mut cat, 60_000, &[Event::Resume]);
        assert_eq!((after.heard, after.breath), (before.heard, before.breath));
    }

    /// The rule behind all of it: she is heard only while she is seen to breathe.
    #[test]
    fn nothing_is_heard_from_a_cat_that_is_not_seen_to_purr() {
        for seed in 0..60 {
            let mut rng = Random(seed);
            let mut cat = CatSchedule::new(
                seed,
                500.,
                CatTiming {
                    sit_to_loaf: [3000, 9000],
                    loaf_to_lie_down: [3000, 9000],
                    sleep_to_wake: [9000, 40_000],
                    ..CatTiming::default()
                },
            );
            cat.set_purr(true);
            let mut last = step(&mut cat, 0, &[]);
            let (mut seen, mut plow, mut hidden) = (false, false, 0);
            while last.now < 600_000 {
                let now = last.now + rng.draw([8, 66]);
                let event = match rng.draw([0, 900]) {
                    0..=6 => Some(Event::Petted),
                    7..=9 => Some(Event::BallNear(BALL)),
                    10 => Some(Event::PlowNear),
                    11 | 12 => {
                        plow = !plow;
                        Some(Event::PlowPassing(plow))
                    }
                    13 => Some(Event::PickedUp),
                    14..=17 => Some(Event::Dropped { x: 500. }),
                    18 => Some(Event::SnowAccumulated),
                    20..=60 if now / 1000 % 60 < 9 => Some(STROKE),
                    _ => None,
                };
                if rng.chance(1) && rng.chance(10) {
                    cat.set_purr(!cat.purr.on);
                }
                let next = step(&mut cat, now, event.as_slice());
                let dt = now - last.now;
                seen |= next.breath.is_some();
                if next.breath.is_some() != last.breath.is_some() {
                    hidden = now;
                }
                if next.heard.gain > 0. {
                    let shown = next.breath.is_some() || now - hidden < CUT;
                    // It can begin and be cut short between two frames.
                    let hushed = next.heard.gain < 0.1;
                    assert!(shown || hushed, "{seed} {now} {:?}", next.pose);
                    let limit = if next.breath.is_some() { 1500 } else { CUT };
                    let change = (next.heard.gain - last.heard.gain).abs();
                    let most = 2.1 * dt as f32 / limit as f32;
                    assert!(change <= most, "{seed} {now} {change}");
                    if last.heard.gain > 0. {
                        let length = LENGTH as f64 / 1000.;
                        let moved = (next.heard.position - last.heard.position + length) % length;
                        assert!((moved - dt as f64 / 1000.).abs() < 1e-6, "{seed} {now}");
                    }
                }
                last = next;
            }
            assert!(seen);
        }
    }

    #[test]
    fn the_table_is_the_one_of_the_recording() {
        assert_eq!(&WAV[..4], b"RIFF");
        assert_eq!(&WAV[8..24], b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        assert_eq!(&WAV[24..28], &(RATE as u32).to_le_bytes());
        assert_eq!(&WAV[32..40], b"\x02\0\x10\0data");
        let pcm = &WAV[44..];
        assert_eq!(&WAV[40..44], &(pcm.len() as u32).to_le_bytes());
        assert_eq!(pcm.len(), 2 * LENGTH as usize * RATE / 1000);
        let sample = |i: usize| i16::from_le_bytes([pcm[2 * i], pcm[2 * i + 1]]);
        assert!(sample(0).abs_diff(sample(pcm.len() / 2 - 1)) < 32);

        // She breathes in and out between the marks, and each mark is a quiet moment.
        let count = pcm.len() / 2;
        let level = |ms: Ms| {
            let half = 40 * RATE / 1000;
            let at = ms as usize * RATE / 1000 + count - half;
            let sum: f64 = (0..2 * half)
                .map(|i| f64::from(sample((at + i) % count)).powi(2))
                .sum();
            sum.sqrt()
        };
        let mut shares = 0.;
        for (i, &[start, turn]) in BREATHS.iter().enumerate() {
            for [from, to] in [[start, turn], [turn, end(i)]] {
                assert!((400..1600).contains(&(to - from)), "{from} {to}");
                let quarter = |i| level(from + i * (to - from) / 4);
                let share = level(from) / (1..4).map(quarter).fold(0., f64::max);
                assert!(share < 0.95, "{from}");
                shares += share;
            }
        }
        assert!(shares / (BREATHS.len() as f64) < 2. * 0.6);
    }
}
