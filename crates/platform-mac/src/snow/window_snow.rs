//! How each flake fades in front of application windows and waits above the screen, read back from
//! the GPU.

use effects_core::weather::Chosen;
use effects_core::{DENSITIES, Rect, Window};
use effects_render::{PARTICLE_BYTES, Snow};

use super::crystals::Stage;

/// Flakes this far back stay behind windows; mirrors snow.wgsl.
const BACK: f32 = 0.35;
/// Further than a flake gets while it fades.
const MARGIN: f64 = 50.0;

struct Flake {
    at: [f64; 2],
    depth: f32,
    seed: u32,
    veil: f32,
}

fn flakes(stage: &Stage, count: u32) -> Vec<Flake> {
    stage
        .read(&stage.scene.particles, count as usize * PARTICLE_BYTES)
        .chunks_exact(PARTICLE_BYTES)
        .map(|flake| {
            let word = |i: usize| u32::from_ne_bytes(flake[4 * i..][..4].try_into().unwrap());
            let [x, y, depth, veil] = [0, 1, 4, 8].map(|i| f32::from_bits(word(i)));
            Flake {
                at: [x.into(), y.into()],
                depth,
                seed: word(7),
                veil,
            }
        })
        .collect()
}

#[test]
fn flakes_fade_gradually_whatever_windows_and_the_setting_do() {
    let stage = Stage::new(600, 400, 1);
    let mut snow = Snow::new(600.0, 400.0, DENSITIES[4].1, 30.0);
    snow.set_dock(Some(Rect::new(150.0, 340.0, 300.0, 60.0)));
    let window = |x, y| Some(Rect::new(x, y, 320.0, 220.0));
    let mut last: Vec<Flake> = Vec::new();
    for (frame, percent, veil) in [
        (window(20.0, 40.0), 30, 0.7),
        (window(240.0, 70.0), 30, 0.7),
        (None, 30, 0.7),
        (window(100.0, 40.0), 0, 1.0),
        (window(100.0, 40.0), 60, 0.4),
        (window(100.0, 40.0), 100, 0.0),
    ] {
        snow.set_window_snow(percent);
        let windows: Vec<_> = frame
            .map(|frame| Window {
                id: 1,
                frame,
                seen: 0.0,
            })
            .into_iter()
            .collect();
        let grown = |by: f64| {
            frame.map(|r| Rect::new(r.x - by, r.y - by, r.width + 2.0 * by, r.height + 2.0 * by))
        };
        let (inner, outer) = (grown(-MARGIN), grown(MARGIN));
        for step in 0..60 {
            let params = *snow.step(&windows, &[]);
            stage.draw(&params);
            let now = flakes(&stage, params.count);
            for (was, is) in last.iter().zip(&now).filter(|(a, b)| a.seed == b.seed) {
                assert!((is.veil - was.veil).abs() < 0.05, "{percent} {step}");
            }
            last = now;
            if step < 30 {
                continue;
            }
            let faded =
                |flake: &&Flake| flake.depth > BACK && inner.is_some_and(|r| r.contains(flake.at));
            assert!(frame.is_none() || last.iter().filter(faded).count() > 50);
            for flake in &last {
                if faded(&flake) {
                    assert!((flake.veil - veil).abs() < 1e-4, "{percent} {step}");
                } else if flake.depth <= BACK || !outer.is_some_and(|r| r.contains(flake.at)) {
                    assert_eq!(flake.veil, 0.0, "{percent} {step}");
                }
            }
        }
    }
}

#[test]
fn flakes_keep_falling_from_above_when_the_power_goes_during_a_preview() {
    let stage = Stage::new(600, 400, 1);
    let mut snow = Snow::new(600.0, 400.0, DENSITIES[1].1, 30.0);
    stage.draw(snow.step(&[], &[]));
    let heavy = Chosen {
        density: 4,
        preview: true,
        ..Chosen::DEFAULT
    };
    snow.follow(&heavy.at(0.0, 1.0));
    snow.ease_power_scale(0.5);
    let mut last: Vec<Flake> = Vec::new();
    let mut waited = 0;
    for step in 0..30 {
        let params = *snow.step(&[], &[]);
        assert!(params.supply[2] > 0.0, "the preview is still fading in");
        stage.draw(&params);
        let now = flakes(&stage, params.count);
        for (was, is) in last.iter().zip(&now).filter(|(was, _)| was.at[1] < -50.0) {
            assert_eq!(was.seed, is.seed, "started over at step {step}");
            waited += 1;
        }
        last = now;
    }
    assert!(waited > 100, "{waited}");
}
