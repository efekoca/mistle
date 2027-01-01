use super::{
    escape::{DOCK_RECT, SCREEN, SHRUNK_DOCK, Scene},
    *,
};
use State::*;

pub(super) fn stroll() -> CatTiming {
    let mut timing = CatTiming {
        sit_to_loaf: [60_000; 2],
        loaf_to_lie_down: [100; 2],
        sleep_to_wake: [100; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::default()
    };
    for beat in &mut timing.beats {
        (beat.states, beat.working_states) = (&[], &[]);
    }
    timing
}

fn scene(fps: usize, dock: Option<Rect>, side: Facing, radius: f64, distance: f64) -> Scene {
    let x = 760. - (distance + radius + 31.) * side.sign();
    let mut s = Scene::facing(Facing::Right, fps, x, dock, stroll);
    s.idle = Some(IdleSample {
        idle_ms: 60_000,
        stale: false,
    });
    s.g.desk = Desk::new(
        SCREEN[0],
        SCREEN[1],
        &[Saved {
            x: 760.,
            radii: vec![radius, 18., 12.],
        }],
    );
    s.g.cat.elapsed_ms += 59_500.;
    s
}

#[test]
fn she_stops_beside_the_snowman_rubs_once_and_blinks_at_the_viewer() {
    for (fps, side) in cases() {
        for dock in [None, Some(DOCK_RECT)] {
            for radius in [24., 30.] {
                let distance = if dock.is_none() { 112. } else { 117.5 };
                let mut s = scene(fps, dock, side, radius, distance);
                let spot = 760. - (radius + 31.) * side.sign();
                let mut last = spot - distance * side.sign();
                let mut tracks = Vec::new();
                let mut count = 0;
                let mut planted = None;
                for _ in 0..fps * 42 {
                    let state = s.step();
                    let d = &s.g.cat.drawing;
                    let track = d.current_track().unwrap();
                    if tracks.last() != Some(&track) {
                        tracks.push(track);
                    }
                    let u = &d.uniforms;
                    let x = f64::from(u.anchor[0]);
                    let travel = (x - last) * side.sign();
                    assert!(
                        (-0.01..=30. / fps.min(29) as f64 + 0.25).contains(&travel),
                        "{fps} {travel} {tracks:?}"
                    );
                    last = x;
                    if state == Rub {
                        assert!((x - spot).abs() <= 0.201, "{x} {spot}");
                        assert_eq!(u.paws, *planted.get_or_insert(u.paws));
                        assert_eq!(track, "rub");
                        count += 1;
                    } else if count > 0 && state == Sit && tracks.contains(&"frontSlow") {
                        break;
                    }
                }
                assert!(
                    (count as f64 - 8.8 * fps as f64).abs() <= 1.,
                    "{count} {tracks:?}"
                );
                assert_eq!(
                    tracks.iter().filter(|&&t| t == "frontSlow").count(),
                    1,
                    "{tracks:?}"
                );
                assert_eq!(s.g.desk.saved()[0].x, 760.);
                assert_eq!(s.g.cat.state, Sit);
            }
        }
    }
}

#[test]
fn only_an_unobstructed_stack_at_rest_on_her_lane_is_in_reach() {
    let mut desk = Desk::new(
        576.,
        324.,
        &[Saved {
            x: 390.,
            radii: vec![26., 16.],
        }],
    );
    desk.step(1.);
    let at = [230., 324.];
    assert!(desk.snowman(at, CLEAR).is_some());
    assert!(desk.snowman([230., 264.], CLEAR).is_none());
    let window = Window {
        id: 2,
        frame: Rect::new(360., 200., 60., 90.),
        seen: 0.,
    };
    assert!(
        desk.snowman(
            at,
            View {
                windows: &[window],
                ..CLEAR
            }
        )
        .is_none()
    );
    assert!(desk.grab([390., 300.], 0.));
    assert!(desk.snowman(at, CLEAR).is_none());
    desk.drag([390., 215.], 0.1);
    desk.release(0.3);
    assert!(desk.snowman(at, CLEAR).is_none());
    desk.step(2.);
    assert!(desk.add(310.));
    assert!(desk.snowman(at, CLEAR).is_none());
}

fn rubbing(ms: f64, dock: Option<Rect>) -> Scene {
    let mut s = scene(30, dock, Facing::Right, 26., 80.);
    s.until(Rub);
    s.g.cat.elapsed_ms += ms;
    assert_eq!(s.step(), Rub);
    s
}

#[test]
fn a_missing_stack_or_a_moving_dock_ends_the_visit() {
    use effects_core::objects::Blade;
    for ms in [120., 4100., 8570.] {
        for change in [
            |s: &mut Scene| s.g.desk.clear(),
            |s: &mut Scene| {
                s.g.desk.plow(
                    Some(Blade {
                        path: [720., 780.],
                        on_dock: true,
                    }),
                    0.1,
                )
            },
            |s: &mut Scene| {
                s.g.snow.set_dock(Some(Rect {
                    x: 360.,
                    ..DOCK_RECT
                }))
            },
        ] {
            let mut s = rubbing(ms, Some(DOCK_RECT));
            change(&mut s);
            s.step();
            assert_eq!((s.g.cat.state, s.g.cat.stage), (Rub, Stage::Exit));
            assert!((0..90).any(|_| s.step() == Sit));
        }
    }
}

#[test]
fn a_dock_that_has_sunk_a_little_does_not_keep_her_from_the_snowman() {
    let mut s = scene(30, Some(DOCK_RECT), Facing::Right, 26., 80.);
    s.g.snow.set_dock(Some(SHRUNK_DOCK));
    s.until(Rub);
}

#[test]
fn the_plow_sends_her_running_from_the_rub() {
    for ms in [120., 4100., 8570.] {
        let seen = escape::pass(&mut rubbing(ms, None), 30);
        assert!(
            seen.starts_with(&[Rub, Stand, Alarm, Dash, Leap, Climb]),
            "{ms} {seen:?}"
        );
    }
}

#[test]
fn a_snowman_lifted_and_dropped_beside_her_makes_her_flinch() {
    for ms in [120., 4100., 8570.] {
        let mut s = rubbing(ms, None);
        let b = s.g.desk.balls().next().unwrap();
        assert!(s.g.desk.grab([b.x, b.y], 0.));
        s.g.desk.drag([b.x, b.y - 210.], 0.2);
        s.step();
        s.g.desk.release(0.6);
        assert!(
            (0..45).any(|_| s.step() == Startled),
            "{ms} {:?}",
            s.g.cat.state
        );
    }
}

#[test]
fn a_window_behind_her_changes_nothing() {
    let film = |behind: &[Window]| {
        let mut s = scene(30, None, Facing::Right, 26., 80.);
        s.windows.extend_from_slice(behind);
        s.until(Rub);
        let b = s.g.desk.balls().next().unwrap();
        assert!(s.g.desk.grab([b.x, b.y], 0.));
        s.g.desk.drag([b.x, b.y - 210.], 0.2);
        s.step();
        s.g.desk.release(0.6);
        let shot = |_| (s.step(), s.g.cat.drawing.uniforms.anchor);
        (0..180).map(shot).collect::<Vec<_>>()
    };
    let wall = Window {
        id: 2,
        frame: Rect::new(0., 0., SCREEN[0], SCREEN[1]),
        seen: 0.,
    };
    let seen = film(&[wall]);
    assert!(seen.iter().any(|&(state, _)| state == Startled));
    assert_eq!(seen, film(&[]));
}
