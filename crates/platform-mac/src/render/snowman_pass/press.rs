use super::*;
use std::io::Write;

const SCALE: usize = 3;
const X: f64 = 240.;
const RADII: [f64; 3] = [53., 39., 26.];

fn top(ball: Ball) -> f64 {
    ball.center_y() - ball.axes()[1]
}

fn depth(lower: Ball, upper: Ball) -> f64 {
    upper.center_y() + upper.axes()[1] - top(lower)
}

fn check_seam(pixels: &[u8], lower: Ball, upper: Ball, frame: i32) {
    let (width, _) = neck(upper, lower);
    let row = |b: Ball| (b.center_y() * SCALE as f64) as usize;
    for i in row(upper)..=row(lower) {
        let y = (i as f64 + 0.5) / SCALE as f64;
        for x in [X - 0.6 * width, X, X + 0.6 * width] {
            assert!(
                pixel(pixels, SCALE, x, y)[3] > 245,
                "gap at ({x}, {y}) in frame {frame}"
            );
        }
    }
}

#[test]
fn snow_compresses_at_both_joins() {
    let mut capture =
        std::env::var_os("MISTLE_SNOWMAN_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let mut stage = Stage::new(SCALE);
    let saved = |x, r| Saved { x, radii: vec![r] };
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[
            saved(X, RADII[0]),
            saved(86., RADII[1]),
            saved(394., RADII[2]),
        ],
    );
    let mut deepest = [0.; 3];
    let mut depths = [0.; 2];
    let mut joins = 0;
    let mut released = None;
    let mut impact = None;
    for frame in 0..480 {
        let now = f64::from(frame) / 60.;
        for (start, duration, x, r, drop) in
            [(24, 78, 86., RADII[1], 58.), (208, 90, 394., RADII[2], 39.)]
        {
            let step = frame - start;
            let y = H as f64 - r;
            if step == 0 {
                assert!(desk.grab([x, y], now));
            } else if (1..=duration).contains(&step) {
                // Ease along a quarter ellipse, lifting clear before crossing the stack.
                let t = f64::from(step) / f64::from(duration);
                let angle = std::f64::consts::FRAC_PI_2 * t * t * (3. - 2. * t);
                desk.drag(
                    [X + (x - X) * angle.cos(), y + (drop - y) * angle.sin()],
                    now,
                );
            } else if step == duration + 6 {
                desk.release(now);
                released = Some(frame);
            }
        }
        let landed = desk.step_on_desktop(1. / 60., None, &[]);
        if landed {
            let flight = frame - released.take().expect("joined before release");
            assert!((6..30).contains(&flight), "flight lasted {flight} frames");
            joins += 1;
            let objects = desk.saved();
            assert_eq!(objects.len(), 3 - joins);
            let stack = objects.iter().find(|s| s.x == X).unwrap();
            assert_eq!(stack.radii, RADII[..=joins]);
        }

        let balls: Vec<_> = desk.balls().collect();
        assert!(balls.iter().all(|&b| top(b) > 4.), "clipped at {frame}");
        if desk.holding() {
            let (&held, others) = balls.split_last().unwrap();
            for b in others {
                let distance = (held.x - b.x).hypot(held.center_y() - b.center_y());
                assert!(distance > held.r + b.r, "crossed another ball at {frame}");
            }
        }
        // Picking up the next ball changes draw order, even for the resting stack.
        let base = balls.iter().position(|b| b.r == RADII[0]).unwrap();
        let stack = &balls[base..=base + joins];
        for (i, &b) in stack.iter().enumerate() {
            assert_eq!(b.x, X);
            let y = top(b);
            assert!(
                y + 0.001 >= deepest[i],
                "ball {i} rose from {} to {y} at {frame}",
                deepest[i]
            );
            deepest[i] = deepest[i].max(y);
            if i > 0 {
                let overlap = depth(stack[i - 1], b);
                assert!(
                    overlap > 0. && overlap + 0.001 >= depths[i - 1],
                    "join {i} opened at {frame}, depth {overlap}"
                );
                depths[i - 1] = depths[i - 1].max(overlap);
            }
        }
        if landed {
            impact = Some((frame, stack[joins - 1], stack[joins]));
        }
        let mut sample = false;
        if let Some((at, lower, upper)) = impact {
            sample = matches!(frame - at, 0 | 4 | 15 | 60);
            if frame - at == 15 {
                assert!(
                    depths[joins - 1] > depth(lower, upper) + 1.,
                    "rigid join {joins}"
                );
                for (b, before) in stack[joins - 1..].iter().zip([lower, upper]) {
                    assert!(
                        b.axes()[1] < before.axes()[1] - 0.1,
                        "no compression at {frame}: {b:?}"
                    );
                }
            }
        }
        if capture.is_some() || sample {
            let pixels = stage.draw(&mut desk, SnowmanStyle::Plain, ObjectLayer::Behind, &[]);
            for pair in stack.windows(2) {
                check_seam(&pixels, pair[0], pair[1], frame);
            }
            if let Some(file) = &mut capture {
                file.write_all(&pixels).unwrap();
            }
        }
    }
    assert_eq!(joins, 2);
    assert_eq!(
        desk.saved(),
        [Saved {
            x: X,
            radii: RADII.to_vec()
        }]
    );
}
