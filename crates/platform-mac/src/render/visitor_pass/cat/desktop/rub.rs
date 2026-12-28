use super::*;
use State::*;
use effects_core::{SnowmanStyle, objects::Saved};

#[test]
fn a_stroll_to_the_snowman_and_one_cheek_rub() {
    let path = std::env::var_os("MISTLE_RUB_BGRA");
    let _ = testing::require_cat_frames!(path.is_some());
    let mut film = path.map(|p| BufWriter::new(std::fs::File::create(p).unwrap()));
    let fps = if film.is_some() { 60 } else { 15 };
    let dock = Rect::new(24., 240., 572., 60.);
    let mut stage = Stage::new([620, 300], 2, fps, Some(dock));
    let mut desk = Desk::new(
        620.,
        300.,
        &[Saved {
            x: 392.,
            radii: vec![26., 18., 12.],
        }],
    );
    let pile = [stage.pile(stage.dock_bed(7 * 256))];
    resident(
        &stage,
        CatCoat::Ginger,
        CatTiming {
            sit_to_loaf: [60_000; 2],
            loaf_to_lie_down: [100; 2],
            sleep_to_wake: [100; 2],
            rise_percent: 100,
            stroll_percent: 100,
            ..Default::default()
        },
    );
    stage
        .scene
        .set_snowmen(desk.snowman_heads(), SnowmanStyle::TopHat);
    let mut states = Vec::new();
    let mut n = 0;
    for i in 0..110 * fps {
        let state = stage.step_cat_with_idle(&mut desk, i as f64 / fps as f64, IDLE);
        if n == 0 && state != Start {
            stage.snow.step(&[], &[]);
            continue;
        }
        if n == 0 && film.is_some() {
            stage.snow.set_power_scale(0.5);
        }
        if states.last() != Some(&state) {
            states.push(state);
        }
        if film.is_some() || n % fps == 0 {
            stage.draw(if n == 0 { &pile } else { &[] });
            let (_, pixels) = stage.target.front_pixels();
            // During the upward stroke there must be no daylight between cheek and snow.
            if n == 11 * fps {
                assert!(
                    (406..444).any(|y| (722..744).all(|x| pixels[(y * 1240 + x) * 4 + 3] > 192))
                );
            }
            if let Some(out) = &mut film {
                out.write_all(&pixels).unwrap();
            }
        } else {
            stage.snow.step(&[], &[]);
        }
        n += 1;
        if n == 20 * fps {
            break;
        }
    }
    assert_eq!(
        states,
        [
            Start, Walk, Stop, Stand, Rub, Stand, StandToSit, Sit, SitFront
        ]
    );
}
