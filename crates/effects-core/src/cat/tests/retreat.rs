use super::*;

fn burst(x: f64, dock: bool) -> Event {
    Event::Shattered {
        x,
        dock,
        radius: 72.,
        ago: 0,
    }
}

fn startled() -> CatSchedule {
    let mut c = cat();
    c.update(0, WORK, &[]);
    c.update(100, WORK, &[burst(553., false)]);
    c
}

#[test]
fn the_hop_and_two_strides_keep_the_same_clock_even_beside_a_busy_hand() {
    for fps in [15, 30, 60, 144] {
        let mut c = startled();
        let mut last = 500.;
        let mut turns = vec![];
        for i in 0..=15 * fps {
            let now = 100 + (i * 1000 + fps / 2) / fps;
            let f = c.update(now, WORK, &[]);
            let max_speed = if now <= 700 { 62. / 290. } else { 32. / 1334. };
            assert!(
                (last - f.x).abs() <= max_speed * (1000. / fps as f64 + 1.),
                "{fps} {now}"
            );
            last = f.x;
            if now < 190 {
                assert_eq!(f.state, Sit);
            } else if now < 2790 {
                assert_eq!(f.state, Shy);
                assert_eq!(f.local_ms, (now - 190) as f64);
                let back = 62. * ((now as f64 - 320.) / 290.).clamp(0., 1.);
                assert!((500. - back - f.x).abs() < 1e-8);
            }
            turns.extend(
                f.events
                    .iter()
                    .filter(|e| e.cue == Cue::SwapFacing)
                    .map(|e| e.at_ms),
            );
            if (11042..13992).contains(&now) {
                assert_eq!(
                    (f.state, f.facing, f.x, f.travel),
                    (Sit, Facing::Right, 358., 142.)
                );
                assert_eq!(f.beat, Some((Beat::LookBack, (now - 11042) as f64)));
            }
        }
        assert_eq!(turns, [3740, 9242]);
        assert_eq!(last, 358.);
        assert!(!c.retreating());
    }
}

#[test]
fn she_reacts_on_the_same_lane_while_seated_or_rubbing() {
    let mut c = cat();
    c.update(0, WORK, &[]);
    for clip in c.timing.clips {
        c.state = clip.state;
        assert_eq!(c.can_startle(550., false), matches!(clip.state, Sit | Rub));
    }
    c.state = Sit;
    for event in [
        burst(499., false),
        burst(500., false),
        burst(591., false),
        burst(510., true),
    ] {
        c.update(1, WORK, &[event]);
        assert!(!c.retreating());
    }
    c.facing = Facing::Left;
    assert!(c.can_startle(410., false));
    assert!(!c.can_startle(501., false));
    for signal in [
        Event::HesperStart,
        Event::PlowPassing(true),
        Event::PickedUp,
        Event::Petted,
        Event::HesperNear {
            x: 560.,
            strokes: true,
        },
        Event::BallNear(ball(558.)),
    ] {
        let mut c = cat();
        c.update(0, WORK, &[]);
        c.update(1, WORK, &[signal, burst(544., false)]);
        assert!(!c.retreating(), "{signal:?}");
    }
}

#[test]
fn the_dock_end_a_wall_and_the_heap_bound_the_hop() {
    for dock in [true, false] {
        for (room, distance) in [
            (29., 0_f64),
            (30., 30.),
            (55., 55.),
            (62., 62.),
            (100., 62.),
            (110., 110.),
            (142., 142.),
        ] {
            let span = [500. - room - REACH, 800.];
            let input = Input {
                surface: Surface {
                    floor: if dock { [0., 1000.] } else { span },
                    dock: dock.then_some(span),
                    turn_margin: REACH,
                },
                ..WORK
            };
            let mut c = cat();
            c.update(0, input, &[burst(560., dock)]);
            let f = c.update(550, input, &[]);
            assert_eq!(f.state, if distance == 0. { Startled } else { Shy });
            assert_eq!((f.on_dock, f.x), (dock, 500. - distance.min(62.)));
            let f = c.update(14500, input, &[]);
            assert_eq!(
                (f.on_dock, f.x, f.facing),
                (dock, 500. - distance, Facing::Right)
            );
        }
    }
    let mut c = cat();
    c.update(0, WORK, &[burst(505., false)]);
    assert_eq!(c.update(100, WORK, &[]).state, Startled);
}

#[test]
fn a_recent_burst_or_reduced_motion_only_flinches_in_place() {
    let mut c = startled();
    for at in [14500, 19999] {
        c.update(at, WORK, &[burst(408., false)]);
        let f = c.update(at + 90, WORK, &[]);
        assert_eq!((f.state, f.root_scale, f.x), (Startled, 0., 358.));
    }
    c.update(22000, WORK, &[burst(408., false)]);
    assert_eq!(c.update(22090, WORK, &[]).state, Shy);
    let mut c = cat();
    c.update(0, REDUCED, &[burst(553., false)]);
    let f = c.update(100, REDUCED, &[]);
    assert_eq!((f.state, f.root_scale, f.reduced), (Startled, 0., true));
    let f = c.update(15000, REDUCED, &[]);
    assert_eq!((f.x, f.travel, f.state), (500., 0., Sit));
}

#[test]
fn the_hand_a_ball_the_plow_and_hesper_take_priority() {
    for ms in [150, 430, 1200, 3400, 6210, 10500] {
        for (event, state) in [
            (Event::PickedUp, Carried),
            (Event::Petted, Petted),
            (
                Event::HesperNear {
                    x: 390.,
                    strokes: true,
                },
                Petted,
            ),
            (
                Event::BallContact {
                    id: 3,
                    speed: 500.,
                    rear: false,
                },
                Startled,
            ),
        ] {
            let mut c = startled();
            let before = c.update(ms, WORK, &[]).x;
            let f = c.update(ms, WORK, &[event]);
            assert_eq!((f.state, f.x), (state, before), "{event:?} at {ms}");
            assert!(!c.retreating());
        }
        let mut c = startled();
        let before = c.update(ms, WORK, &[]).x;
        let to = Refuge {
            leap: before,
            reach: 90.,
            side: Facing::Right,
            strokes: 3,
            drop: None,
            boxed: false,
        };
        let f = c.update(ms, WORK, &[Event::PlowPassing(true), Event::Flee(to)]);
        assert_eq!((f.state, f.x), (Alarm, before));
        assert!(!c.retreating());
        let mut c = startled();
        c.update(ms, WORK, &[Event::HesperStart]);
        assert!(!c.retreating());
        assert_eq!(c.update(14000, WORK, &[]).state, Sit);
    }
}

#[test]
fn a_disappearing_dock_drops_her_from_the_actual_point_in_the_arc() {
    let dock = Input {
        surface: Surface {
            dock: Some([160., 750.]),
            ..WORK.surface
        },
        ..WORK
    };
    for ms in [55, 350, 5100] {
        let mut c = cat();
        c.update(0, dock, &[burst(550., true)]);
        let x = c.update(ms, dock, &[]).x;
        assert!(c.retreating());
        let f = c.update(ms, WORK, &[]);
        assert_eq!((f.state, f.x, f.on_dock), (Land, x, false));
        assert!(!c.retreating());
    }
}

#[test]
fn a_toy_or_a_window_can_cut_the_walk_short() {
    let mut c = startled();
    let x = c.update(6200, WORK, &[]).x;
    c.update(6200, WORK, &[Event::BallNear(ball(x - 44.))]);
    assert!(!c.retreating());
    assert!(c.target().is_some());

    for ms in [440, 6200] {
        let mut c = startled();
        let x = c.update(ms, WORK, &[]).x;
        c.set_limits([x - NOSE - 2., f64::INFINITY]);
        assert_eq!(c.update(ms, WORK, &[]).x, x);
        let f = c.update(15000, WORK, &[]);
        assert_eq!((f.state, f.x), (Sit, x));
    }
}

#[test]
fn a_low_pass_and_a_lift_draw_the_eyes_to_different_heights() {
    let mut c = cat();
    c.facing = Facing::Left;
    let held = |height| Event::Lifted { x: 450., height };
    c.update(0, WORK, &[held(25.)]);
    let mut now = 0;
    let mut look = |height| {
        for _ in 0..40 {
            now += 50;
            c.update(now, WORK, &[held(height)]);
        }
        let (beat, ms) = c.update(now, WORK, &[]).beat.unwrap();
        assert_eq!(beat, Beat::Watch);
        ms
    };
    let low = look(25.);
    let high = look(180.);
    let back = look(25.);
    assert!(high > low && low > 0.);
    assert_eq!(low, back);
    let f = c.update(now + 600, WORK, &[]);
    assert_eq!((f.beat, f.x, f.state), (None, 500., Sit));
    c.update(now + 700, WORK, &[burst(447., false)]);
    let f = c.update(now + 15500, WORK, &[]);
    assert_eq!((f.state, f.x, f.facing), (Sit, 642., Facing::Left));
}
