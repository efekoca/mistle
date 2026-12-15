use super::*;
use std::io::Write;

const SCALE: usize = 3;
const R: f64 = 53.;

// Compare the opaque silhouette in ball-local coordinates, ignoring the other ball.
fn silhouette(frame: &[u8], x: usize) -> Vec<bool> {
    let width = W * SCALE;
    let mut mask = Vec::new();
    for row in frame.chunks_exact(4 * width) {
        let slice = &row[(x - 60) * SCALE * 4..(x + 60) * SCALE * 4];
        mask.extend(slice.chunks_exact(4).map(|px| px[3] >= 128));
    }
    mask
}

#[test]
fn roll_lift_and_drop() {
    let mut capture =
        std::env::var_os("MISTLE_SNOWMAN_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let mut stage = Stage::new(SCALE);
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[
            Saved {
                x: 88.,
                radii: vec![R],
            },
            Saved {
                x: 404.,
                radii: vec![34.],
            },
        ],
    );
    let ease = |u: f64| u * u * (3. - 2. * u);
    let mut rest = vec![];
    let mut packed = vec![];
    let mut impact = None;
    let mut settled_height = 0;
    let mut lowest = usize::MAX;
    for frame in 0..480 {
        let now = f64::from(frame) / 60.;
        let y = H as f64 - R;
        match frame {
            20 => assert!(desk.grab([88., y], now)),
            21..=122 => {
                let t = ease(f64::from(frame - 20) / 102.);
                desk.drag([88. + 152. * t, y], now);
            }
            134..=194 => {
                let t = ease(f64::from(frame - 134) / 60.);
                desk.drag([240., y - (y - 67.) * t], now);
            }
            207 | 371 => desk.release(now),
            283 => assert!(desk.grab([404., 236.], now)),
            284..=364 => {
                let t = f64::from(frame - 283) / 81.;
                let f = ease(t);
                desk.drag(
                    [
                        404. - 164. * f,
                        236. - 180. * f - 50. * (t * std::f64::consts::PI).sin().powi(2),
                    ],
                    now,
                );
            }
            _ => {}
        }
        let landed = desk.step_on_desktop(1. / 60., None, &[]);
        if landed && desk.snowman_heads() == 0 {
            impact = Some(frame);
        }
        let sample = matches!(frame, 0 | 17 | 122 | 200 | 279 | 310 | 479)
            || impact.is_some_and(|at| frame - at <= 24);
        if !sample && capture.is_none() {
            continue;
        }
        let pixels = stage.draw(&mut desk, SnowmanStyle::TopHat, ObjectLayer::Behind, &[]);
        if sample {
            let mask = silhouette(&pixels, if frame < 20 { 88 } else { 240 });
            let height =
                |m: &[bool]| H * SCALE - m.iter().position(|v| *v).unwrap() / (120 * SCALE);
            match frame {
                0 => rest = mask,
                17 => assert!(mask == rest, "movement at rest"),
                122 => {
                    let moved = mask.iter().zip(&rest).filter(|(a, b)| a != b).count();
                    assert!(moved > 400, "only {moved} silhouette pixels turned");
                    settled_height = height(&mask);
                }
                200 => assert!(desk.balls().last().unwrap().contact() == 0.),
                310 => assert!(mask == packed, "the dent drifted after the ball settled"),
                479 => assert_eq!(
                    desk.saved(),
                    [Saved {
                        x: 240.,
                        radii: vec![R, 34.]
                    }]
                ),
                _ => {
                    let h = height(&mask);
                    assert!(h <= lowest, "rebound at {frame}: {lowest}px to {h}px");
                    lowest = h;
                    if frame == 279 {
                        packed = mask;
                    }
                }
            }
        }
        if let Some(file) = &mut capture {
            file.write_all(&pixels).unwrap();
        }
    }
    assert!(impact.is_some());
    assert!(
        (2 * SCALE..=4 * SCALE).contains(&(settled_height.saturating_sub(lowest))),
        "rolled {settled_height}px, compressed {lowest}px"
    );
}
