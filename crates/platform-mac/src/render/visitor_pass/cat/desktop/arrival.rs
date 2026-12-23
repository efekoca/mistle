//! A new resident comes in from outside the screen instead of appearing on it.
use super::*;

/// The left and right ends of whatever stands clear of the snow.
fn visible(stage: &Stage, clear_of: usize) -> Option<[usize; 2]> {
    let (width, pixels) = stage.target.front_pixels();
    let (_, over) = effects_render::premultiplied_check(&pixels);
    assert_eq!(over, 0);
    let above = &pixels[..clear_of * width * 4];
    let solid = |x: &usize| {
        above
            .chunks_exact(4 * width)
            .any(|row| row[4 * x + 3] > 180)
    };
    Some([(0..width).find(solid)?, (0..width).rfind(solid)?])
}

fn arrive(stage: &Stage) {
    let captures = testing::load_coat(&testing::captures_path(), CatCoat::Ginger);
    stage.scene.update_cat(
        CatCoat::Ginger,
        || Cat::new(17, &stage.snow, CatTiming::default()).arriving(&stage.snow),
        |cat| cat.set_frames(Some(captures)),
    );
}

#[test]
fn a_new_cat_walks_in_over_the_edge_and_sits_down() {
    let path = std::env::var_os("MISTLE_ARRIVAL_BGRA");
    let _ = testing::require_cat_frames!(path.is_some());
    let mut film = path.map(|p| BufWriter::new(std::fs::File::create(p).unwrap()));
    const SIZE: [usize; 2] = [720, 200];
    let mut stage = Stage::new(SIZE, 2, 30, None);
    let mut desk = Desk::new(SIZE[0] as f64, SIZE[1] as f64, &[]);
    let pile = [stage.pile(std::array::from_fn(|i| {
        ((7. + 1.5 * (i as f32 * 0.09).sin()) * 256.) as u32
    }))];
    arrive(&stage);
    let mut nose = 0;
    let mut last = None;
    let mut state = State::Stand;
    for i in 0..540 {
        state = stage.step_cat(&mut desk, f64::from(i) / 30.);
        if film.is_none() && i % 6 != 0 {
            stage.snow.step(&[], &[]);
            continue;
        }
        stage.draw(if i == 0 { &pile } else { &[] });
        if let Some(out) = &mut film {
            out.write_all(&stage.target.front_pixels().1).unwrap();
        }
        last = visible(&stage, 2 * (SIZE[1] - 16));
        if i == 0 {
            assert_eq!(last, None, "part of the cat is already on the screen");
        }
        if let Some([left, right]) = last {
            // Its nose comes first, and it never skips ahead of the walk.
            assert!(right <= nose + 60, "{i}: {nose} -> {right}");
            assert!(left <= 2 || right - left > 60, "{i}: [{left}, {right}]");
            nose = right;
        }
    }
    assert_eq!(state, State::Sit);
    let [left, right] = last.unwrap();
    assert!(left > 300 && right < 700, "[{left}, {right}]");
}

#[test]
fn a_dock_without_room_beside_it_is_jumped_onto_from_above() {
    let _ = testing::require_cat_frames!();
    let dock = Rect::new(60., 220., 600., 60.);
    let mut stage = Stage::new([720, 280], 1, 30, Some(dock));
    let mut desk = Desk::new(720., 280., &[]);
    arrive(&stage);
    let mut y = f32::MIN;
    for i in 0..60 {
        let state = stage.step_cat(&mut desk, f64::from(i) / 30.);
        stage.draw(&[]);
        if i == 0 {
            assert_eq!(state, State::Land);
            assert!(stage.target.front_pixels().1.iter().all(|&p| p == 0));
        }
        let at = stage
            .scene
            .with_cat(|cat| cat.unwrap().drawing.uniforms.anchor[1]);
        assert!(at >= y && at <= dock.y as f32, "{i}: {y} -> {at}");
        y = at;
    }
    assert_eq!(y, dock.y as f32);
}
