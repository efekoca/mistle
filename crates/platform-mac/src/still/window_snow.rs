//! Falling snow in front of application windows, from all of it down to none.

use effects_core::{FlakeMode, FlakeSize};

use super::*;

const FRAME: Rect = Rect::new(120.0, 90.0, 560.0, 330.0);

/// `FRAME`, `by` points wider on every side.
fn grown(by: f64) -> Rect {
    let r = FRAME;
    Rect::new(r.x - by, r.y - by, r.width + 2.0 * by, r.height + 2.0 * by)
}

/// The summed opacity inside `r`, and the pixels outside it.
fn split(image: &Image, r: Rect) -> (u64, Vec<[u8; 4]>) {
    let (mut light, mut outside) = (0, Vec::new());
    for (i, px) in image.bgra.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % image.width, i / image.width);
        if r.contains([x as f64 / SCALE, y as f64 / SCALE]) {
            light += u64::from(px[3]);
        } else {
            outside.push(*px);
        }
    }
    (light, outside)
}

#[test]
fn snow_fades_in_front_of_windows_and_nowhere_else() {
    for (style, size) in [
        (FlakeMode::Natural, FlakeSize::Small),
        (FlakeMode::Rich, FlakeSize::Medium),
    ] {
        let [full, most, some, none] = [100, 60, 30, 0].map(|percent| {
            let image = render_with(
                WIDTH,
                HEIGHT,
                SECONDS * 30,
                |_, sky| {
                    sky.set_flakes(style, size);
                    sky.set_window_snow(percent);
                },
                |_| {
                    vec![Window {
                        frame: FRAME,
                        ..WINDOW
                    }]
                },
                |_| Vec::new(),
                // Flakes land in no fixed order, so two runs would build slightly different piles.
                |_, params| params.deposit = 0.0,
            );
            image.save(&format!("window_snow_{style:?}_{percent}").to_lowercase());
            // A flake is still changing when it has just crossed an edge.
            (split(&image, grown(-50.0)).0, split(&image, grown(50.0)).1)
        });
        for (picture, wanted) in [(&most, 0.6), (&some, 0.3)] {
            let share = picture.0 as f64 / full.0 as f64;
            assert!((share - wanted).abs() < 0.03, "{style:?}: {share:.3}");
        }
        assert_eq!(none.0, 0, "{style:?}");
        assert!(
            [most.1, some.1, none.1].iter().all(|o| *o == full.1),
            "{style:?}"
        );
    }
}
