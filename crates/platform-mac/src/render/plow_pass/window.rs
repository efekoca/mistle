use super::*;
use effects_core::Window;
use std::ops::Range;

const SIZE: [f64; 2] = [640., 216.];
const SHELF: Rect = Rect::new(64., 131., 512., 85.);
const FPS: usize = 15;

fn browser() -> Window {
    Window {
        id: 42,
        frame: Rect::new(16., -600., 608., 729.), // bottom two points above the Dock
        seen: 0.,
    }
}

fn crossing(manual: bool) {
    let mut bed = [0; COLS];
    bed[20..236].fill(8 * 256); // Leave the rounded shoulders clear.
    let mut stage = Stage::new(SIZE, 1, FPS, Some(SHELF), bed);
    let mut plow = Plow::default();
    if manual {
        plow.start(SIZE, stage.dock);
    } else {
        assert!(plow.step(719.99, SIZE, stage.dock, true, false).is_none());
    }
    // Sample the growing fir and then the laden truck near the middle of the Dock.
    // In each sequence first draw uncovered, then cover, then drag the browser up
    // until only its trailing fade covers the sample.
    for tick in 1..=54 {
        let start = if tick <= 12 { 10 } else { 52 };
        let mut window = browser();
        window.seen = tick as f64 / FPS as f64;
        window.frame.y -= 60. * f64::from((tick - start).max(0));
        let windows = if tick >= start {
            std::slice::from_ref(&window)
        } else {
            &[]
        };
        let frame = stage.step(&mut plow, !manual, false, windows).unwrap();
        if !matches!(tick - start, -1 | 0 | 2) {
            continue;
        }
        let params = stage.snow.params();
        assert!(frame.on_dock);
        assert_eq!(params.rects, 1 + windows.len() as u32);
        assert_eq!(params.fade, if tick == start + 2 { 1. } else { 0. });
        let (width, pixels) = stage.target.front_pixels();
        let count = |x: Range<usize>, y: Range<usize>, threshold| {
            y.map(|row| {
                let offset = row * width;
                pixels[4 * (offset + x.start)..4 * (offset + x.end)]
                    .chunks_exact(4)
                    .filter(|p| p[3] > threshold)
                    .count()
            })
            .sum::<usize>()
        };
        // The settled bed can cast a soft shadow onto the Dock. The foot of a fir shows past its
        // round corners.
        let inside = count(92..548, 131..211, 150) + count(64..576, 159..183, 150);
        assert_eq!(inside, 0, "inside Dock at {tick}");
        let check = |part: &str, x, y, minimum| {
            let pixels = count(x, y, 150);
            assert!(
                pixels >= minimum,
                "{part} at tick {tick}, {pixels} opaque pixels"
            );
        };
        if tick <= 12 {
            assert!(frame.stage.unwrap().firs[0] > 0.8);
            check("entry fir", 64..104, 44..104, 400);
        } else {
            assert!(frame.stage.is_none());
            assert_eq!(params.plow_slot, DOCK as u32);
            let x = frame.pose.anchor[0] as usize;
            let tip = frame.sweep.unwrap()[1].ceil() as usize;
            check("cab", x - 30..x + 30, 62..104, 800);
            // Beyond the blade and above the eight-point bed, only carried snow can draw.
            check("snow bank", tip + 1..tip + 33, 65..120, 50);
        }
    }
}

#[test]
fn manual_dock_pass_stays_visible_over_a_still_and_dragged_browser() {
    crossing(true);
}

#[test]
fn automatic_dock_pass_stays_visible_over_the_browser() {
    crossing(false);
}

#[test]
fn reduced_motion_keeps_the_manual_blade_clipped_and_fading_in() {
    let mut stage = Stage::new(SIZE, 1, FPS, Some(SHELF), [0; COLS]);
    let mut plow = Plow::default();
    stage.snow.set_reduce_motion(true);
    plow.start(SIZE, stage.dock);
    let mut window = browser();
    let mut frame = None;
    for tick in 1..=5 {
        window.seen = tick as f64 / FPS as f64;
        window.frame.x += 2.;
        frame = stage.step(&mut plow, false, true, &[window]);
    }
    let frame = frame.unwrap();
    assert!(frame.stage.is_none());
    assert_eq!(stage.snow.params().fade, 1.);
    let (width, pixels) = stage.target.front_pixels();
    let mut peak = 0;
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        if p[3] != 0 {
            assert!((64..576).contains(&(i % width)) && i / width < 131);
            peak = peak.max(p[3]);
        }
    }
    let alpha = (255. * frame.pose.opacity).round() as u8;
    assert!(
        (100..160).contains(&alpha) && peak.abs_diff(alpha) <= 2,
        "blade {peak}, expected {alpha}"
    );
}

#[test]
fn the_first_window_is_not_a_dock_on_a_floor_pass() {
    let mut stage = Stage::new(SIZE, 2, FPS, None, [6 * 256; COLS]);
    let mut plow = Plow::default();
    plow.start(SIZE, None);
    let mut window = browser();
    window.frame.height += SHELF.height;
    for _ in 0..3 * FPS {
        let frame = stage.step(&mut plow, false, false, &[window]).unwrap();
        assert!(!frame.on_dock);
    }
    // At t = 3 s the cab is centred at x = 260. The window covers this entire patch.
    let cab = |stage: &Stage| {
        let (width, pixels) = stage.target.front_pixels();
        pixels
            .chunks_exact(width * 4)
            .skip(2 * 147)
            .take(2 * 42)
            .flat_map(|row| row.chunks_exact(4).skip(2 * 230).take(2 * 60))
            .filter(|p| p[3] > 150)
            .count()
    };
    assert_eq!(stage.snow.params().rects, 1);
    assert!(cab(&stage) > 800 * 4);
    plow.cancel();
    assert!(stage.step(&mut plow, false, false, &[window]).is_none());
    assert_eq!(cab(&stage), 0);
}

#[test]
fn a_rolling_ball_only_lifts_snow_where_it_is_visible() {
    for dock in [None, Some(SHELF)] {
        let base = dock.map_or(SIZE[1], |d| d.y);
        let window = Window {
            frame: Rect::new(240., -600., 300., 600. + base - 2.),
            ..browser()
        };
        for layer in [ObjectLayer::Behind, ObjectLayer::Moving, ObjectLayer::Front] {
            let mut stage = Stage::new(SIZE, 2, FPS, dock, [10 * 256; COLS]);
            let mut desk = Desk::new(SIZE[0], SIZE[1], &[]);
            let y = base - effects_core::objects::NEW_RADIUS;
            desk.make_snowball(160., dock, &[window], true).unwrap();
            desk.step_on_desktop(1. / FPS as f64, dock, &[window]);
            assert!(desk.grab([160., y], 0.));
            let mut plow = Plow::default();
            let behind = layer == ObjectLayer::Behind;
            let mut roll = |x, time| {
                desk.drag([x, y], time);
                stage.snow.set_desktop(&mut desk, layer);
                stage.step(&mut plow, false, false, &[window]);
                let (width, pixels) = stage.target.front_pixels();
                // Check the top of the ball, clear of the ten-point bed.
                let i = (2. * (base - 13.)) as usize * width + (2. * x) as usize;
                assert_eq!(pixels[i * 4 + 3] > 150, !behind, "{layer:?} {dock:?}");
                effects_render::scooped_area(stage.scene.scooped())
            };
            // The first pass crosses 82 two-point columns. Exactly half are covered.
            assert_eq!(roll(320., 0.1), (if behind { 41. } else { 82. }) * 2. * 8.5);
            assert_eq!(roll(390., 0.2) > 0., !behind);
        }
    }
}
