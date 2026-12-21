//! Drive the actual hit target, desk drag, fall clock and Metal compositor.
use super::*;

type Sample = (usize, [f32; 2], [f32; 2]);

fn capture(
    stage: &mut Stage,
    recording: &mut Option<BufWriter<std::fs::File>>,
    trace: &mut Vec<Sample>,
    state: State,
    frame: i32,
) {
    stage.draw(&[]);
    let (_, pixels) = stage.target.front_pixels();
    let (edges, over) = effects_render::premultiplied_check(&pixels);
    assert!(edges > 100 && over == 0, "{state:?} {frame}");
    stage.scene.with_cat(|cat| {
        let a = &cat.unwrap().drawing;
        let key = a.preview_frame().expect("unexpected vector fallback").0;
        if let Some(out) = recording {
            out.write_all(&pixels).unwrap();
            trace.push((key, a.uniforms.anchor, a.vertices()[0].world));
        }
    });
}

#[test]
fn pick_up_mid_stride_and_lower_onto_four_paws() {
    let path = std::env::var_os("MISTLE_WALK_DROP_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    let mut desk = Desk::new(320., 180., &[]);
    resident(
        &stage,
        CatCoat::Black,
        CatTiming {
            sit_to_loaf: [450; 2],
            loaf_to_lie_down: [100; 2],
            sleep_to_wake: [200; 2],
            walk_stroll: [3600; 2],
            rise_percent: 100,
            stroll_percent: 100,
            ..Default::default()
        },
    );
    let start = (0..900)
        .find(|&i| stage.step_cat_with_idle(&mut desk, f64::from(i) / 30., IDLE) == State::Walk)
        .expect("stroll never started");
    let mut press = [0., 0.];
    let mut states = Vec::new();
    let mut trace = Vec::new();
    for i in 1..=132 {
        let now = f64::from(start + i) / 30.;
        if i == 13 {
            let x = stage
                .scene
                .with_cat(|c| c.unwrap().drawing.uniforms.anchor[0]);
            stage.snow.set_pointer(now, [x as f64, 158.]);
            let target = stage.cat_target();
            press = target.parts()[1].center;
            desk.set_cat(Some(target));
            assert!(desk.grab(press, now));
        }
        if (14..=79).contains(&i) {
            let t = (f64::from(i - 13) / 25.).min(1.);
            let u = t * (2. - t);
            let pos = [press[0] + 42. * u, press[1] - 60. * u];
            desk.drag(pos, now);
            stage.snow.set_pointer(now, pos);
        }
        if i == 80 {
            desk.release(now);
        }
        let state = stage.step_cat_with_idle(&mut desk, now, IDLE);
        if states.last() != Some(&state) {
            states.push(state);
        }
        capture(&mut stage, &mut recording, &mut trace, state, i);
    }
    if let Some(out) = &mut recording {
        out.flush().unwrap();
        println!("Stroll {trace:?}");
    }
    use State::*;
    assert_eq!(states, [Walk, Carried, Dangle, Land, Stand, Start]);
}

#[test]
fn hold_just_above_the_floor() {
    let path = std::env::var_os("MISTLE_LOW_DROP_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    let mut desk = Desk::new(320., 180., &[]);
    resident(&stage, CatCoat::Ginger, CatTiming::default());
    stage.snow.set_pointer(0., [109., 156.]);
    let mut press = [0., 0.];
    let mut trace = Vec::new();
    for i in 0..112 {
        let now = f64::from(i) / 30.;
        if i == 10 {
            let target = stage.cat_target();
            press = target.parts()[1].center;
            desk.set_cat(Some(target));
            assert!(desk.grab(press, now));
        }
        if (11..78).contains(&i) {
            let pos = [press[0] + 4. + f64::from(i - 11) * 0.42, press[1] - 2.];
            desk.drag(pos, now);
            stage.snow.set_pointer(now, pos);
        }
        if i == 78 {
            desk.release(now);
        }
        let state = stage.step_cat(&mut desk, now);
        if (11..78).contains(&i) {
            assert!(
                matches!(state, State::Carried | State::Dangle),
                "dropped on {i}"
            );
        }
        if i == 78 {
            assert_eq!(state, State::Land);
        }
        if i == 111 {
            assert_eq!(state, State::Stand);
        }
        capture(&mut stage, &mut recording, &mut trace, state, i);
    }
    if let Some(out) = &mut recording {
        out.flush().unwrap();
        println!("Low {trace:?}");
    }
}

#[test]
fn drag_and_release_over_snow() {
    let path = std::env::var_os("MISTLE_DROP_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    for (coat, height, release, reduced) in [
        (CatCoat::Black, 84., 79, false),
        (CatCoat::Ginger, 40., 24, false),
        (CatCoat::Grey, 18., 51, false),
        (CatCoat::White, 68., 64, true),
    ] {
        let mut stage = Stage::new([320, 180], 2, 30, None);
        stage.snow.set_reduce_motion(reduced);
        let mut desk = Desk::new(320., 180., &[]);
        resident(&stage, coat, CatTiming::default());
        stage.snow.set_pointer(0., [109., 156.]);
        let mut press = [0., 0.];
        let mut trace = vec![];
        let mut states = vec![];
        for i in 0..release + 42 {
            let now = f64::from(i) / 30.;
            if i == 10 {
                let target = stage.cat_target();
                press = target.parts()[1].center;
                desk.set_cat(Some(target));
                assert!(desk.grab(press, now));
            }
            if (11..release).contains(&i) {
                let t = (f64::from(i - 10) / 15.).min(1.);
                let u = t * (2. - t);
                let pan = f64::from(i - 10) / f64::from(release - 10);
                let pos = [press[0] + 96. * pan * pan, press[1] - height * u];
                desk.drag(pos, now);
                stage.snow.set_pointer(now, pos);
            }
            if i == release {
                desk.release(now);
            }
            let state = stage.step_cat(&mut desk, now);
            if states.last() != Some(&state) {
                states.push(state);
            }
            if recording.is_some() || i >= release - 2 || i <= 11 {
                capture(&mut stage, &mut recording, &mut trace, state, i);
            }
        }
        if let Some(out) = &mut recording {
            out.flush().unwrap();
            println!("{coat:?} {trace:?}");
        }
        use State::*;
        assert_eq!(
            states,
            if release == 24 {
                vec![Sit, Carried, Land, Stand]
            } else {
                vec![Sit, Carried, Dangle, Land, Stand]
            },
            "{coat:?}"
        );
    }
}
