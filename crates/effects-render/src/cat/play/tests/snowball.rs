use super::*;
use effects_core::objects::{NEW_RADIUS, Saved};

const WORKING_SAMPLES: [Option<IdleSample>; 3] = [
    None,
    Some(IdleSample {
        idle_ms: 0,
        stale: false,
    }),
    Some(IdleSample {
        idle_ms: 60_000,
        stale: true,
    }),
];

const IDLE_SAMPLE: Option<IdleSample> = Some(IdleSample {
    idle_ms: 30_000,
    stale: false,
});

const TEST_RATES: [usize; 2] = [30, 60];

fn fixture_game(fps: usize, timing: CatTiming) -> Game {
    let mut g = Game::new(fps, timing);
    g.step();
    g
}

pub(super) fn step_layer(
    g: &mut Game,
    layer: ObjectLayer,
    windows: &[Window],
    idle: Option<IdleSample>,
) -> State {
    g.snow.step_objects_with_cat(
        &mut g.desk,
        layer,
        windows,
        g.cat.elapsed_ms / 1000.,
        Some(0),
        Some(Play {
            cat: &mut g.cat,
            idle,
            visit: &Visit::default(),
            plow: &Plow::default(),
        }),
    );
    g.cat.state
}

fn roll_on_floor(g: &mut Game, dx: f64, vx: f64) {
    roll_ball(g, NEW_RADIUS, dx, vx);
}

fn roll_ball(g: &mut Game, radius: f64, dx: f64, vx: f64) {
    let x = f64::from(g.cat.drawing.uniforms.anchor[0]) + dx;
    let y = 324. - radius;
    let ball = Saved {
        x,
        radii: vec![radius],
    };
    g.desk = Desk::new(576., 324., &[ball]);
    assert!(g.desk.grab([x, y], 0.));
    g.desk.drag([x - vx * 0.07, y], 0.10);
    g.desk.drag([x, y], 0.17);
    g.desk.release(0.17);
}

#[test]
fn fast_thrown_snowball_startles_flinches_and_rebounds_including_front_layer_and_floor_flicks() {
    let full_window = [Window {
        id: 1,
        frame: Rect::new(0., 0., 576., 324.),
        seen: 0.,
    }];
    for fps in TEST_RATES {
        for reduced in [false, true] {
            for (label, layer, windows, floor_flick) in [
                ("clear-air", ObjectLayer::Moving, &[][..], false),
                ("front-window", ObjectLayer::Front, &full_window[..], false),
                ("floor-flick", ObjectLayer::Moving, &[][..], true),
            ] {
                let mut g = fixture_game(fps, CatTiming::default());
                g.snow.set_reduce_motion(reduced);
                if layer == ObjectLayer::Front {
                    g.snow.set_desktop(&mut g.desk, ObjectLayer::Front);
                }
                let anchor_x = f64::from(g.cat.drawing.uniforms.anchor[0]);
                if floor_flick {
                    roll_on_floor(&mut g, 60., -600.);
                } else {
                    g.throw(150., 30., -750., -40.);
                }
                let expected_track = if reduced { "quietFlinch" } else { "flinch" };
                let mut saw_startled = false;
                let mut saw_track = false;
                let mut min_x = f64::INFINITY;
                let mut rebounded = false;
                for _ in 0..3 * fps {
                    let state = step_layer(&mut g, layer, windows, WORKING_SAMPLES[1]);
                    if state == State::Startled {
                        saw_startled = true;
                        if g.cat.drawing.current_track() == Some(expected_track) {
                            saw_track = true;
                        }
                    }
                    let bx = g.desk.balls().next().unwrap().x;
                    if bx < min_x {
                        min_x = bx;
                    } else if bx > min_x + 0.5 {
                        rebounded = true;
                    }
                }
                let final_x = g.desk.balls().next().unwrap().x;
                assert!(saw_startled, "{label} {fps} reduced={reduced}");
                assert!(
                    saw_track,
                    "{label} {fps} reduced={reduced}: expected {expected_track}"
                );
                assert!(
                    rebounded && final_x > anchor_x + 10.,
                    "{label} {fps} reduced={reduced}: min_x={min_x} final_x={final_x} anchor={anchor_x}"
                );
                assert_eq!(g.cat.state, State::Sit, "{label} {fps} reduced={reduced}");
            }
        }
    }
}

#[test]
fn slow_rolled_and_tossed_snowballs_trigger_crouch_then_bat_or_pounce_at_30_and_60_fps() {
    let full_window = [Window {
        id: 1,
        frame: Rect::new(0., 0., 576., 324.),
        seen: 0.,
    }];
    for fps in TEST_RATES {
        // Rolled past from ahead -> Crouch -> Bat (hits ball and sends it forward).
        for (layer, windows) in [
            (ObjectLayer::Moving, &[][..]),
            (ObjectLayer::Front, &full_window[..]),
        ] {
            let mut g = fixture_game(
                fps,
                CatTiming {
                    pounce_percent: 0,
                    ..CatTiming::default()
                },
            );
            if layer == ObjectLayer::Front {
                g.snow.set_desktop(&mut g.desk, ObjectLayer::Front);
            }
            let anchor_x = f64::from(g.cat.drawing.uniforms.anchor[0]);
            roll_on_floor(&mut g, 55., -235.);
            let mut saw_crouch = false;
            let mut saw_bat = false;
            let mut saw_bat_track = false;
            let mut min_x = f64::INFINITY;
            for _ in 0..4 * fps {
                let s = step_layer(&mut g, layer, windows, IDLE_SAMPLE);
                saw_crouch |= s == State::Crouch;
                if s == State::Bat {
                    saw_bat = true;
                    if matches!(g.cat.drawing.current_track(), Some("swat" | "lowSwat")) {
                        saw_bat_track = true;
                    }
                }
                min_x = min_x.min(g.desk.balls().next().unwrap().x);
            }
            let final_x = g.desk.balls().next().unwrap().x;
            assert!(saw_crouch && saw_bat && saw_bat_track, "{layer:?} {fps}");
            assert!(
                final_x > min_x + 15. && final_x > anchor_x + 35.,
                "{layer:?} {fps}: bat missed (min_x={min_x}, final_x={final_x}, anchor={anchor_x})"
            );
            assert_eq!(g.cat.state, State::Sit, "{layer:?} {fps}");
        }

        // Rolled from ahead and from behind -> (Turn) -> Crouch -> Pounce -> Hug.
        for (dx, vx, expect_turn) in [(85., -230., false), (-85., 230., true)] {
            let mut g = fixture_game(
                fps,
                CatTiming {
                    pounce_percent: 100,
                    ..CatTiming::default()
                },
            );
            roll_on_floor(&mut g, dx, vx);
            let mut saw_turn = false;
            let mut saw_crouch = false;
            let mut saw_pounce = false;
            let mut saw_hug = false;
            let mut grasped = false;
            for _ in 0..14 * fps {
                let s = step_layer(&mut g, ObjectLayer::Moving, &[], IDLE_SAMPLE);
                saw_turn |= s == State::Turn;
                saw_crouch |= s == State::Crouch;
                saw_pounce |= s == State::Pounce;
                saw_hug |= s == State::Hug;
                grasped |= g.desk.grasp_id().is_some();
            }
            assert_eq!(saw_turn, expect_turn, "{fps} dx={dx}");
            assert!(
                saw_crouch && saw_pounce && saw_hug && grasped,
                "{fps} dx={dx}: crouch={saw_crouch} pounce={saw_pounce} hug={saw_hug} grasped={grasped}"
            );
            assert_eq!(g.cat.state, State::Sit, "{fps} dx={dx}");
        }

        // Gentle airborne toss -> Crouch -> Pounce -> Hug (gravity does not cancel with BallGone).
        let mut g = fixture_game(
            fps,
            CatTiming {
                pounce_percent: 100,
                ..CatTiming::default()
            },
        );
        g.throw(95., 25., -200., -30.);
        let mut saw_crouch = false;
        let mut saw_pounce = false;
        let mut saw_hug = false;
        for _ in 0..12 * fps {
            let s = step_layer(&mut g, ObjectLayer::Moving, &[], IDLE_SAMPLE);
            saw_crouch |= s == State::Crouch;
            saw_pounce |= s == State::Pounce;
            saw_hug |= s == State::Hug;
        }
        assert!(saw_crouch && saw_pounce && saw_hug, "{fps}");
        assert_eq!(g.cat.state, State::Sit, "{fps}");

        // Reduce Motion: rolled ball triggers QuietBat, never Pounce.
        let mut g = fixture_game(
            fps,
            CatTiming {
                pounce_percent: 100,
                ..CatTiming::default()
            },
        );
        g.snow.set_reduce_motion(true);
        roll_on_floor(&mut g, 55., -235.);
        let mut saw_crouch = false;
        let mut saw_bat = false;
        let mut saw_pounce = false;
        let mut min_x = f64::INFINITY;
        for _ in 0..5 * fps {
            let s = step_layer(&mut g, ObjectLayer::Moving, &[], IDLE_SAMPLE);
            saw_crouch |= s == State::Crouch;
            saw_bat |= s == State::Bat;
            saw_pounce |= s == State::Pounce;
            min_x = min_x.min(g.desk.balls().next().unwrap().x);
        }
        let final_x = g.desk.balls().next().unwrap().x;
        assert!(saw_crouch && saw_bat && !saw_pounce, "reduced {fps}");
        assert!(final_x > min_x + 5., "reduced {fps}: quiet bat missed");
    }
}

#[test]
fn working_user_throws_still_trigger_play_while_non_user_balls_are_ignored() {
    for fps in TEST_RATES {
        // Every definition of `working`: idle=None, idle_ms < quiet_ms, stale=true.
        for working in WORKING_SAMPLES {
            // User-rolled ball while working -> noticed, crouched, pounced.
            let mut g = fixture_game(
                fps,
                CatTiming {
                    pounce_percent: 100,
                    ..CatTiming::default()
                },
            );
            roll_on_floor(&mut g, 85., -230.);
            let mut saw_crouch = false;
            let mut saw_pounce = false;
            let mut saw_hug = false;
            for _ in 0..12 * fps {
                let s = step_layer(&mut g, ObjectLayer::Moving, &[], working);
                saw_crouch |= s == State::Crouch;
                saw_pounce |= s == State::Pounce;
                saw_hug |= s == State::Hug;
            }
            assert!(
                saw_crouch && saw_pounce && saw_hug,
                "{fps} {working:?}: user roll ignored while working"
            );

            // Non-user ball (make_snowball drop) while working -> ignored.
            let mut g = fixture_game(
                fps,
                CatTiming {
                    pounce_percent: 100,
                    ..CatTiming::default()
                },
            );
            let target_x = f64::from(g.cat.drawing.uniforms.anchor[0]) + 50.;
            g.desk.make_snowball(target_x, None, &[], false).unwrap();
            for _ in 0..3 * fps {
                let s = step_layer(&mut g, ObjectLayer::Moving, &[], working);
                assert_eq!(
                    s,
                    State::Sit,
                    "{fps} {working:?}: non-user ball should be ignored while working"
                );
            }
        }
    }
}

#[test]
fn walking_cat_startles_at_fast_ball_and_stops_to_play_with_slow_ball() {
    let stroll = |pounce_percent| CatTiming {
        sit_to_loaf: [1; 2],
        loaf_to_lie_down: [1; 2],
        sleep_to_wake: [1; 2],
        walk_stroll: [8000; 2],
        rise_percent: 100,
        stroll_percent: 100,
        pounce_percent,
        ..CatTiming::default()
    };
    for fps in TEST_RATES {
        // Walking cat + slow ball (while working!) -> stops walking, crouches, pounces & hugs.
        let mut g = fixture_game(fps, stroll(100));
        for _ in 0..20 * fps {
            if step_layer(&mut g, ObjectLayer::Moving, &[], IDLE_SAMPLE) == State::Walk {
                break;
            }
        }
        assert_eq!(g.cat.state, State::Walk, "{fps}");
        roll_on_floor(&mut g, 95., -220.);
        let mut saw_stop = false;
        let mut saw_crouch = false;
        let mut saw_pounce = false;
        let mut saw_hug = false;
        for _ in 0..14 * fps {
            let s = step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
            saw_stop |= s == State::Stop;
            saw_crouch |= s == State::Crouch;
            saw_pounce |= s == State::Pounce;
            saw_hug |= s == State::Hug;
        }
        assert!(
            saw_stop && saw_crouch && saw_pounce && saw_hug,
            "walk+play {fps}: stop={saw_stop} crouch={saw_crouch} pounce={saw_pounce} hug={saw_hug}"
        );

        // Walking cat + fast throw -> startles, flinches, ball rebounds.
        let mut g = fixture_game(fps, stroll(0));
        for _ in 0..20 * fps {
            if step_layer(&mut g, ObjectLayer::Moving, &[], IDLE_SAMPLE) == State::Walk {
                break;
            }
        }
        assert_eq!(g.cat.state, State::Walk, "{fps}");
        g.throw(140., 30., -800., -40.);
        let mut saw_startled = false;
        let mut saw_flinch = false;
        let mut min_x = f64::INFINITY;
        let mut rebounded = false;
        for _ in 0..3 * fps {
            let s = step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
            if s == State::Startled {
                saw_startled = true;
                if g.cat.drawing.current_track() == Some("flinch") {
                    saw_flinch = true;
                }
            }
            let bx = g.desk.balls().next().unwrap().x;
            if bx < min_x {
                min_x = bx;
            } else if bx > min_x + 0.5 {
                rebounded = true;
            }
        }
        assert!(
            saw_startled && saw_flinch && rebounded,
            "walk+startle {fps}: startled={saw_startled} flinch={saw_flinch} rebounded={rebounded}"
        );
    }
}

#[test]
fn a_thrown_ball_is_always_touched_wherever_it_stops() {
    for (d, sign) in (18..160).step_by(7).flat_map(|d| [(d, 1.), (d, -1.)]) {
        let mut g = fixture_game(30, CatTiming::default());
        // Keep room for the walk on the left as well.
        let anchor = f64::from(g.cat.drawing.uniforms.anchor[0]);
        if sign < 0. && f64::from(d) + 60. > anchor - NEW_RADIUS {
            continue;
        }
        roll_on_floor(&mut g, sign * (f64::from(d) + 16.), sign * -140.);
        let mut touched = false;
        for _ in 0..25 * 30 {
            let rest = !g.desk.has_flights();
            step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
            touched |= g.desk.grasp_id().is_some() || rest && g.desk.has_flights();
        }
        assert!(touched, "the cat missed a ball {d} pt away on side {sign}");
        assert_eq!(g.cat.state, State::Sit, "{d}");
    }
}

/// How deep the balls on the ground are in her body, at most.
fn sunk(g: &Game) -> f64 {
    let c = &g.cat.drawing.contact;
    let [head, hips] = c.spine;
    let parts = [head, c.chest, hips].map(|at| g.cat.drawing.world(at));
    g.desk
        .balls()
        .flat_map(|b| {
            let deep = move |([x, y], r): ([f64; 2], f64)| r + b.r - (b.x - x).hypot(b.y - y);
            parts.into_iter().zip(GIRTH).map(deep)
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn a_ball_of_any_size_is_set_in_motion_and_none_rests_inside_her() {
    // The made-up cat turns around in one frame.
    let ginger = testing::captures_path().join("ginger.mcat");
    let limit = if ginger.is_file() { 2.5 } else { 6. };
    for radius in [12., 16., 20., 30., 45.] {
        for (gap, sign) in [(8., 1.), (45., 1.), (90., 1.), (8., -1.), (45., -1.)] {
            let case = format!("{radius} pt, {} away", sign * gap);
            let mut g = fixture_game(30, CatTiming::default());
            roll_ball(&mut g, radius, sign * (gap + 24. + radius), sign * -140.);
            let mut touched = false;
            for _ in 0..25 * 30 {
                let rest = !g.desk.has_flights();
                let state = step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
                touched |= rest && g.desk.has_flights();
                if !matches!(state, State::Bat | State::Startled) {
                    assert!(sunk(&g) < limit, "{case}: {state:?} {}", sunk(&g));
                }
            }
            assert!(touched, "{case}: never touched");
            assert_eq!(g.cat.state, State::Sit, "{case}");
        }
    }
}

#[test]
fn a_big_ball_gives_a_little_under_both_paws_and_rolls_back() {
    let drawn = testing::captures_path().join("ginger.mcat").is_file();
    for (fps, sign) in [(30, 1.), (60, -1.)] {
        for (radius, give) in [(18., 15. ..25.), (20., 4. ..6.), (45., 0.5..1.5)] {
            let case = format!("{radius} pt at {fps} fps");
            let mut g = fixture_game(fps, CatTiming::default());
            roll_ball(&mut g, radius, sign * (69. + radius), sign * -140.);
            let mut home = f64::NAN;
            let mut most = 0f64;
            let mut frame = 0;
            for _ in 0..20 * fps {
                if step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]) != State::Shove
                {
                    continue;
                }
                let ball = g.desk.balls().next().unwrap();
                if frame == 0 {
                    home = ball.x;
                }
                most = most.max((ball.x - home) * sign);
                let ms = frame * 1000 / fps;
                frame += 1;
                if drawn && radius >= 20. && (880..3600).contains(&ms) {
                    let paw = g.cat.drawing.contact.socket.unwrap();
                    let [x, y] = g.cat.drawing.world(paw);
                    let gap = (ball.x - x).hypot(ball.y - y) - ball.r;
                    assert!((-1. ..5.).contains(&gap), "{case}: {gap} at {ms} ms");
                }
            }
            assert!(give.contains(&most), "{case}: {most}");
            let left = (g.desk.balls().next().unwrap().x - home) * sign;
            assert_eq!(left, if radius < 20. { most } else { 0. }, "{case}");
            assert_eq!(g.cat.state, State::Sit, "{case}");
        }
    }
}

#[test]
fn put_down_on_a_ball_she_ends_up_beside_it() {
    for radius in [9., 20., 45.] {
        for dx in [-20., -4., 0., 11.] {
            let mut g = fixture_game(30, CatTiming::default());
            let ball = Saved {
                x: f64::from(g.cat.drawing.uniforms.anchor[0]) + dx,
                radii: vec![radius],
            };
            g.desk = Desk::new(576., 324., &[ball]);
            assert!(sunk(&g) > 1.5, "{radius} {dx} starts beside her");
            let mut near = None;
            for _ in 0..4 * 30 {
                step_layer(&mut g, ObjectLayer::Front, &[], WORKING_SAMPLES[1]);
                // The ball doesn't change sides with her while they overlap.
                let side = g.desk.near_balls();
                assert_eq!(*near.get_or_insert(side), side, "{radius} {dx}");
            }
            assert!(sunk(&g) < 1.5, "{radius} {dx}: {}", sunk(&g));
        }
    }
}

#[test]
fn a_ball_on_the_dock_is_out_of_reach_of_the_cat_on_the_floor() {
    let dock = Some(Rect::new(300., 260., 200., 64.));
    for resting in [false, true] {
        let mut g = fixture_game(30, CatTiming::default());
        g.snow.set_dock(dock);
        let anchor = f64::from(g.cat.drawing.uniforms.anchor[0]);
        let x = 330.;
        assert!(x - anchor < 160. + 40.);
        assert!(g.desk.add(x));
        assert!(g.desk.grab([x, 324. - NEW_RADIUS], 0.));
        let [vx, y] = if resting { [0., 240.] } else { [30., 200.] };
        g.desk.drag([x - vx * 0.07, y], 0.10);
        g.desk.drag([x, y], 0.17);
        g.desk.release(0.17);
        for _ in 0..20 * 30 {
            let state = step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
            assert!(
                !matches!(state, State::Bat | State::Pounce | State::Walk),
                "{state:?}"
            );
        }
        let b = g.desk.balls().next().unwrap();
        assert!((b.y + b.r - 260.).abs() < 1., "{b:?}");
        assert_eq!(g.cat.state, State::Sit);
    }
}

#[test]
fn a_ball_from_high_up_bounces_off_the_cat_or_breaks_beside_it() {
    let mut noticed = false;
    for fps in TEST_RATES {
        for dx in (-70i32..=70).step_by(14) {
            let case = format!("{fps} fps, {dx} pt away");
            let mut g = fixture_game(fps, CatTiming::default());
            g.throw(f64::from(dx), 290., 0., 200.);
            let mut startled = false;
            for _ in 0..10 * fps {
                let state = step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
                startled |= state == State::Startled;
                noticed |= state == State::Crouch;
            }
            let whole = g.desk.count() == 1;
            assert_eq!(startled, whole, "{case}");
            if dx == 0 {
                assert!(whole, "{case}");
            } else if dx.abs() >= 42 {
                assert!(!whole, "{case}");
            }
            assert_eq!(g.cat.state, State::Sit, "{case}");
        }
    }
    assert!(noticed, "the cat never watched a ball that broke");
}

#[test]
fn whatever_is_thrown_at_her_gets_an_answer() {
    use State::*;
    for fps in [30, 60] {
        for radius in [12., 16., 34., 60.] {
            for gap in [0., 10., 25., 60.] {
                for speed in [120., 240., 260., 450., 700.] {
                    let mut g = fixture_game(fps, CatTiming::default());
                    roll_ball(&mut g, radius, 34. + radius + gap, -speed);
                    let answered = (0..12 * fps).any(|_| {
                        let state =
                            step_layer(&mut g, ObjectLayer::Moving, &[], WORKING_SAMPLES[1]);
                        matches!(state, Bat | Pounce | Shove | Startled)
                    });
                    assert!(answered, "{radius} pt, {gap} away at {speed}, {fps} fps");
                }
            }
        }
    }
}
