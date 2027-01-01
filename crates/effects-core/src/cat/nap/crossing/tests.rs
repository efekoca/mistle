use super::super::tests::{WORK, drowsy, until};
use super::*;

const SCREEN: [f64; 2] = [1512., 982.];
const DOCK: Rect = Rect::new(335., 913., 842., 69.);
const WORKING: Input = Input {
    surface: Surface {
        floor: [0., 1512.],
        dock: Some([335., 1177.]),
        turn_margin: REACH,
    },
    ..WORK
};
const BOXES: [[f64; 2]; 3] = [[182., 982.], [850., 913.], [1339.7, 982.]];

fn travel(x: f64, base: [f64; 2]) -> CatSchedule {
    let mut cat = drowsy(17, x, Facing::Right);
    cat.set_box(None, false);
    cat.nap.offer = Trip::plan(SCREEN, Some(DOCK), x, base, 1.);
    cat
}

#[test]
fn each_ground_to_each_other_ground() {
    for (i, x) in [190., 750., 1390.].into_iter().enumerate() {
        for (j, base) in BOXES.into_iter().enumerate() {
            if i == j {
                continue;
            }
            let mut cat = travel(x, base);
            let mut now = 0;
            let seen = until(&mut cat, &mut now, 33, WORKING, Settle);
            let jumps = seen
                .windows(3)
                .filter(|p| *p == [Peer, Vault, Stand])
                .count();
            assert_eq!(jumps, i.abs_diff(j), "{seen:?}");
            assert!(seen.ends_with(&[Peer, Hop, Settle]));
            assert_eq!(cat.dock, j == 1);
            assert_eq!(cat.x, base[0] + SEAT[0]);
            assert!(cat.in_box());
            assert_eq!(cat.update(now + 120_000, WORKING, &[]).state, Sleep);
        }
    }
}

#[test]
fn room_for_every_step_and_for_the_way_out() {
    let bad = [
        (DOCK, 190., [460., 913.]),
        (DOCK, 190., [1080., 913.]),
        (DOCK, 190., [1410., 982.]),
        (DOCK, 190., [1339., 910.]),
        (Rect::new(100., 913., 1077., 69.), 50., BOXES[2]),
        (Rect::new(335., 940., 96., 42.), 190., BOXES[2]),
        (Rect::new(335., 944., 842., 38.), 190., BOXES[2]),
        (Rect::new(335., 880., 842., 102.), 190., BOXES[2]),
    ];
    for (dock, x, base) in bad {
        assert!(
            Trip::plan(SCREEN, Some(dock), x, base, 1.).is_none(),
            "{dock:?} {x} {base:?}"
        );
    }
    for (width, near) in [(2560., true), (3840., true), (4600., false)] {
        let dock = Some(Rect::new(0.3 * width, 913., 0.4 * width, 69.));
        let trip = Trip::plan([width, 982.], dock, 256., [0.75 * width + 54., 982.], 1.);
        assert_eq!(trip.is_some(), near, "{width}");
    }
    for n in 48..=90 {
        let spot = 1177. + f64::from(n);
        let trip = Trip::plan(SCREEN, Some(DOCK), 190., [spot + LEAP[0], 982.], 1.).unwrap();
        assert!((trip.last.unwrap().on - spot).abs() <= SLACK);
    }
}

#[test]
fn she_gets_to_the_box_in_its_first_place() {
    for width in [1024., 1280., 1512., 1920.] {
        for length in (320..width as usize).step_by(10) {
            let length = length as f64;
            let dock = Rect::new((width - length) / 2., DOCK.y, length, DOCK.height);
            // A window can cover the whole Dock while the box is turned on.
            let window = crate::Window {
                id: 1,
                frame: Rect::new(0., 0., width, dock.y + 1.),
                seen: 0.,
            };
            // Beside a longer Dock the box is only where it can be seen.
            let covered = [window];
            let covered = &covered[..usize::from(dock.x >= 164.)];
            for windows in [&[][..], covered] {
                let mut desk = Desk::new(width, SCREEN[1], &[]);
                desk.set_cozy_box(true);
                desk.step_on_desktop(0.03, Some(dock), windows);
                let base = desk.resting_cozy_box().unwrap();
                let home = if dock.x < 256. { width / 2. } else { 128. };
                let trip = Trip::plan([width, SCREEN[1]], Some(dock), home, base, 1.);
                assert!(trip.is_some(), "{width} {length} {base:?}");
            }
        }
    }
}

#[test]
fn the_room_that_the_box_needs_is_the_room_that_she_needs() {
    let [width, floor] = SCREEN;
    for height in [44., 69., 85., 96.] {
        let dock = Rect::new(400., floor - height, 712., height);
        let ends = [dock.x, dock.x + dock.width];
        for (ground, y) in [
            ([0., ends[0]], floor),
            (ends, dock.y),
            ([ends[1], width], floor),
        ] {
            let usable = |x| {
                let mut starts = [128., 756., 1384.].into_iter();
                starts.all(|from| Trip::plan(SCREEN, Some(dock), from, [x, y], 1.).is_some())
            };
            let [before, after] = box_room(ground, Some(dock), floor, 1.);
            // Half of the box is 46 pt wide.
            let [first, last] = [ground[0] + before.max(46.), ground[1] - after];
            for n in 0..=(last - first) as usize {
                assert!(usable(first + n as f64), "{height} {ground:?} {n}");
            }
            assert!(!usable(last + 1.) && (before == 0. || !usable(first - 1.)));
        }
    }
}

#[test]
fn a_long_walk_on_one_ground() {
    let floor = Input {
        surface: Surface {
            dock: None,
            ..WORKING.surface
        },
        ..WORKING
    };
    let base = [1134., 982.];
    let mut cat = drowsy(17, 256., Facing::Right);
    cat.set_box(Some(base[0]), true);
    assert!(cat.to_spot().is_none());
    cat.nap.offer = Trip::plan(SCREEN, None, 256., base, 1.);
    let mut now = 0;
    let seen = until(&mut cat, &mut now, 33, floor, Settle);
    assert!(seen.ends_with(&[Peer, Hop, Settle]), "{seen:?}");
    assert_eq!(cat.x, base[0] + SEAT[0]);
}

#[test]
fn from_beyond_a_box_beside_the_dock_back_into_it() {
    for (gap, over) in [
        (46., true),
        (90., true),
        (128., true),
        (130., false),
        (163., false),
    ] {
        for x in [98., 150.] {
            let base = [1177. + gap, 982.];
            let mut cat = travel(base[0] + x, base);
            cat.set_box(Some(base[0]), true);
            let mut seen = vec![];
            for now in (0..240_000).step_by(33) {
                let state = cat.update(now, WORKING, &[]).state;
                if seen.last() != Some(&state) {
                    seen.push(state);
                }
                if state == Settle {
                    break;
                }
            }
            // There is no room to leap in from, so she goes round over the end of the Dock.
            let way: &[State] = if over {
                &[Peer, Vault, Stand, Turn, Stand, Peer, Hop, Settle]
            } else {
                &[Turn, Stand, Peer, Hop, Settle]
            };
            assert!(seen.ends_with(way), "{gap} {seen:?}");
            assert_eq!(seen.contains(&Vault), over);
            assert_eq!(cat.x, base[0] + SEAT[0]);
        }
    }
}

#[test]
fn a_long_frame_and_many_short_ones_end_in_the_same_box() {
    for base in [BOXES[2], [1270., 982.]] {
        for step in [16, 65, 5000, 180_000] {
            let mut cat = travel(190., base);
            cat.update(0, WORKING, &[]);
            for t in (step..180_000).step_by(step as usize) {
                cat.update(t, WORKING, &[]);
            }
            let f = cat.update(180_000, WORKING, &[]);
            assert_eq!(f.state, Sleep);
            assert_eq!(f.x, base[0] + SEAT[0]);
            assert!(!f.on_dock && f.boxed.unwrap().behind);
        }
    }
}

#[test]
fn one_end_of_the_dock_between_her_and_the_box_is_still_close() {
    for (x, base, close) in [
        (1137., [1267., 982.], true),
        (900., [1339.7, 982.], true),
        (500., [1267., 982.], false),
        (190., [600., 913.], true),
        (190., [1000., 913.], false),
        (190., [1267., 982.], false),
        (1390., [1267., 982.], true),
        (1390., [182., 982.], false),
    ] {
        let trip = Trip::plan(SCREEN, Some(DOCK), x, base, 1.).unwrap();
        assert_eq!(trip.close, close, "{x} {base:?}");
    }
}

#[test]
fn a_box_right_beside_the_dock_is_entered_from_there() {
    for (gap, straight) in [(46., true), (90., true), (150., true), (151., false)] {
        for x in [190., 750.] {
            let base = [1177. + gap, 982.];
            let mut cat = travel(x, base);
            let mut now = 0;
            let mut seen = vec![];
            let (mut top, mut last) = (0_f64, None);
            while seen.last() != Some(&Settle) {
                let f = cat.update(now, WORKING, &[]);
                now += 5;
                if seen.last() != Some(&f.state) {
                    seen.push(f.state);
                }
                let Some(boxed) = f.boxed.filter(|_| f.state == Hop) else {
                    continue;
                };
                if let Some((x, rise)) = last.replace((f.x, boxed.rise)) {
                    assert!(
                        (0. ..2.5).contains(&(f.x - x)) && (boxed.rise - rise).abs() < 2.1,
                        "{gap} {} {x} {rise} -> {} {}",
                        f.local_ms,
                        f.x,
                        boxed.rise
                    );
                }
                top = top.max(boxed.rise);
            }
            let vaults = seen.iter().filter(|&&state| state == Vault).count();
            assert_eq!(vaults, usize::from(x < 335.) + usize::from(!straight));
            assert!(seen.ends_with(&[Peer, Hop, Settle]), "{seen:?}");
            assert_eq!(cat.x, base[0] + SEAT[0]);
            assert!(cat.in_box() && cat.nap.trip.is_none());
            // A little higher than the Dock, or up from the floor over the rim.
            assert!((top - if straight { 89. } else { 37. }).abs() < 1., "{top}");
        }
    }
}

#[test]
fn a_visitor_the_plow_and_reduce_motion_rule_out_the_trip() {
    for (reduced, event) in [
        (true, None),
        (false, Some(Event::HesperStart)),
        (false, Some(Event::PlowPassing(true))),
    ] {
        let mut cat = travel(190., BOXES[2]);
        let input = Input { reduced, ..WORKING };
        cat.update(0, input, event.as_slice());
        assert!(!(0..100).any(|_| cat.prefers_box()));
    }
}

#[test]
fn a_hit_a_burst_and_a_stroke_wait_for_touchdown() {
    for (event, expected) in [
        (
            Event::BallContact {
                id: 18,
                speed: 400.,
                rear: false,
            },
            Startled,
        ),
        (
            Event::Shattered {
                x: 420.,
                dock: true,
                radius: 35.,
                ago: 5,
            },
            Startled,
        ),
        (Event::Petted, Petted),
    ] {
        for ms in [1070, 1200, 1450, 1550] {
            let mut cat = travel(190., BOXES[2]);
            let mut now = 0;
            until(&mut cat, &mut now, 5, WORKING, Vault);
            let f = cat.update(now + ms, WORKING, &[event]);
            assert!(f.vault_progress().is_some());
            let contact = f.next_change_ms.unwrap();
            let f = cat.update(contact, WORKING, &[]);
            assert_eq!(f.state, expected);
            assert!(f.on_dock && f.x == 387.);
            assert_eq!(
                f.events.iter().filter(|e| e.cue == Cue::LandFore).count(),
                1
            );
        }
    }
}

#[test]
fn before_the_paws_leave_a_pet_or_a_hit_stops_the_leap() {
    for (event, expected) in [
        (
            Event::BallContact {
                id: 18,
                speed: 400.,
                rear: false,
            },
            Startled,
        ),
        (Event::Petted, Petted),
    ] {
        let mut cat = travel(190., BOXES[2]);
        let mut now = 0;
        until(&mut cat, &mut now, 5, WORKING, Vault);
        let f = cat.update(now + 1050, WORKING, &[event]);
        assert_eq!(f.state, expected);
        assert!(!f.on_dock && (f.x - 271.).abs() <= walk::SLACK);
        assert!(cat.nap.trip.is_none());
    }
}
