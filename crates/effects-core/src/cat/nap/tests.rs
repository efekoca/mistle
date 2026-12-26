use super::*;

const BOX: f64 = 700.;
const IDLE: Input = Input {
    surface: Surface {
        floor: [0., 1500.],
        dock: None,
        turn_margin: REACH,
    },
    reduced: false,
    idle: Some(IdleSample {
        idle_ms: 25_000,
        stale: false,
    }),
};
const WORK: Input = Input { idle: None, ..IDLE };

/// A cat with short rests that always gets up after a yawn, about to lie down at `x`.
fn drowsy(seed: u64, x: f64, facing: Facing) -> CatSchedule {
    let mut timing = CatTiming {
        sit_to_loaf: [1000; 2],
        loaf_to_lie_down: [1000; 2],
        sleep_to_wake: [9000; 2],
        rise_percent: 100,
        ..Default::default()
    };
    for beat in &mut timing.beats {
        beat.states = &[];
        beat.working_states = &[];
    }
    let mut cat = CatSchedule::new(seed, x, timing);
    cat.facing = facing;
    cat.set_box(Some(BOX));
    cat
}

/// Steps until she is in that state. Nothing on the way may move her faster than a leap does.
fn until(cat: &mut CatSchedule, now: &mut Ms, step: Ms, input: Input, state: State) -> Vec<State> {
    let mut seen = vec![cat.state];
    let mut last = {
        let f = cat.update(*now, input, &[]);
        [f.x, f.boxed.map_or(0., |b| b.rise)]
    };
    while cat.state != state {
        *now += step;
        assert!(*now < 900_000, "{state:?} after {seen:?}");
        let f = cat.update(*now, input, &[]);
        let at = [f.x, f.boxed.map_or(0., |b| b.rise)];
        for (i, (a, b)) in at.iter().zip(last).enumerate() {
            let most = 0.32 * step as f64 + 1e-9;
            assert!((a - b).abs() <= most, "{:?} {i} {b} -> {a}", f.state);
        }
        last = at;
        if seen.last() != Some(&f.state) {
            seen.push(f.state);
        }
    }
    seen
}

/// A cat that has chosen the box, and when.
fn sleepy(x: f64, facing: Facing) -> (CatSchedule, Ms) {
    for seed in 0..60 {
        let mut cat = drowsy(seed, x, facing);
        for now in (0..12_000).step_by(20) {
            cat.update(now, IDLE, &[]);
            if cat.nap.sleepy {
                return (cat, now);
            }
        }
    }
    panic!("never chose the box from {x}");
}

fn asleep() -> (CatSchedule, Ms) {
    let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
    until(&mut cat, &mut now, 20, IDLE, Sleep);
    (cat, now)
}

#[test]
fn she_gets_to_the_spot_from_either_side_and_leaps_onto_the_seat() {
    for x in (150..=1150).step_by(19).map(f64::from) {
        for facing in [Facing::Left, Facing::Right] {
            let way = (x - (BOX - LEAP[0])).abs();
            if (SLACK..32.).contains(&way) {
                continue;
            }
            for step in [8, 33] {
                let (mut cat, mut now) = sleepy(x, facing);
                until(&mut cat, &mut now, step, IDLE, Peer);
                assert_eq!(cat.facing, Facing::Right);
                assert!((cat.x - (BOX - LEAP[0])).abs() <= SLACK, "{x} {}", cat.x);
                assert!(!cat.in_box());
                assert_eq!(
                    until(&mut cat, &mut now, step, IDLE, Settle),
                    [Peer, Hop, Settle]
                );
                assert!(cat.in_box());
                assert!((cat.x - BOX - SEAT[0]).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn a_nap_in_the_box_ends_with_a_leap_out_and_a_stretch() {
    for step in [8, 16, 33, 66] {
        let (mut cat, mut now) = sleepy(BOX - 200., Facing::Left);
        until(&mut cat, &mut now, step, IDLE, Settle);
        let went_in = now;
        let seen = until(&mut cat, &mut now, step, IDLE, Sleep);
        assert_eq!(seen, [Settle, Sit, Loaf, LieDown, Sleep]);
        assert!(
            (16_000..32_000).contains(&(now - went_in)),
            "{}",
            now - went_in
        );
        let f = cat.update(now, IDLE, &[]);
        assert_eq!(f.boxed.map(|b| (b.rise, b.behind)), Some((SEAT[1], true)));
        assert_eq!(f.x, BOX + SEAT[0]);
        let seen = until(&mut cat, &mut now, step, IDLE, Stretch);
        assert_eq!(seen, [Sleep, WakeUp, Yawn, HopOut, Stand, Stretch]);
        let f = cat.update(now, IDLE, &[]);
        assert_eq!((f.boxed, f.facing), (None, Facing::Right));
        assert!((f.x - BOX - LEAP[1]).abs() < 1e-9);
    }
}

#[test]
fn she_crosses_the_front_of_the_box_in_the_air() {
    let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
    until(&mut cat, &mut now, 10, IDLE, Peer);
    let mut sides = Vec::new();
    while cat.state != Stretch {
        now += 1;
        let f = cat.update(now, IDLE, &[]);
        let Some(b) = f.boxed else { continue };
        assert!((0. ..=1.).contains(&b.within) && b.rise >= 0.);
        if sides.last().is_none_or(|&(behind, _)| behind != b.behind) {
            sides.push((b.behind, b.rise));
        }
    }
    let [(false, start), (true, inwards), (false, outwards)] = sides[..] else {
        panic!("{sides:?}");
    };
    assert_eq!(start, 0.);
    assert!(inwards > 30. && outwards > 30., "{inwards} {outwards}");
}

#[test]
fn about_every_third_nap_is_in_the_box() {
    let naps = 600;
    let chosen = (0..naps)
        .filter(|&seed| {
            let mut cat = drowsy(seed, BOX - 200., Facing::Right);
            let mut now = 0;
            while cat.state != LieDown && !cat.nap.sleepy {
                now += 50;
                cat.update(now, IDLE, &[]);
            }
            cat.nap.sleepy
        })
        .count();
    assert!((160..240).contains(&chosen), "{chosen} of {naps}");
}

#[test]
fn she_lies_down_where_she_is_if_the_box_is_no_use() {
    let narrow = |floor| Input {
        surface: Surface {
            floor,
            ..IDLE.surface
        },
        ..IDLE
    };
    let reduced = Input {
        reduced: true,
        ..IDLE
    };
    let free = [f64::NEG_INFINITY, f64::INFINITY];
    let x = BOX - 200.;
    for (x, input, limits, near) in [
        (x, WORK, free, Some(BOX)),
        (x, reduced, free, Some(BOX)),
        (x, IDLE, free, None),
        // No room to land or to leap in.
        (x, narrow([0., BOX + 100.]), free, Some(BOX)),
        (BOX + 200., narrow([BOX - 120., 1500.]), free, Some(BOX)),
        // A heavy ball in the way.
        (x, IDLE, [f64::NEG_INFINITY, BOX - 120.], Some(BOX)),
        (BOX + 200., IDLE, [BOX + 60., f64::INFINITY], Some(BOX)),
        (x, IDLE, [f64::NEG_INFINITY, BOX + 80.], Some(BOX)),
        // Too far, and too close for whole steps.
        (BOX + 700., IDLE, free, Some(BOX)),
        (BOX - LEAP[0] - 25., IDLE, free, Some(BOX)),
    ] {
        for seed in 0..12 {
            let mut cat = drowsy(seed, x, Facing::Right);
            cat.set_box(near);
            cat.set_limits(limits);
            let mut now = 0;
            until(&mut cat, &mut now, 50, input, LieDown);
            assert!((cat.x - x).abs() < 1e-9);
        }
    }
}

#[test]
fn a_user_who_is_back_at_work_keeps_her_out_of_the_box() {
    for walking in [false, true] {
        let (mut cat, mut now) = sleepy(BOX - 400., Facing::Right);
        if walking {
            until(&mut cat, &mut now, 20, IDLE, Walk);
        }
        until(&mut cat, &mut now, 20, WORK, Sit);
        until(&mut cat, &mut now, 20, WORK, Loaf);
        assert!(!cat.nap.sleepy && !cat.in_box());
        assert_eq!(
            until(&mut cat, &mut now, 20, WORK, Sleep),
            [Loaf, LieDown, Sleep]
        );
    }
}

#[test]
fn a_box_that_moves_before_her_eyes_startles_her() {
    for x in [None, Some(BOX + 60.)] {
        let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
        until(&mut cat, &mut now, 20, IDLE, Peer);
        cat.set_box(x);
        let seen = until(&mut cat, &mut now, 20, IDLE, Sit);
        assert_eq!(seen, [Peer, Startled, Sit]);
        assert!(!cat.in_box() && !cat.nap.sleepy);
    }
}

#[test]
fn she_rides_along_in_the_box() {
    let (mut cat, now) = asleep();
    for (i, x) in [BOX + 1., BOX + 300., 80.].into_iter().enumerate() {
        cat.set_box(Some(x));
        let f = cat.update(now + i as Ms, IDLE, &[Event::SupportLowered]);
        assert_eq!((f.state, f.x), (Sleep, x + SEAT[0]));
    }
    // The Dock under it comes and goes.
    let docked = Input {
        surface: Surface {
            dock: Some([20., 900.]),
            ..IDLE.surface
        },
        ..IDLE
    };
    assert!(cat.update(now + 10, docked, &[]).on_dock);
    let f = cat.update(now + 20, IDLE, &[]);
    assert_eq!((f.state, f.on_dock, f.x), (Sleep, false, 80. + SEAT[0]));
}

fn drop(cat: &mut CatSchedule, now: Ms, x: f64, over: bool) {
    cat.update(now, IDLE, &[Event::PickedUp]);
    assert!(!cat.in_box());
    cat.hold_over_box(over);
    cat.update(now + 900, IDLE, &[Event::Dropped { x }]);
    assert_eq!((cat.state, cat.in_box()), (Land, over));
}

#[test]
fn let_go_over_the_box_she_settles_in_it_facing_the_way_out() {
    for facing in [Facing::Left, Facing::Right] {
        let mut cat = drowsy(3, 300., facing);
        cat.update(0, IDLE, &[]);
        drop(&mut cat, 100, BOX - 20., true);
        assert_eq!(cat.x, BOX + SEAT[0]);
        let mut now = 1000;
        let seen = until(&mut cat, &mut now, 20, IDLE, Sleep);
        let (mut turn, plain) = (vec![Land, Stand], vec![Land, Stand, StandToSit]);
        turn.extend([Turn, Stand, StandToSit]);
        let mut path = if facing == Facing::Left { turn } else { plain };
        path.extend([Sit, Loaf, LieDown, Sleep]);
        assert_eq!((seen, cat.facing), (path, Facing::Right));
        assert_eq!(cat.x, BOX + SEAT[0]);
        // Out of the box again, and down beside it.
        drop(&mut cat, now, BOX - 20., false);
        assert_eq!(cat.x, BOX - 20.);
    }
}

#[test]
fn a_box_without_a_way_out_keeps_her() {
    let narrow = Input {
        surface: Surface {
            floor: [0., BOX + 100.],
            ..IDLE.surface
        },
        ..IDLE
    };
    let (mut cat, mut now) = asleep();
    for _ in 0..3 {
        until(&mut cat, &mut now, 50, narrow, Yawn);
        let seen = until(&mut cat, &mut now, 50, narrow, Sleep);
        assert_eq!(seen, [Yawn, Sit, Loaf, LieDown, Sleep]);
        assert!(cat.hurry_out().is_none());
        cat.update(now, narrow, &[Event::LeaveBox]);
        assert_eq!(cat.state, Sleep);
    }
    until(&mut cat, &mut now, 50, IDLE, HopOut);
}

#[test]
fn before_the_plow_she_is_out_as_soon_as_promised() {
    let plow = [Event::PlowPassing(true), Event::LeaveBox];
    for from in [Settle, Sit, Loaf, LieDown, Sleep, WakeUp, Yawn, Petted] {
        for facing in [Facing::Right, Facing::Left] {
            let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
            until(&mut cat, &mut now, 20, IDLE, Settle);
            if from == Petted {
                until(&mut cat, &mut now, 20, IDLE, Loaf);
                cat.update(now, IDLE, &[Event::Petted]);
            } else {
                until(&mut cat, &mut now, 20, IDLE, from);
            }
            now += 120;
            cat.update(now, IDLE, &[]);
            cat.facing = facing;
            let (x, ms) = cat.hurry_out().unwrap();
            assert_eq!(x, BOX + LEAP[1]);
            cat.update(now, IDLE, &plow);
            assert_eq!(cat.hurry_out(), None);
            let before = cat.update(now + ms - 1, IDLE, &[Event::PlowNear]);
            assert_eq!(before.state, HopOut, "{from:?} {facing:?}");
            let f = cat.update(now + ms, IDLE, &[]);
            assert_eq!((f.state, f.boxed), (Stand, None), "{from:?} {facing:?}");
            assert!((f.x - x).abs() < 1e-9);
        }
    }
}

#[test]
fn a_hurried_leap_shows_every_pose_but_the_wiggle() {
    let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
    until(&mut cat, &mut now, 20, IDLE, Settle);
    until(&mut cat, &mut now, 20, IDLE, Sit);
    cat.update(now, IDLE, &[Event::LeaveBox]);
    let mut last = 0.;
    while cat.state == HopOut {
        let ms = cat.update(now, IDLE, &[]).local_ms;
        let cut = last < LOWERED as f64 && ms >= WIGGLED as f64;
        assert!((0. ..=2.).contains(&(ms - last)) || cut, "{last} -> {ms}");
        last = ms;
        now += 1;
        cat.update(now, IDLE, &[]);
    }
    assert!(last > 3840.);
}

#[test]
fn in_the_box_she_leaves_balls_and_visitors_alone() {
    let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
    until(&mut cat, &mut now, 20, IDLE, Settle);
    until(&mut cat, &mut now, 20, IDLE, Sit);
    let ball = Ball {
        id: 7,
        x: BOX + 40.,
        radius: 8.,
        speed: 80.,
        user_thrown: true,
    };
    let f = cat.update(now, IDLE, &[Event::BallNear(ball), Event::FallingSnow]);
    assert_eq!((f.state, f.beat), (Sit, None));
    assert!(cat.target().is_none() && cat.seat().is_none());
    assert!(!cat.can_startle(BOX + 40., false));
    // A hit still makes her jump, but on the spot.
    let hit = Event::BallContact {
        id: 7,
        speed: 400.,
        rear: true,
    };
    let f = cat.update(now, IDLE, &[hit]);
    assert_eq!((f.state, f.root_scale), (Startled, 0.));
    let seen = until(&mut cat, &mut now, 20, IDLE, Loaf);
    assert_eq!(seen, [Startled, Shake, Sit, Loaf]);
    assert_eq!(cat.facing, Facing::Right);
}

#[test]
fn the_same_nap_at_any_frame_rate() {
    let run = |step: usize| {
        let (mut cat, start) = sleepy(BOX - 300., Facing::Left);
        (start..start + 90_000)
            .step_by(step)
            .map(|now| {
                let f = cat.update(now, IDLE, &[]);
                (f.state, f.x, f.boxed)
            })
            .step_by(660 / step)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(11), run(66));
}
