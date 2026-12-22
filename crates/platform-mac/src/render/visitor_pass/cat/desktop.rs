//! Exercise the production resident with the optional captured animation set.
use super::*;
use effects_render::cat::FrameSet;
use std::path::PathBuf;

mod curiosity;
mod displays;
mod drops;
mod life;
mod paw_prints;
mod play;
mod reactions;
mod shedding;
mod turns;
mod windows;

pub(super) fn source() -> PathBuf {
    std::env::var_os("MISTLE_CAT_CAPTURES").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
        PathBuf::from,
    )
}

pub(super) fn resident(stage: &Stage, coat: CatCoat, timing: CatTiming) {
    let path = source().join(format!("{coat:?}.mcat").to_lowercase());
    let captures = FrameSet::parse(std::fs::read(path).unwrap()).unwrap();
    stage.scene.update_cat(
        coat,
        || Cat::new(17, &stage.snow, timing),
        |cat| cat.set_frames(Some(captures)),
    );
}

pub(super) fn fixture_resident(stage: &Stage, coat: CatCoat, timing: CatTiming) {
    let captures = effects_render::cat::testing::fixture_frames();
    stage.scene.update_cat(
        coat,
        || Cat::new(17, &stage.snow, timing),
        |cat| cat.set_frames(Some(captures)),
    );
}

#[test]
fn coats_share_the_live_snow_bed_hit_regions_and_window_mask() {
    if !source().is_dir() {
        return;
    }
    for (coat, scale, dock) in [
        (CatCoat::Ginger, 2, None),
        (CatCoat::Black, 1, Some(Rect::new(8., 96., 240., 48.))),
        (CatCoat::Grey, 2, Some(Rect::new(8., 96., 240., 48.))),
        (CatCoat::White, 1, None),
    ] {
        let mut stage = Stage::new([256, 144], scale, 30, dock);
        let mut desk = Desk::new(256., 144., &[]);
        resident(&stage, coat, CatTiming::default());
        let y = dock.map_or(144., |d| d.y);
        stage.snow.set_pointer(0.1, [90., y - 24.]);
        stage.step_cat(&mut desk, 0.1);
        stage.draw(&[]);
        assert!(stage.scene.copying_cat_bed());
        let bare = stage.top();
        let (width, pixels) = stage.target.front_pixels();
        assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
        let target = stage.cat_target();
        assert_eq!(target.parts().len(), 3);
        for part in target.parts() {
            let [x, y] = part.center.map(|p| (p * scale as f64) as usize);
            assert!(pixels[(y * width + x) * 4 + 3] > 200, "{coat:?} {x} {y}");
        }
        stage.step_cat(&mut desk, 0.13);
        stage.draw_with_windows(
            &[],
            &[Window {
                id: 1,
                frame: Rect::new(0., 0., 256., 144.),
                seen: 0.,
            }],
        );
        assert!(stage.target.front_pixels().1.iter().all(|&x| x == 0));
        stage.step_cat(&mut desk, 0.16);
        let rise = (bare - stage.crown(10)) as f64 / scale as f64;
        assert!((rise - 7.).abs() <= 1., "{coat:?} rise={rise}");
        stage.step_cat(&mut desk, 0.2);
        let lifted = stage.cat_target();
        assert!(
            (target.anchor[1] - lifted.anchor[1] - 7.).abs() <= 1.,
            "{coat:?} before {:?}, after {:?}",
            target.anchor,
            lifted.anchor
        );
        desk.set_cat(Some(lifted));
        let point = lifted.parts()[0].center;
        assert!(desk.grab(point, 0.2));
        desk.drag([point[0] + 10., point[1] - 38.], 0.3);
        for i in 0..48 {
            let state = stage.step_cat(&mut desk, 0.3 + f64::from(i) / 30.);
            assert!(matches!(state, State::Carried | State::Dangle));
            stage.draw(&[]);
        }
        desk.release(2.);
        assert_eq!(stage.step_cat(&mut desk, 2.), State::Land);
        stage.draw(&[]);
        stage.scene.with_cat(|cat| {
            let cat = cat.unwrap();
            assert!(cat.drawing.preview_frame().is_some());
            cat.set_frames(None);
        });
        stage.step_cat(&mut desk, 2.1);
        stage.draw(&[]);
        stage
            .scene
            .with_cat(|cat| assert!(cat.unwrap().drawing.preview_frame().is_none()));
    }
}

#[test]
fn queued_pose_uploads_match_a_synchronized_draw() {
    if !source().is_dir() {
        return;
    }
    let mut stage = Stage::new([256, 144], 2, 30, None);
    resident(
        &stage,
        CatCoat::Black,
        CatTiming {
            sit_to_loaf: [50; 2],
            ..Default::default()
        },
    );
    // Keep several changing poses in flight before reading the last one.
    let mut indices = Vec::new();
    assert!(stage.target.present(|texture| {
        for _ in 0..24 {
            stage.scene.with_cat(|resident| {
                let cat = resident.unwrap();
                cat.step(&stage.snow, IDLE, &stage.visit, &Plow::default());
                indices.push(cat.drawing.preview_frame().unwrap().0);
            });
            let params = stage.snow.step(&[], &[]);
            stage.scene.render(&stage.queue, texture, params, &[]);
        }
    }));
    let fence = stage.queue.commandBuffer().unwrap();
    fence.commit();
    fence.waitUntilCompleted();
    indices.dedup();
    assert!(indices.len() > 12);
    let (_, queued) = stage.target.front_pixels();
    assert!(queued.iter().any(|&x| x != 0));
    stage.draw(&[]);
    let (_, synced) = stage.target.front_pixels();
    assert!(queued == synced);
}

#[test]
fn scheduled_snowflake() {
    let path = std::env::var_os("MISTLE_FLAKE_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let coat = match std::env::var("MISTLE_FLAKE_COAT").as_deref() {
        Ok("black") => CatCoat::Black,
        Ok("white") => CatCoat::White,
        Ok("grey") => CatCoat::Grey,
        _ => CatCoat::Ginger,
    };
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    let mut desk = Desk::new(320., 180., &[]);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    let pile = [stage.pile(std::array::from_fn(|i| {
        ((3.2 + 0.45 * (i as f32 * 0.14).cos()) * 256.) as u32
    }))];
    resident(&stage, coat, CatTiming::default());
    let mut samples = Vec::new();
    for i in 0..420 {
        assert_eq!(
            stage.step_cat_with_idle(&mut desk, f64::from(i) / 30., IDLE),
            State::Sit
        );
        let index = stage
            .scene
            .with_cat(|cat| cat.unwrap().drawing.preview_frame().unwrap().0);
        samples.push(index);
        if recording.is_some() || i % 10 == 0 {
            stage.draw(if i == 0 { &pile } else { &[] });
            let (w, pixels) = stage.target.front_pixels();
            assert_eq!((w, pixels.len()), (640, 640 * 360 * 4));
            assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
            if let Some(out) = &mut recording {
                out.write_all(&pixels).unwrap();
            }
        }
    }
    if let Some(out) = &mut recording {
        out.flush().unwrap();
    }
    // At 30 Hz the first sample after settling at 3.25 s is frame 98.
    // Millisecond rounding occasionally repeats a capture or advances two.
    let reach = &samples[98..355];
    for (i, &index) in reach.iter().enumerate() {
        let expected = reach[0] + (i as f64 * 255. / (8.55 * 30.)).round() as usize;
        assert!(
            index.abs_diff(expected) <= 1,
            "{coat:?} {i}: {index} vs {expected}"
        );
    }
    assert!(samples[97] < reach[0] && samples[355] < reach[0]);
}

#[test]
fn black_coat_folds_and_wakes_in_order() {
    let path = std::env::var_os("MISTLE_TUCK_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    for (fps, reduced) in [(15, false), (30, false), (60, false), (30, true)] {
        let film = recording.is_some() && fps == 30 && !reduced;
        let mut stage = Stage::new([320, 180], 2, fps, None);
        let mut desk = Desk::new(320., 180., &[]);
        stage.snow.set_reduce_motion(reduced);
        resident(
            &stage,
            CatCoat::Black,
            CatTiming {
                sit_to_loaf: [700; 2],
                loaf_to_lie_down: [900; 2],
                sleep_to_wake: [2400; 2],
                ..Default::default()
            },
        );
        let mut indices = Vec::new();
        let mut turn_start = None;
        let mut previous = None;
        let mut states = Vec::new();
        for n in 0..20 * fps {
            let state = stage.step_cat_with_idle(&mut desk, n as f64 / fps as f64, IDLE);
            if states.last() != Some(&state) {
                states.push(state);
                if let (Some(start), Some(last)) = (turn_start.take(), previous.take()) {
                    // A frozen turn would also be monotone. Check the whole
                    // excursion, allowing a sample either side of each cue.
                    let span = if state == State::Sleep { 86 } else { 132 };
                    assert!((span - 4..=span).contains(&(last - start)), "{states:?}");
                }
            }
            if state == State::Yawn || (state == State::Sit && states.len() > 1) {
                break;
            }
            let index = stage
                .scene
                .with_cat(|cat| cat.unwrap().drawing.preview_frame().unwrap().0);
            if matches!(state, State::LieDown | State::WakeUp) {
                // Each turn is a contiguous 30 Hz take. At low refresh
                // rates allow one extra sample for millisecond rounding.
                if let Some(last) = previous {
                    assert!(
                        (last..=last + 30_usize.div_ceil(fps) + 1).contains(&index),
                        "{fps} Hz {state:?} at {n}: {last} -> {index}"
                    );
                }
                turn_start.get_or_insert(index);
                previous = Some(index);
            }
            if film {
                indices.push(index);
                stage.draw(&[]);
                let (_, bytes) = stage.target.front_pixels();
                assert_eq!(effects_render::premultiplied_check(&bytes).1, 0);
                recording.as_mut().unwrap().write_all(&bytes).unwrap();
            }
        }
        assert!(
            states.starts_with(&[
                State::Sit,
                State::Loaf,
                State::LieDown,
                State::Sleep,
                State::WakeUp
            ]) && states.len() == 6,
            "{fps} Hz {states:?}"
        );
        if film {
            recording.as_mut().unwrap().flush().unwrap();
            println!("Black {indices:?}");
        }
    }
}

#[test]
fn scheduled_desktop_cycle() {
    let path = std::env::var_os("MISTLE_DESKTOP_BGRA");
    if path.is_none() && !source().is_dir() {
        return;
    }
    let mut recording = path.map(|p| BufWriter::new(std::fs::File::create_new(p).unwrap()));
    let mut stage = Stage::new([320, 180], 2, 30, None);
    let mut desk = Desk::new(320., 180., &[]);
    stage.snow.set_wind(WINDS[0].1);
    stage.snow.set_power_scale(0.6);
    let pile = [stage.pile(std::array::from_fn(|i| {
        ((3.2 + 0.45 * (i as f32 * 0.14).cos()) * 256.) as u32
    }))];
    // Only long idle holds are abbreviated. Use real motion durations and
    // the same scheduler, pointer, snow, command buffers and masks as the app.
    resident(
        &stage,
        CatCoat::Ginger,
        CatTiming {
            sit_to_loaf: [1700; 2],
            loaf_to_lie_down: [900; 2],
            sleep_to_wake: [3300; 2],
            walk_stroll: [2450; 2],
            rise_percent: 100,
            stroll_percent: 100,
            snow_fill: 180_000,
            ..Default::default()
        },
    );
    let mut states = Vec::new();
    for i in 0..900 {
        let state = stage.step_cat_with_idle(&mut desk, f64::from(i) / 30., IDLE);
        if states.last() != Some(&state) {
            states.push(state);
        }
        stage.scene.with_cat(|cat| {
            let cat = cat.unwrap();
            assert!(cat.drawing.preview_frame().is_some(), "{i} {state:?}");
        });
        if recording.is_some() || i % 10 == 0 {
            stage.draw(if i == 0 { &pile } else { &[] });
            let (w, pixels) = stage.target.front_pixels();
            assert_eq!((w, pixels.len()), (640, 640 * 360 * 4));
            assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
            if let Some(out) = &mut recording {
                out.write_all(&pixels).unwrap();
            }
        }
        if states.contains(&State::StandToSit) && state == State::Sit {
            break;
        }
    }
    if let Some(out) = &mut recording {
        out.flush().unwrap();
    }
    for state in [
        State::Sit,
        State::Loaf,
        State::LieDown,
        State::Sleep,
        State::WakeUp,
        State::Yawn,
        State::SitToStand,
        State::Stretch,
        State::Start,
        State::Walk,
        State::Stop,
        State::StandToSit,
    ] {
        assert!(states.contains(&state), "{states:?}");
    }
}
