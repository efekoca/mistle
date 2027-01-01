use super::*;
use crate::visit::{entrance, meeting};

const WIDTH: f64 = 1512.;
const FRAME: Ms = 33;

fn screen(dock: Option<[f64; 2]>, reduced: bool) -> Input {
    Input {
        surface: Surface {
            floor: [0., WIDTH],
            dock,
            turn_margin: REACH,
        },
        reduced,
        idle: None,
    }
}

fn arriving(input: Input) -> CatSchedule {
    let mut cat = CatSchedule::new(17, 400., CatTiming::default());
    assert_eq!(cat.arrive(input.surface), Some(-REACH));
    cat
}

#[test]
fn a_new_cat_walks_in_past_a_busy_user_and_sits_down() {
    for (dock, reduced, on_dock) in [
        (None, false, false),
        (None, true, false),
        (Some([400., 1100.]), false, false),
        (Some([255., 1300.]), false, false),
        // A Windows taskbar is as wide as the screen.
        (Some([0., WIDTH]), false, true),
    ] {
        let input = screen(dock, reduced);
        let mut cat = arriving(input);
        let mut x = -REACH;
        let mut seated = None;
        for now in (0..40_000).step_by(FRAME as usize) {
            let f = cat.update(now, input, &[]);
            assert_eq!(f.on_dock, on_dock);
            assert_eq!(f.facing, Facing::Right);
            assert!((0. ..=1.).contains(&(f.x - x)), "{x} -> {}", f.x);
            x = f.x;
            if f.state == Sit {
                seated.get_or_insert(now);
            } else {
                assert!(
                    seated.is_none() && matches!(f.state, Start | Walk | Stop | Stand | StandToSit)
                );
            }
        }
        let limit = if reduced { 26_000 } else { 17_000 };
        assert!(seated.is_some_and(|at| at < limit), "{seated:?}");
        let segment = dock.filter(|_| !on_dock).map_or(WIDTH, |[a, _]| a);
        assert!((REACH..=segment - REACH).contains(&x), "{dock:?} {x}");
        assert!(
            (x - 256_f64.min(segment - REACH)).abs() <= 48.,
            "{dock:?} {x}"
        );
    }
}

#[test]
fn a_dock_that_leaves_no_room_for_strolls_and_a_visitor_is_not_walked_past() {
    for left in [140., 250.] {
        let mut cat = CatSchedule::new(17, 400., CatTiming::default());
        let surface = screen(Some([left, WIDTH - left]), false).surface;
        assert_eq!(cat.arrive(surface), None);
        assert_eq!(cat.update(0, WORK, &[]).state, Sit);
    }
}

#[test]
fn strolls_end_where_a_visitor_can_come_to_her() {
    for (dock, nearest, furthest) in [
        (None, entrance(1.), WIDTH - REACH),
        (Some([335., 1177.]), entrance(1.), 335. - REACH),
        // There Hesper comes without a gate.
        (Some([256., 1256.]), meeting(1.), 256. - REACH),
    ] {
        for facing in [Facing::Left, Facing::Right] {
            let input = Input {
                idle: IDLE.idle,
                ..screen(dock, false)
            };
            let timing = CatTiming {
                rise_percent: 100,
                stroll_percent: 100,
                ..CatTiming::desktop()
            };
            // Put down next to the side of the screen.
            let mut cat = CatSchedule::new(17, 60., timing);
            cat.facing = facing;
            cat.set_on_lane(true);
            let mut rests = vec![60.];
            for now in (0..12 * 3_600_000).step_by(500) {
                let f = cat.update(now, input, &[]);
                if f.state == Sit && rests.last() != Some(&f.x) {
                    rests.push(f.x);
                }
            }
            let reached = rests.iter().position(|&x| x >= nearest).unwrap();
            assert!(rests[..=reached].is_sorted() && reached < 4, "{rests:?}");
            for x in &rests[reached..] {
                assert!((nearest..=furthest).contains(x), "{dock:?} {rests:?}");
            }
            assert!(cat.travel > 3000., "{dock:?} {}", cat.travel);
        }
    }
}

#[test]
fn an_interrupted_arrival_never_leaves_the_cat_over_the_edge() {
    let near = |x| Event::BallNear(ball(x));
    let hit = |rear| Event::BallContact {
        id: 7,
        speed: 600.,
        rear,
    };
    let scripts: [(&str, &[(Ms, Event)]); 10] = [
        ("stroke", &[(0, Event::Petted)]),
        (
            "drag",
            &[(0, Event::PickedUp), (400, Event::Dropped { x: -20. })],
        ),
        ("ball ahead", &[(0, near(90.)), (1500, Event::BallGone(7))]),
        (
            "ball behind",
            &[(0, near(-30.)), (1500, Event::BallGone(7))],
        ),
        ("hit", &[(0, hit(false)), (300, Event::BallGone(7))]),
        (
            "hit from behind",
            &[(0, hit(true)), (300, Event::BallGone(7))],
        ),
        ("full coat", &[(0, Event::SnowAccumulated)]),
        ("pause", &[(0, Event::Pause), (5000, Event::Resume)]),
        (
            "Hesper",
            &[(0, Event::HesperStart), (9000, Event::HesperEnd)],
        ),
        (
            "plow",
            &[
                (0, Event::PlowPassing(true)),
                (600, Event::PlowNear),
                (6000, Event::PlowPassing(false)),
            ],
        ),
    ];
    for (name, script) in scripts {
        for reduced in [false, true] {
            for start in (0..6000).step_by(230) {
                let input = screen(None, reduced);
                let mut cat = arriving(input);
                let mut due = script.iter().peekable();
                let mut last = -REACH;
                for now in (0..45_000).step_by(FRAME as usize) {
                    let mut events = Vec::new();
                    while let Some((_, e)) = due.next_if(|(at, _)| start + at <= now) {
                        events.push(*e);
                    }
                    let f = cat.update(now, input, &events);
                    if name != "drag" {
                        assert!((f.x - last).abs() < 8., "{name} {start}: {last} -> {}", f.x);
                    }
                    last = f.x;
                }
                let f = cat.update(45_000, input, &[]);
                assert!(
                    f.x >= REACH,
                    "{name} at {start}, reduced {reduced}: {}",
                    f.x
                );
                assert!(
                    matches!(f.state, Sit | Loaf),
                    "{name} at {start}: {:?}",
                    f.state
                );
                assert_eq!(cat.arrival, None);
            }
        }
    }
}

#[test]
fn a_cat_waits_outside_until_hesper_has_passed() {
    let input = screen(None, false);
    let mut cat = arriving(input);
    let f = cat.update(0, input, &[Event::HesperStart]);
    assert_eq!(f.x, -REACH);
    for now in (FRAME..20_000).step_by(FRAME as usize) {
        assert_eq!(cat.update(now, input, &[]).x, -REACH);
    }
    cat.update(20_000, input, &[Event::HesperEnd]);
    assert!(cat.update(30_000, input, &[]).x > REACH);
}

#[test]
fn a_resized_screen_keeps_the_arrival_outside() {
    let input = screen(None, false);
    let mut cat = arriving(input);
    cat.update(0, input, &[]);
    cat.resize_floor(WIDTH, 2. * WIDTH);
    assert_eq!(cat.update(FRAME, input, &[]).x.round(), -REACH);
}

#[test]
fn a_dock_that_turns_up_late_never_strands_the_cat_at_the_edge() {
    for edge in (60..400).step_by(20) {
        for seen in (0..14_000).step_by(700) {
            let mut input = screen(None, false);
            let mut cat = arriving(input);
            for now in (0..30_000).step_by(FRAME as usize) {
                if now >= seen {
                    input.surface.dock = Some([f64::from(edge), WIDTH - f64::from(edge)]);
                }
                cat.update(now, input, &[]);
            }
            let f = cat.update(30_000, input, &[]);
            assert!(f.x >= REACH && f.state == Sit, "{edge} at {seen}: {f:?}");
            assert_eq!(cat.arrival, None);
        }
    }
}
