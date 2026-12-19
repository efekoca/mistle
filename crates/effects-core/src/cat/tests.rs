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
        (Sit, &[SitFront, Loaf, Yawn, SitToStand, Turn, Crouch, Bat, Shake, Petted]),
        (SitFront, &[Sit, Petted]), (Loaf, &[Sit, LieDown, Petted]),
        (LieDown, &[Sleep]), (Sleep, &[WakeUp]), (WakeUp, &[Sit]),
        (Yawn, &[SitToStand, Sit]), (SitToStand, &[Stand]),
        (Stand, &[Stretch, Start, StandToSit, Turn, Crouch]), (Stretch, &[Stand]),
        (Start, &[Walk]), (Walk, &[Stop]), (Stop, &[Stand]), (StandToSit, &[Sit]),
        (Turn, &[Sit, Stand, Crouch]), (Crouch, &[Sit, Bat, Pounce]), (Bat, &[Sit]),
        (Pounce, &[Hug, Sit]), (Hug, &[Sit]), (Shake, &[Sit]), (Petted, &[Loaf, Sit]),
        (Carried, &[Dangle]), (Dangle, &[Land]), (Land, &[Stand]), (Startled, &[Shake, Sit]),
    ];
    assert_eq!(GROUNDED.len(), 20);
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
            let grounded = !matches!(from, Pounce | Carried | Dangle | Land | Startled);
            if to.contains(&clip.state)
                || grounded && matches!(clip.state, Startled | Carried | Land)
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
    assert_eq!(c.travel, 128.);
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
        let f = c.update(walk_at() + art::WALK[0] / 8, input, event.as_slice());
        assert_eq!((f.state, f.travel), (Walk, 4.));
        assert_eq!(
            c.update(walk_at() + art::WALK[0] - 1, IDLE, &[]).state,
            Walk
        );
        let f = c.update(walk_at() + art::WALK[0], IDLE, &[]);
        assert_eq!((f.state, f.local_ms, f.travel), (Stop, 0., 32.));
    }
    let mut c = stroll(500., IDLE);
    assert_eq!(c.update(walk_at() + art::WALK[0], WORK, &[]).state, Stop);
}

#[test]
fn reduced_motion_preserves_walk_and_beat_phase() {
    let mut c = stroll(500., IDLE);
    let f = c.update(walk_at() + art::WALK[0] / 2, REDUCED, &[]);
    assert_eq!(
        (f.state, f.local_ms, f.travel),
        (Walk, (art::WALK[1] / 2) as f64, 16.)
    );
    assert_eq!(
        f.next_change_ms,
        Some(walk_at() + art::WALK[0] / 2 + art::WALK[1] / 2)
    );
    let f = c.update(
        walk_at() + art::WALK[0] / 2 + art::WALK[1] / 2,
        REDUCED,
        &[],
    );
    assert_eq!((f.local_ms, f.travel), (0., 32.));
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
    c.update(1000, IDLE, &[Event::BallNear(ball(550.))]);
    let f = c.update(1230, IDLE, &[]);
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 1230,
            cue: Cue::BallContact,
            ball: Some(7)
        }]
    );
    let f = c.update(1230, REDUCED, &[]);
    assert_eq!(f.local_ms, 230. * 820. / 640.);
    assert!(f.events.is_empty());
    assert!(c.update(2000, REDUCED, &[]).events.is_empty());
    let mut c = cat();
    c.update(0, REDUCED, &[Event::BallNear(ball(550.))]);
    let f = c.update(310, IDLE, &[]);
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
        (walk_at() - art::START[0], StandToSit),
        (walk_at(), Stop),
    ] {
        let mut c = stroll(500., IDLE);
        assert_eq!(c.update(time, WORK, &[]).state, state);
        assert_eq!(c.update(time + 2000, WORK, &[]).travel, 0.);
    }
}

#[test]
fn edge_turn_requires_swept_room_and_must_not_extend_the_stroll_forever() {
    for dock in [false, true] {
        let mut input = IDLE;
        let span = [400., 560.];
        if dock {
            input.surface.dock = Some(span);
        } else {
            input.surface.floor = span;
        }
        input.surface.turn_margin = 49.;
        let mut c = stroll(480., input);
        let f = c.update(walk_at() + art::WALK[0], input, &[]);
        assert_eq!((f.state, f.x, f.on_dock), (Stop, 512., dock));
        let t = stroll_timing();
        let turn = walk_at() + art::WALK[0] + art::STOP[0] + t.after_stop[0];
        let swap = turn + art::TURN_SWAP[0];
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
            art::TURN_SWAP[0] as f64 * duration[1] as f64 / duration[0] as f64
        );
        let end = swap
            + (duration[1] - art::TURN_SWAP[1])
            + t.after_turn[1]
            + art::START[0]
            + t.walk_stroll[0]
            + art::WALK[0]
            + art::STOP[0]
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
    let f = c.update(45000, WORK, &[Event::Petted, Event::BallNear(ball(550.))]);
    assert_eq!(f.state, Petted);
    let f = c.update(
        45010,
        WORK,
        &[
            Event::PickedUp,
            Event::Petted,
            Event::BallContact { id: 1, speed: 300. },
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
    let f = c.update(360, IDLE, &[]);
    assert_eq!((f.state, f.stage), (SitFront, Stage::Hold));
    assert_eq!(
        c.update(361, IDLE, &[Event::LanternRaised]).beat,
        Some((Beat::SlowBlink, 0.))
    );
    assert_eq!(c.update(362, IDLE, &[Event::HesperEnd]).stage, Stage::Exit);
    assert_eq!(c.update(722, IDLE, &[]).state, Sit);
    let mut c = stroll(500., IDLE);
    c.update(
        wake_at(0) - 10000,
        IDLE,
        &[Event::HesperStart, Event::BallNear(ball(550.))],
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
    let hit = Event::BallContact { id: 2, speed: 240. };
    assert_eq!(c.update(asleep + 10, WORK, &[hit]).state, Startled);
    let f = c.update(asleep + 930, WORK, &[hit]);
    assert_eq!((f.state, f.x), (Sit, 495.));
    assert_eq!(c.update(asleep + 940, WORK, &[hit]).state, Sit);
    assert_eq!(
        c.update(asleep + 950, WORK, &[Event::BallGone(2), hit])
            .state,
        Startled
    );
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
            ..ball(550.)
        })],
    );
    c
}

#[test]
fn only_direct_throws_override_work_and_oversized_or_reduced_balls_only_get_batted() {
    let mut c = cat();
    let ambient = Ball {
        user_thrown: false,
        ..ball(550.)
    };
    assert_eq!(c.update(0, WORK, &[Event::BallNear(ambient)]).state, Sit);
    for (input, radius, contact) in [(REDUCED, 8., 650 + 330), (WORK, 60., 420 + 230)] {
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

#[test]
fn only_a_confirmed_catch_attaches_and_both_release_paths_are_one_shot() {
    for interrupt in [true, false] {
        let mut c = play(WORK, 10.);
        let f = c.update(1400, WORK, &[]);
        assert_eq!(f.events[0].cue, Cue::PounceCatch);
        let f = c.update(1460, WORK, &[Event::Caught(7)]);
        assert_eq!(f.state, Hug);
        assert_eq!(f.events[1].cue, Cue::BallAttach);
        let x = f.x;
        assert_eq!(x, 528.);
        let (at, action) = if interrupt {
            (1600, Some(Event::PickedUp))
        } else {
            (1460 + art::RELEASE, None)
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
        let f = c.update(5000, WORK, &[]);
        assert_eq!(f.x, x);
        assert!(!f.events.iter().any(|e| e.cue == Cue::BallRelease));
    }
    let mut c = play(WORK, 8.);
    let f = c.update(1700, WORK, &[]);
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
    let f = c.update(shake + art::PUFF, IDLE, &[]);
    assert_eq!(f.events[0].cue, Cue::SnowPuff);
    let f = c.update(shake + 1 + art::PUFF, REDUCED, &[]);
    assert_eq!(f.stage, Stage::ClearSnow);
    assert!(c.update(2000, IDLE, &[]).events.is_empty());
}

#[test]
fn pause_freezes_clip_and_does_not_replay_missed_time() {
    let mut c = cat();
    c.update(100, IDLE, &[Event::BallNear(ball(550.))]);
    let f = c.update(300, IDLE, &[Event::Pause]);
    assert_eq!(f.next_change_ms, None);
    assert_eq!(c.update(100000, IDLE, &[]).local_ms, 200.);
    let f = c.update(110000, IDLE, &[Event::Resume]);
    assert_eq!((f.local_ms, f.next_change_ms), (200., Some(110030)));
    assert!(f.events.is_empty());
    assert_eq!(c.update(110050, IDLE, &[]).events[0].at_ms, 110030);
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
fn reduced_motion_routes_an_active_hug_to_a_gentle_follow_through() {
    let mut c = play(IDLE, 8.);
    c.update(1400, IDLE, &[]);
    c.update(1460, IDLE, &[Event::Caught(7)]);
    c.update(1700, IDLE, &[]);
    let f = c.update(1980, REDUCED, &[]);
    assert_eq!((f.state, f.local_ms), (Bat, 164.));
    assert_eq!(
        f.events,
        [OneShot {
            at_ms: 1980,
            cue: Cue::BallRelease,
            ball: Some(7)
        }]
    );
    assert!(c.update(4200, REDUCED, &[]).events.is_empty());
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
    assert_eq!(c.update(980, IDLE, &[near(550., 0.)]).state, Bat);
    assert_eq!(c.update(1620, IDLE, &[near(550., 0.)]).state, Sit);
    assert_eq!(c.update(1621, IDLE, &[near(550., 0.)]).state, Sit);
}

#[test]
fn a_stalled_ball_cannot_renew_the_crouch_until_it_moves_again() {
    // At 80 pt/s the 96 pt approach from notice to bat range takes 1.2 s.
    // Allow up to one extra second for a slower ball, then lose interest.
    let mut c = cat();
    let stopped = Event::BallNear(Ball {
        speed: 0.,
        ..ball(650.)
    });
    c.update(0, IDLE, &[Event::BallNear(ball(660.))]);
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
    for t in (walk_at() - art::START[0]..=walk_at() + 2000).step_by(50) {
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
            assert_eq!(f.root_scale, (expected / art::JUMP) as f32);
            c.update(1400, IDLE, &[]);
            let at = if catch { 1460 } else { 1700 };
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

mod motion;
