use super::*;

const SCREEN: Input = Input {
    surface: Surface {
        floor: [0., 1500.],
        dock: None,
        turn_margin: 48.,
    },
    ..IDLE
};

/// A cat at `x` that has just heard the plow.
fn alarmed(x: f64, refuge: Refuge) -> CatSchedule {
    let mut cat = CatSchedule::new(17, x, CatTiming::default());
    cat.update(0, SCREEN, &[]);
    let f = cat.update(
        100,
        SCREEN,
        &[Event::PlowPassing(true), Event::Flee(refuge)],
    );
    assert_eq!((f.state, f.x), (Alarm, x));
    cat
}

/// Runs until the cat is in `state`, every millisecond.
fn until(cat: &mut CatSchedule, now: &mut Ms, state: State) -> (f64, f64) {
    let start = *now;
    loop {
        *now += 1;
        let f = cat.update(*now, SCREEN, &[]);
        if f.state == state {
            return (f.x, f.travel);
        }
        assert!(
            *now < start + 10_000,
            "{:?} never became {state:?}",
            f.state
        );
    }
}

#[test]
fn a_run_takes_whole_bounds_and_as_long_as_it_said() {
    for way in (60..900).step_by(7).map(f64::from) {
        for sign in [1., -1.] {
            let from = if sign > 0. { 300. } else { 1200. };
            let refuge = Refuge {
                leap: from + sign * way,
                strokes: 3,
            };
            if strain(way).is_none() {
                assert!(way < 62. || (112. ..131.).contains(&way), "{way}");
                continue;
            }
            let mut probe = CatSchedule::new(17, from, CatTiming::default());
            probe.update(0, SCREEN, &[]);
            let [alarm, run] = probe.escape_ms(refuge).unwrap();

            let mut cat = alarmed(from, refuge);
            let mut now = 100;
            until(&mut cat, &mut now, Dash);
            assert_eq!(now, 100 + alarm);
            let (x, travel) = until(&mut cat, &mut now, Leap);
            assert!((x - refuge.leap).abs() < 1e-6 && (travel - way).abs() < 1e-6);
            assert_eq!(cat.facing.sign(), sign);
            until(&mut cat, &mut now, Climb);
            now += 3 * STROKE_MS;
            assert_eq!(now, 100 + alarm + run);
            let f = cat.update(now, SCREEN, &[]);
            assert_eq!((f.state, f.stage, f.x), (Climb, Stage::Hold, x));
            // Up there it waits for as long as it takes.
            assert_eq!(f.next_change_ms, None);
        }
    }
}

#[test]
fn the_run_never_stutters() {
    let mut cat = alarmed(
        300.,
        Refuge {
            leap: 1000.,
            strokes: 2,
        },
    );
    let mut now = 100;
    until(&mut cat, &mut now, Dash);
    let [mut x, mut speed] = [300., 0.];
    loop {
        now += 10;
        let f = cat.update(now, SCREEN, &[]);
        if f.state != Dash {
            break;
        }
        let v = (f.x - x) / 0.01;
        assert!((v - speed).abs() < 40., "{speed} -> {v}");
        (x, speed) = (f.x, v);
    }
    assert!((250. ..350.).contains(&speed), "{speed}");
}

#[test]
fn a_cat_that_was_asleep_takes_longer_to_get_going() {
    let refuge = Refuge {
        leap: 800.,
        strokes: 1,
    };
    let alarm = |cat: &CatSchedule| cat.escape_ms(refuge).map(|[alarm, _]| alarm);
    let timing = CatTiming {
        sit_to_loaf: [100; 2],
        loaf_to_lie_down: [100; 2],
        ..CatTiming::default()
    };
    let mut cat = CatSchedule::new(17, 400., timing);
    cat.update(0, WORK, &[]);
    assert_eq!(alarm(&cat), Some(500));
    let mut now = 0;
    while cat.state != Sleep {
        now += 10;
        cat.update(now, WORK, &[]);
    }
    assert_eq!(alarm(&cat), Some(500 + 1056));
    let f = cat.update(now + 10, WORK, &[Event::Flee(refuge)]);
    assert_eq!((f.state, f.local_ms), (Alarm, 0.));
    // The pose keeps its place in the clip however long that takes.
    let f = cat.update(now + 10 + 778, WORK, &[]);
    assert_eq!((f.state, f.local_ms), (Alarm, 250.));
    assert_eq!(cat.update(now + 10 + 1556, WORK, &[]).state, Dash);
}

#[test]
fn only_a_cat_with_its_paws_on_the_lane_and_motion_allowed_runs() {
    let refuge = Refuge {
        leap: 800.,
        strokes: 2,
    };
    let flee = &[Event::Flee(refuge), Event::PlowNear];

    // Without motion it flinches as ever.
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    cat.update(0, REDUCED, &[]);
    assert_eq!(cat.escape_ms(refuge), None);
    assert_eq!(cat.update(10, REDUCED, flee).state, Startled);

    // One plow is one fright.
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    cat.update(0, IDLE, &[]);
    cat.update(10, IDLE, &[Event::PlowPassing(true), Event::PlowNear]);
    assert_eq!(cat.escape_ms(refuge), None);
    for now in (20..3000).step_by(10) {
        assert!(matches!(
            cat.update(now, IDLE, flee).state,
            Startled | Sit | SitFront
        ));
    }
    cat.update(3000, IDLE, &[Event::PlowPassing(false)]);
    assert_eq!(cat.update(3010, IDLE, flee).state, Alarm);

    // Not in the hand, still coming in, or past the end of its lane.
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    cat.update(0, IDLE, &[Event::PickedUp]);
    assert_eq!(cat.update(10, IDLE, flee).state, Carried);
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    cat.arrive(IDLE.surface);
    cat.update(0, IDLE, &[]);
    assert_eq!(cat.escape_ms(refuge), None);
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    cat.update(0, IDLE, &[]);
    for leap in [-1., 1001.] {
        assert_eq!(cat.escape_ms(Refuge { leap, ..refuge }), None);
    }
}

#[test]
fn a_hand_or_a_lost_edge_ends_the_escape_anywhere() {
    let refuge = Refuge {
        leap: 400.,
        strokes: 3,
    };
    for state in [Alarm, Spin, Dash, Leap, Climb] {
        for fall in [false, true] {
            let mut cat = alarmed(700., refuge);
            let mut now = 100;
            if state != Alarm {
                until(&mut cat, &mut now, state);
            }
            now += 150;
            let f = cat.update(now, SCREEN, &[]);
            assert_eq!(f.state, state);
            let x = f.x;
            if fall {
                cat.leave_edge(x, SCREEN.surface, [90.; 2]);
            } else {
                assert_eq!(cat.update(now, SCREEN, &[Event::PickedUp]).state, Carried);
                cat.update(now + 50, SCREEN, &[Event::Dropped { x }]);
            }
            now += 60;
            let f = cat.update(now, SCREEN, &[]);
            assert_eq!((f.state, f.x), (Land, x), "{state:?}");
            until(&mut cat, &mut now, Stand);
            until(&mut cat, &mut now, Sit);
            // The plow is still on its way.
            let f = cat.update(now + 1, SCREEN, &[Event::PlowNear]);
            assert_eq!(f.state, Startled, "{state:?}");
        }
    }
}

#[test]
fn an_escape_under_way_survives_a_pause_and_reduced_motion() {
    let refuge = Refuge {
        leap: 700.,
        strokes: 3,
    };
    for reduce in [false, true] {
        let mut cat = alarmed(400., refuge);
        let mut now = 100;
        until(&mut cat, &mut now, Dash);
        let before = cat.update(now + 100, SCREEN, &[Event::Pause]);
        let (state, x, ms) = (before.state, before.x, before.local_ms);
        let after = cat.update(now + 60_000, SCREEN, &[Event::Resume]);
        assert_eq!((state, x, ms), (after.state, after.x, after.local_ms));
        now += 60_000;
        let input = Input {
            reduced: reduce,
            ..SCREEN
        };
        let [mut last, mut states] = [(x, Dash); 2].map(|v| vec![v]);
        for _ in 0..400 {
            now += 10;
            let f = cat.update(now, input, &[]);
            assert!((f.x - last[0].0).abs() < 5.);
            last[0].0 = f.x;
            if states.last().unwrap().1 != f.state {
                states.push((f.x, f.state));
            }
        }
        assert_eq!(
            states.iter().map(|s| s.1).collect::<Vec<_>>(),
            [Dash, Leap, Climb]
        );
        assert!((last[0].0 - refuge.leap).abs() < 1e-6);
    }
}

#[test]
fn losing_the_dock_drops_a_running_cat_but_not_one_on_the_edge() {
    let mut docked = SCREEN;
    docked.surface.dock = Some([200., 1200.]);
    let refuge = Refuge {
        leap: 1100.,
        strokes: 2,
    };
    for (state, expected) in [(Alarm, Land), (Dash, Land), (Leap, Leap), (Climb, Climb)] {
        let mut cat = CatSchedule::new(17, 700., CatTiming::default());
        assert!(cat.update(0, docked, &[]).on_dock);
        let mut now = 10;
        cat.update(now, docked, &[Event::Flee(refuge)]);
        while cat.state != state {
            now += 10;
            cat.update(now, docked, &[]);
        }
        let f = cat.update(now + 10, SCREEN, &[]);
        assert_eq!((f.state, f.on_dock), (expected, false));
    }
}
