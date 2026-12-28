use super::*;
use crate::cat::Cue::SwapFacing;

const SCREEN: Input = Input {
    surface: Surface {
        floor: [0., 1500.],
        dock: None,
        turn_margin: 48.,
    },
    ..IDLE
};

/// An edge to leap at from there, for a cat at `from`.
fn at(from: f64, leap: f64, strokes: u8) -> Refuge {
    Refuge {
        leap,
        reach: 90.,
        side: if leap < from {
            Facing::Left
        } else {
            Facing::Right
        },
        strokes,
        drop: None,
        boxed: false,
    }
}

#[test]
fn a_full_coat_still_needs_a_shake_if_the_edge_goes_before_she_runs() {
    let mut c = CatSchedule::new(17, 400., CatTiming::default());
    c.update(0, WORK, &[Event::SnowAccumulated]);
    let plow = [Event::PlowPassing(true), Event::Flee(at(400., 700., 2))];
    assert_eq!(c.update(100, SCREEN, &plow).state, Alarm);
    c.leave_edge(400., SCREEN.surface, [0.; 2]);
    c.update(120, SCREEN, &[Event::PlowPassing(false)]);
    let mut now = 120;
    until(&mut c, &mut now, Shake);
}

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
            let refuge = at(from, from + sign * way, 3);
            if refuge.strain(from).is_none() {
                assert!(
                    (6. ..62.).contains(&way) || (112. ..131.).contains(&way),
                    "{way}"
                );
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
fn beside_the_edge_it_springs_from_its_coil() {
    for (side, turn) in [(Facing::Right, 0), (Facing::Left, 400)] {
        let refuge = Refuge {
            side,
            ..at(400., 400., 2)
        };
        let mut probe = CatSchedule::new(17, 400., CatTiming::default());
        probe.update(0, SCREEN, &[]);
        let up = 400 + 2 * STROKE_MS;
        assert_eq!(probe.escape_ms(refuge), Some([500 + turn, up]));

        let mut cat = alarmed(400., refuge);
        let mut now = 100;
        assert_eq!(until(&mut cat, &mut now, Leap), (400., 0.));
        assert_eq!((now, cat.facing), (600 + turn, side));
        assert!(cat.update(now, SCREEN, &[]).close);
        until(&mut cat, &mut now, Climb);
        assert_eq!(now, 1000 + turn);
    }
    // One that has run there leaps on the run.
    let mut cat = alarmed(400., at(400., 700., 2));
    let mut now = 100;
    until(&mut cat, &mut now, Leap);
    assert!(!cat.update(now, SCREEN, &[]).close);
}

#[test]
fn pushing_a_nearby_ball_does_not_shorten_the_next_running_leap() {
    let (mut cat, mut now) = shoving(100);
    assert!(cat.update(now, WORK, &[]).close);
    now += 6000;
    cat.update(
        now,
        SCREEN,
        &[Event::PlowPassing(true), Event::Flee(at(500., 800., 2))],
    );
    until(&mut cat, &mut now, Dash);
    until(&mut cat, &mut now, Leap);
    assert!(!cat.update(now, SCREEN, &[]).close);
}

/// The run off the end of a Dock at 900, `ahead` of the cat, to an edge `beyond` that end.
fn dive(ahead: f64, beyond: f64, height: f64) -> (Input, CatSchedule, Refuge) {
    let mut docked = SCREEN;
    docked.surface.dock = Some([100., 900.]);
    let refuge = Refuge {
        leap: 900. + beyond,
        reach: 90.,
        side: Facing::Right,
        strokes: 2,
        drop: Some(Drop { end: 900., height }),
        boxed: false,
    };
    let mut cat = CatSchedule::new(17, 900. - ahead, CatTiming::default());
    assert!(cat.update(0, docked, &[]).on_dock);
    (docked, cat, refuge)
}

#[test]
fn it_jumps_off_the_end_of_the_dock_without_breaking_its_run() {
    let (mut ways, mut tried) = (0, 0);
    for height in [30., 48., 66., 85., 110.] {
        for ahead in (40..700).step_by(13).map(f64::from) {
            for beyond in (86..400).step_by(29).map(f64::from) {
                let (docked, mut cat, refuge) = dive(ahead, beyond, height);
                tried += 1;
                let Some([alarm, run]) = cat.escape_ms(refuge) else {
                    continue;
                };
                ways += 1;
                let dive = refuge.dive(900. - ahead).unwrap();
                let at = |x: f64| dive.at(x).map_or(height, |fall| fall.height);
                cat.update(0, docked, &[Event::Flee(refuge)]);
                let (mut now, mut path) = (0, vec![]);
                while cat.state != Leap {
                    now += 5;
                    let f = cat.update(now, docked, &[]);
                    assert!(matches!(f.state, Alarm | Dash | Leap), "{:?}", f.state);
                    if f.state == Dash {
                        path.push((f.x, dive.at(f.x)));
                    }
                }
                assert!((alarm..alarm + 5).contains(&(now - path.len() as Ms * 5)));
                assert!((cat.x - refuge.leap).abs() < 1e-6);
                let left = alarm + run - 400 - 2 * STROKE_MS;
                assert!((left..left + 5).contains(&now), "{now} {left}");

                assert_eq!(at(path[0].0), height);
                // Level again before the leap.
                let last = path.last().unwrap().1;
                assert!(last.is_none_or(|fall| fall.height == 0. && fall.pitch < 0.02));
                let start = path.iter().find(|(_, fall)| fall.is_some()).unwrap().0;
                let off = path.iter().find(|(_, fall)| fall.is_some_and(|f| f.flying));
                for w in path.windows(3) {
                    let [a, b, c] = [w[0], w[1], w[2]];
                    // As fast as in the bounds before and after it.
                    assert!((0. ..2.1).contains(&(c.0 - b.0)), "{} -> {}", b.0, c.0);
                    let [Some(p), Some(q), Some(r)] = [a.1, b.1, c.1] else {
                        continue;
                    };
                    assert!((r.pitch - q.pitch).abs() < 0.03);
                    if p.flying && q.flying && r.flying {
                        let bend = r.height - 2. * q.height + p.height;
                        assert!((bend + 1800. * 25e-6).abs() < 5e-3, "{bend}");
                    } else if !r.flying && !q.flying {
                        assert!(r.height == 0. || r.height == height);
                    }
                    // It has its hind paws past the end before they come below that.
                    let heel = start + b.0 - off.unwrap().0;
                    assert!(q.height > height - 4.5 || heel > 896.5, "{heel} {q:?}");
                }
            }
        }
    }
    assert!(10 * ways > 9 * tried, "{ways} of {tried}");
}

#[test]
fn a_dock_that_goes_away_only_stops_the_cat_before_it_jumps_off() {
    for dived in [false, true] {
        let (docked, mut cat, refuge) = dive(300., 150., 66.);
        cat.update(0, docked, &[Event::Flee(refuge)]);
        let mut now = 0;
        while cat.state != Dash || cat.diving() != dived {
            now += 10;
            cat.update(now, docked, &[]);
        }
        let f = cat.update(now + 10, SCREEN, &[]);
        assert_eq!(f.state, if dived { Dash } else { Land });
        if dived {
            let (x, _) = until(&mut cat, &mut now, Leap);
            assert!((x - refuge.leap).abs() < 1e-6);
        }
    }
}

/// Up on an edge 90 points past the leap, on its way down again from there.
fn descending(cat: &mut CatSchedule, now: &mut Ms, refuge: Refuge) -> f64 {
    until(cat, now, Climb);
    *now += STROKE_MS * Ms::from(refuge.strokes);
    assert_eq!(cat.update(*now, SCREEN, &[]).stage, Stage::Hold);
    let edge = refuge.leap + cat.facing.sign() * 90.;
    cat.climb_down(edge, edge - cat.facing.sign() * 52., SCREEN.surface);
    edge
}

#[test]
fn it_slides_down_and_lands_on_its_feet_facing_away_from_the_edge() {
    for strokes in 1..=3 {
        for (from, leap) in [(400., 800.), (900., 500.)] {
            let refuge = at(from, leap, strokes);
            let mut cat = alarmed(from, refuge);
            let mut now = 100;
            let edge = descending(&mut cat, &mut now, refuge);
            let side = cat.facing;
            let land = edge - side.sign() * 52.;
            // It slides for longer from further up, but through the same poses.
            let slide = now;
            let mut last = -1.;
            while cat.state == Climb {
                let f = cat.update(now, SCREEN, &[]);
                assert!((f.stage, f.x) == (Stage::Exit, land) || f.state == Alight);
                assert!(f.state == Alight || f.local_ms > last && f.local_ms < SLIDE_MS as f64);
                last = f.local_ms;
                now += 1;
            }
            assert_eq!(now - 1 - slide, 320 + 160 * Ms::from(strokes));
            let jump = now - 1;
            let mut turned = 0;
            last = 0.;
            loop {
                let f = cat.update(now, SCREEN, &[]);
                turned += f.events.iter().filter(|e| e.cue == SwapFacing).count();
                if f.state == Stand {
                    break;
                }
                assert!(f.state == Alight && f.x == land && f.local_ms > last);
                assert_eq!(f.facing == side, f.local_ms < 230., "{}", f.local_ms);
                last = f.local_ms;
                now += 1;
            }
            assert_eq!((now - jump, turned), (920, 1));
            assert_eq!(cat.facing.sign(), -side.sign());
            until(&mut cat, &mut now, StandToSit);
        }
    }
}

/// How long after the start of its state the cat gets to these points of the clip.
fn reaches<const N: usize>(cat: &mut CatSchedule, now: &mut Ms, clip: [Ms; N]) -> [Ms; N] {
    let (state, start) = (cat.state, *now);
    clip.map(|ms| {
        while cat.state == state && cat.local_ms() < ms as f64 {
            *now += 1;
            cat.update(*now, SCREEN, &[]);
        }
        *now - start
    })
}

#[test]
fn a_leap_at_an_edge_further_off_takes_longer_in_the_air_only() {
    for reach in [24., 85., 99., 112., 140., 180., 220.] {
        let refuge = Refuge {
            reach,
            ..at(400., 800., 1)
        };
        let mut cat = alarmed(400., refuge);
        let mut now = 100;
        until(&mut cat, &mut now, Leap);
        let start = now;
        let [push, grab, end] = reaches(&mut cat, &mut now, [120, 300, 400]);
        assert_eq!((push, cat.state), (120, Climb));
        let air = 180. * leap_airtime(reach);
        assert!((grab as f64 - 120. - air).abs() < 1.5, "{reach}: {grab}");
        assert!((end - grab).abs_diff(100) < 2, "{reach}: {grab} {end}");
        // Never faster than a cat leaps, and no slower than before to an edge close by.
        let speed = (reach - PUSH) / air * 1000.;
        assert!(speed < 450.1 && (reach > 99. || air == 180.), "{reach}");
        assert!(reach < 99. || speed > 449.9, "{reach}: {speed}");

        // It knows that before it runs.
        let mut probe = CatSchedule::new(17, 400., CatTiming::default());
        probe.update(0, SCREEN, &[]);
        let [alarm, run] = probe.escape_ms(refuge).unwrap();
        let run_up = start - 100 - alarm;
        assert_eq!(run, run_up + end + STROKE_MS, "{reach}");
    }
}

#[test]
fn a_jump_to_a_lane_further_off_takes_longer_in_the_air_only() {
    let refuge = at(400., 800., 1);
    for far in [20., 52., 80., 116., 146., 208.] {
        let mut cat = alarmed(400., refuge);
        let mut now = 100;
        let edge = descending(&mut cat, &mut now, refuge);
        cat.climb_down(edge, edge - far, SCREEN.surface);
        until(&mut cat, &mut now, Alight);
        let [push, land, end] = reaches(&mut cat, &mut now, [150, 420, 920]);
        assert_eq!(push, 150);
        let air = 270. * jump_airtime(far);
        assert!((land as f64 - 150. - air).abs() < 1.5, "{far}: {land}");
        assert!((end - land).abs_diff(500) < 2, "{far}: {land} {end}");
        // Never faster than a cat jumps: 450 points are four metres to this one.
        assert!(far / air * 1000. < 450., "{far}");
    }
}

#[test]
fn only_a_cat_that_hangs_on_climbs_down() {
    let refuge = at(400., 800., 2);
    let mut cat = alarmed(400., refuge);
    let mut now = 100;
    for state in [Alarm, Dash, Leap, Climb] {
        if state != Alarm {
            until(&mut cat, &mut now, state);
        }
        cat.climb_down(890., 838., SCREEN.surface);
        let f = cat.update(now, SCREEN, &[]);
        assert_eq!((f.state, f.stage), (state, Stage::Clip));
        assert!(f.x != 838.);
    }
}

#[test]
fn the_run_never_stutters() {
    let mut cat = alarmed(300., at(300., 1000., 2));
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
    let refuge = at(400., 800., 1);
    let alarm = |cat: &CatSchedule| cat.escape_ms(refuge).map(|[alarm, _]| alarm);
    let timing = CatTiming {
        sit_to_loaf: [100; 2],
        loaf_to_lie_down: [100; 2],
        ..CatTiming::default()
    };
    let mut cat = CatSchedule::new(17, 400., timing);
    cat.update(0, WORK, &[]);
    let (mut now, mut last) = (0, 500);
    assert_eq!(alarm(&cat), Some(last));
    while cat.state != Sleep {
        now += 10;
        cat.update(now, WORK, &[]);
        let ms = alarm(&cat).unwrap();
        assert!(ms.abs_diff(last) <= 80, "{:?} {last} -> {ms}", cat.state);
        assert!((cat.state, cat.stage) != (Loaf, Stage::Hold) || ms == 650);
        last = ms;
    }
    assert_eq!(last, 1000);
    let f = cat.update(now + 10, WORK, &[Event::Flee(refuge)]);
    assert_eq!((f.state, f.local_ms), (Alarm, 0.));
    // The pose keeps its place in the clip however long that takes.
    let f = cat.update(now + 10 + 500, WORK, &[]);
    assert_eq!((f.state, f.local_ms), (Alarm, 250.));
    assert_eq!(cat.update(now + 10 + 1000, WORK, &[]).state, Dash);
}

#[test]
fn only_a_cat_with_its_paws_on_the_lane_and_motion_allowed_runs() {
    let refuge = at(400., 800., 2);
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
    let refuge = at(700., 400., 3);
    let on_the_run = [Alarm, Spin, Dash, Leap, Climb].map(|state| (state, Stage::Clip));
    let down = [(Climb, Stage::Exit), (Alight, Stage::Clip)];
    for (state, stage) in on_the_run.into_iter().chain(down) {
        for fall in [false, true] {
            let mut cat = alarmed(700., refuge);
            let mut now = 100;
            if stage == Stage::Exit || state == Alight {
                descending(&mut cat, &mut now, refuge);
            }
            if !matches!((state, stage), (Alarm, _) | (_, Stage::Exit)) {
                until(&mut cat, &mut now, state);
            }
            now += 150;
            let f = cat.update(now, SCREEN, &[]);
            assert_eq!((f.state, f.stage), (state, stage));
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
    let refuge = at(400., 700., 3);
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

        // Neither changes the way down.
        cat.climb_down(790., 738., SCREEN.surface);
        let halfway = cat.update(now + 400, input, &[Event::Pause]);
        let (stage, ms) = (halfway.stage, halfway.local_ms);
        assert_eq!((stage, ms), (Stage::Exit, 400.));
        now += 60_000;
        let f = cat.update(now, SCREEN, &[Event::Resume]);
        assert_eq!((f.stage, f.local_ms), (stage, ms));
        assert_eq!(cat.update(now + 399, input, &[]).stage, Stage::Exit);
        assert_eq!(cat.update(now + 400 + 229, input, &[]).local_ms, 229.);
        assert_eq!(cat.update(now + 400 + 919, input, &[]).state, Alight);
        assert_eq!(cat.update(now + 400 + 920, input, &[]).state, Stand);
    }
}

#[test]
fn losing_the_dock_drops_a_running_cat_but_not_one_on_the_edge() {
    let mut docked = SCREEN;
    docked.surface.dock = Some([200., 1200.]);
    let refuge = at(700., 1100., 2);
    for (state, expected) in [
        (Alarm, Land),
        (Dash, Land),
        (Leap, Leap),
        (Climb, Climb),
        (Alight, Land),
    ] {
        let mut cat = CatSchedule::new(17, 700., CatTiming::default());
        assert!(cat.update(0, docked, &[]).on_dock);
        let mut now = 10;
        cat.update(now, docked, &[Event::Flee(refuge)]);
        while cat.state != state {
            now += 10;
            cat.update(now, docked, &[]);
            cat.climb_down(1190., 1138., docked.surface);
        }
        let f = cat.update(now + 10, SCREEN, &[]);
        assert_eq!((f.state, f.on_dock), (expected, false));
    }
}
