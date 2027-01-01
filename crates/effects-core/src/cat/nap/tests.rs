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
pub(super) const WORK: Input = Input { idle: None, ..IDLE };

/// A cat with short rests that always gets up after a yawn, about to lie down at `x`.
pub(super) fn drowsy(seed: u64, x: f64, facing: Facing) -> CatSchedule {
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
    cat.set_box(Some(BOX), true);
    cat
}

/// Steps until she is in that state. Nothing on the way may move her faster than a leap does.
pub(super) fn until(
    cat: &mut CatSchedule,
    now: &mut Ms,
    step: Ms,
    input: Input,
    state: State,
) -> Vec<State> {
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
fn close_to_the_box_she_lies_down_nowhere_else() {
    for x in (100..=1150).step_by(50).map(f64::from) {
        for input in [IDLE, WORK] {
            let (mut cat, mut now) = (drowsy(x as u64, x, Facing::Right), 0);
            let seen = until(&mut cat, &mut now, 20, input, Settle);
            assert!(!seen.contains(&Loaf), "{x} {seen:?}");
        }
    }
}

#[test]
fn stroked_beside_the_box_she_sits_until_she_goes_there() {
    for (near, next) in [(Some(BOX), Sit), (None, Loaf)] {
        let mut cat = drowsy(3, BOX - 200., Facing::Right);
        cat.timing.loaf_percent = 100;
        cat.set_box(near, near.is_some());
        cat.update(0, WORK, &[Event::Petted]);
        let mut now = 0;
        let seen = until(&mut cat, &mut now, 20, WORK, next);
        assert_eq!(seen, [Petted, next]);
        let sleeps = until(&mut cat, &mut now, 20, WORK, Sleep);
        assert_eq!(cat.in_box(), near.is_some(), "{sleeps:?}");
    }
}

/// A cat that has further to go to the box.
fn far_off(seed: u64) -> CatSchedule {
    let [x, base] = [100., 1000.];
    let mut cat = drowsy(seed, x, Facing::Right);
    cat.set_box(Some(base), true);
    assert!(cat.to_spot().is_none());
    cat.nap.offer = Trip::plan([1500., 982.], None, x, [base, 982.], 1.);
    cat
}

#[test]
fn about_every_third_nap_is_in_a_box_further_off() {
    let naps = 600;
    let chosen = (0..naps)
        .filter(|&seed| {
            let (mut cat, mut now) = (far_off(seed), 0);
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
            cat.set_box(near, true);
            cat.set_limits(limits);
            let mut now = 0;
            until(&mut cat, &mut now, 50, input, LieDown);
            assert!((cat.x - x).abs() < 1e-9);
        }
    }
}

#[test]
fn a_busy_user_does_not_keep_her_out_of_the_box() {
    // She still wears the snow of a long sit beside a busy hand.
    for snow in [false, true] {
        for seed in 0..12 {
            let (mut cat, mut now) = (drowsy(seed, BOX - 300., Facing::Left), 0);
            let snowfall = snow.then_some(Event::SnowAccumulated);
            cat.update(now, WORK, snowfall.as_slice());
            let seen = until(&mut cat, &mut now, 20, WORK, Sleep);
            assert_eq!((cat.in_box(), seen.contains(&Shake)), (true, snow));
        }
    }
}

#[test]
fn a_box_put_down_beside_her_gets_her_up_after_her_nap() {
    let (mut cat, mut now) = (drowsy(7, BOX - 300., Facing::Right), 0);
    cat.set_box(None, false);
    until(&mut cat, &mut now, 20, WORK, Sleep);
    let slept = now;
    cat.set_box(Some(BOX), true);
    until(&mut cat, &mut now, 20, WORK, WakeUp);
    assert!((now - slept).abs_diff(9000) <= 20);
    until(&mut cat, &mut now, 20, WORK, Settle);
}

/// A cat asleep far from the box beside a busy user, and since when.
fn asleep_at_work(seed: u64, snow: bool) -> Option<(CatSchedule, Ms)> {
    let (mut cat, mut now) = (far_off(seed), 0);
    until(&mut cat, &mut now, 20, WORK, Sleep);
    let snowfall = snow.then_some(Event::SnowAccumulated);
    cat.update(now, WORK, snowfall.as_slice());
    (!cat.in_box()).then_some((cat, now))
}

#[test]
fn a_nap_that_a_busy_user_makes_last_goes_on_in_the_box() {
    for snow in [false, true] {
        let (mut first, mut all) = (0, 0);
        for seed in 0..240 {
            let Some((mut cat, mut now)) = asleep_at_work(seed, snow) else {
                continue;
            };
            let slept = now;
            assert_eq!(until(&mut cat, &mut now, 20, WORK, WakeUp), [Sleep, WakeUp]);
            // One nap of nine seconds after the other.
            let naps = (now - slept + 100) / 9000;
            assert!((now - slept).abs_diff(naps * 9000) <= 20 * naps, "{naps}");
            all += 1;
            first += u32::from(naps == 1);
            let mut seen = until(&mut cat, &mut now, 20, WORK, Settle);
            seen.retain(|state| !matches!(state, Sit | Stand | Walk));
            let mut way = vec![WakeUp, Shake, Yawn, SitToStand, Start, Peer, Hop, Settle];
            way.retain(|&state| snow || state != Shake);
            assert_eq!(seen, way);
            until(&mut cat, &mut now, 20, WORK, Sleep);
            // There she sleeps on until the user has a break.
            now += 3_600_000;
            let f = cat.update(now, WORK, &[]);
            assert_eq!((f.state, f.next_change_ms), (Sleep, None));
            assert!(cat.in_box());
            assert_eq!(cat.update(now + 20, IDLE, &[]).state, WakeUp);
        }
        assert!((all / 4..all / 2).contains(&first), "{first} of {all}");
    }
}

#[test]
fn a_break_wakes_her_with_a_box_around_too() {
    for seed in 0..40 {
        let Some((mut cat, now)) = asleep_at_work(seed, false) else {
            continue;
        };
        if cat.update(now + 9010, WORK, &[]).state == Sleep {
            assert_eq!(cat.update(now + 9030, IDLE, &[]).state, WakeUp);
            assert!(!cat.nap.sleepy);
        }
    }
}

#[test]
fn beside_a_busy_user_she_gets_up_for_nothing_but_the_box() {
    let reduced = Input {
        reduced: true,
        ..WORK
    };
    let free = [f64::NEG_INFINITY, f64::INFINITY];
    for (input, near, limits) in [
        (WORK, None, free),
        (reduced, Some(BOX), free),
        (WORK, Some(BOX), [f64::NEG_INFINITY, BOX - 120.]),
    ] {
        let mut cat = drowsy(7, BOX - 200., Facing::Right);
        cat.set_box(near, true);
        cat.set_limits(limits);
        let mut now = 0;
        until(&mut cat, &mut now, 20, input, Sleep);
        for _ in 0..1200 {
            now += 500;
            assert_eq!(cat.update(now, input, &[]).state, Sleep);
        }
        let quiet = Input {
            idle: IDLE.idle,
            ..input
        };
        assert_eq!(cat.update(now + 20, quiet, &[]).state, WakeUp);
    }
}

#[test]
fn a_user_who_is_back_at_work_does_not_stop_her_on_the_way() {
    for state in [Sit, Walk, Peer, Hop] {
        let (mut cat, mut now) = sleepy(BOX - 400., Facing::Right);
        until(&mut cat, &mut now, 20, IDLE, state);
        until(&mut cat, &mut now, 20, WORK, Sleep);
        assert!(cat.in_box(), "{state:?}");
    }
}

#[test]
fn a_box_that_is_put_away_or_reduce_motion_stops_her_on_the_way() {
    let reduced = |input| Input {
        reduced: true,
        ..input
    };
    for (there, input) in [
        (false, IDLE),
        (false, WORK),
        (true, reduced(IDLE)),
        (true, reduced(WORK)),
    ] {
        let (mut cat, mut now) = sleepy(BOX - 500., Facing::Right);
        until(&mut cat, &mut now, 20, IDLE, Walk);
        let x = cat.x;
        cat.set_box(there.then_some(BOX), there);
        let seen = until(&mut cat, &mut now, 20, input, Sit);
        assert_eq!(seen, [Walk, Stop, Stand, StandToSit, Sit]);
        assert!(cat.x - x <= 2. * cat.timing.cycle_distance, "{}", cat.x - x);
    }
}

#[test]
fn a_visitor_the_plow_or_reduce_motion_stops_her_before_she_leaps() {
    for (reduced, event) in [
        (true, None),
        (false, Some(Event::HesperStart)),
        (false, Some(Event::PlowPassing(true))),
    ] {
        let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
        until(&mut cat, &mut now, 20, IDLE, Peer);
        let input = Input { reduced, ..IDLE };
        now += 500;
        let f = cat.update(now, input, event.as_slice());
        assert_eq!(f.state, Stand);
        let seen = until(&mut cat, &mut now, 20, input, Sit);
        assert_eq!(seen[..2], [Stand, StandToSit]);
        assert!(!cat.in_box() && !cat.nap.sleepy);
    }
}

#[test]
fn a_box_that_moves_before_her_eyes_startles_her() {
    // Within her reach it can still be too close to the end of the ground to get out again.
    let narrow = Input {
        surface: Surface {
            floor: [0., BOX + 120.],
            ..IDLE.surface
        },
        ..IDLE
    };
    for (x, input) in [
        (None, IDLE),
        (Some(BOX + 60.), IDLE),
        (Some(BOX + 14.), narrow),
    ] {
        let (mut cat, mut now) = sleepy(BOX - 200., Facing::Right);
        until(&mut cat, &mut now, 20, IDLE, Peer);
        cat.set_box(x, true);
        let seen = until(&mut cat, &mut now, 20, input, Sit);
        assert_eq!(seen, [Peer, Startled, Sit]);
        assert!(!cat.in_box() && !cat.nap.sleepy);
    }
}

#[test]
fn she_rides_along_in_the_box() {
    let (mut cat, now) = asleep();
    for (i, x) in [BOX + 1., BOX + 300., 80.].into_iter().enumerate() {
        cat.set_box(Some(x), true);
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
    let (mut cat, mut now) = asleep();
    for _ in 0..3 {
        until(&mut cat, &mut now, 50, narrow(), Yawn);
        let seen = until(&mut cat, &mut now, 50, narrow(), Sleep);
        assert_eq!(seen, [Yawn, Sit, Loaf, LieDown, Sleep]);
    }
    until(&mut cat, &mut now, 50, IDLE, HopOut);
}

/// An edge that far from her seat.
fn refuge(way: f64) -> Refuge {
    Refuge {
        leap: BOX + SEAT[0] + way,
        reach: 90.,
        side: Facing::Right,
        strokes: 2,
        drop: None,
        boxed: true,
    }
}

/// Off to it, and how long she said that takes.
fn flee(cat: &mut CatSchedule, now: Ms, way: f64) -> [Ms; 2] {
    let refuge = refuge(way);
    let ms = cat.escape_ms(refuge).unwrap();
    let f = cat.update(now, IDLE, &[Event::PlowPassing(true), Event::Flee(refuge)]);
    assert_eq!((f.state, f.x), (Alarm, BOX + SEAT[0]));
    ms
}

#[test]
fn before_the_plow_she_leaps_out_into_her_run_as_soon_as_promised() {
    for from in [Settle, Sit, Loaf, LieDown, Sleep, WakeUp, Yawn, Petted] {
        for facing in [Facing::Right, Facing::Left] {
            for way in [116., 160., 208., 250., 520.] {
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
                let [alarm, run] = flee(&mut cat, now, way);
                now += alarm;
                assert!(!cat.update(now - 1, IDLE, &[]).bursts);
                let f = cat.update(now, IDLE, &[]);
                assert_eq!((f.state, f.bursts, f.x), (Dash, true, BOX + SEAT[0]));
                assert_eq!(f.boxed.map(|b| (b.rise, b.behind)), Some((SEAT[1], true)));
                let f = cat.update(now + run, IDLE, &[]);
                assert_eq!((f.state, f.stage, f.boxed), (Climb, Stage::Hold, None));
                assert!((f.x - BOX - SEAT[0] - way).abs() < 1e-9, "{from:?} {way}");
            }
        }
    }
}

#[test]
fn her_run_crosses_the_front_of_the_box_in_the_air_and_never_stops() {
    for way in [116., 160., 208., 520.] {
        let (mut cat, mut now) = asleep();
        now += flee(&mut cat, now, way)[0];
        let (mut x, mut rise) = (BOX + SEAT[0], SEAT[1]);
        let (mut sides, mut landed) = (vec![], None);
        for ms in 0.. {
            let f = cat.update(now + ms, IDLE, &[]);
            if f.state != Dash {
                break;
            }
            let (by, up) = (f.x - x, f.boxed.map_or(0., |b| b.rise) - rise);
            // She gets off the cushion first, and from there on every bit takes her on.
            assert!(
                by == 0. && ms <= 185 || (0.19..0.42).contains(&by),
                "{ms} {by}"
            );
            assert!(up.abs() < 0.25, "{ms} {up}");
            (x, rise) = (x + by, rise + up);
            match f.boxed {
                Some(b) if sides.last().is_none_or(|&(behind, _)| behind != b.behind) => {
                    sides.push((b.behind, rise));
                }
                None if landed.is_none() => landed = Some(ms),
                _ => {}
            }
        }
        assert_eq!(landed, Some(535));
        let [(true, _), (false, over)] = sides[..] else {
            panic!("{sides:?}");
        };
        assert!(over > 25., "{over}");
    }
}

#[test]
fn a_box_that_is_moved_under_her_paws_keeps_her() {
    let (mut cat, now) = asleep();
    let [alarm, _] = flee(&mut cat, now, 160.);
    cat.set_box(Some(BOX + 300.), true);
    let f = cat.update(now + alarm, IDLE, &[]);
    assert_eq!(
        (f.state, f.x, f.root_scale),
        (Startled, BOX + 300. + SEAT[0], 0.)
    );
    assert!(cat.in_box());
}

#[test]
fn she_stays_in_a_box_that_is_held() {
    let (mut cat, mut now) = asleep();
    cat.set_box(Some(BOX), false);
    assert_eq!(cat.escape_ms(refuge(160.)), None);
    until(&mut cat, &mut now, 20, IDLE, Yawn);
    let seen = until(&mut cat, &mut now, 20, IDLE, Sleep);
    assert_eq!(seen, [Yawn, Sit, Loaf, LieDown, Sleep]);
    cat.set_box(Some(BOX), true);
    assert!(cat.escape_ms(refuge(160.)).is_some());
    until(&mut cat, &mut now, 20, IDLE, HopOut);
}

/// A cat that many milliseconds into a leap over the rim, or into getting ready for it.
fn leaping(state: State, ms: Ms) -> (CatSchedule, Ms) {
    let (mut cat, mut now) = if state == Hop {
        sleepy(BOX - 200., Facing::Right)
    } else {
        asleep()
    };
    if matches!(state, Alarm | Dash) {
        flee(&mut cat, now, 160.);
    }
    until(&mut cat, &mut now, 1, IDLE, state);
    cat.update(now + ms, IDLE, &[]);
    assert_eq!(cat.state, state);
    (cat, now + ms)
}

#[test]
fn taken_up_before_she_leaps_the_box_startles_her() {
    for (state, ms) in [(Hop, 1000), (HopOut, 2200), (Alarm, 300), (Dash, 150)] {
        let (mut cat, now) = leaping(state, ms);
        let x = cat.x;
        cat.set_box(Some(BOX), false);
        let f = cat.update(now + 1, IDLE, &[]);
        assert_eq!((f.state, f.x, f.root_scale), (Startled, x, 0.), "{state:?}");
        assert_eq!(cat.in_box(), state != Hop);
        let seen = until(&mut cat, &mut (now + 1), 20, IDLE, Sit);
        assert_eq!(seen, [Startled, Sit]);
    }
}

/// Ground that ends so soon after the box that she wouldn't get out of it.
fn narrow() -> Input {
    let floor = [0., BOX + 110.];
    let surface = Surface {
        floor,
        ..IDLE.surface
    };
    Input { surface, ..IDLE }
}

#[test]
fn she_does_not_leap_into_a_box_that_she_would_not_get_out_of() {
    let reduced = Input {
        reduced: true,
        ..IDLE
    };
    for input in [narrow(), reduced] {
        for ms in [100, 1050] {
            let (mut cat, now) = leaping(Hop, ms);
            let x = cat.x;
            let f = cat.update(now + 5, input, &[]);
            assert_eq!((f.state, f.x), (Stand, x));
            assert!(!cat.in_box());
            let seen = until(&mut cat, &mut (now + 5), 20, input, Sleep);
            assert_eq!(seen, [Stand, StandToSit, Sit, Loaf, LieDown, Sleep]);
        }
        let (mut cat, now) = leaping(Hop, 1070);
        until(&mut cat, &mut { now }, 20, input, Settle);
        assert!(cat.in_box());
    }
}

#[test]
fn a_dock_that_comes_up_to_her_before_she_leaps_pushes_her_along() {
    let (mut cat, now) = leaping(Hop, 400);
    let x = cat.x;
    let docked = |end| Input {
        surface: Surface {
            dock: Some([100., end]),
            ..IDLE.surface
        },
        ..IDLE
    };
    cat.update(now, docked(x - 60.), &[]);
    assert_eq!(cat.state, Hop);
    let f = cat.update(now + 20, docked(x + 4.), &[]);
    assert_eq!((f.state, f.x, f.on_dock), (Stand, x + 4. + NOSE, false));
}

#[test]
fn with_no_ground_left_beyond_the_box_she_stays_in_it() {
    // Even in the last frame before her paws leave it.
    for ms in [100, 2285] {
        let (mut cat, now) = leaping(HopOut, ms);
        let f = cat.update(now + 4, narrow(), &[]);
        assert_eq!((f.state, f.x), (Startled, BOX + SEAT[0]));
        assert!(cat.in_box());
    }
}

#[test]
fn in_the_air_she_carries_on_without_the_box() {
    for (state, ms, next) in [
        (Hop, 1070, Settle),
        (HopOut, 2300, Stand),
        (Dash, 200, Leap),
    ] {
        let (mut cat, mut now) = leaping(state, ms);
        assert!(cat.over_rim());
        cat.set_box(Some(BOX), false);
        let seen = until(&mut cat, &mut now, 20, IDLE, next);
        assert_eq!(seen, [state, next]);
        assert_eq!(cat.in_box(), state == Hop);
    }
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
