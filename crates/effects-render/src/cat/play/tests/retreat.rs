use super::*;

const X: f64 = 288.;
const Y: f64 = 324.;

fn scene(fps: usize, dx: f64, radii: &[f64], other: Option<Saved>) -> Game {
    let mut g = Game::new(fps, CatTiming::desktop());
    g.cat.schedule = CatSchedule::new(17, X, CatTiming::desktop());
    let mut objects = vec![Saved {
        x: X + dx,
        radii: radii.to_vec(),
    }];
    objects.extend(other);
    g.desk = Desk::new(576., Y, &objects);
    g.step();
    g
}

fn lift(g: &mut Game, height: f64) {
    let b = g.desk.balls().next().unwrap();
    assert!(g.desk.grab([b.x, b.center_y()], 0.));
    g.desk.drag([b.x, b.center_y() - height], 0.2);
}

#[test]
fn the_drop_drives_the_watch_hop_turn_walk_and_one_slow_blink() {
    for fps in [15, 30, 60, 144] {
        let mut g = scene(fps, 54., &[22., 15., 10.], None);
        lift(&mut g, 210.);
        for _ in 0..2 * fps {
            g.step();
        }
        assert_eq!(g.cat.drawing.current_track(), Some("watch"));
        g.desk.release(0.5);
        let mut old = X;
        let mut seen = Vec::new();
        for i in 1..=16 * fps {
            g.step();
            let t = i as f64 / fps as f64;
            let x = f64::from(g.cat.drawing.uniforms.anchor[0]);
            let track = g.cat.drawing.current_track().unwrap();
            if seen.last() != Some(&track) {
                seen.push(track);
            }
            let local = t - (2. * 210. / effects_core::objects::GRAVITY).sqrt() - 0.09;
            if local < 2.6 {
                let planned = X - 62. * ((local - 0.13) / 0.29).clamp(0., 1.);
                assert!((x - planned).abs() < 0.5, "{fps} {i}: {x} vs {planned}");
            }
            let max = if local < 0.55 {
                0.214 * (1000. / fps as f64).ceil()
            } else {
                24. / fps as f64 + 1.
            };
            assert!((x - old).abs() < max, "{fps} {i}: {old} to {x}");
            old = x;
        }
        assert_eq!(old, X - 142.);
        assert_eq!(seen.iter().filter(|&&t| t == "slowBlink").count(), 1);
        assert_eq!(seen.iter().filter(|&&t| t == "turn").count(), 2);
        for expected in ["shy", "start", "walk", "stop", "sit", "lookRight"] {
            assert!(seen.contains(&expected), "{fps} {seen:?}");
        }
    }
}

#[test]
fn only_a_large_single_ball_that_breaks_in_front_starts_the_hop() {
    for (dx, r, hops) in [
        (65., 14., true),
        (65., 8., false),
        (-65., 14., false),
        (98., 14., false),
    ] {
        let mut g = scene(60, dx, &[r], None);
        lift(&mut g, 285.);
        g.desk.release(0.5);
        let mut reacted = false;
        for _ in 0..90 {
            reacted |= g.step() == State::Shy;
        }
        assert_eq!(reacted, hops, "{dx} {r}");
    }
}

#[test]
fn the_hop_and_following_steps_leave_room_for_a_toy_stack_trunk_or_window() {
    for (object, distance) in [
        ("toy", 46.),
        ("stack", 46.),
        ("window", 46.),
        ("tree", 46.),
        ("far", 110.),
        ("close", 0.),
    ] {
        let radii = if object == "stack" {
            vec![12., 9.]
        } else {
            vec![8.]
        };
        let other = matches!(object, "toy" | "stack" | "far" | "close").then(|| Saved {
            x: X - 26.
                - radii[0]
                - match object {
                    "close" => 24.,
                    "far" => 120.,
                    _ => distance,
                },
            radii,
        });
        let mut g = scene(30, 60., &[15., 9.], other);
        let windows = [Window {
            id: 4,
            frame: Rect::new(0., 100., X - REACH - distance, 224.),
            seen: 0.,
        }];
        let windows = if object == "window" {
            &windows[..]
        } else {
            &[]
        };
        if object == "tree" {
            g.desk.set_tree(true, false);
            g.step();
            let [x, y] = g.desk.tree_base().unwrap();
            assert!(g.desk.grab([x, y - 60.], 0.));
            g.desk.drag([X - REACH - 12. - distance, y - 60.], 0.1);
            g.desk.release(0.2);
            for _ in 0..60 {
                g.step();
            }
        }
        lift(&mut g, 210.);
        g.desk.release(0.5);
        let mut flinched = false;
        for _ in 0..30 * 13 {
            flinched |= g.tick(windows, None) == State::Startled;
        }
        let x = f64::from(g.cat.drawing.uniforms.anchor[0]);
        assert!((x - (X - distance)).abs() < 0.6, "{object}: {x}");
        assert_eq!(flinched, distance == 0., "{object}");
    }
}

#[test]
fn the_blade_a_window_or_another_surface_cannot_start_a_retreat() {
    let mut g = scene(60, 65., &[16., 10.], None);
    g.desk.plow(
        Some(effects_core::objects::Blade {
            path: [X, X + 80.],
            on_dock: false,
        }),
        0.1,
    );
    let mut e = g.desk.take_shatters().pop().unwrap();
    assert!(g.cat.shatter(&e, CLEAR).is_none());
    e.plowed = false;
    assert!(g.cat.shatter(&e, CLEAR).is_some());
    for surface in [ShatterSurface::Dock, ShatterSurface::Window(1)] {
        e.surface = surface;
        assert!(g.cat.shatter(&e, CLEAR).is_none());
    }
    let windows = [Window {
        id: 1,
        frame: Rect::new(80., 200., 400., 110.),
        seen: 0.,
    }];
    g.cat.enable_window_perches();
    g.snow.step(&windows, &[]);
    g.cat.perch = g.cat.drop_edge(
        (&g.snow).into(),
        View {
            windows: &windows,
            ..CLEAR
        },
        [X, 194.],
    );
    assert!(g.cat.perch.is_some());
    e.surface = ShatterSurface::Floor;
    assert!(g.cat.shatter(&e, CLEAR).is_none());
}

#[test]
fn the_hand_can_catch_her_in_the_hop_or_on_the_walk() {
    for at in [50, 390] {
        let mut g = scene(60, 54., &[22., 15., 10.], None);
        lift(&mut g, 210.);
        g.desk.release(0.5);
        for _ in 0..at {
            g.step();
        }
        assert!(matches!(g.cat.state, State::Shy | State::Walk));
        let offset = g.press();
        g.drag(offset, 210., 170.);
        assert_eq!(g.step(), State::Carried);
        assert!(!g.cat.schedule.retreating());
    }
}
