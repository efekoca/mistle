//! A nap in the Cozy Box as the app draws it.
use super::*;

const SIZE: [usize; 2] = [620, 300];
const SCALE: usize = 2;
const DOCK_RECT: Rect = Rect::new(24., 240., 572., 60.);
const BOX: f64 = 390.;

fn timing() -> CatTiming {
    let mut timing = CatTiming {
        sit_to_loaf: [900; 2],
        loaf_to_lie_down: [900; 2],
        sleep_to_wake: [4000; 2],
        rise_percent: 100,
        stroll_percent: 0,
        ..CatTiming::default()
    };
    for beat in &mut timing.beats {
        (beat.states, beat.working_states) = (&[], &[]);
    }
    timing
}

/// The middle of the front of the box, below the rim.
fn front(pixels: &[u8]) -> Vec<u8> {
    let [x, foot] = [BOX as usize - 30, DOCK_RECT.y as usize].map(|v| v * SCALE);
    (foot - 17 * SCALE..foot - 10 * SCALE)
        .flat_map(|y| &pixels[(y * SIZE[0] * SCALE + x) * 4..][..60 * SCALE * 4])
        .copied()
        .collect()
}

#[test]
fn a_nap_in_the_box_from_the_first_step_to_the_stretch() {
    let path = std::env::var_os("MISTLE_NAP_BGRA");
    let _ = testing::require_cat_frames!(path.is_some());
    let mut film = path.map(|p| BufWriter::new(std::fs::File::create(p).unwrap()));
    let fps = if film.is_some() { 60 } else { 30 };
    let dock = Some(DOCK_RECT);
    let mut stage = Stage::new(SIZE, SCALE, fps, dock);
    if film.is_some() {
        stage.snow.set_power_scale(0.5);
    }
    let mut desk = Desk::new(SIZE[0] as f64, SIZE[1] as f64, &[]);
    desk.set_cozy_box(true);
    desk.step_on_desktop(0., dock, &[]);
    let [x, y] = desk.cozy_box_base().unwrap();
    assert!(desk.grab([x, y - 15.], 0.));
    desk.drag([BOX, y - 15.], 0.1);
    desk.release(0.2);
    desk.step_on_desktop(2., dock, &[]);
    assert_eq!(desk.cozy_box_base(), Some([BOX, DOCK_RECT.y]));
    let pile = [stage.pile(stage.dock_bed(7 * 256))];
    let captures = testing::load_coat(&testing::captures_path(), CatCoat::Ginger);
    // This one goes to the box for her first nap.
    stage.scene.update_cat(
        CatCoat::Ginger,
        || Cat::new(1, &stage.snow, timing()),
        |cat| cat.set_frames(Some(captures)),
    );

    let mut states = vec![State::Sit];
    let mut empty = Vec::new();
    let mut inside = false;
    for i in 0.. {
        let state = stage.step_cat_with_idle(&mut desk, i as f64 / fps as f64, IDLE);
        if states.last() != Some(&state) {
            states.push(state);
            assert!(states.len() < 40, "{states:?}");
        }
        let was = std::mem::replace(&mut inside, stage.scene.cat_in_box());
        stage
            .scene
            .set_cozy_box(desk.cozy_box_base(), inside, false);
        let near = matches!(state, State::Hop | State::HopOut);
        if film.is_none() && i > 0 && !near && i % 15 != 0 {
            stage.snow.step(&[], &[]);
            continue;
        }
        stage.draw(if i == 0 { &pile } else { &[] });
        let (_, pixels) = stage.target.front_pixels();
        assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
        if let Some(film) = &mut film {
            film.write_all(&pixels).unwrap();
        }
        if i == 0 {
            empty = front(&pixels);
        }
        // The front hides all of her below the rim, and it changes sides with her where that
        // shows nothing.
        if (inside || was) && film.is_none() {
            let now = front(&pixels);
            let off = now.iter().zip(&empty).any(|(a, b)| a.abs_diff(*b) > 1);
            assert!(!off, "{state:?} before the box at {i}");
        }
        if state == State::Stretch && !inside && states.contains(&State::HopOut) && i % fps == 0 {
            break;
        }
    }
    let nap = states.iter().position(|s| *s == State::Peer).unwrap();
    assert_eq!(
        states[nap..],
        [
            State::Peer,
            State::Hop,
            State::Settle,
            State::Sit,
            State::Loaf,
            State::LieDown,
            State::Sleep,
            State::WakeUp,
            State::Yawn,
            State::HopOut,
            State::Stand,
            State::Stretch,
        ]
    );
}
