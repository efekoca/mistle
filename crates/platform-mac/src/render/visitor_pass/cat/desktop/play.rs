//! Exercise the production 3D cat against live `Desk` snowballs.
use super::*;
use effects_core::objects::{Ball, NEW_RADIUS};

const WIDTH: usize = 320;
const HEIGHT: usize = 180;
const SCALE: usize = 2;
const FPS: usize = 30;
const OUT_WIDTH: usize = WIDTH * SCALE;
const OUT_HEIGHT: usize = HEIGHT * SCALE;
const OUT_BYTES: usize = OUT_WIDTH * OUT_HEIGHT * 4;
const THROW_FRAME: usize = FPS / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shot {
    Bat,
    QuietBat,
    PounceHug,
    RollBat,
    RollPounce,
    Startled,
    Behind,
    Chase,
}

impl Shot {
    fn parse(name: &str) -> Self {
        match name {
            "bat" => Self::Bat,
            "quiet-bat" => Self::QuietBat,
            "pounce-hug" => Self::PounceHug,
            "roll-bat" => Self::RollBat,
            "roll-pounce" => Self::RollPounce,
            "startled" => Self::Startled,
            "behind" => Self::Behind,
            "chase" => Self::Chase,
            other => {
                panic!(
                    "unknown MISTLE_PLAY_SHOT {other:?}; expected bat, quiet-bat, pounce-hug, roll-bat, roll-pounce, startled, behind, or chase"
                )
            }
        }
    }

    fn expected(self) -> State {
        match self {
            Self::Bat | Self::QuietBat | Self::RollBat => State::Bat,
            Self::PounceHug | Self::RollPounce | Self::Chase => State::Hug,
            Self::Startled | Self::Behind => State::Startled,
        }
    }
}

// Bring a real ball in from the edge of the desktop. Keep the final
// pointer samples linear so release and the first physics step agree.
fn approach(desk: &mut Desk, origin: f64, shot: Shot, frame: usize) {
    let rest_y = HEIGHT as f64 - NEW_RADIUS;
    let now = frame as f64 / FPS as f64;
    if matches!(shot, Shot::RollBat | Shot::RollPounce | Shot::Chase) {
        let (dx, vx) = match shot {
            Shot::RollBat => (55., -235.),
            Shot::RollPounce => (85., -230.),
            Shot::Chase => (140., -140.),
            _ => unreachable!(),
        };
        let left = (THROW_FRAME - frame) as f64 / FPS as f64;
        let x = (origin + dx - vx * left).min(WIDTH as f64 - NEW_RADIUS);
        if frame == 1 {
            assert!(desk.add(x));
            assert!(desk.grab([x, rest_y], 0.));
        }
        desk.drag([x, rest_y], now);
        let _ = desk.take_scoop();
        if frame == THROW_FRAME {
            desk.release(now);
        }
        return;
    }
    let (dx, height, vx, vy) = match shot {
        Shot::Bat | Shot::QuietBat => (27., 8., -20., 0.),
        Shot::PounceHug => (66., 10., -150., -30.),
        Shot::Startled => (132., 26., -820., -45.),
        Shot::Behind => (-80., 24., 640., -45.),
        Shot::RollBat | Shot::RollPounce | Shot::Chase => unreachable!(),
    };
    let left = (THROW_FRAME - frame) as f64 / FPS as f64;
    let lead = (left - 2. / FPS as f64).max(0.);
    let x = origin + dx - vx * left + dx.signum() * 275. * lead * lead;
    let y = rest_y - height - vy * left.min(2. / FPS as f64) - 42. * lead;
    if frame == 1 {
        let start = x.clamp(NEW_RADIUS, WIDTH as f64 - NEW_RADIUS);
        assert!(desk.add(start));
        assert!(desk.grab([start, rest_y], 0.));
    }
    desk.drag([x, y], now);
    if frame == THROW_FRAME {
        desk.release(now);
    }
}

fn snow_pixels_in_ball(pixels: &[u8], ball: Ball, fraction: f64) -> (usize, usize) {
    let cx = ball.x * SCALE as f64;
    let cy = ball.center_y() * SCALE as f64;
    let r = ball.r * SCALE as f64 * fraction;
    let r2 = r * r;
    let x0 = (cx - r).floor().max(0.) as usize;
    let x1 = (cx + r).ceil().min((OUT_WIDTH - 1) as f64) as usize;
    let y0 = (cy - r).floor().max(0.) as usize;
    let y1 = (cy + r).ceil().min((OUT_HEIGHT - 1) as f64) as usize;
    let (mut snow, mut total) = (0, 0);
    for y in y0..=y1 {
        let dy = y as f64 + 0.5 - cy;
        for x in x0..=x1 {
            let dx = x as f64 + 0.5 - cx;
            if dx * dx + dy * dy <= r2 {
                total += 1;
                let p = &pixels[(y * OUT_WIDTH + x) * 4..];
                if p[3] >= 240
                    && p[0] >= 170
                    && p[1] >= 165
                    && p[2] >= 150
                    && p[0].saturating_add(4) >= p[2]
                {
                    snow += 1;
                }
            }
        }
    }
    (snow, total)
}

fn run_shot(shot: Shot, mut recording: Option<&mut BufWriter<std::fs::File>>) {
    let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, FPS, None);
    let mut desk = Desk::new(WIDTH as f64, HEIGHT as f64, &[]);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    stage.snow.set_reduce_motion(shot == Shot::QuietBat);
    let pile = [stage.pile(std::array::from_fn(|i| {
        ((3.2 + 0.45 * (i as f32 * 0.14).cos()) * 256.) as u32
    }))];
    let default_coat = match shot {
        Shot::PounceHug | Shot::RollPounce => CatCoat::Ginger,
        Shot::Bat | Shot::RollBat => CatCoat::Grey,
        Shot::QuietBat => CatCoat::White,
        Shot::Startled | Shot::Behind => CatCoat::Black,
        Shot::Chase => CatCoat::Ginger,
    };
    let coat = std::env::var("MISTLE_PLAY_COAT")
        .ok()
        .as_deref()
        .and_then(|name| match name {
            "ginger" => Some(CatCoat::Ginger),
            "grey" => Some(CatCoat::Grey),
            "white" => Some(CatCoat::White),
            "black" => Some(CatCoat::Black),
            _ => None,
        })
        .unwrap_or(default_coat);
    resident(
        &stage,
        coat,
        CatTiming {
            pounce_percent: if shot == Shot::RollBat { 0 } else { 100 },
            ..Default::default()
        },
    );

    let expected = shot.expected();
    let min_frames = if recording.is_some() {
        if matches!(shot, Shot::PounceHug | Shot::RollPounce) {
            6 * FPS
        } else {
            3 * FPS
        }
    } else {
        0
    };
    let settle_goal = if recording.is_some() { FPS / 2 } else { 5 };
    let max_frames = if shot == Shot::Chase { 24 } else { 14 } * FPS;

    let mut states = Vec::new();
    let mut initial_anchor = 0.;
    let mut min_ball_x = f64::INFINITY;
    let mut grasp_frames = 0usize;
    let mut was_grasped = false;
    let mut released_after_grasp = false;
    let mut release_x = None;
    let mut hug_ball_visible = false;
    let mut throw_ball_visible = false;
    let mut final_ball_visible = false;
    let mut saw_expected = false;
    let mut settled = 0usize;

    for i in 0..max_frames {
        let now = i as f64 / FPS as f64;
        if i == 1 {
            initial_anchor = stage
                .scene
                .with_cat(|cat| f64::from(cat.unwrap().drawing.uniforms.anchor[0]));
        }
        if (1..=THROW_FRAME).contains(&i) {
            approach(&mut desk, initial_anchor, shot, i);
        }
        // `step_cat` runs `step_objects_with_cat`, transferring live `Desk` balls
        // into `stage.snow` via `set_desktop` before `stage.draw`.
        let state = stage.step_cat(&mut desk, now);
        let changed = states.last() != Some(&state);
        if changed {
            states.push(state);
        }
        if i < THROW_FRAME {
            assert_eq!(state, State::Sit, "{shot:?} pre-throw frame {i}");
            assert_eq!(
                desk.count(),
                usize::from(i > 0),
                "{shot:?} pre-throw frame {i}"
            );
        } else {
            assert_eq!(desk.count(), 1, "{shot:?} frame {i}");
            let ball = desk.balls().next().unwrap();
            min_ball_x = min_ball_x.min(ball.x);
        }

        saw_expected |= state == expected;
        let grasped = desk.grasp_id().is_some();
        if grasped {
            grasp_frames += 1;
        } else if was_grasped {
            released_after_grasp = true;
            release_x.get_or_insert_with(|| desk.balls().next().unwrap().x);
        }
        let grasp_changed = grasped != was_grasped;
        was_grasped = grasped;

        stage.scene.with_cat(|cat| {
            let cat = cat.unwrap();
            assert!(
                cat.drawing.preview_frame().is_some(),
                "{shot:?} frame {i} {state:?}"
            );
            if grasped {
                assert_eq!(state, State::Hug, "{shot:?} frame {i}");
                assert_eq!(
                    cat.drawing.ball_layer().map(|(index, _)| index),
                    Some(0),
                    "{shot:?} frame {i}"
                );
            } else {
                assert!(
                    cat.drawing.ball_layer().is_none(),
                    "{shot:?} frame {i} {state:?}"
                );
            }
        });

        if saw_expected && state == State::Sit && !grasped && !desk.has_flights() {
            settled += 1;
        } else {
            settled = 0;
        }
        let done = settled >= settle_goal && i + 1 >= min_frames;
        let should_draw = recording.is_some()
            || i == 0
            || i == THROW_FRAME
            || changed
            || grasp_changed
            || (grasped && grasp_frames == 15)
            || i % 10 == 0
            || done;

        if should_draw {
            assert_eq!(
                stage.snow.params().ball_count as usize,
                desk.count(),
                "{shot:?} frame {i}"
            );
            if let Some(ball) = desk.balls().next() {
                let drawn = stage.snow.params().balls[0];
                assert!(
                    (drawn[0] - ball.x as f32).abs() < 1e-3
                        && (drawn[1] - ball.center_y() as f32).abs() < 1e-3,
                    "{shot:?} frame {i}: snow ball {drawn:?} vs desk ({}, {})",
                    ball.x,
                    ball.center_y()
                );
            }
            stage.draw(if i == 0 { &pile } else { &[] });
            let (w, pixels) = stage.target.front_pixels();
            assert_eq!((w, pixels.len()), (OUT_WIDTH, OUT_BYTES));
            assert_eq!(
                effects_render::premultiplied_check(&pixels).1,
                0,
                "{shot:?} frame {i}"
            );
            if i == 0 {
                let transparent = pixels[..OUT_BYTES / 2]
                    .chunks_exact(4)
                    .filter(|p| p[3] == 0)
                    .count();
                assert!(
                    transparent > OUT_WIDTH * OUT_HEIGHT * 9 / 20,
                    "{shot:?}: expected transparent desktop sky, got {transparent}"
                );
            }
            if let Some(ball) = desk.balls().next() {
                if i == THROW_FRAME {
                    let (snow, total) = snow_pixels_in_ball(&pixels, ball, 0.55);
                    assert!(
                        total > 0 && snow * 10 >= total * 9,
                        "{shot:?} frame {i}: live ball missing ({snow}/{total} snow px)"
                    );
                    throw_ball_visible = true;
                }
                if grasped {
                    let (snow, _) = snow_pixels_in_ball(&pixels, ball, 0.85);
                    hug_ball_visible |= snow >= 80;
                }
                if done {
                    let (snow, total) = snow_pixels_in_ball(&pixels, ball, 0.55);
                    final_ball_visible = total > 0 && snow * 10 >= total * 9;
                }
            }
            if let Some(out) = &mut recording {
                out.write_all(&pixels).unwrap();
            }
        }
        if done {
            break;
        }
    }

    assert!(
        settled >= settle_goal,
        "{shot:?}: never returned to settled Sit; states={states:?}"
    );
    assert!(throw_ball_visible, "{shot:?}: thrown ball was not visible");
    assert!(final_ball_visible, "{shot:?}: settled ball was not visible");
    assert_eq!(desk.count(), 1, "{shot:?}");
    assert!(desk.grasp_id().is_none(), "{shot:?}");
    assert!(!desk.has_flights(), "{shot:?}");
    stage.scene.with_cat(|cat| {
        let cat = cat.unwrap();
        assert!(cat.drawing.preview_frame().is_some(), "{shot:?}");
        assert!(cat.drawing.ball_layer().is_none(), "{shot:?}");
    });

    let final_anchor = stage
        .scene
        .with_cat(|cat| f64::from(cat.unwrap().drawing.uniforms.anchor[0]));
    let final_ball = desk.balls().next().unwrap();
    match shot {
        Shot::Bat | Shot::QuietBat | Shot::RollBat => {
            if shot == Shot::RollBat {
                assert_eq!(states, [State::Sit, State::Crouch, State::Bat, State::Sit]);
            } else {
                assert_eq!(states, [State::Sit, State::Bat, State::Sit]);
            }
            assert_eq!(grasp_frames, 0);
            let (reach, travel) = if shot == Shot::QuietBat {
                (24., 6.)
            } else {
                (38., 17.)
            };
            assert!(
                final_ball.x > initial_anchor + reach && final_ball.x > min_ball_x + travel,
                "bat did not propel ball forward: anchor={initial_anchor} min={min_ball_x} final={}",
                final_ball.x
            );
        }
        Shot::PounceHug | Shot::RollPounce | Shot::Chase => {
            let catch = [
                State::Sit,
                State::Crouch,
                State::Pounce,
                State::Hug,
                State::Sit,
            ];
            if shot == Shot::Chase {
                assert_eq!(states[..2], catch[..2]);
                assert!(states.contains(&State::Walk));
                assert_eq!(states[states.len() - 4..], catch[1..]);
            } else {
                assert_eq!(states, catch);
            }
            assert!(
                (193..=194).contains(&grasp_frames),
                "expected a 6.44 s grasp, got {grasp_frames} frames"
            );
            assert!(released_after_grasp, "pounce-hug never released ball");
            assert!(hug_ball_visible, "live ball was not visible during Hug");
            let release_x = release_x.expect("ball release position");
            assert!(
                final_ball.x > release_x + 8. && final_ball.x > final_anchor + 8.,
                "hug release did not roll the ball forward: anchor={final_anchor} release={release_x} final={}",
                final_ball.x
            );
        }
        Shot::Startled => {
            assert_eq!(
                states,
                [State::Sit, State::Startled, State::Shake, State::Sit]
            );
            assert_eq!(grasp_frames, 0);
            assert!(
                final_anchor < initial_anchor - 1.,
                "startled did not recoil: {initial_anchor} -> {final_anchor}"
            );
            assert!(
                min_ball_x > initial_anchor && final_ball.x > min_ball_x,
                "startled ball did not rebound: anchor={initial_anchor} final={}",
                final_ball.x
            );
        }
        Shot::Behind => {
            assert_eq!(
                states,
                [
                    State::Sit,
                    State::Startled,
                    State::Turn,
                    State::Shake,
                    State::Sit,
                ]
            );
            assert!(
                final_anchor > initial_anchor + 1.,
                "startled did not recoil: {initial_anchor} -> {final_anchor}"
            );
            assert!(final_ball.x < initial_anchor);
        }
    }
}

#[test]
fn production_snowball() {
    let path = std::env::var_os("MISTLE_PLAY_BGRA").filter(|v| !v.is_empty());
    if path.is_none() && !source().is_dir() {
        return;
    }
    let selected = std::env::var("MISTLE_PLAY_SHOT")
        .ok()
        .filter(|s| !s.is_empty())
        .map(|s| Shot::parse(&s));
    if let Some(path) = path {
        let shot = selected.unwrap_or(Shot::PounceHug);
        let mut out = BufWriter::new(std::fs::File::create_new(path).unwrap());
        run_shot(shot, Some(&mut out));
        out.flush().unwrap();
        return;
    }
    if let Some(shot) = selected {
        run_shot(shot, None);
    } else {
        for shot in [
            Shot::Bat,
            Shot::QuietBat,
            Shot::PounceHug,
            Shot::RollBat,
            Shot::RollPounce,
            Shot::Startled,
            Shot::Behind,
            Shot::Chase,
        ] {
            run_shot(shot, None);
        }
    }
}

#[test]
fn production_floor_roll() {
    let path = std::env::var_os("MISTLE_ROLL_BGRA").filter(|v| !v.is_empty());
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let rest_y = HEIGHT as f64 - NEW_RADIUS;
    let release_x = 110.0;
    let start_x = 20.0;

    for (speed, drag_frames, expected) in [(300.0, 9usize, 47.94), (900.0, 3usize, 125.73)] {
        let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, FPS, None);
        let mut desk = Desk::new(WIDTH as f64, HEIGHT as f64, &[]);
        stage.snow.set_wind(WINDS[0].1);
        stage.snow.set_power_scale(0.6);
        let pile = [stage.pile(std::array::from_fn(|i| {
            ((3.2 + 0.45 * (i as f32 * 0.14).cos()) * 256.) as u32
        }))];

        let pause = 8usize;
        let release_frame = pause + drag_frames;
        let total = release_frame + 42;
        assert!(desk.add(start_x));
        let mut released_at = 0.0;
        let mut settled_at = 0.0;

        for i in 0..total {
            let now = i as f64 / FPS as f64;
            if i == pause {
                assert!(desk.grab([start_x, rest_y], now));
            }
            if i > pause && i <= release_frame {
                let t = (i - pause) as f64 / drag_frames as f64;
                let x = start_x + (release_x - start_x) * t;
                desk.drag([x, rest_y], now);
                let _ = desk.take_scoop();
                if i == release_frame {
                    desk.release(now);
                    released_at = desk.balls().next().unwrap().x;
                }
            }
            stage
                .snow
                .step_objects(&mut desk, ObjectLayer::Moving, &[], now, Some(0));
            if i > release_frame && !desk.has_flights() && settled_at == 0.0 {
                settled_at = desk.balls().next().unwrap().x;
            }
            if recording.is_some() || i == 0 || i == release_frame || i + 1 == total {
                stage.draw(if i == 0 { &pile } else { &[] });
                let (w, pixels) = stage.target.front_pixels();
                assert_eq!((w, pixels.len()), (OUT_WIDTH, OUT_BYTES));
                assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
                if let Some(out) = &mut recording {
                    out.write_all(&pixels).unwrap();
                }
            }
        }
        assert!(!desk.has_flights(), "speed={speed}: roll did not settle");
        let travel = settled_at - released_at;
        assert!(
            (travel - expected).abs() < 0.25,
            "speed={speed}: travel={travel} expected={expected}"
        );
    }
    if let Some(mut out) = recording {
        out.flush().unwrap();
    }
}
