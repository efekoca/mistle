use super::*;

const IDLE: Input = Input {
    surface: Surface {
        floor: [0., 1000.],
        dock: None,
        turn_margin: 48.,
    },
    reduced: false,
    idle: Some(IdleSample {
        idle_ms: 25000,
        stale: false,
    }),
};
const WORK: Input = Input { idle: None, ..IDLE };
const REDUCED: Input = Input {
    reduced: true,
    ..IDLE
};

fn cat() -> CatSchedule {
    CatSchedule::new(17, 500., CatTiming::default())
}

fn snow_sit(duration: Ms) -> CatSchedule {
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [duration; 2];
    // Isolate weather from the independent, randomized blinks and glances.
    for beat in &mut timing.beats {
        beat.states = &[];
        beat.working_states = &[];
    }
    let mut cat = CatSchedule::new(17, 500., timing);
    cat.update(0, IDLE, &[]);
    cat
}

#[test]
fn a_new_size_moves_her_only_away_from_the_ends_of_her_ground() {
    const WIDTH: f64 = 1000.;
    let at = |size: f64| {
        let mut input = IDLE;
        input.surface.floor = [0., WIDTH / size];
        input
    };
    let mut walks = 0;
    for (from, to) in [(0.8, 2.), (2., 0.8)] {
        for x in [0., 250., 500., 750., WIDTH] {
            for changed in (walk_at() - 4000..walk_at() + 16_000).step_by(450) {
                let mut cat = CatSchedule::new(17, x / from, stroll_timing());
                cat.size = from;
                for now in (0..changed).step_by(50) {
                    cat.update(now, at(from), &[]);
                }
                let before = cat.update(changed, at(from), &[]).x * from;
                if !cat.resizable(to) {
                    continue;
                }
                cat.resize(to);
                let f = cat.update(changed, at(to), &[]);
                let (after, walking) = (f.x * to, matches!(f.state, Start | Walk | Stop));
                walks += u32::from(walking);
                let steps = f64::from(walking) * 2. * cat.timing.cycle_distance * to;
                let ends = [0., WIDTH].map(|end| (before - end).abs());
                if ends[0].min(ends[1]) > REACH * to + steps {
                    assert!((after - before).abs() < 1e-9, "{before} to {after}");
                }
                for now in (changed..changed + 9000).step_by(50) {
                    let x = cat.update(now, at(to), &[]).x * to;
                    let inside = REACH * to - 1e-9..=WIDTH - REACH * to + 1e-9;
                    assert!(inside.contains(&x), "{from} to {to} at {changed}: {x}");
                }
            }
        }
    }
    assert!(walks > 20, "{walks}");
}

#[test]
fn beside_a_wide_dock_a_large_cat_stays_on_the_screen_and_off_the_dock() {
    const WIDTH: f64 = 1000.;
    for strip in [90., 100., 150., 190.] {
        for left in [true, false] {
            let at = |size: f64| {
                let mut input = IDLE;
                input.surface.floor = [0., WIDTH / size];
                input.surface.dock = Some([strip / size, (WIDTH - strip) / size]);
                input
            };
            let x = if left { 30. } else { WIDTH - 30. };
            let mut cat = CatSchedule::new(17, x / 0.8, stroll_timing());
            cat.size = 0.8;
            cat.update(0, at(0.8), &[]);
            assert!(cat.resizable(2.));
            cat.resize(2.);
            for now in (50..40_000).step_by(50) {
                let x = cat.update(now, at(2.), &[]).x * 2.;
                assert!(!cat.dock);
                let end = (REACH * 2.).min(strip - 2.) - 1e-9;
                let side = if left { x } else { WIDTH - x };
                assert!((end..strip).contains(&side), "{strip}: {x}");
            }
        }
    }
}

#[test]
fn on_her_way_in_she_grows_once_she_is_clear_of_the_edge() {
    let mut input = IDLE;
    input.surface.floor = [0., 1250.];
    let mut cat = CatSchedule::new(17, 0., stroll_timing());
    cat.size = 0.8;
    cat.arrive(input.surface).unwrap();
    for now in (0..60_000).step_by(50) {
        let x = cat.update(now, input, &[]).x * 0.8;
        if cat.resizable(2.) {
            assert!(x >= REACH * 2., "{x}");
            return;
        }
    }
    panic!("she never grew");
}

#[test]
fn catch_flake_requires_live_snow_a_free_paw_and_a_full_sitting_window() {
    let snow = &[Event::FallingSnow];
    let mut cat = snow_sit(45_000);
    assert_eq!(cat.update(3249, IDLE, snow).beat, None);
    assert_eq!(cat.update(3250, IDLE, &[]).beat, None);
    assert_eq!(cat.update(3250, WORK, snow).beat, None);
    assert_eq!(cat.update(3250, REDUCED, snow).beat, None);
    let f = cat.update(3250, IDLE, snow);
    assert_eq!(f.beat, Some((Beat::CatchFlake, 0.)));
    assert_eq!(f.next_change_ms, Some(11_800));
    assert_eq!(
        cat.update(7400, WORK, &[]).beat,
        Some((Beat::CatchFlake, 4150.))
    );
    assert_eq!(
        cat.update(11_799, IDLE, snow).beat,
        Some((Beat::CatchFlake, 8549.))
    );
    assert_eq!(cat.update(11_800, IDLE, snow).beat, None);
    assert_eq!(cat.update(39_000, IDLE, snow).beat, None);
    assert_eq!(cat.update(45_000, IDLE, snow).state, Loaf);
    let mut short = snow_sit(11_799);
    assert_eq!(short.update(3250, IDLE, snow).beat, None);
}

#[test]
fn catch_flake_yields_to_touch_but_finishes_before_shaking_or_watching() {
    for (event, state) in [
        (Event::PickedUp, Carried),
        (Event::Petted, Petted),
        (Event::BallNear(ball(525.)), Bat),
        (Event::SnowAccumulated, Shake),
        (Event::HesperStart, SitFront),
    ] {
        let mut cat = snow_sit(45_000);
        cat.update(3250, IDLE, &[Event::FallingSnow]);
        let f = cat.update(8000, IDLE, &[event]);
        if matches!(state, Shake | SitFront) {
            assert_eq!(f.beat, Some((Beat::CatchFlake, 4750.)));
            assert_eq!(cat.update(11_800, IDLE, &[]).state, state);
        } else {
            assert_eq!(f.state, state);
            assert_eq!(f.beat, None);
        }
    }
    let mut cat = snow_sit(45_000);
    cat.update(3250, IDLE, &[Event::FallingSnow]);
    cat.update(7000, IDLE, &[Event::Pause]);
    assert_eq!(
        cat.update(12_000, IDLE, &[Event::Resume]).beat,
        Some((Beat::CatchFlake, 3750.))
    );
    assert_eq!(cat.update(12_001, REDUCED, &[]).beat, None);
    assert_eq!(cat.update(12_002, IDLE, &[Event::FallingSnow]).beat, None);
}

fn ball(x: f64) -> Ball {
    Ball {
        id: 7,
        x,
        radius: 8.,
        speed: 80.,
        user_thrown: true,
    }
}

#[test]
fn transitions_match_every_from_list_and_reach_all_states() {
    let timing = CatTiming::default();
    #[rustfmt::skip]
    let edges: &[(State, &[State])] = &[
        (Sit, &[SitFront, Loaf, Yawn, SitToStand, Turn, Crouch, Bat, Shake, Petted, Shove, Shy, HopOut]),
        (SitFront, &[Sit, Petted]), (Loaf, &[Sit, LieDown, Petted]),
        (LieDown, &[Sleep]), (Sleep, &[WakeUp]), (WakeUp, &[Sit]),
        (Yawn, &[SitToStand, Sit, HopOut]), (SitToStand, &[Stand]),
        (Stand, &[Stretch, Start, StandToSit, Turn, Crouch, Peer, Rub]), (Stretch, &[Stand]),
        (Start, &[Walk, Stand]), (Walk, &[Stop, Stand]), (Stop, &[Stand]), (StandToSit, &[Sit]),
        (Turn, &[Sit, Stand, Crouch]), (Crouch, &[Sit, Bat, Pounce]), (Bat, &[Sit]),
        (Pounce, &[Hug, Sit]), (Hug, &[Sit]), (Shake, &[Sit]), (Petted, &[Loaf, Sit]),
        (Carried, &[Dangle]), (Dangle, &[Land]), (Land, &[Stand]), (Startled, &[Shake, Sit]),
        (Alarm, &[Spin, Dash, Leap]), (Spin, &[Dash, Leap]), (Dash, &[Leap]), (Leap, &[Climb]),
        (Climb, &[Alight]), (Alight, &[Stand]), (Shove, &[Sit]), (Shy, &[Stand]),
        (Peer, &[Hop, Vault, Stand]), (Vault, &[Stand]), (Hop, &[Settle, Stand]), (Settle, &[Sit]), (HopOut, &[Stand]), (Rub, &[Stand]),
    ];
    assert_eq!(GROUNDED.len(), 26);
    let mut seen = vec![Sit];
    let mut i = 0;
    while i < seen.len() {
        for clip in timing.clips {
            if clip.from.contains(&seen[i]) && !seen.contains(&clip.state) {
                seen.push(clip.state);
            }
        }
        i += 1;
    }
    assert_eq!(seen.len(), timing.clips.len());
    for (i, clip) in timing.clips.iter().enumerate() {
        assert_eq!(clip.state as usize, i);
        let mut expected = Vec::new();
        for &(from, to) in edges {
            let grounded = GROUNDED.contains(&from);
            if to.contains(&clip.state)
                || grounded && matches!(clip.state, Startled | Carried | Land | Alarm)
            {
                expected.push(from);
            }
        }
        assert_eq!(clip.from.len(), expected.len(), "{:?}", clip.state);
        for from in expected {
            assert!(clip.from.contains(&from), "{from:?} -> {:?}", clip.state);
        }
    }
}

#[test]
fn work_gate_fails_closed_and_opens_at_exactly_25_seconds() {
    for (sample, working) in [
        (None, true),
        (Some((24999, false)), true),
        (Some((25000, false)), false),
        (Some((100000, true)), true),
    ] {
        let input = Input {
            idle: sample.map(|(idle_ms, stale)| IdleSample { idle_ms, stale }),
            ..IDLE
        };
        let mut c = cat();
        assert_eq!(input.working(&c.timing), working);
        let f = c.update(0, input, &[Event::SnowAccumulated]);
        assert_eq!(f.state, if working { Sit } else { Shake });
    }
}

#[test]
fn work_only_allows_quiet_beats_and_the_path_to_sleep() {
    let mut c = cat();
    let mut at = 0;
    let mut states = vec![];
    while at < 1_000_000 {
        let f = c.update(at, WORK, &[]);
        if states.last() != Some(&f.state) {
            states.push(f.state);
        }
        if let Some((beat, _)) = f.beat {
            assert!(match beat {
                Beat::Blink | Beat::EarTwitch | Beat::SlowBlink => matches!(f.state, Sit | Loaf),
                Beat::SitSigh => f.state == Loaf,
                Beat::SleepSigh | Beat::DreamTwitch => f.state == Sleep,
                _ => false,
            });
        }
        at = f.next_change_ms.unwrap();
    }
    assert_eq!(states, [Sit, Loaf, LieDown, Sleep]);
    assert_eq!(c.update(at, IDLE, &[]).state, WakeUp);
}

#[test]
fn overlapping_beats_defer_from_end_and_resample_only_after_playing() {
    let mut c = cat();
    for (beat, _) in SEATED_BEATS {
        c.timing.beats[beat as usize].states = &[];
    }
    c.timing.beats[Beat::Blink as usize].interval = [5000; 2];
    c.timing.beats[Beat::EarTwitch as usize].interval = [5030; 2];
    assert_eq!(c.update(0, IDLE, &[]).next_change_ms, Some(5000));
    assert_eq!(c.update(5000, IDLE, &[]).beat, Some((Beat::Blink, 0.)));
    assert_eq!(c.update(5150, IDLE, &[]).next_change_ms, Some(5600));
    assert_eq!(c.update(5599, IDLE, &[]).beat, None);
    assert_eq!(c.update(5600, IDLE, &[]).beat, Some((Beat::EarTwitch, 0.)));
    assert_eq!(c.update(5900, IDLE, &[]).next_change_ms, Some(10150));
}

fn stroll_timing() -> CatTiming {
    let mut t = CatTiming {
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::default()
    };
    for range in [
        &mut t.sit_to_loaf,
        &mut t.loaf_to_lie_down,
        &mut t.sleep_to_wake,
        &mut t.walk_stroll,
        &mut t.stand_hold,
        &mut t.after_stop,
    ] {
        range[1] = range[0];
    }
    t
}

fn wake_at(mode: usize) -> Ms {
    let t = stroll_timing();
    t.sit_to_loaf[0]
        + t.clip(Loaf).duration[mode]
        + t.loaf_to_lie_down[0]
        + t.clip(LieDown).duration[mode]
        + t.sleep_to_wake[0]
}

fn walk_at() -> Ms {
    let t = stroll_timing();
    wake_at(0)
        + [WakeUp, Yawn, SitToStand, Stretch, Start]
            .map(|s| t.clip(s).duration[0])
            .iter()
            .sum::<Ms>()
        + 2 * t.stand_hold[0]
}

fn stroll(x: f64, input: Input) -> CatSchedule {
    let t = stroll_timing();
    let mut c = CatSchedule::new(17, x, t);
    c.update(0, input, &[]);
    c
}

#[test]
fn idle_wakes_through_the_reverse_bridge_and_walks_whole_cycles() {
    let mut c = stroll(500., IDLE);
    assert_eq!(c.update(wake_at(0) - 1, IDLE, &[]).state, Sleep);
    check_stroll(&mut c, IDLE);
    assert_eq!(c.travel, 112.);
}

#[test]
fn work_and_lane_yields_stop_on_the_first_phase_zero_even_if_the_trigger_clears() {
    for (input, event) in [
        (WORK, None),
        (IDLE, Some(Event::HesperStart)),
        (IDLE, Some(Event::PlowPassing(true))),
        (WORK, Some(Event::BallNear(ball(600.)))),
    ] {
        let mut c = stroll(500., IDLE);
        let f = c.update(walk_at() + timing::WALK[0] / 8, input, event.as_slice());
        assert_eq!(f.state, Walk);
        assert!((f.travel - (8. + 32. * f.local_ms / 1334.)).abs() < 1e-9);
        assert_eq!(
            c.update(walk_at() + timing::WALK[0] - 1, IDLE, &[]).state,
            Walk
        );
        let f = c.update(walk_at() + timing::WALK[0], IDLE, &[]);
        assert_eq!((f.state, f.local_ms, f.travel), (Stop, 0., 40.));
    }
    let mut c = stroll(500., IDLE);
    assert_eq!(c.update(walk_at() + timing::WALK[0], WORK, &[]).state, Stop);
}

#[test]
fn reduced_motion_preserves_walk_and_beat_phase() {
    let mut c = stroll(500., IDLE);
    let f = c.update(walk_at() + timing::WALK[0] / 2, REDUCED, &[]);
    assert_eq!(
        (f.state, f.local_ms, f.travel),
        (Walk, (timing::WALK[1] / 2) as f64, 24.)
    );
    assert_eq!(
        f.next_change_ms,
        Some(walk_at() + timing::WALK[0] / 2 + timing::WALK[1] / 2)
    );
    let f = c.update(
        walk_at() + timing::WALK[0] / 2 + timing::WALK[1] / 2,
        REDUCED,
        &[],
    );
    assert_eq!((f.local_ms, f.travel), (0., 40.));
    let mut c = cat();
    c.timing.beats[Beat::Blink as usize].interval = [5000; 2];
    c.update(0, IDLE, &[]);
    let f = c.update(5075, REDUCED, &[]);
    assert_eq!(f.beat, Some((Beat::Blink, 90.)));
    assert_eq!(f.next_change_ms, Some(5165));
}

#[test]
fn retiming_never_repeats_or_loses_a_crossed_marker() {
    let mut c = cat();
    c.update(1000, IDLE, &[Event::BallNear(ball(525.))]);
    let f = c.update(1414, IDLE, &[]);
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 1414,
            cue: Cue::BallContact,
            ball: Some(7)
        }]
    );
    let f = c.update(1414, REDUCED, &[]);
    assert_eq!(f.local_ms, 414. * 1476. / 1152.);
    assert!(f.events.is_empty());
    assert!(c.update(2000, REDUCED, &[]).events.is_empty());
    let mut c = cat();
    c.update(0, REDUCED, &[Event::BallNear(ball(525.))]);
    let f = c.update(558, IDLE, &[]);
    assert_eq!(f.events[0].cue, Cue::BallContact);
    assert!(c.update(850, IDLE, &[]).events.is_empty());
}

#[test]
fn returning_at_a_bridge_never_starts_a_new_big_motion() {
    for (time, state) in [
        (wake_at(0), Sleep),
        (wake_at(0) + stroll_timing().clip(WakeUp).duration[0], Sit),
        (
            wake_at(0)
                + stroll_timing().clip(WakeUp).duration[0]
                + stroll_timing().clip(Yawn).duration[0],
            Sit,
        ),
        (walk_at() - timing::START[0], StandToSit),
        (walk_at(), Stop),
    ] {
        let mut c = stroll(500., IDLE);
        assert_eq!(c.update(time, WORK, &[]).state, state);
        assert_eq!(
            c.update(time + 2000, WORK, &[]).travel,
            if state == Stop { 16. } else { 0. }
        );
    }
}

#[test]
fn edge_turn_requires_swept_room_and_must_not_extend_the_stroll_forever() {
    for dock in [false, true] {
        let mut input = IDLE;
        let span = [400., 576.];
        if dock {
            input.surface.dock = Some(span);
        } else {
            input.surface.floor = span;
        }
        input.surface.turn_margin = 49.;
        let mut c = stroll(480., input);
        let f = c.update(walk_at() + timing::WALK[0], input, &[]);
        assert_eq!((f.state, f.x, f.on_dock), (Stop, 520., dock));
        let t = stroll_timing();
        let turn = walk_at() + timing::WALK[0] + timing::STOP[0] + t.after_stop[0];
        let swap = turn + timing::TURN_SWAP[0];
        let f = c.update(turn, input, &[]);
        assert_eq!((f.state, f.facing), (StandToSit, Facing::Right));
        assert_eq!(
            c.update(turn + t.clip(StandToSit).duration[0], input, &[])
                .state,
            Sit
        );

        input.surface.turn_margin = 48.;
        let mut c = stroll(480., input);
        assert_eq!(c.update(turn, input, &[]).state, Turn);
        let f = c.update(swap, input, &[]);
        assert_eq!(f.facing, Facing::Left);
        assert_eq!(f.events.last().unwrap().cue, Cue::SwapFacing);
        let f = c.update(
            swap,
            Input {
                reduced: true,
                ..input
            },
            &[],
        );
        let duration = t.clip(Turn).duration;
        assert_eq!(
            f.local_ms,
            timing::TURN_SWAP[0] as f64 * duration[1] as f64 / duration[0] as f64
        );
        let end = swap
            + (duration[1] - timing::TURN_SWAP[1])
            + t.after_turn[1]
            + timing::START[0]
            + t.walk_stroll[0]
            + timing::WALK[0]
            + timing::STOP[0]
            + t.after_stop[0]
            + t.clip(StandToSit).duration[0];
        let f = c.update(end, input, &[]);
        assert_eq!((f.state, f.facing), (Sit, Facing::Left));
        assert!(f.events.is_empty());
    }
}

#[test]
fn direct_events_preempt_autonomy_and_early_release_lands_once() {
    let mut c = stroll(500., WORK);
    let f = c.update(45000, WORK, &[Event::Petted, Event::BallNear(ball(525.))]);
    assert_eq!(f.state, Petted);
    let f = c.update(
        45010,
        WORK,
        &[
            Event::PickedUp,
            Event::Petted,
            Event::BallContact {
                id: 1,
                speed: 300.,
                rear: false,
            },
        ],
    );
    assert_eq!(f.state, Carried);
    let f = c.update(45020, WORK, &[Event::Dropped { x: 300. }]);
    assert_eq!((f.state, f.x), (Land, 300.));
    let clip = *c.timing.clip(Land);
    let end = 45020 + clip.duration[0];
    let f = c.update(end, WORK, &[]);
    let expected: Vec<_> = clip
        .markers
        .iter()
        .map(|m| OneShot {
            at_ms: 45020 + m.0[0],
            cue: m.1,
            ball: None,
        })
        .collect();
    assert_eq!(f.events, expected);
    assert_eq!(f.state, Stand);
    assert!(c.update(end, WORK, &[]).events.is_empty());
}

#[test]
fn only_long_falls_can_be_caught_before_contact() {
    for input in [IDLE, REDUCED] {
        for (height, ms) in [(45.5, 225), (45.6, 226)] {
            assert_eq!(CatTiming::fall_ms(height), ms);
            let mut c = cat();
            c.update(0, input, &[]);
            c.leave_edge(500., input.surface, [height; 2]);
            let expected = if ms > 225 { Carried } else { Land };
            assert_eq!(c.update(100, input, &[Event::PickedUp]).state, expected);
            let mut hand = cat();
            hand.update_with_drop(
                0,
                input,
                &[Event::PickedUp, Event::Dropped { x: 500. }],
                Some([height; 2]),
            );
            assert_eq!(hand.update(100, input, &[Event::PickedUp]).state, expected);
            assert!(!hand.catching_fall());
        }
    }
}

#[test]
fn loss_of_dock_begins_landing_at_notification_and_narrow_dock_falls_back() {
    let mut input = REDUCED;
    input.surface.dock = Some([452., 548.]);
    let mut c = cat();
    assert!(c.update(0, input, &[]).on_dock);
    input.surface.dock = Some([453., 548.]);
    let f = c.update(50, input, &[]);
    assert_eq!((f.state, f.on_dock), (Land, false));
    assert_eq!(
        c.update(50 + c.timing.clip(Land).duration[1], input, &[])
            .state,
        Stand
    );
    assert!(!cat().update(0, input, &[]).on_dock);
}

#[test]
fn lane_events_watch_once_and_never_wake_a_sleeping_cat() {
    let mut c = cat();
    c.update(0, IDLE, &[Event::HesperStart]);
    let f = c.update(800, IDLE, &[]);
    assert_eq!((f.state, f.stage), (SitFront, Stage::Hold));
    assert_eq!(
        c.update(801, IDLE, &[Event::LanternRaised]).beat,
        Some((Beat::SlowBlink, 0.))
    );
    assert_eq!(c.update(802, IDLE, &[Event::HesperEnd]).stage, Stage::Exit);
    assert_eq!(c.update(1602, IDLE, &[]).state, Sit);
    let mut c = stroll(500., IDLE);
    c.update(
        wake_at(0) - 10000,
        IDLE,
        &[Event::HesperStart, Event::BallNear(ball(525.))],
    );
    assert_eq!(c.update(wake_at(0), IDLE, &[]).state, Sleep);
    assert_eq!(
        c.update(
            wake_at(0),
            IDLE,
            &[Event::HesperEnd, Event::PlowPassing(true)]
        )
        .state,
        Sleep
    );
    assert_eq!(
        c.update(wake_at(0), IDLE, &[Event::PlowPassing(false)])
            .state,
        WakeUp
    );
}

#[test]
fn sleeping_pet_sighs_but_a_fast_impact_startles_once_until_separation() {
    let mut c = stroll(500., WORK);
    let asleep = wake_at(0) - 180000;
    let f = c.update(asleep, WORK, &[Event::Petted]);
    assert_eq!((f.state, f.beat), (Sleep, Some((Beat::SleepSigh, 0.))));
    let hit = Event::BallContact {
        id: 2,
        speed: 240.,
        rear: false,
    };
    assert_eq!(c.update(asleep + 10, WORK, &[hit]).state, Startled);
    let f = c.update(asleep + 1160, WORK, &[hit]);
    assert_eq!((f.state, f.x), (Shake, 495.));
    assert_eq!(c.update(asleep + 1170, WORK, &[hit]).state, Shake);
    assert_eq!(
        c.update(asleep + 1180, WORK, &[Event::BallGone(2), hit])
            .state,
        Startled
    );
}

#[test]
fn a_snowball_from_behind_turns_the_cat_around_before_it_shakes() {
    for (rear, reduced) in [(false, false), (true, false), (true, true)] {
        let mut c = cat();
        let input = if reduced { REDUCED } else { WORK };
        let facing = c.update(0, input, &[]).facing;
        let hit = Event::BallContact {
            id: 2,
            speed: 400.,
            rear,
        };
        assert_eq!(c.update(100, input, &[hit]).state, Startled);
        let mut states = vec![Startled];
        let mut t = 100;
        while states.last() != Some(&Sit) {
            t += 10;
            assert!(t < 10_000);
            let f = c.update(t, input, &[Event::BallGone(2)]);
            if states.last() != Some(&f.state) {
                states.push(f.state);
            }
        }
        let f = c.update(t, input, &[]);
        assert_eq!(f.facing == facing, !rear);
        // It shies away from the ball, whichever end was hit.
        assert_eq!(f.x < 500., !rear && !reduced);
        let expected: &[State] = match (rear, reduced) {
            (false, _) => &[Startled, Shake, Sit],
            (true, false) => &[Startled, Turn, Shake, Sit],
            (true, true) => &[Startled, Turn, Sit],
        };
        assert_eq!(states, expected);
    }

    // Without motion the snow still goes at once, even while someone works.
    let quiet_work = Input {
        reduced: true,
        ..WORK
    };
    let mut c = cat();
    c.update(0, quiet_work, &[]);
    c.update(
        100,
        quiet_work,
        &[Event::BallContact {
            id: 2,
            speed: 400.,
            rear: false,
        }],
    );
    let startle = c.timing.clip(Startled).duration[1];
    let f = c.update(100 + startle, quiet_work, &[Event::BallGone(2)]);
    assert_eq!((f.state, f.stage), (Sit, Stage::ClearSnow));

    // The plow keeps it quiet.
    let mut c = cat();
    c.update(0, WORK, &[]);
    let hit = Event::BallContact {
        id: 2,
        speed: 400.,
        rear: true,
    };
    c.update(100, WORK, &[hit]);
    c.update(200, WORK, &[Event::BallGone(2), Event::PlowPassing(true)]);
    assert_eq!(c.update(2000, WORK, &[]).state, Sit);
}

#[test]
fn struck_cat_loses_its_snow_before_noticing_another_ball() {
    for (input, expected) in [
        (IDLE, &[Startled, Turn, Shake, Sit][..]),
        (REDUCED, &[Startled, Turn, Sit]),
    ] {
        let mut c = cat();
        c.update(0, input, &[]);
        let hit = Event::BallContact {
            id: 2,
            speed: 400.,
            rear: true,
        };
        assert_eq!(c.update(100, input, &[hit]).state, Startled);

        let near = Event::BallNear(ball(440.));
        let mut t = 100;
        let mut states = vec![Startled];
        while c.snow {
            t += 10;
            assert!(t < 10_000, "did not finish recovery: {states:?}");
            let turning = states.last() == Some(&Turn);
            let event = if turning { near } else { Event::BallGone(2) };
            let state = c.update(t, input, &[event]).state;
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        while c.state != Sit || c.stage == Stage::ClearSnow {
            t += 10;
            assert!(t < 10_000, "did not settle: {states:?}");
            let state = c.update(t, input, &[]).state;
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        assert_eq!(states, expected);
        assert_eq!(c.update(t + 10, input, &[near]).state, Crouch);
    }
}

fn play(input: Input, radius: f64) -> CatSchedule {
    let mut c = cat();
    c.timing.pounce_percent = 100;
    assert_eq!(
        c.update(0, input, &[Event::BallNear(ball(660.))]).state,
        Crouch
    );
    c.update(
        400,
        input,
        &[Event::BallNear(Ball {
            radius,
            ..ball(525.)
        })],
    );
    c
}

#[test]
fn only_direct_throws_override_work_and_large_or_reduced_balls_only_get_batted() {
    let mut c = cat();
    let ambient = Ball {
        user_thrown: false,
        ..ball(525.)
    };
    assert_eq!(c.update(0, WORK, &[Event::BallNear(ambient)]).state, Sit);
    for (input, radius, contact) in [(REDUCED, 8., 650 + 594), (WORK, 16., 420 + 414)] {
        let mut c = play(input, radius);
        let f = c.update(contact, input, &[]);
        assert_eq!(f.state, Bat);
        assert_eq!(
            f.events,
            [OneShot {
                at_ms: contact,
                cue: Cue::BallContact,
                ball: Some(7)
            }]
        );
    }
}

/// Rolls ball 7 of `radius` to a stop at `x` and lets the cat play until she sits still again
/// without it. Returns every state with the time spent in it, where she ends up, and whether she
/// pushed the ball from close up.
fn walk_up_to(radius: f64, x: f64, limits: [f64; 2]) -> (Vec<(State, Ms)>, f64, bool) {
    let mut c = cat();
    c.set_limits(limits);
    let near = |speed| {
        Event::BallNear(Ball {
            radius,
            speed,
            ..ball(x)
        })
    };
    let mut states = vec![(c.update(0, WORK, &[near(60.)]).state, 0)];
    let mut close = false;
    for t in (10..20_000).step_by(10) {
        let f = c.update(t, WORK, &[near(0.)]);
        let (state, at) = (f.state, f.x);
        close |= state == Shove && f.close;
        match states.last_mut() {
            Some((last, ms)) if *last == state => *ms += 10,
            _ => states.push((state, 10)),
        }
        if state == Sit && c.target().is_none() {
            return (states, at, close);
        }
    }
    panic!("she never sat down again: {states:?}");
}

const OPEN: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];

#[test]
fn she_gets_up_for_a_big_ball_stops_at_it_and_tries_to_push_it() {
    // Seven points further off than where the ball touches her face as she stands.
    for (radius, stop) in [(13., 42.3), (24., 56.), (34., 65.), (60., 82.6)] {
        for x in [600., 620., 641., 340.] {
            let (states, at, close) = walk_up_to(radius, x, OPEN);
            let away = (x - at).abs();
            assert!((away - stop).abs() < 0.5, "{radius} {x}: {away}");
            assert!(!close);
            let mut order: Vec<State> = states.iter().map(|s| s.0).collect();
            order.retain(|s| !matches!(s, Turn | Walk));
            let expected = [Crouch, SitToStand, Start, Stand, StandToSit, Shove, Sit];
            assert_eq!(order, expected, "{radius} {x}");
            assert_eq!(states[states.len() - 2], (Shove, 5400));
        }
    }
}

#[test]
fn a_smaller_one_gets_a_paw() {
    for radius in [10.5, 12., 12.9] {
        let (states, ..) = walk_up_to(radius, 620., OPEN);
        let order: Vec<State> = states.iter().map(|s| s.0).collect();
        assert!(order.ends_with(&[Stand, StandToSit, Bat, Sit]), "{order:?}");
    }
    for (radius, dx) in [(10.5, 30.), (13., 35.), (16., 37.5)] {
        let (states, at, _) = walk_up_to(radius, 500. + dx, OPEN);
        let order: Vec<State> = states.iter().map(|s| s.0).collect();
        assert_eq!((order, at), (vec![Bat, Sit], 500.));
    }
}

#[test]
fn she_pushes_a_big_ball_beside_her_without_getting_up() {
    for (radius, dx, near) in [
        (17., 40.5, true),
        (24., 49., true),
        (24., 57., false),
        (60., 77., true),
        (60., 83., false),
    ] {
        let (states, at, close) = walk_up_to(radius, 500. + dx, OPEN);
        let order: Vec<State> = states.iter().map(|s| s.0).collect();
        assert_eq!((order, at), (vec![Crouch, Shove, Sit], 500.));
        assert_eq!(close, near, "{radius} {dx}");
    }
}

#[test]
fn a_ball_behind_a_wall_of_balls_stays_out_of_reach() {
    let (states, at, _) = walk_up_to(34., 620., [f64::NEG_INFINITY, 530.]);
    assert_eq!((states.len(), states[0].0, at), (2, Crouch, 500.));
}

/// She has had her paws on ball 7 since `since`, for `ms` of the clip.
fn shoving(ms: Ms) -> (CatSchedule, Ms) {
    let mut c = cat();
    let near = Event::BallNear(Ball {
        radius: 24.,
        speed: 0.,
        ..ball(545.)
    });
    c.ball = Some(Ball {
        radius: 24.,
        speed: 0.,
        ..ball(545.)
    });
    assert_eq!(c.update(1, WORK, &[near]).state, Shove);
    assert_eq!(c.update(1 + ms, WORK, &[near]).local_ms, ms as f64);
    (c, 1 + ms)
}

#[test]
fn once_the_ball_is_gone_the_paws_come_down() {
    let rolls = Event::BallNear(Ball {
        radius: 24.,
        speed: 130.,
        ..ball(550.)
    });
    for event in [rolls, Event::BallGone(7), Event::Pressed] {
        // Not on it yet.
        let (mut c, t) = shoving(500);
        assert_eq!(c.update(t + 10, WORK, &[event]).state, Sit);
        for ms in [900, 1700, 3000] {
            let (mut c, t) = shoving(ms);
            let f = c.update(t, WORK, &[event]);
            assert_eq!(f.state, Shove);
            let left = 5400. - f.local_ms;
            assert!((strain(f.local_ms) - strain(ms as f64)).abs() < 1e-9);
            assert!((1640. ..=1880.).contains(&left), "{ms}: {left}");
            assert!(c.target().is_none());
            let end = t + left.ceil() as Ms;
            assert_eq!(c.update(end - 1, WORK, &[event]).state, Shove);
            assert_eq!(c.update(end, WORK, &[event]).state, Sit);
        }
    }
    // Reduce Motion doesn't cut it short either.
    let (mut c, t) = shoving(1200);
    assert_eq!(c.update(t, REDUCED, &[]).state, Shove);
    assert_eq!(c.update(t + 2000, REDUCED, &[]).state, Sit);
}

#[test]
fn a_ball_taken_away_near_the_edge_stops_her_before_it() {
    // It lies at the edge and would have stopped her 48 points before it, in the middle of a step.
    let near = |speed| {
        Event::BallNear(Ball {
            radius: 17.,
            speed,
            ..ball(983.)
        })
    };
    let mut c = cat();
    c.x = 880.;
    c.update(0, WORK, &[near(60.)]);
    let (mut t, mut x) = (0, 0.);
    while x < 930. {
        t += 10;
        let f = c.update(t, WORK, &[near(0.)]);
        x = f.x;
        assert!(t < 10_000, "{:?}", f.state);
    }
    let f = c.update(t, WORK, &[Event::BallGone(7)]);
    assert_eq!((f.state, f.x), (Stand, x));
    for t in (t..t + 5000).step_by(10) {
        assert!(c.update(t, WORK, &[]).x <= 1000. - REACH);
    }
}

#[test]
fn a_ball_in_the_way_ends_a_stroll_and_a_big_one_the_step() {
    for (radius, state, stop) in [(8., Stop, 1340), (24., Stand, 500)] {
        let mut c = cat();
        c.enter(SitToStand);
        c.enter(Stand);
        c.enter(Start);
        c.enter(Walk);
        c.walk_until = 60_000;
        let mut x = c.update(0, IDLE, &[]).x;
        for t in (20..60_000).step_by(20) {
            if t == 500 {
                c.meet(radius);
            }
            let f = c.update(t, IDLE, &[]);
            assert!((f.x - x).abs() < 0.6, "{x} {}", f.x);
            x = f.x;
            if f.state != Walk {
                assert_eq!((f.state, t), (state, stop));
                break;
            }
        }
        assert!(x > 510., "{x}");
    }
}

#[test]
fn only_a_confirmed_catch_attaches_and_both_release_paths_are_one_shot() {
    for interrupt in [true, false] {
        let mut c = play(WORK, 10.);
        let f = c.update(1610, WORK, &[]);
        assert_eq!(f.events[0].cue, Cue::PounceCatch);
        let f = c.update(1700, WORK, &[Event::Caught(7)]);
        assert_eq!(f.state, Hug);
        assert_eq!(f.events[1].cue, Cue::BallAttach);
        let x = f.x;
        assert_eq!(x, 528.);
        let (at, action) = if interrupt {
            (1800, Some(Event::PickedUp))
        } else {
            (1700 + 6440, None)
        };
        let f = c.update(at, WORK, action.as_slice());
        assert_eq!(
            f.events.last(),
            Some(&OneShot {
                at_ms: at,
                cue: Cue::BallRelease,
                ball: Some(7)
            })
        );
        let f = c.update(11000, WORK, &[]);
        assert_eq!(f.x, x);
        assert!(!f.events.iter().any(|e| e.cue == Cue::BallRelease));
    }
    let mut c = play(WORK, 8.);
    let f = c.update(2060, WORK, &[]);
    assert_eq!((f.state, f.x), (Sit, 528.));
    assert!(!f.events.iter().any(|e| e.cue == Cue::BallAttach));
}

#[test]
fn quiet_snow_clearing_never_emits_a_puff() {
    let mut c = cat();
    let clear = c.timing.snow_clear;
    let f = c.update(0, REDUCED, &[Event::SnowAccumulated]);
    assert_eq!(
        (f.state, f.stage, f.next_change_ms),
        (Sit, Stage::ClearSnow, Some(clear))
    );
    assert!(c.update(clear, REDUCED, &[]).events.is_empty());
    let shake = clear + 1;
    c.update(shake, IDLE, &[Event::SnowAccumulated]);
    let f = c.update(shake + timing::PUFF, IDLE, &[]);
    assert_eq!(f.events[0].cue, Cue::SnowPuff);
    let f = c.update(shake + 1 + timing::PUFF, REDUCED, &[]);
    assert_eq!(f.stage, Stage::ClearSnow);
    assert!(c.update(2000, IDLE, &[]).events.is_empty());
}

#[test]
fn pause_freezes_clip_and_does_not_replay_missed_time() {
    let mut c = cat();
    c.update(100, IDLE, &[Event::BallNear(ball(525.))]);
    let f = c.update(300, IDLE, &[Event::Pause]);
    assert_eq!(f.next_change_ms, None);
    assert_eq!(c.update(100000, IDLE, &[]).local_ms, 200.);
    let f = c.update(110000, IDLE, &[Event::Resume]);
    assert_eq!((f.local_ms, f.next_change_ms), (200., Some(110214)));
    assert!(f.events.is_empty());
    assert_eq!(c.update(110250, IDLE, &[]).events[0].at_ms, 110214);
}

#[test]
fn same_seed_and_clock_are_independent_of_poll_frequency() {
    for input in [IDLE, WORK, REDUCED] {
        let mut a = cat();
        let mut b = cat();
        for end in (0u64..2_000_000).step_by(10_000) {
            let mut events = vec![];
            for t in (end.saturating_sub(10_000)..end).step_by(137) {
                events.extend_from_slice(b.update(t, input, &[]).events);
            }
            let left = a.update(end, input, &[]);
            let right = b.update(end, input, &[]);
            events.extend_from_slice(right.events);
            assert_eq!(left.events, events);
            assert_eq!(
                left,
                Frame {
                    events: &events,
                    ..right
                }
            );
        }
    }
}

#[test]
fn reduced_motion_lets_go_of_an_active_hug_without_a_swat() {
    let mut c = play(IDLE, 8.);
    c.update(1610, IDLE, &[]);
    c.update(1700, IDLE, &[Event::Caught(7)]);
    c.update(2540, IDLE, &[]);
    let f = c.update(3520, REDUCED, &[]);
    assert_eq!((f.state, f.stage, f.local_ms), (Sit, Stage::Hold, 0.));
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 3520,
            cue: Cue::BallRelease,
            ball: Some(7)
        }]
    );
    let f = c.update(4200, REDUCED, &[]);
    assert_eq!(f.state, Sit);
    assert!(f.events.is_empty());
}

#[test]
fn a_stroke_waits_for_the_cat_to_sit_up_from_an_interrupted_hug() {
    let stroke = |pressed, petted| {
        let mut c = play(IDLE, 8.);
        c.update(1610, IDLE, &[]);
        c.update(1700, IDLE, &[Event::Caught(7)]);
        c.update(2540, IDLE, &[]);
        c.update(pressed, IDLE, &[Event::Pressed]);
        c.update(petted, IDLE, &[Event::Petted]);
        let clip = c.timing.clip(Petted).duration[0];
        c.clock.duration - clip
    };
    let gather = CatTiming::default().gather[0];
    // A quick tap can press and stroke within one frame.
    let mut c = play(IDLE, 8.);
    c.update(1610, IDLE, &[]);
    c.update(1700, IDLE, &[Event::Caught(7)]);
    c.update(3520, IDLE, &[Event::Petted]);
    assert_eq!(c.gather_ms(), gather);
    assert_eq!(stroke(3520, 3520), gather);
    assert_eq!(stroke(3520, 3970), gather);
    assert_eq!(stroke(3520, 4195), gather / 2);
    assert_eq!(stroke(3520, 4420), 0);
    // The clip has already brought it back up.
    assert_eq!(stroke(11_500, 11_600), 0);
}

#[test]
fn reduced_rest_cycle_uses_the_longer_bridges_and_omits_dream_twitches() {
    let mut c = stroll(500., REDUCED);
    let wake = wake_at(1);
    let mut t = 0;
    while t < wake {
        let f = c.update(t, REDUCED, &[]);
        assert!(!matches!(f.beat, Some((Beat::DreamTwitch, _))));
        t = f.next_change_ms.unwrap();
    }
    check_stroll(&mut c, REDUCED);
}

fn check_stroll(c: &mut CatSchedule, input: Input) {
    let mode = input.reduced as usize;
    let timing = stroll_timing();
    let mut at = wake_at(mode);
    let cycle = timing.clip(Walk).duration[mode];
    let mut previous = Sleep;
    for state in [
        WakeUp, Yawn, SitToStand, Stand, Stretch, Stand, Start, Walk, Stop, Stand, StandToSit, Sit,
    ] {
        let f = c.update(at, input, &[]);
        assert_eq!((f.state, f.local_ms), (state, 0.), "{at}");
        if state == Yawn {
            assert_eq!(
                f.events[0].at_ms,
                wake_at(mode) + timing.clip(WakeUp).markers[0].0[mode]
            );
        }
        at += match state {
            Walk => timing.walk_stroll[0].div_ceil(cycle) * cycle,
            Stand if previous == Stop => timing.after_stop[0],
            Stand => timing.stand_hold[0],
            _ => timing.clip(state).duration[mode],
        };
        previous = state;
    }
}

#[test]
fn a_pause_cancels_a_drag_and_does_not_lose_lane_changes() {
    let mut c = cat();
    c.update(0, IDLE, &[Event::PickedUp]);
    let lift = c.timing.clip(Carried).duration[0];
    assert_eq!(c.update(lift, IDLE, &[]).state, Dangle);
    c.update(lift + 1, IDLE, &[Event::Pause, Event::HesperStart]);
    c.update(2000, IDLE, &[Event::HesperEnd]);
    let f = c.update(3000, IDLE, &[Event::Resume]);
    assert_eq!((f.state, f.local_ms), (Land, 0.));
    assert_eq!(
        c.update(3000 + c.timing.clip(Land).duration[0], IDLE, &[])
            .state,
        Stand
    );
}

#[test]
fn a_ball_behind_the_cat_requires_room_to_turn_and_a_valid_target() {
    let mut c = CatSchedule::new(1, 980., CatTiming::default());
    let mut input = WORK;
    input.surface.turn_margin = 50.;
    let f = c.update(0, input, &[Event::BallNear(ball(880.))]);
    assert_eq!((f.state, f.x), (Sit, 952.));
    assert_eq!(
        c.update(1, WORK, &[Event::BallNear(ball(900.))]).state,
        Turn
    );
    let turn = 1 + c.timing.clip(Turn).for_posture(true).duration[0];
    assert_eq!(c.update(turn, WORK, &[]).state, Crouch);
    assert_eq!(
        c.update(turn + 1, WORK, &[Event::BallGone(7)]).stage,
        Stage::Exit
    );
    assert_eq!(
        c.update(turn + 1 + c.timing.clip(Crouch).exit[0], WORK, &[])
            .state,
        Sit
    );
}

#[test]
fn a_new_ball_must_move_but_a_tracked_ball_can_stop_in_reach() {
    // One starting radius per second excludes settling jitter while admitting a slow roll.
    let mut c = cat();
    c.timing.pounce_percent = 100;
    let near = |x, speed| Event::BallNear(Ball { speed, ..ball(x) });
    for speed in [0., 7.99, 240.] {
        assert_eq!(c.update(0, IDLE, &[near(550., speed)]).state, Sit);
    }
    assert_eq!(c.update(0, IDLE, &[near(570., 8.)]).state, Crouch);
    // Beyond the paw, but within a leap.
    assert_eq!(c.update(980, IDLE, &[near(550., 0.)]).state, Crouch);
    assert_eq!(c.update(1541, IDLE, &[near(550., 0.)]).state, Pounce);
    assert_eq!(c.update(2640, IDLE, &[near(550., 0.)]).state, Sit);
    assert_eq!(c.update(2641, IDLE, &[near(550., 0.)]).state, Sit);
}

#[test]
fn the_paw_only_swings_at_a_ball_it_can_touch() {
    for (dx, state) in [(20., Bat), (28., Bat), (30., Crouch), (60., Crouch)] {
        let mut c = cat();
        c.timing.pounce_percent = 0;
        let near = [Event::BallNear(ball(500. + dx))];
        assert_eq!(c.update(0, IDLE, &near).state, state, "{dx}");
        let mut t = 0;
        while c.update(t, IDLE, &near).state == Crouch {
            t += 10;
        }
        assert_eq!(c.update(t, IDLE, &near).state == Pounce, state == Crouch);

        // Reduce Motion never leaps, and never swings at the air.
        let mut c = cat();
        for t in (0..6000).step_by(20) {
            let f = c.update(t, REDUCED, &near);
            assert!(
                f.state != Pounce && (f.state != Bat || state == Bat),
                "{dx}"
            );
        }
    }
}

#[test]
fn the_cat_walks_to_a_thrown_ball_that_stops_out_of_reach() {
    for (x, input) in [(580., IDLE), (650., WORK), (350., IDLE)] {
        let mut c = cat();
        let near = |speed| [Event::BallNear(Ball { speed, ..ball(x) })];
        c.update(0, input, &near(80.));
        let mut states = vec![];
        let mut t = 0;
        while !states.contains(&Pounce) {
            t += 10;
            assert!(t < 20_000, "{x}: {states:?}");
            let state = c.update(t, input, &near(0.)).state;
            if states.last() != Some(&state) {
                states.push(state);
            }
        }
        let away = (x - c.update(t, input, &[]).x).abs();
        assert!((24. ..=68.).contains(&away), "{x}: {away}");
        states.retain(|s| *s != Walk);
        assert!(states.ends_with(&[SitToStand, Start, Stop, Crouch, Pounce]));
        // Taken away on the way, it is forgotten without a jump.
        let mut c = cat();
        c.update(0, input, &near(80.));
        let mut t = 0;
        while c.update(t, input, &near(0.)).state != Start {
            t += 10;
        }
        c.update(t, input, &[Event::BallGone(7)]);
        for t in (t..t + 4000).step_by(20) {
            assert!(!matches!(
                c.update(t, input, &[]).state,
                Crouch | Pounce | Bat
            ));
        }
    }
}

#[test]
fn a_stalled_ball_cannot_renew_the_crouch_until_it_moves_again() {
    // At 80 pt/s the 96 pt approach from notice to bat range takes 1.2 s.
    // Allow up to one extra second for a slower ball, then lose interest.
    let mut c = cat();
    let ambient = |x, speed| {
        Event::BallNear(Ball {
            speed,
            user_thrown: false,
            ..ball(x)
        })
    };
    let stopped = ambient(650., 0.);
    c.update(0, IDLE, &[ambient(660., 80.)]);
    let hold = c.update(420, IDLE, &[stopped]);
    let end = hold.next_change_ms.unwrap();
    assert!((1200..=2200).contains(&(end - 420)));
    assert_eq!(c.update(end - 1, IDLE, &[stopped]).state, Crouch);
    assert_eq!(c.update(end, IDLE, &[stopped]).stage, Stage::Exit);
    assert_eq!(c.update(end + 420, IDLE, &[stopped]).state, Sit);
    assert_eq!(c.update(end + 1000, IDLE, &[stopped]).state, Sit);
    assert_eq!(
        c.update(end + 1001, IDLE, &[Event::BallNear(ball(650.))])
            .state,
        Crouch
    );
}

#[test]
fn floor_cat_turns_at_the_dock_edge_and_sits_on_a_narrow_segment() {
    let mut input = IDLE;
    input.surface.dock = Some([400., 800.]);
    let mut c = stroll(320., input);
    let mut turned = false;
    let mut walked_left = false;
    for t in (walk_at()..=walk_at() + 5000).step_by(50) {
        let f = c.update(t, input, &[]);
        assert!(!f.on_dock, "floor cat must never jump onto the Dock");
        assert!(
            f.x <= 352.,
            "must keep 48 pt clearance from Dock edge: {}",
            f.x
        );
        turned |= f.state == Turn;
        walked_left |= f.state == Walk && f.facing == Facing::Left;
    }
    assert!(turned && walked_left);

    // A right-side floor segment also stops at the Dock's right edge.
    let mut c = stroll(880., input);
    let mut turned_right = false;
    for t in (walk_at()..=walk_at() + 5000).step_by(50) {
        let f = c.update(t, input, &[]);
        assert!(!f.on_dock);
        assert!((848. ..=952.).contains(&f.x), "x={}", f.x);
        turned_right |= f.state == Turn;
    }
    assert!(turned_right);

    // Too narrow a floor segment between screen edge and Dock: sit instead of walking.
    input.surface.dock = Some([90., 800.]);
    let mut c = stroll(48., input);
    for t in (walk_at() - timing::START[0]..=walk_at() + 2000).step_by(50) {
        let f = c.update(t, input, &[]);
        assert!(!f.on_dock);
        assert_ne!(f.state, Walk);
        assert_ne!(f.state, Turn);
    }
}

#[test]
fn overhead_dock_rescues_floor_cat_once_and_support_lowered_lands_on_dock() {
    let mut c = cat();
    assert!(!c.update(0, IDLE, &[]).on_dock);

    let mut with_dock = IDLE;
    with_dock.surface.dock = Some([300., 700.]);
    let f = c.update(100, with_dock, &[]);
    assert_eq!((f.state, f.on_dock), (Sit, true));

    let f = c.update(200, with_dock, &[Event::SupportLowered]);
    assert_eq!((f.state, f.on_dock, f.local_ms), (Land, true, 0.));
    let f = c.update(200 + c.timing.clip(Land).duration[0], with_dock, &[]);
    assert_eq!((f.state, f.on_dock), (Stand, true));
}

#[test]
fn a_dock_cat_near_an_end_stays_on_a_shrinking_dock() {
    let mut input = IDLE;
    input.surface.dock = Some([300., 800.]);
    let mut c = cat();
    assert!(c.update(0, input, &[]).on_dock);
    // An app quits and the Dock loses an icon on each side; the cat is now 20 pt from an end.
    input.surface.dock = Some([480., 620.]);
    let f = c.update(50, input, &[]);
    assert_eq!((f.state, f.on_dock), (Sit, true));
}

#[test]
fn a_cat_at_the_end_of_a_dock_that_has_shrunk_walks_back_in() {
    for (x, facing) in [(750., Facing::Right), (350., Facing::Left)] {
        for less in [0., 1., 28., 49.] {
            let mut input = IDLE;
            input.surface.dock = Some([300., 800.]);
            let mut c = CatSchedule::new(1, x, stroll_timing());
            c.facing = facing;
            c.update(0, input, &[]);
            input.surface.dock = Some([300. + less, 800. - less]);
            // Hesper can meet her there as well.
            c.update(50, input, &[]);
            assert_eq!(c.seat(), Some(x), "{less}");
            let mut now = 50;
            while (c.x - x).abs() < 48. {
                now += 50;
                assert!(now < 600_000, "{facing:?} {less}");
                assert!(c.update(now, input, &[]).on_dock);
            }
        }
    }
}

#[test]
fn a_dock_that_grows_beside_the_cat_pushes_her_along() {
    for (left, right) in [(560., 900.), (100., 440.)] {
        let mut input = IDLE;
        input.surface.dock = Some([left, right]);
        let mut c = cat();
        assert!(!c.update(0, input, &[]).on_dock);
        // Two apps start, one after the other.
        for i in 1..=100 {
            let by = f64::from(i) * 0.5;
            input.surface.dock = Some([left - by, right + by]);
            let f = c.update(100 + i as Ms * 16, input, &[]);
            assert_eq!((f.state, f.on_dock), (Sit, false));
            let room = if left > 500. {
                left - by - f.x
            } else {
                f.x - right - by
            };
            assert_eq!(room, (60. - by).max(NOSE), "{i}");
        }
    }
    // With nowhere to go she ends up on top.
    let mut input = IDLE;
    input.surface.dock = Some([560., 900.]);
    let mut c = cat();
    c.update(0, input, &[]);
    input.surface.dock = Some([40., 960.]);
    assert!(c.update(16, input, &[]).on_dock);
}

#[test]
fn a_dock_that_comes_up_in_her_way_stops_her() {
    for end in [530., 545., 560., 600.] {
        let mut c = stroll(500., IDLE);
        let at = walk_at() + 200;
        let f = c.update(at, IDLE, &[]);
        assert_eq!(f.state, Walk);
        let far = f.x.max(end - NOSE);
        let mut input = IDLE;
        input.surface.dock = Some([end, 1000.]);
        for i in 1..200 {
            let f = c.update(at + i * 33, input, &[]);
            assert!(!f.on_dock && f.x < far + 1.5, "{end} {f:?}");
        }
    }
}

#[test]
fn a_cat_that_loses_the_end_of_the_dock_comes_down_clear_of_it() {
    for (dock, x) in [([510., 900.], 484.), ([100., 490.], 516.)] {
        let mut input = IDLE;
        input.surface.dock = Some([300., 700.]);
        let mut c = cat();
        assert!(c.update(0, input, &[]).on_dock);
        input.surface.dock = Some(dock);
        let f = c.update(16, input, &[]);
        assert_eq!((f.state, f.on_dock, f.x), (Land, false, x));
    }
}

#[test]
fn a_scaled_jump_transfers_once_in_either_direction() {
    for facing in [Facing::Left, Facing::Right] {
        for catch in [false, true] {
            let mut c = play(IDLE, 8.);
            c.facing = facing;
            c.ball = Some(ball(500. + facing.sign() * 50.));
            c.timing.jump_distance = 52.;
            let expected = c.timing.max_jump;
            let f = c.update(980, IDLE, &[]);
            assert_eq!((f.state, f.x), (Pounce, 500.));
            assert_eq!(f.root_scale, (expected / timing::JUMP) as f32);
            c.update(1610, IDLE, &[]);
            let at = if catch { 1700 } else { 2060 };
            let event = catch.then_some(Event::Caught(7));
            let f = c.update(at, IDLE, event.as_slice());
            assert_eq!(f.state, if catch { Hug } else { Sit });
            let x = 500. + facing.sign() * expected;
            assert_eq!(f.x, x);
            assert_eq!(c.update(4100, IDLE, &[]).x, x);
        }
    }
}

#[test]
fn cancelled_wiggle_plays_its_exit_and_does_not_jump() {
    let mut c = play(IDLE, 8.);
    let f = c.update(700, IDLE, &[Event::BallGone(7)]);
    assert_eq!((f.state, f.stage, f.local_ms), (Crouch, Stage::Exit, 0.));
    let f = c.update(1120, IDLE, &[]);
    assert_eq!((f.state, f.x), (Sit, 500.));
    assert_eq!(
        f.events,
        [OneShot {
            cue: Cue::FoldingTile,
            at_ms: 897,
            ball: None
        }]
    );
}

#[test]
fn pausing_on_the_turn_cue_holds_the_incoming_side_until_resume() {
    for input in [IDLE, REDUCED] {
        for rest in [Sit, Stand] {
            let mut c = CatSchedule::new(17, 500., CatTiming::desktop());
            c.update(0, input, &[]);
            c.state = rest;
            c.enter(Turn);
            let clip = c.timing.clip(Turn).for_posture(rest == Sit);
            let at = clip.markers[0].0[input.reduced as usize];
            let facing = c.facing;
            let frame = c.update(at, input, &[Event::Pause]);
            assert!(frame.events.is_empty());
            assert_eq!(frame.facing, facing);
            assert!(frame.local_ms < at as f64 && frame.local_ms > at as f64 - 1.);
            let resumed = c.update(at + 2500, input, &[Event::Resume]);
            assert_eq!(resumed.local_ms, at as f64);
            assert_eq!(resumed.facing, facing.reverse());
            assert_eq!(resumed.events.len(), 1);
            assert_eq!(resumed.events[0].cue, Cue::SwapFacing);
            assert!(c.update(at + 2501, input, &[]).events.is_empty());
        }
    }
}

#[test]
fn a_turn_swaps_once_and_keeps_its_posture_when_the_target_leaves() {
    for input in [IDLE, REDUCED] {
        let mode = input.reduced as usize;
        for rest in [Sit, Stand] {
            let clip = CatTiming::default().clip(Turn).for_posture(rest == Sit);
            let swap = clip.markers[0].0[mode];
            let end = clip.duration[mode];
            for facing in [Facing::Right, Facing::Left] {
                let mut c = cat();
                c.update(0, input, &[]);
                c.state = rest;
                c.facing = facing;
                let behind = Event::BallNear(ball(500. - facing.sign() * 70.));
                let f = c.update(0, input, &[behind]);
                assert_eq!((f.state, f.seated_turn), (Turn, rest == Sit));
                let f = c.update(swap - 1, input, &[Event::BallGone(7)]);
                assert_eq!((f.facing, f.seated_turn), (facing, rest == Sit));
                assert!(f.events.is_empty());
                let f = c.update(swap, input, &[]);
                assert_eq!((f.facing, f.seated_turn), (facing.reverse(), rest == Sit));
                assert_eq!(
                    f.events,
                    [OneShot {
                        at_ms: swap,
                        cue: Cue::SwapFacing,
                        ball: None
                    }]
                );
                let f = c.update(end, input, &[]);
                assert_eq!(
                    (f.state, f.facing, f.seated_turn),
                    (rest, facing.reverse(), false)
                );
                assert!(f.events.is_empty());
                if rest == Stand {
                    let start = f.next_change_ms.unwrap();
                    assert_eq!(c.update(start, input, &[]).state, Start);
                }
            }
        }
    }
}

#[test]
fn approaching_plow_with_desktop_timing_follows_3d_startle_watch_and_sleep_sigh() {
    // 3D desktop timings: Startled (1150 ms) -> SitFront Clip (800 ms) -> Hold -> Exit (800 ms) -> Sit.
    let mut c = snow_sit(45_000);
    // CatchFlake (finishing_sit_action) yields immediately to an approaching snowplow.
    assert_eq!(
        c.update(3250, IDLE, &[Event::FallingSnow]).beat,
        Some((Beat::CatchFlake, 0.))
    );
    let f = c.update_with_attention(
        4000,
        WORK,
        &[Event::PlowPassing(true), Event::PlowNear],
        None,
        Some(0.8),
    );
    assert_eq!((f.state, f.stage, f.beat), (Startled, Stage::Clip, None));

    // Repeated PlowNear during the same pass is ignored; after 1150 ms Startled enters SitFront.
    assert_eq!(c.update(5149, WORK, &[Event::PlowNear]).state, Startled);
    let f = c.update(5150, WORK, &[Event::PlowNear]);
    assert_eq!((f.state, f.stage), (SitFront, Stage::Clip));
    let f = c.update(5950, WORK, &[]);
    assert_eq!((f.state, f.stage), (SitFront, Stage::Hold));
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 5950,
            cue: Cue::FrontTile,
            ball: None
        }]
    );

    // Holds SitFront past front_hold while the plow remains on the lane and ignores attention.
    let f = c.update_with_attention(35_000, WORK, &[], None, Some(0.8));
    assert_eq!((f.state, f.stage, f.beat), (SitFront, Stage::Hold, None));

    // Clearing the lane exits SitFront (800 ms) back to Sit and rearms for a future pass.
    let f = c.update(35_010, WORK, &[Event::PlowPassing(false)]);
    assert_eq!((f.state, f.stage), (SitFront, Stage::Exit));
    assert_eq!(c.update(35_809, WORK, &[]).state, SitFront);
    let f = c.update(35_810, WORK, &[]);
    assert_eq!((f.state, f.stage), (Sit, Stage::Hold));
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 35_810,
            cue: Cue::SeatedTile,
            ball: None
        }]
    );
    assert_eq!(
        c.update(36_000, WORK, &[Event::PlowPassing(true), Event::PlowNear])
            .state,
        Startled
    );

    // Sleeping 3D cat stays asleep and only sighs once per pass.
    let mut timing = CatTiming::desktop();
    timing.sit_to_loaf = [1000; 2];
    timing.loaf_to_lie_down = [1000; 2];
    timing.sleep_to_wake = [60_000; 2];
    let mut sleeper = CatSchedule::new(17, 500., timing);
    sleeper.update(0, WORK, &[]);
    let asleep = 1000
        + sleeper.timing.clip(Loaf).duration[0]
        + 1000
        + sleeper.timing.clip(LieDown).duration[0];
    assert_eq!(sleeper.update(asleep, WORK, &[]).state, Sleep);
    let f = sleeper.update(
        asleep + 10,
        WORK,
        &[Event::PlowPassing(true), Event::PlowNear],
    );
    assert_eq!((f.state, f.beat), (Sleep, Some((Beat::SleepSigh, 0.))));
    assert_eq!(
        sleeper.update(asleep + 20, WORK, &[Event::PlowNear]).state,
        Sleep
    );
}

mod arrival;
mod attention;
mod behavior;
mod escape;
mod motion;
mod retreat;
mod rub;

#[test]
fn desktop_stroll_reserves_takeoff_and_braking_room_and_keeps_position() {
    for mut input in [IDLE, REDUCED] {
        for facing in [Facing::Right, Facing::Left] {
            let sign = facing.sign();
            let start = 500. - 24. * sign;
            input.surface.dock = Some([428., 572.]);
            let mut c = stroll(start, input);
            c.facing = facing;
            c.enter(SitToStand);
            c.enter(Stand);
            c.stroll();
            let ramp = c.timing.clip(Start).duration[input.reduced as usize];
            assert_eq!(c.update(0, input, &[]).state, Start);
            let mut prev = start;
            for ms in 1..=4 * ramp {
                let f = c.update(ms, input, &[]);
                let dx = sign * (f.x - prev);
                assert!(dx >= -1e-9 && dx <= 16. / ramp as f64 + 1e-9);
                assert!(f.on_dock && (476.0..=524.0).contains(&f.x));
                assert!((f.travel - (f.x - start).abs()).abs() < 1e-8);
                if ms == ramp {
                    assert_eq!((f.state, f.travel), (Walk, 8.));
                } else if ms == 3 * ramp {
                    assert_eq!((f.state, f.travel), (Stop, 40.));
                } else if ms == 4 * ramp {
                    assert_eq!((f.state, f.travel), (Stand, 48.));
                }
                prev = f.x;
            }
            // One point less space cannot accommodate a complete stroll.
            input.surface.dock = Some([428.5, 571.5]);
            let mut short = stroll(start + sign * 0.5, input);
            short.facing = facing;
            short.enter(SitToStand);
            short.enter(Stand);
            short.stroll();
            assert_eq!(short.state, StandToSit);
        }
    }
}

#[test]
fn an_interrupted_stride_gets_time_to_plant_without_retiming_a_seated_pet() {
    for (action, state) in [(Event::Petted, Petted), (Event::PickedUp, Carried)] {
        for input in [IDLE, REDUCED] {
            let mode = input.reduced as usize;
            let mut c = CatSchedule::new(17, 500., CatTiming::desktop());
            c.update(0, input, &[]);
            c.enter(SitToStand);
            c.enter(Stand);
            c.enter(Start);
            c.enter(Walk);
            let duration = c.timing.clip(state).duration[mode];
            let frame = c.update(220, input, &[action]);
            assert_eq!((frame.state, frame.local_ms), (state, 0.));
            let x = frame.x;
            let total = c.clock.duration;
            assert!(total > duration);
            let mid = 220 + total / 2;
            let f = c.update(mid, input, &[]);
            assert_eq!(f.x, x);
            assert!((f.local_ms - duration as f64 / 2.).abs() < 1e-5);
            let f = c.update(220 + total, input, &[]);
            assert!(f.state == Dangle || f.stage == Stage::Exit);

            let mut seated = CatSchedule::new(17, 500., CatTiming::desktop());
            seated.update(0, input, &[action]);
            assert_eq!(seated.clock.duration, duration);
        }
    }
}

#[test]
fn rest_keeps_the_active_pose_and_idle_deadline() {
    for input in [IDLE, REDUCED] {
        let timing = CatTiming {
            sit_to_loaf: [300; 2],
            loaf_to_lie_down: [250; 2],
            sleep_to_wake: [1300; 2],
            ..CatTiming::default()
        };
        let mut cat = CatSchedule::new(17, 500., timing);
        cat.update(0, input, &[]);
        let mode = input.reduced as usize;
        assert_eq!(cat.update(299, input, &[]).state, Sit);
        let curl = 300 + CatTiming::desktop().clip(Loaf).duration[mode] + 250;
        let d = CatTiming::desktop().clip(LieDown).duration[mode];
        assert_eq!(cat.update(curl, input, &[]).state, LieDown);
        let mid = curl + d / 2;
        assert_eq!(cat.update(mid, input, &[]).local_ms, (d / 2) as f64);
        let asleep = cat.update(curl + d, input, &[]);
        assert_eq!(asleep.state, Sleep);
        assert_eq!(
            asleep
                .events
                .iter()
                .filter(|e| e.cue == Cue::CurlTile)
                .count(),
            1
        );
        let wake = curl + d + 1300;
        assert_eq!(cat.update(wake, input, &[]).state, WakeUp);
        let end = wake + CatTiming::desktop().clip(WakeUp).duration[mode];
        assert_eq!(cat.update(end - 1, input, &[]).state, WakeUp);
        assert_eq!(cat.update(end, input, &[]).state, Yawn);
    }
}

#[test]
fn changing_motion_preserves_the_fraction_before_and_after_paw_contact() {
    for height in [6., 84., 800.] {
        let fall = CatTiming::fall_ms(height);
        for at in [fall / 2, fall + 25, fall + 345] {
            let mut cat = CatSchedule::new(17, 300., CatTiming::desktop());
            cat.update_with_drop(
                0,
                IDLE,
                &[Event::PickedUp, Event::Dropped { x: 300. }],
                Some([height; 2]),
            );
            let before = cat.update(at, IDLE, &[]).local_ms;
            let f = cat.update(at, REDUCED, &[]);
            let expected = if before < 160. {
                before * 460. / 160.
            } else {
                460. + (before - 160.) * 360. / 500.
            };
            assert!(
                (f.local_ms - expected).abs() < 1e-6,
                "{height}/{at}: {} vs {expected}",
                f.local_ms
            );
            assert!(f.events.is_empty());
            let restored = cat.update(at, IDLE, &[]);
            assert!((restored.local_ms - before).abs() < 1e-6);
            assert!(restored.events.is_empty());
        }
    }
}

/// A visit from Hesper, who walks up from the left and strokes the cat once it is ready.
/// Returns what the cat does until then, and how far away Hesper is when it sits there.
fn receive(cat: &mut CatSchedule, from: Ms, input: Input, snowy: bool) -> (Vec<State>, f64) {
    let mut states = vec![cat.state];
    let mut events = vec![Event::HesperStart];
    if snowy {
        events.push(Event::SnowAccumulated);
    }
    let speed = if input.reduced { 26.7 } else { 35.2 };
    for i in 0.. {
        let away = 340. - speed * i as f64 / 30.;
        assert!(away > -100., "{states:?}");
        let x = cat.x - away.max(crate::visit::GAP);
        events.push(Event::HesperNear { x, strokes: false });
        let state = cat.update(from + i * 1000 / 30, input, &events).state;
        events.clear();
        if states.last() != Some(&state) {
            states.push(state);
        }
        if cat.receives() && !(cat.snow && away > crate::visit::GAP + PASSING) {
            return (states, away);
        }
    }
    unreachable!()
}

fn asleep(input: Input) -> (CatSchedule, Ms) {
    let mut cat = CatSchedule::new(17, 500., CatTiming::desktop());
    let mut at = 0;
    while cat.update(at, input, &[]).state != Sleep {
        at += 100;
    }
    (cat, at + 100)
}

#[test]
fn a_guest_finds_the_cat_awake_turned_and_without_its_snow() {
    for input in [IDLE, WORK, REDUCED] {
        for snowy in [false, true] {
            let (mut cat, now) = asleep(input);
            assert_eq!(cat.seat(), Some(cat.x));
            let (states, away) = receive(&mut cat, now, input, snowy);
            let shaken = snowy && !input.reduced;
            let expected = if shaken {
                vec![Sleep, WakeUp, Turn, Shake, Sit]
            } else {
                vec![Sleep, WakeUp, Turn, Sit]
            };
            assert_eq!(states, expected, "{input:?}");
            assert!(!cat.snow);
            assert!(away > crate::visit::GAP, "{input:?} {snowy} {away}");
        }
    }
}

#[test]
fn only_a_guest_wakes_the_cat() {
    let (mut cat, now) = asleep(WORK);
    for i in 0..300 {
        let events: &[Event] = if i == 0 { &[Event::HesperStart] } else { &[] };
        assert_eq!(cat.update(now + i * 33, WORK, events).state, Sleep);
    }
    // Once stroked, the cat goes back to its own ways.
    let (mut cat, now) = asleep(WORK);
    let (_, _) = receive(&mut cat, now, WORK, false);
    let x = cat.x - crate::visit::GAP;
    let stroke = Event::HesperNear { x, strokes: true };
    let mut at = cat.now;
    for _ in 0..60 {
        at += 33;
        assert_eq!(cat.update(at, WORK, &[stroke]).state, Petted);
    }
    let mut event = Event::HesperEnd;
    while cat.update(at, WORK, &[event]).state != Loaf {
        at += 33;
        event = Event::LanternRaised;
        assert!(at < now + 120_000);
    }
}

#[test]
fn the_users_hand_does_not_stand_in_for_the_guest() {
    let (mut cat, now) = asleep(WORK);
    let x = cat.x - 330.;
    let near = Event::HesperNear { x, strokes: false };
    cat.update(now, WORK, &[Event::HesperStart, near, Event::Petted]);
    let mut at = now;
    while cat.state == Sleep {
        at += 33;
        cat.update(at, WORK, &[near]);
        assert!(at < now + 5000);
    }
    assert_eq!(cat.state, WakeUp);
}

#[test]
fn a_cat_in_the_hand_or_on_the_run_has_no_seat() {
    let mut cat = CatSchedule::new(17, 500., CatTiming::desktop());
    cat.update(0, IDLE, &[]);
    assert_eq!(cat.seat(), Some(500.));
    assert!(!cat.receives());
    cat.update(10, IDLE, &[Event::PickedUp]);
    assert_eq!((cat.state, cat.seat()), (Carried, None));
    cat.update(400, IDLE, &[Event::Dropped { x: 300. }]);
    assert_eq!((cat.state, cat.seat()), (Land, Some(300.)));
    cat.update(2000, IDLE, &[Event::PlowPassing(true), Event::PlowNear]);
    assert_eq!((cat.state, cat.seat()), (Startled, None));
}
