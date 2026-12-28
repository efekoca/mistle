//! CPU-only playback. The day uses the shipping odds, the cuts force specific branches.
use super::*;
use State::*;
use effects_core::cat::{Ball, Ms, OneShot, Refuge};

const IDLE: Input = Input {
    surface: Surface {
        floor: [0., 1440.],
        dock: Some([100., 1340.]),
        turn_margin: 48.,
    },
    reduced: false,
    idle: Some(IdleSample {
        idle_ms: 60_000,
        stale: false,
    }),
};

fn ball(x: f64) -> Event {
    Event::BallNear(Ball {
        id: 7,
        x,
        speed: 80.,
        radius: 8.,
        user_thrown: true,
    })
}

fn throw(cat: &mut CatSchedule, input: Input) {
    assert_eq!(cat.update(0, input, &[ball(840.)]).state, Crouch);
    cat.aim(770.);
    cat.update(300, input, &[ball(745.)]);
}

fn advance(motion: &mut Motion, f: &Frame<'_>) -> (Pose, f32) {
    assert!(
        f.local_ms.is_finite() && f.local_ms >= 0. && f.x.is_finite(),
        "{f:?}"
    );
    let swing = if matches!(f.state, Carried | Dangle) && !f.reduced {
        6.
    } else {
        0.
    };
    let (pose, angle) = motion.advance(f, swing);
    // index() clamps the phase, which would hide a broken source clock.
    assert!(
        angle.is_finite() && (0. ..=1.).contains(&pose.1),
        "{pose:?} {f:?}"
    );
    if f.state == Land && f.local_ms >= TIMING.clip(Land).markers[0].0[f.reduced as usize] as f64 {
        assert_eq!(angle, 0., "tilted at contact {pose:?} {f:?}");
    }
    (pose, angle)
}

#[test]
fn a_throw_only_rolls_into_a_hug_after_confirmed_contact() {
    for caught in [false, true] {
        let timing = CatTiming {
            pounce_percent: 100,
            ..CatTiming::desktop()
        };
        let mut cat = CatSchedule::new(17, 720., timing);
        throw(&mut cat, IDLE);
        let mut motion = Motion::default();
        let mut cues = Vec::new();
        let mut tracks = Vec::new();
        let mut now = 300;
        loop {
            let f = cat.update(now, IDLE, &[]);
            let ((track, _), _) = advance(&mut motion, &f);
            assert!(TRACKS.contains(&track), "{f:?} {track}");
            if tracks.last() != Some(&track) {
                tracks.push(track);
            }
            cues.extend(f.events.iter().filter(|e| e.ball == Some(7)).map(|e| e.cue));
            if f.state == Sit && track == "rest" {
                break;
            }
            let next = f.next_change_ms.unwrap().min(now + 33);
            assert!(next > now && next < 12_000, "{f:?}");
            if caught && f.events.iter().any(|e| e.cue == Cue::PounceCatch) {
                cat.update(now, IDLE, &[Event::Caught(7)]);
            }
            now = next;
        }
        if caught {
            assert_eq!(
                cues,
                [
                    Cue::PounceCatch,
                    Cue::HugBranch,
                    Cue::BallAttach,
                    Cue::BallRelease
                ]
            );
            assert_eq!(
                tracks,
                ["stalk", "ready", "spring", "cradle", "follow", "rest"]
            );
        } else {
            assert_eq!(cues, [Cue::PounceCatch]);
            assert_eq!(tracks, ["stalk", "ready", "spring", "miss", "rest"]);
        }
    }
}

// Decode each capture once, even the samples missed by every display rate.
fn check_pixels(set: &mut FrameSet) {
    for &track in TRACKS {
        for i in set.tracks[track].clone() {
            let pose = (track, set.poses[i].phase);
            assert_eq!(set.index(pose), i);
            assert!(set.select(pose, false).is_some(), "decode {pose:?}");
            let c = &set.poses[i];
            let visible = |[x, y]: [f32; 2]| {
                let x = (WIDTH as f32 / 2. + 2. * x).floor() as usize;
                let y = (2. * (BASE + y)).floor() as usize;
                if x >= WIDTH || y >= HEIGHT {
                    return false;
                }
                let p = 4 * (y * WIDTH + x);
                set.pixels[p + 3] >= 128 && set.pixels[p..p + 3] != [0; 3]
            };
            assert!(
                c.centers.into_iter().all(visible),
                "invisible hit region {pose:?}"
            );
            // Airborne paws and those around the ball need no planted sole.
            if !fall::airborne(track)
                && !(running(track) && c.weights == [0.; 4])
                && !matches!(
                    track,
                    "lift"
                        | "hang"
                        | "hangHalf"
                        | "hangShut"
                        | "lower"
                        | "fallHang"
                        | "fallLift"
                        | "scoop"
                        | "extend"
                        | "spring"
                        | "cradle"
                        | "follow"
                        | "unclasp"
                        | "miss"
                )
            {
                assert!(
                    c.feet
                        .into_iter()
                        .zip(c.weights)
                        .any(|(p, w)| w > 0. && p[1].abs() < 5. && visible(p)),
                    "no visible loaded paw {pose:?} {:?} {:?}",
                    c.feet,
                    c.weights
                );
            }
        }
    }
    println!(
        "{} decoded captures in {} tracks",
        set.poses.len(),
        set.tracks.len()
    );
}

/// Played by the escapes from the plow and the leaps over the rim of the Cozy Box, which need more
/// than a cat.
fn fleeing(track: &str) -> bool {
    running(track) && track != "shy" || matches!(track, "reachDash" | "reachWall")
}

#[derive(Default)]
struct Stats {
    states: Vec<usize>,
    tracks: BTreeMap<&'static str, usize>,
    transitions: usize,
    joins: usize,
    peak: (f32, Pose, Pose),
    last: Option<(Ms, usize, [[f32; 2]; 3])>,
    since: Ms,
}

impl Stats {
    fn reset(&mut self, set: &mut FrameSet) {
        self.states.resize(TIMING.clips.len(), 0);
        set.motion = Motion::default();
        self.last = None;
    }

    fn observe(&mut self, set: &mut FrameSet, now: Ms, f: &Frame<'_>) {
        let previous = set.motion.last;
        let (pose @ (track, t), angle) = advance(&mut set.motion, f);
        let range = &set.tracks[track];
        let index = set.index(pose);
        let c = &set.poses[index];
        assert!(
            range.contains(&index) && (c.phase - t).abs() * (range.len() - 1) as f64 <= 0.500001,
            "bad seek {pose:?} at {now} ms"
        );

        let support = set.support(pose);
        if matches!(track, "plantStart" | "plantWalk" | "plantStop") {
            assert!(support.is_some(), "lost stride at {now} ms {pose:?}");
        }
        let (paws, weights) =
            support.unwrap_or_else(|| (c.feet.map(|p| p[0] - c.shift), c.weights));
        assert!(
            paws.iter().all(|x| x.abs() < WIDTH as f32 / 4.)
                && weights.iter().all(|&w| w >= 0.)
                && (weights.iter().sum::<f32>() - 1.).abs() < 0.00002,
            "invalid support {pose:?} {paws:?} {weights:?}"
        );

        // Compare registered positions across stride loops, facing swaps and jumps.
        let dx = match f.state {
            Start | Walk | Stop => (TIMING.gait_distance(f.state, c.phase) - f.stride) as f32,
            Pounce => c.travel * TIMING.branch_dx as f32 * f.root_scale,
            Startled if track == "flinch" => {
                let u = (c.phase as f32 / 0.3).min(1.);
                TIMING.startle_dx as f32 * f.root_scale * u * u * (3. - 2. * u)
            }
            _ => 0.,
        };
        let sign = f.facing.sign() as f32;
        let (sin, cos) = angle.to_radians().sin_cos();
        let [px, py] = c.centers[1];
        let points = c.centers.map(|[x, y]| {
            let u = (x - px) * sign;
            let v = y - py;
            [
                f.x as f32 + sign * (px - c.shift + dx) + cos * u - sin * v,
                py + sin * u + cos * v,
            ]
        });
        self.states[f.state as usize] += 1;
        *self.tracks.entry(track).or_default() += 1;
        if let (Some((then, last, before)), Some((state, stage, from))) = (self.last, previous) {
            self.transitions += usize::from(state != f.state);
            self.joins += usize::from(from.0 != track);
            let static_hold = f.stage == Stage::Hold
                && (f.reduced
                    || f.state == Crouch
                    || matches!(f.beat, Some((Beat::HeadGlance, _))));
            if index != last
                || static_hold
                || f.stage != stage
                || state != f.state
                || f.next_change_ms.is_none()
            {
                self.since = now;
            }
            assert!(now - self.since < 750, "stalled {pose:?} at {now} ms {f:?}");
            let step = points
                .into_iter()
                .zip(before)
                .map(|([x, y], [a, b])| (x - a).hypot(y - b))
                .fold(0., f32::max);
            if step > self.peak.0 {
                self.peak = (step, from, pose);
            }
            // At an input timestamp only a local breath may be discarded.
            let limit = if now == then {
                1.5
            } else {
                5. + 0.25 * (now - then) as f32
            };
            assert!(
                step <= limit,
                "jump {step:.2} pt in {} ms at {now} ms {state:?} {from:?} -> {pose:?} {f:?}",
                now - then
            );
        } else {
            self.since = now;
        }
        self.last = Some((now, index, points));
    }

    fn report(&self, label: &str, hz: Ms) {
        let states: Vec<_> = TIMING
            .clips
            .iter()
            .filter_map(|c| {
                let count = self.states[c.state as usize];
                (count > 0).then_some((c.state, count))
            })
            .collect();
        println!(
            "{label} {hz} Hz: {} frames, {} state changes, {} track changes, {} tracks, peak step {:?} pt, {} states {states:?}",
            self.states.iter().sum::<usize>(),
            self.transitions,
            self.joins,
            self.tracks.len(),
            self.peak,
            states.len()
        );
    }
}

type Checkpoint = (
    State,
    Stage,
    Facing,
    f64,
    f64,
    Option<(Beat, f64)>,
    Option<Ms>,
);

fn day(set: &mut FrameSet, hz: Ms) -> (Stats, Vec<OneShot>, Vec<Checkpoint>) {
    let mut cat = CatSchedule::new(37, 720., CatTiming::desktop());
    let mut stats = Stats::default();
    stats.reset(set);
    let mut cues = Vec::new();
    let mut minutes = Vec::new();
    let mut frozen = None;
    let (mut x, mut direction) = (720., 1.);
    for tick in 0..86_400 * hz {
        let now = tick * 1000 / hz;
        let hour = (now / 3_600_000) as u8;
        let sec = now / 1000 % 3600;
        cat.set_local_hour(hour);
        cat.set_purr(hour % 2 == 1);
        let work = matches!(hour, 8..=11 | 13..=17 | 20..=21);
        let idle_ms = if work && sec < 2100 {
            now % 8000
        } else if work {
            (sec - 2100) * 1000
        } else {
            60_000 + sec * 1000
        };
        let input = Input {
            idle: Some(IdleSample {
                idle_ms,
                stale: work && (2090..2110).contains(&sec),
            }),
            reduced: matches!(hour, 4 | 16),
            ..IDLE
        };
        // Drive inputs on the same wall-clock boundaries at all three rates.
        let signal = if tick % hz == 0 {
            match sec {
                0..=120 if hour % 3 == 0 => Some(Event::FallingSnow),
                121 if hour % 3 == 0 => Some(Event::SnowAccumulated),
                990 if work => Some(Event::Petted),
                2160 => Some(Event::BallContact {
                    id: 7,
                    speed: 260.,
                    rear: false,
                }),
                2161 => Some(Event::BallGone(7)),
                2162 if hour % 3 != 0 => Some(ball(x + direction * 120.)),
                2164 if hour % 3 == 0 => Some(ball(x + direction * 18.)),
                2163 if hour % 3 != 0 => {
                    // A cat with reduced motion crouches, but never leaps.
                    let ahead = if input.reduced { 18. } else { 50. };
                    let target = x + direction * ahead;
                    cat.aim(target);
                    Some(ball(target))
                }
                2175 => Some(Event::BallGone(7)),
                2180..=2181 => Some(Event::Petted),
                2200 => Some(Event::HesperStart),
                2203 => Some(Event::LanternRaised),
                2230 => Some(Event::HesperEnd),
                2240 => Some(Event::PickedUp),
                2255 => Some(Event::Dropped { x }),
                2430 | 2440 => Some(Event::PlowPassing(sec == 2430)),
                3000 => Some(Event::Pause),
                3300 => Some(Event::Resume),
                _ => None,
            }
        } else {
            None
        };
        let f = cat.update(now, input, signal.as_slice());
        (x, direction) = (f.x, f.facing.sign());
        let snapshot = (
            f.state,
            f.stage,
            f.facing,
            f.local_ms,
            f.x,
            f.beat,
            f.next_change_ms,
        );
        if (3000..3300).contains(&sec) {
            assert_eq!(f.next_change_ms, None);
            assert_eq!(*frozen.get_or_insert(snapshot), snapshot);
        } else {
            frozen = None;
            assert!(
                f.next_change_ms
                    .map_or(f.stage == Stage::Hold, |deadline| deadline > now),
                "invalid deadline at {now} ms {f:?}"
            );
        }
        if tick % (60 * hz) == 0 {
            minutes.push(snapshot);
        }
        cues.extend_from_slice(f.events);
        stats.observe(set, now, &f);
        if hour % 3 == 1 && f.events.iter().any(|e| e.cue == Cue::PounceCatch) {
            // Physics answers at this draw, inside the 90 ms branch window even at 15 Hz.
            let reply = cat.update(now, input, &[Event::Caught(7)]);
            assert!(reply.events.is_empty(), "replayed contact {reply:?}");
        }
    }
    stats.report("day", hz);
    println!("{} cues, {} minute checkpoints", cues.len(), minutes.len());
    for state in [
        Sit, Loaf, LieDown, Sleep, WakeUp, Petted, Bat, Carried, Dangle, Land,
    ] {
        assert!(stats.states[state as usize] > 0, "day missed {state:?}");
    }
    for track in ["wash", "scratch", "preen", "watch"] {
        assert!(stats.tracks.contains_key(track), "day missed {track}");
    }
    (stats, cues, minutes)
}

// Seek by scheduler deadlines, then sample the interruption at display cadence.
fn source(
    motion: &mut Motion,
    input: Input,
    state: State,
    beat: Option<Beat>,
    purrs: bool,
    percent: Ms,
) -> (CatSchedule, Ms) {
    let mode = input.reduced as usize;
    let mut timing = CatTiming {
        rise_percent: 100,
        stroll_percent: 100,
        pounce_percent: if state == Bat { 0 } else { 100 },
        ..CatTiming::desktop()
    };
    if let Some(want) = beat {
        for b in &mut timing.beats {
            if b.beat != want {
                b.states = &[];
            } else {
                // A normal crouch expires before its first random ear twitch.
                b.interval = [700; 2];
                b.reduced = None;
            }
        }
    }
    let napping = matches!(state, Peer | Settle);
    if napping {
        // Not every nap is in the box. Nothing holds up the next one.
        timing.beats.iter_mut().for_each(|b| b.states = &[]);
    }
    let mut cat = CatSchedule::new(percent, 720., timing);
    cat.set_purr(purrs);
    cat.set_box(napping.then_some(832.), true);
    if state == Rub {
        cat.set_snowman(Some(effects_core::cat::Snowman {
            id: 1,
            x: 858.,
            radius: 26.,
            ground: 916.,
        }));
    }
    let mut now = 0;
    if (state == Turn && matches!(percent, 12 | 60)) || (state == Crouch && percent <= 40) {
        cat.update(0, input, &[Event::SupportLowered]);
        now = TIMING.clip(Land).duration[mode];
        let stand = cat.update(now, input, &[]);
        assert_eq!(stand.state, Stand);
        advance(motion, &stand);
    }
    match (state, beat, percent) {
        (Sit, Some(Beat::CatchFlake), _) => {
            cat.update(0, input, &[]);
            now = 3250;
            cat.update(now, input, &[Event::FallingSnow]);
        }
        (Shove, _, _) => {
            let mut b = Ball {
                id: 7,
                x: 720. + if percent < 50 { 49. } else { 57. },
                speed: 80.,
                radius: 24.,
                user_thrown: true,
            };
            cat.update(0, input, &[Event::BallNear(b)]);
            now = 100;
            b.speed = 0.;
            cat.update(now, input, &[Event::BallNear(b)]);
        }
        (Pounce | Hug, _, _) | (Bat | Crouch, None, 41..) => {
            throw(&mut cat, input);
            now = 300;
        }
        _ => {
            let first = match state {
                Shy => Some(Event::Shattered {
                    x: 773.,
                    dock: true,
                    radius: 100.,
                    ago: 0,
                }),
                SitFront => Some(Event::HesperStart),
                Turn => Some(ball(600.)),
                Crouch => Some(ball(840.)),
                Bat => Some(ball(745.)),
                Shake => Some(Event::SnowAccumulated),
                Petted => Some(Event::Petted),
                Dangle => Some(Event::PickedUp),
                _ => None,
            };
            cat.update(now, input, first.as_slice());
        }
    }
    for _ in 0..512 {
        let f = cat.update(now, input, &[]);
        if f.state == state && beat.is_none_or(|b| f.beat.map(|p| p.0) == Some(b)) {
            let clip = TIMING.clip(state).for_posture(f.seated_turn);
            let length = match beat {
                Some(b) => TIMING.beats[b as usize].duration[mode],
                None if purrs && state == Sleep => 12_000,
                None if purrs => 4300,
                None if f.stage == Stage::Hold => 300,
                None if state == Crouch && percent <= 40 => clip.exit[mode],
                None => clip.duration[mode] - f.local_ms as Ms,
            };
            return (cat, now + length * percent / 100);
        }
        advance(motion, &f);
        let next = f.next_change_ms.unwrap();
        if state == Hug && f.events.iter().any(|e| e.cue == Cue::PounceCatch) {
            cat.update(now, input, &[Event::Caught(7)]);
        }
        now = next;
    }
    panic!("could not reach {state:?} {beat:?} {input:?}");
}

fn interruptions(set: &mut FrameSet, hz: Ms) -> Stats {
    let mut stats = Stats::default();
    let mut cases = 0;
    for reduced in [false, true] {
        let input = Input { reduced, ..IDLE };
        let mode = reduced as usize;
        let clips = TIMING
            .clip(Carried)
            .from
            .iter()
            .copied()
            .chain([Pounce])
            // The leap over an end of the Dock has its own tests.
            .filter(|&s| s != Vault)
            .filter(|s| {
                !reduced || !matches!(s, Shake | Hug | Pounce | Shove | Shy | Peer | Settle | Rub)
            })
            .map(|s| (s, None, false));
        let beats = TIMING
            .beats
            .iter()
            .filter(|b| b.duration[mode] > 0)
            .flat_map(|b| b.states.iter().map(move |&s| (s, Some(b.beat), false)));
        let purrs = [(Petted, None, true), (Sleep, None, true)];
        let extra = [
            (Sit, Some(Beat::CatchFlake), false),
            (Crouch, Some(Beat::TailTip), false),
        ];
        for (state, beat, purrs) in clips
            .chain(beats)
            .chain(purrs)
            .chain(extra.into_iter().filter(|_| !reduced))
        {
            let cuts: &[Ms] = if state == Rub {
                &[1, 12, 32, 49, 50, 57, 72, 88, 99]
            } else if state == Shy {
                &[0, 3, 5, 6, 8, 10, 12, 14, 16, 19, 40, 60, 88]
            } else {
                &[12, 40, 60, 88]
            };
            for &percent in cuts {
                let mut actions = match state {
                    Dangle => vec![(Some(Event::Dropped { x: 720. }), Land)],
                    Pounce => vec![(Some(Event::BallGone(7)), Pounce)],
                    _ => vec![
                        (Some(Event::PickedUp), Carried),
                        (
                            Some(Event::Petted),
                            if matches!(state, LieDown | Sleep) {
                                Sleep
                            } else {
                                Petted
                            },
                        ),
                        (
                            Some(Event::SupportLowered),
                            // The box holds her.
                            if state == Settle { Settle } else { Land },
                        ),
                        (
                            Some(Event::BallContact {
                                id: 7,
                                speed: 280.,
                                rear: false,
                            }),
                            Startled,
                        ),
                    ],
                };
                if matches!(state, Hug | Bat) {
                    actions.push((Some(Event::Pressed), Sit));
                }
                if matches!(
                    beat,
                    Some(Beat::Wash | Beat::Scratch | Beat::Preen | Beat::Watch)
                ) {
                    // Work resuming cancels the action without changing state.
                    actions.extend([
                        (None, Sit),
                        (Some(Event::Pressed), Sit),
                        (Some(ball(745.)), Bat),
                        (Some(ball(600.)), Turn),
                        (Some(ball(840.)), Crouch),
                    ]);
                }
                // Off she goes from the plow, half of the time with a turn before that.
                let refuge = |x: f64| {
                    let side = if state == Settle || percent <= 40 {
                        Facing::Right
                    } else {
                        Facing::Left
                    };
                    Refuge {
                        leap: x + 250. * side.sign(),
                        reach: 90.,
                        side,
                        strokes: 2,
                        drop: None,
                        boxed: state == Settle,
                    }
                };
                actions.push((Some(Event::Flee(refuge(0.))), Alarm));
                for (mut action, expected) in actions {
                    stats.reset(set);
                    let (mut cat, at) = source(&mut set.motion, input, state, beat, purrs, percent);
                    let from = cat.update(at, input, &[]);
                    assert_eq!(from.state, state);
                    if let Some(b) = beat {
                        assert_eq!(from.beat.map(|b| b.0), Some(b), "{from:?}");
                    }
                    let x = from.x;
                    let attached = state == Hug
                        && from.local_ms < TIMING.clip(Hug).markers.last().unwrap().0[0] as f64;
                    let mut releases = 0;
                    stats.observe(set, at, &from);
                    if expected == Alarm {
                        let refuge = refuge(x);
                        if cat.escape_ms(refuge).is_none() {
                            assert!(reduced || matches!(state, Dangle | Pounce), "{state:?}");
                            continue;
                        }
                        action = Some(Event::Flee(refuge));
                    }
                    let release = match percent {
                        12 => 100,
                        40 => 480,
                        60 => TIMING.clip(Carried).duration[mode] + 100,
                        _ => 2500,
                    };
                    let mut holding = expected == Carried;
                    let input = if action.is_none() {
                        Input {
                            idle: None,
                            ..input
                        }
                    } else {
                        input
                    };
                    let settled = if purrs { 7 } else { 4 } * hz;
                    for tick in 0..=settled {
                        let elapsed = tick * 1000 / hz;
                        let event = if tick == 0 {
                            action
                        } else if holding && elapsed >= release {
                            holding = false;
                            Some(Event::Dropped { x })
                        } else {
                            None
                        };
                        let drop =
                            matches!(event, Some(Event::Dropped { .. } | Event::SupportLowered))
                                .then(|| {
                                    let height = if percent <= 40 { 20. } else { 360. };
                                    set.motion.gentle_drop = CatTiming::fall_ms(height) <= 225;
                                    [height; 2]
                                });
                        let f = cat.update_with_drop(at + elapsed, input, event.as_slice(), drop);
                        if matches!(event, Some(Event::SupportLowered))
                            && let Some([height, _]) = drop
                        {
                            set.start_reach(&f, CatTiming::fall_ms(height) as f32);
                        }
                        releases += f
                            .events
                            .iter()
                            .filter(|e| e.cue == Cue::BallRelease)
                            .count();
                        if tick == 0 {
                            assert_eq!(
                                f.state, expected,
                                "{state:?} {beat:?} {percent}% {action:?}"
                            );
                            if expected == Sit {
                                assert_eq!(f.beat, None, "cancelled action still scheduled");
                            }
                        }
                        stats.observe(set, at + elapsed, &f);
                        if f.state == Dash {
                            break;
                        }
                        if tick == settled {
                            assert!(
                                !matches!(
                                    f.state,
                                    Carried
                                        | Dangle
                                        | Land
                                        | Startled
                                        | Petted
                                        | Pounce
                                        | Alarm
                                        | Spin
                                ),
                                "did not settle {state:?} {action:?} {f:?}"
                            );
                        }
                    }
                    assert_eq!(
                        releases,
                        usize::from(attached),
                        "{state:?} {percent}% {action:?}"
                    );
                    cases += 1;
                }
            }
        }
    }
    stats.report("interruptions", hz);
    println!("{cases} planned cuts");
    stats
}

#[test]
#[ignore = "24 hours per cadence plus scripted interruptions, requires the rendered frames"]
fn desktop_day_and_interruptions() {
    let dir = testing::require_cat_frames!(true);
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Black);
    check_pixels(&mut set);
    let mut reference: Option<(Vec<OneShot>, Vec<Checkpoint>)> = None;
    let mut coverage = BTreeMap::new();
    for hz in [15, 30, 60] {
        let (daily, cues, minutes) = day(&mut set, hz);
        if let Some((events, snapshots)) = &reference {
            assert_eq!(events.len(), cues.len(), "cue count at {hz} Hz");
            for (index, (a, b)) in cues.iter().zip(events).enumerate() {
                assert_eq!(a, b, "cue {index} at {hz} Hz");
            }
            for (minute, (a, b)) in minutes.iter().zip(snapshots).enumerate() {
                assert_eq!(a, b, "minute {minute} at {hz} Hz");
            }
        } else {
            reference = Some((cues, minutes));
        }
        let cuts = interruptions(&mut set, hz);
        for clip in &TIMING.clips[..=Startled as usize] {
            let i = clip.state as usize;
            assert!(
                daily.states[i] + cuts.states[i] > 0,
                "missed {:?} at {hz} Hz",
                clip.state
            );
        }
        for (track, count) in daily.tracks.into_iter().chain(cuts.tracks) {
            *coverage.entry(track).or_insert(0_usize) += count;
        }
    }
    println!("Track sample counts {coverage:?}");
    let missing: Vec<_> = TRACKS
        .iter()
        .copied()
        .filter(|name| !coverage.contains_key(name) && !fleeing(name))
        .collect();
    assert!(missing.is_empty(), "unplayed tracks {missing:?}");
}

fn jump_limits(hz: Ms) -> (f32, f32, u32) {
    match hz {
        15 => (19.5, 6., 1_550_000),
        30 => (11.5, 4., 1_050_000),
        _ => (7.5, 2.8, 750_000),
    }
}

fn pixel_delta(set: &mut FrameSet, a: Pose, b: Pose) -> u32 {
    set.select(a, false).unwrap();
    let pa = set.pixels[..WIDTH * HEIGHT * 4].to_vec();
    set.select(b, false).unwrap();
    pa.iter()
        .zip(&set.pixels[..WIDTH * HEIGHT * 4])
        .map(|(x, y)| u32::from(x.abs_diff(*y)))
        .sum()
}

fn pose_step(set: &FrameSet, a: Pose, b: Pose) -> (f32, f32) {
    let from = &set.poses[set.index(a)];
    let to = &set.poses[set.index(b)];
    let step = |p: &[[f32; 2]], q: &[[f32; 2]]| {
        p.iter()
            .zip(q)
            .map(|([x, y], [u, v])| ((x - from.shift) - (u - to.shift)).hypot(y - v))
            .fold(0., f32::max)
    };
    (step(&from.feet, &to.feet), step(&from.centers, &to.centers))
}

#[test]
fn catching_a_hand_drop_starts_from_the_visible_pose_and_swing() {
    let dir = testing::require_cat_frames!();
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Black);
    for hz in [15, 30, 60] {
        for reduced in [false, true] {
            let input = Input { reduced, ..IDLE };
            let lift = TIMING.clip(Carried).duration[reduced as usize];
            for (at, track) in [
                (lift / 2, "fallLift"),
                (lift, "lower"),
                (lift + 500, if reduced { "lower" } else { "fallHang" }),
            ] {
                let flight = if reduced {
                    TIMING.clip(Land).markers[0].0[1]
                } else {
                    CatTiming::fall_ms(144.)
                };
                let last = (flight * hz).div_ceil(1000) - 1;
                let (paw_limit, center_limit, pixels) = jump_limits(hz);
                for cut in [0, 1, last / 2, last] {
                    let mut cat = CatSchedule::new(17, 720., CatTiming::desktop());
                    let mut motion = Motion::default();
                    motion.advance(&cat.update(0, input, &[Event::PickedUp]), 0.);
                    motion.advance(&cat.update(at, input, &[]), 6.);
                    let drop = cat.update_with_drop(
                        at,
                        input,
                        &[Event::Dropped { x: 720. }],
                        Some([144.; 2]),
                    );
                    let mut before = motion.advance(&drop, 0.);
                    for tick in 1..=cut {
                        before = motion.advance(&cat.update(at + tick * 1000 / hz, input, &[]), 0.);
                    }
                    if cut == last / 2 {
                        assert_eq!(before.0.0, track);
                    }
                    let now = at + cut * 1000 / hz;
                    let f = cat.update(now, input, &[Event::PickedUp]);
                    assert_eq!(f.state, Carried);
                    let (mut prev, angle) = motion.advance(&f, 0.);
                    assert_eq!(angle, before.1);
                    assert_eq!(pose_step(&set, before.0, prev), (0., 0.));
                    assert_eq!(pixel_delta(&mut set, before.0, prev), 0);
                    for tick in 1..=(lift * hz).div_ceil(1000) {
                        let f = cat.update(now + tick * 1000 / hz, input, &[]);
                        let pose = motion.advance(&f, 0.).0;
                        let (paw, center) = pose_step(&set, prev, pose);
                        let px = if prev.0 != pose.0 {
                            pixel_delta(&mut set, prev, pose)
                        } else {
                            0
                        };
                        assert!(
                            paw <= paw_limit && center <= center_limit && px <= pixels,
                            "{hz}Hz reduced={reduced} {track} cut={cut} {prev:?} -> {pose:?}: paw={paw} center={center} pixels={px}"
                        );
                        prev = pose;
                    }
                    assert_eq!(motion.last.unwrap().0, Dangle);
                }
            }
        }
    }
}

#[test]
fn rapid_overlapping_seated_interactions_stay_continuous_at_15_30_60_hz() {
    let dir = testing::require_cat_frames!();
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Black);
    let snow = Snow::new(1440., 900., effects_core::DENSITIES[0].1, 60.);
    let banks: Vec<_> = (0..21)
        .map(|j| {
            let mut bed = Bed::default();
            let edge = (700. / COL_W) as usize + j;
            bed.rows[0][edge..].fill(10 * crate::FIXED as u32);
            bed
        })
        .collect();

    let world = |set: &FrameSet, f: &Frame<'_>, pose: Pose, angle: f32| {
        let c = &set.poses[set.index(pose)];
        let dx = match f.state {
            Start | Walk | Stop => (TIMING.gait_distance(f.state, c.phase) - f.stride) as f32,
            Pounce => c.travel * TIMING.branch_dx as f32 * f.root_scale,
            Startled if pose.0 == "flinch" => {
                let u = (c.phase as f32 / 0.3).min(1.);
                TIMING.startle_dx as f32 * f.root_scale * u * u * (3. - 2. * u)
            }
            _ => 0.,
        };
        let sign = f.facing.sign() as f32;
        let anchor_x = f.x as f32 + sign * dx;
        let (sin, cos) = angle.to_radians().sin_cos();
        let [px, py] = c.centers[1];
        let pt = |[x, y]: [f32; 2]| {
            let u = (x - px) * sign;
            let v = y - py;
            [
                anchor_x + sign * (px - c.shift) + cos * u - sin * v,
                py + sin * u + cos * v,
            ]
        };
        let (paws, weights) = set
            .support(pose)
            .unwrap_or_else(|| (c.feet.map(|p| p[0] - c.shift), c.weights));
        let u = Uniforms {
            anchor: [anchor_x, 900.],
            paws: paws.map(|x| sign * x),
            weights,
            ..Uniforms::default()
        };
        let lifts: [f32; 21] = std::array::from_fn(|j| banks[j].cat_lift(&u, &snow));
        (c.feet.map(pt), c.centers.map(pt), lifts)
    };

    type Step = (Ms, Option<Event>, Option<bool>);
    type Case<'a> = (&'a str, State, Option<Beat>, Ms, &'a [Step]);
    // At 15 and 30 Hz the exit can fall entirely between two draws.
    let double_pet = &[
        (0, Some(Event::Petted), None),
        (367, Some(Event::Petted), None),
    ];
    let cases: &[Case<'_>] = &[
        ("wash_double_pet", Sit, Some(Beat::Wash), 45, double_pet),
        (
            "scratch_double_pet",
            Sit,
            Some(Beat::Scratch),
            60,
            double_pet,
        ),
        ("preen_double_pet", Sit, Some(Beat::Preen), 65, double_pet),
        ("watch_double_pet", Sit, Some(Beat::Watch), 40, double_pet),
        (
            "flake_double_pet",
            Sit,
            Some(Beat::CatchFlake),
            65,
            double_pet,
        ),
        (
            "wash_hold_pet",
            Sit,
            Some(Beat::Wash),
            50,
            &[
                (0, Some(Event::Petted), None),
                (200, Some(Event::Petted), None),
            ],
        ),
        // Paw still in air after wash/swat: 2nd contact, turn, or pickup stays continuous.
        (
            "wash_bat_press_bat",
            Sit,
            Some(Beat::Wash),
            18,
            &[
                (0, Some(ball(745.)), None),
                (367, Some(Event::Pressed), None),
                (433, Some(ball(745.)), None),
            ],
        ),
        (
            "wash_bat_press_turn",
            Sit,
            Some(Beat::Wash),
            18,
            &[
                (0, Some(ball(745.)), None),
                (367, Some(Event::Pressed), None),
                (433, Some(ball(600.)), None),
            ],
        ),
        (
            "scratch_press_pickup_drop_pet",
            Sit,
            Some(Beat::Scratch),
            35,
            &[
                (0, Some(Event::Pressed), None),
                (67, Some(Event::PickedUp), None),
                (200, Some(Event::Dropped { x: 720. }), None),
                (867, Some(Event::Petted), None),
            ],
        ),
        // Early-aborted Crouch/SitFront from gaze or flake must never snap to fold=1 or lowSwat.
        (
            "look_crouch_abort_bat",
            Sit,
            Some(Beat::HeadGlance),
            45,
            &[
                (0, Some(ball(840.)), None),
                (33, Some(Event::Pressed), None),
                (500, Some(ball(745.)), None),
            ],
        ),
        (
            "look_front_abort",
            Sit,
            Some(Beat::HeadGlance),
            45,
            &[
                (0, Some(Event::HesperStart), None),
                (33, Some(Event::HesperEnd), None),
            ],
        ),
        (
            "front_look_pet_pickup",
            SitFront,
            Some(Beat::HeadGlance),
            45,
            &[
                (0, Some(Event::Petted), None),
                (33, Some(Event::PickedUp), None),
                (167, Some(Event::Dropped { x: 720. }), None),
            ],
        ),
        (
            "flake_crouch_abort",
            Sit,
            Some(Beat::CatchFlake),
            65,
            &[
                (0, Some(ball(840.)), None),
                (33, Some(Event::Pressed), None),
            ],
        ),
        (
            "flake_reduced_in_place",
            Sit,
            Some(Beat::CatchFlake),
            65,
            &[(0, None, Some(true))],
        ),
        // Quick release after landing into an immediate second pet/pickup stays on standing support.
        (
            "wash_quick_drop_again",
            Sit,
            Some(Beat::Wash),
            72,
            &[
                (0, Some(Event::SupportLowered), None),
                (767, Some(Event::SupportLowered), None),
            ],
        ),
        (
            "pet_exit_into_loaf_abort",
            Sit,
            Some(Beat::Wash),
            45,
            &[
                (0, Some(Event::HesperStart), None),
                (100, Some(Event::Petted), None),
                (200, Some(Event::Petted), None),
            ],
        ),
    ];

    let calm: &[Step] = &[(0, None, Some(true))];
    let clicks = [133, 433, 667, 833].map(|ms| {
        [
            (0, Some(Event::Pressed), None),
            (ms, Some(Event::Petted), None),
            (ms + 400, Some(Event::Petted), None),
        ]
    });
    let tap: &[Step] = &[(0, Some(Event::Petted), None)];
    let grab: &[Step] = &[(0, Some(Event::PickedUp), None)];
    let pickup: &[Step] = &[
        (0, Some(Event::Pressed), None),
        (100, Some(Event::PickedUp), None),
    ];
    let hugs = [4, 12, 25, 32, 40, 50, 60, 67, 75, 90].map(|pct| {
        let [quick, slow, late, last] = clicks.each_ref().map(|c| ("hug_click", c.as_slice()));
        [
            ("hug_reduced_in_place", calm),
            ("hug_tap", tap),
            ("hug_grab", grab),
            ("hug_pickup", pickup),
            quick,
            slow,
            late,
            last,
        ]
        .map(|(name, script)| -> Case<'_> { (name, Hug, None, pct, script) })
    });
    let cases: Vec<Case<'_>> = [cases, hugs.as_flattened()].concat();

    for &hz in &[15u64, 30, 60] {
        let (paw_lim, ctr_lim, px_lim) = jump_limits(hz);
        for &(name, st, bt, pct, script) in &cases {
            let mut input = IDLE;
            set.motion = Motion::default();
            let (mut cat, at) = source(&mut set.motion, input, st, bt, false, pct);
            let first = cat.update(at, input, &[]);
            let (mut prev_pose, angle) = advance(&mut set.motion, &first);
            let (mut prev_feet, mut prev_ctr, mut prev_lifts) =
                world(&set, &first, prev_pose, angle);
            let mut prev_state = first.state;
            let mut prev_facing = first.facing;
            let mut next_step = 0usize;

            for tick in 0..=2 * hz {
                let elapsed = tick * 1000 / hz;
                let mut evs = Vec::new();
                while next_step < script.len() && elapsed >= script[next_step].0 {
                    if let Some(red) = script[next_step].2 {
                        input.reduced = red;
                    }
                    if let Some(ev) = script[next_step].1 {
                        evs.push(ev);
                    }
                    next_step += 1;
                }
                let drop = evs
                    .iter()
                    .any(|e| matches!(e, Event::Dropped { .. } | Event::SupportLowered))
                    .then_some([80.; 2]);
                let f = cat.update_with_drop(at + elapsed, input, &evs, drop);
                let (pose, angle) = advance(&mut set.motion, &f);
                let (feet, ctr, lifts) = world(&set, &f, pose, angle);

                let paw_step = if prev_facing == f.facing {
                    feet.into_iter()
                        .zip(prev_feet)
                        .map(|([x, y], [a, b])| (x - a).hypot(y - b))
                        .fold(0_f32, f32::max)
                } else {
                    0.
                };
                let ctr_step = ctr
                    .into_iter()
                    .zip(prev_ctr)
                    .map(|([x, y], [a, b])| (x - a).hypot(y - b))
                    .fold(0_f32, f32::max);
                let grounded = !matches!(prev_state, Carried | Dangle | Pounce)
                    && !matches!(f.state, Carried | Dangle | Pounce);
                let lift_step = if grounded {
                    lifts
                        .into_iter()
                        .zip(prev_lifts)
                        .map(|(a, b)| (a - b).abs())
                        .fold(0_f32, f32::max)
                } else {
                    0.
                };

                if tick == 0 {
                    assert!(
                        paw_step < 1.5 && ctr_step < 1.2 && lift_step < 0.75,
                        "{name} {hz}Hz dt0 jump {prev_pose:?}->{pose:?}: paw={paw_step:.2} ctr={ctr_step:.2} lift={lift_step:.2}"
                    );
                } else {
                    assert!(
                        paw_step <= paw_lim && ctr_step <= ctr_lim,
                        "{name} {hz}Hz t={elapsed}ms jump {prev_pose:?}->{pose:?}: paw={paw_step:.2} ctr={ctr_step:.2}"
                    );
                    if prev_pose.0 != pose.0 && prev_facing == f.facing {
                        let px = pixel_delta(&mut set, prev_pose, pose);
                        assert!(
                            px <= px_lim,
                            "{name} {hz}Hz t={elapsed}ms pixel snap {prev_pose:?}->{pose:?}: {px}"
                        );
                    }
                }
                if name == "wash_hold_pet" && elapsed == 1000 {
                    assert_eq!(f.state, Petted);
                    assert_eq!(pose, sample(&f), "normal pet exit at {hz} Hz");
                }
                if prev_pose.0 == "pet" && f.state == Petted {
                    assert!(
                        life_duration(pose.0).is_none(),
                        "{name} {hz}Hz t={elapsed}ms replayed {pose:?} during Petted"
                    );
                }
                if prev_pose.0 == "land" && f.state == Land {
                    assert!(
                        life_duration(pose.0).is_none(),
                        "{name} {hz}Hz t={elapsed}ms replayed {pose:?} during Land"
                    );
                }
                prev_pose = pose;
                prev_feet = feet;
                prev_ctr = ctr;
                prev_lifts = lifts;
                prev_state = f.state;
                prev_facing = f.facing;
            }
        }
    }
}

fn window_fall(x: f32, height: f64, reduced: bool) -> Landing {
    Landing {
        from: [x, 128.],
        from_slot: SLOTS as u32,
        from_dock: [0.; 2],
        progress: 0.,
        curve_start: 0.,
        local_start: 0.,
        reduced,
        fall_ms: CatTiming::fall_ms(height) as f32,
        support_lost: true,
        leaping: false,
    }
}

#[test]
fn closing_a_window_keeps_short_drops_and_reaches_from_the_visible_pose() {
    let dir = testing::require_cat_frames!();
    let mut drawing = Drawing {
        frames: Some(testing::load_coat(&dir, effects_core::CatCoat::Ginger)),
        ..Default::default()
    };
    for (state, beat, percent, row) in [
        (Start, None, 60, "reachStep"),
        (Stop, None, 40, "reachStep"),
        (Walk, None, 12, "reachWalk"),
        (Walk, None, 40, "reachWalk"),
        (Walk, None, 89, "reachWalk"),
        (Stand, None, 60, "reachBody"),
        (Sit, None, 60, "reachBody"),
        (Loaf, None, 60, "reachRest"),
        (Sleep, None, 40, "reachRest"),
        (Turn, None, 60, "reachTurn"),
        (Turn, None, 40, "reachPivot"),
        (SitFront, None, 60, "reachPivot"),
        (Sit, Some(Beat::Wash), 60, "reachLife"),
        (Sit, Some(Beat::Scratch), 40, "reachLife"),
        (Sit, Some(Beat::Preen), 40, "reachLife"),
        (Sit, Some(Beat::Watch), 40, "reachLife"),
    ] {
        for (height, facing) in [
            (45.5, Facing::Right),
            (144., Facing::Right),
            (144., Facing::Left),
        ] {
            let set = drawing.frames.as_mut().unwrap();
            set.motion = Motion::default();
            let (mut cat, now) = source(&mut set.motion, IDLE, state, beat, false, percent);
            let mut before = cat.update(now, IDLE, &[]);
            before.facing = facing;
            assert_eq!(before.state, state);
            let x = before.x;
            drawing.update(&before, 128.);
            let set = drawing.frames.as_ref().unwrap();
            let initial = set.current;
            let mut legacy = Motion {
                last: set.motion.last,
                last_ms: set.motion.last_ms,
                gentle_drop: true,
                ..Default::default()
            };
            cat.leave_edge(x, IDLE.surface, [height; 2]);
            let mut land = window_fall(x as f32, height, false);
            let mut reached = false;
            for ms in [0, 34, 67, 100, 167, 200, 225, 264, 333, 400, 450] {
                let mut frame = cat.update(now + ms, IDLE, &[]);
                frame.facing = facing;
                land.advance(&frame, 160.);
                drawing.update_with(&frame, land.from, Some(land), 0., 0.);
                let set = drawing.frames.as_ref().unwrap();
                let pose = set.motion.last.unwrap().2;
                if height < 46. {
                    assert_eq!(
                        pose,
                        legacy.advance(&frame, 0.).0,
                        "{state:?} {beat:?} {ms}"
                    );
                    assert!(!set.reaching());
                } else if ms == 0 {
                    assert_eq!(set.current, initial, "{state:?} {beat:?}");
                } else if ms < 400 {
                    assert!(
                        matches!(pose.0, "brace") || pose.0 == row,
                        "{state:?} {beat:?} {ms} {pose:?}"
                    );
                    assert_eq!(set.poses[set.index(pose)].weights, [0.; 4]);
                    reached |= pose.0 == "brace" && pose.1 > 0.9;
                } else if ms == 400 {
                    assert!(reached, "{state:?} {beat:?}");
                    assert_eq!(pose, ("absorb", 0.));
                } else {
                    assert_eq!(set.index(pose), set.index(("absorb", 0.1)));
                }
            }
        }
    }
}

#[test]
fn closing_a_window_during_attention_flinch_or_play_keeps_the_visible_pose() {
    let dir = testing::require_cat_frames!();
    let mut drawing = Drawing {
        frames: Some(testing::load_coat(&dir, effects_core::CatCoat::Ginger)),
        ..Default::default()
    };
    let glance = TIMING.beats[Beat::HeadGlance as usize].duration[0] / 2;
    for (track, attention, event, at) in [
        ("lookLeft", Some(-1.), None, glance),
        ("lookRight", Some(1.), None, glance),
        ("slowBlink", Some(0.), None, 525),
        ("flinch", None, Some(Event::PlowNear), 225),
        ("quietFlinch", None, Some(Event::PlowNear), 225),
        ("swat", None, Some(ball(745.)), 414),
    ] {
        let input = Input {
            reduced: track == "quietFlinch",
            ..IDLE
        };
        let contact = TIMING.clip(Land).markers[0].0[input.reduced as usize] as f32;
        for hz in [15, 30, 60] {
            let (paw_lim, ctr_lim, px_lim) = jump_limits(hz);
            for (height, delay) in [(45.5, 0), (45.6, 1), (144., 0), (144., 1)] {
                let mut cat = CatSchedule::new(17, 720., CatTiming::desktop());
                cat.update_with_attention(0, input, event.as_slice(), None, attention);
                let before = cat.update(at, input, &[]);
                drawing.frames.as_mut().unwrap().motion = Motion::default();
                drawing.update(&before, 128.);
                let short = CatTiming::fall_ms(height) <= 225;
                let reach = !short && track != "swat";
                let mut legacy = Motion {
                    gentle_drop: short,
                    ..Default::default()
                };
                let mut previous = legacy.advance(&before, 0.).0;
                assert_eq!(previous.0, track, "{before:?}");
                let x = drawing.uniforms.anchor[0];
                cat.leave_edge(f64::from(x), input.surface, [height; 2]);
                let mut land = window_fall(x, height, input.reduced);
                let mut opened = false;
                for tick in 0..=hz.div_ceil(2) {
                    let ms = (tick + delay) * 1000 / hz;
                    let frame = cat.update(at + ms, input, &[]);
                    if tick == 0 {
                        land.local_start = frame.local_ms as f32;
                    }
                    land.advance(&frame, contact);
                    drawing.update_with(&frame, land.from, Some(land), 0., 0.);
                    let set = drawing.frames.as_mut().unwrap();
                    let pose = set.motion.last.unwrap().2;
                    if !reach {
                        assert!(!set.reaching());
                        assert_eq!(pose, legacy.advance(&frame, 0.).0);
                        continue;
                    }
                    assert!(set.reaching());
                    assert_eq!(drawing.uniforms.anchor[0], x);
                    if tick == 0 {
                        assert_eq!(pose, previous);
                        assert_eq!(set.current, Some(set.index(previous)));
                    }
                    let (paw, center) = pose_step(set, previous, pose);
                    let px = if previous.0 != pose.0 {
                        pixel_delta(set, previous, pose)
                    } else {
                        0
                    };
                    assert!(
                        paw <= paw_lim && center <= ctr_lim && px <= px_lim,
                        "{track} {hz}Hz {ms}ms {previous:?} -> {pose:?}: paw={paw:.3} center={center:.3} pixels={px}"
                    );
                    opened |= pose.0 == "reachBody";
                    previous = pose;
                }
                if reach {
                    assert!(opened);
                    assert_eq!(
                        previous.0,
                        if input.reduced { "softLand" } else { "absorb" }
                    );
                }
            }
        }
    }
}

#[test]
fn a_fast_drop_lowers_the_gaze_before_takeoff_and_joins_cleanly_at_both_ends() {
    let dir = testing::require_cat_frames!();
    let mut set = testing::load_coat(&dir, effects_core::CatCoat::Ginger);
    for hz in [15, 30, 60, 144] {
        let mut cat = CatSchedule::new(17, 720., CatTiming::desktop());
        let mut motion = Motion::default();
        let mut prev = ("rest", 0.);
        let (paw_limit, center_limit, pixels) = jump_limits(hz);
        for tick in 0..=6 * hz {
            let now = tick * 1000 / hz;
            let event = if tick <= 2 * hz {
                Some(Event::Lifted {
                    x: 773.,
                    height: 230.,
                })
            } else if tick == 2 * hz + 1 {
                Some(Event::Shattered {
                    x: 773.,
                    dock: true,
                    radius: 100.,
                    ago: 0,
                })
            } else {
                None
            };
            let f = cat.update(now, IDLE, event.as_slice());
            let pose = advance(&mut motion, &f).0;
            if pose.0 != prev.0 {
                let (paw, center) = pose_step(&set, prev, pose);
                let px = pixel_delta(&mut set, prev, pose);
                assert!(
                    paw <= paw_limit && center <= center_limit && px <= pixels,
                    "{hz}Hz {prev:?} -> {pose:?}: paw={paw} center={center} pixels={px}"
                );
            }
            prev = pose;
            if now >= 5000 {
                assert_eq!(f.state, Stand);
                break;
            }
        }
    }
}
