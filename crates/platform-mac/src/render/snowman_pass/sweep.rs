use super::*;
use effects_core::objects::{NEW_RADIUS, SNOWBALL_AREA};
use effects_render::{COLS, DOCK};
use objc2_metal::MTLResourceOptions;
use std::io::Write;
use std::ptr::NonNull;

const SCALE: usize = 3;
const DEPTH: u32 = 640; // 2.5 pt, thin enough to need more than 100 pt of sweeping.
const SHELF: Rect = Rect::new(30., 210., 420., 60.);

fn seed(stage: &Stage, slot: usize, depth: u32) -> (Buffer, usize, usize) {
    let mut heights = [depth; COLS];
    if slot == DOCK {
        // Taper to the angle of repose so nothing slides off the shelf.
        let n = SHELF.width as usize / 2;
        for (i, h) in heights[..n].iter_mut().enumerate() {
            *h = depth.min((i + 1).min(n - i) as u32 * 128);
        }
    }
    let buffer = unsafe {
        stage.queue.device().newBufferWithBytes_length_options(
            NonNull::from(&heights).cast(),
            size_of_val(&heights),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap();
    (buffer, 0, slot)
}

fn check_trail(trail: &[u32], depth: u32) {
    assert!(trail.iter().all(|&h| h > 0 && h < depth));
    let step = trail.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap();
    assert!(step <= 1, "step of {step}/256 pt in {trail:?}");
}

fn sample(stage: &mut Stage, desk: &mut Desk, now: f64, at: [f64; 2]) {
    stage.snow.set_pointer(now, at);
    let delta = stage.scene.try_scooped().unwrap();
    stage
        .snow
        .step_objects(desk, ObjectLayer::Behind, &[], now, Some(delta));
    stage.paint(&[], &[]);
}

// The desktop cursor isn't part of the transparent Metal surface.
fn cursor(pixels: &mut [u8], [x, y]: [f64; 2]) {
    for row in 0..16 * SCALE {
        for col in 0..12 * SCALE {
            let u = col as f64 / SCALE as f64;
            let v = row as f64 / SCALE as f64;
            let edge = (v - 1.35 * u)
                .min(11. - v)
                .min(u)
                .max((1.5 - (u - 0.45 * v).abs()).min(16. - v).min(v - 7.));
            if edge < -0.4 {
                continue;
            }
            let i =
                ((y * SCALE as f64) as usize - row) * W * SCALE + (x * SCALE as f64) as usize - col;
            let c = if edge < 0.65 { 255 } else { 22 };
            pixels[4 * i..4 * i + 4].copy_from_slice(&[c, c, c, 255]);
        }
    }
}

fn sweep(abort: bool, dock: Option<Rect>) {
    let mut capture =
        std::env::var_os("MISTLE_SNOWMAN_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let mut stage = Stage::new(if capture.is_some() { SCALE } else { 1 });
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    let slot = if dock.is_some() { DOCK } else { 0 };
    let base = dock.map_or(H as f64, |d| d.y);
    stage.snow.set_dock(dock);
    stage.snow.set_reduce_motion(dock.is_some());
    stage.snow.step(&[], &[]);
    stage.paint(&[], &[seed(&stage, slot, DEPTH)]);
    let pile = |stage: &Stage| {
        stage.scene.test_heights(&stage.queue)[slot]
            .iter()
            .sum::<u32>()
    };
    let before = pile(&stage);
    let mut radius = 0.;
    let mut material = None;
    let mut formed = None;
    let mut returned = false;
    let mut at = [120., base - 1.];
    for frame in 0..120 {
        let now = f64::from(frame) / 60.;
        if (1..=if abort { 34 } else { 60 }).contains(&frame) && formed.is_none() {
            at[0] += 3.;
        }
        if !abort && frame == 74 {
            let b = desk.balls().next().unwrap();
            at = [b.x, b.center_y()];
            assert!(desk.grab(at, now));
        }
        if desk.holding() {
            if frame < 104 {
                at[0] += 3.;
                desk.drag(at, now);
            } else if frame == 109 {
                desk.release(now);
            }
        }
        stage.snow.set_pointer(now, at);
        let delta = stage.scene.try_scooped().expect("completed draw");
        let changed =
            stage
                .snow
                .step_objects(&mut desk, ObjectLayer::Behind, &[], now, Some(delta));
        let mut pixels = stage.paint(&[], &[]);
        let p = stage.snow.params();
        assert_eq!(p.debris, 0, "double emission at frame {frame}");
        if frame == 34 {
            let start = ((120. - p.surface[slot].x0) / 2.) as usize;
            let heights = stage.scene.test_heights(&stage.queue);
            check_trail(&heights[slot][start + 4..start + 49], DEPTH);
        }
        if p.ball_count > 0 {
            let [x, y, r, _] = p.balls[0];
            assert_eq!(
                *material.get_or_insert(p.ball_shape[0][3]),
                p.ball_shape[0][3]
            );
            assert!(r >= radius);
            radius = r;
            if desk.count() == 0 {
                assert!(desk.ball_at([x.into(), y.into()]).is_none());
                assert!(desk.saved().is_empty());
                assert!(x > at[0] as f32);
            } else if formed.is_none() {
                assert!(changed);
                assert!(frame > 34, "thin snow must take longer");
                let ball = desk.balls().next().unwrap();
                assert!((ball.y + ball.r - base).abs() < 1e-6);
                assert!((NEW_RADIUS..NEW_RADIUS + 0.001).contains(&ball.r));
                assert_eq!(desk.saved()[0].radii, [ball.r]);
                let units = before - pile(&stage);
                assert_eq!(units, (SNOWBALL_AREA * 128.).ceil() as u32);
                let removed = effects_render::scooped_area(units);
                assert!((removed - SNOWBALL_AREA * (ball.r / NEW_RADIUS).powi(2)).abs() < 1e-8);
                formed = Some(frame);
            }
        }
        if p.return_units > 0 {
            assert!(abort && !returned);
            assert_eq!(pile(&stage), before);
            returned = true;
        }
        if let Some(file) = &mut capture {
            cursor(&mut pixels, at);
            for _ in 0..4 {
                file.write_all(&pixels).unwrap();
            }
        }
    }
    assert_eq!(returned, abort);
    if abort {
        assert!(radius > 4. && desk.saved().is_empty());
        assert_eq!(stage.snow.params().ball_count, 0);
        assert_eq!(pile(&stage), before);
        let p = stage.snow.params();
        let center = ((p.return_x - p.surface[slot].x0) / 2.) as usize;
        let heights = stage.scene.test_heights(&stage.queue);
        let side = &heights[slot][center..];
        let width = side.iter().position(|&h| h <= DEPTH).unwrap();
        assert!((2.0..3.3).contains(&(2. * width as f32 / radius)));
        let side = &side[..=width];
        let steepest = side.windows(2).map(|w| w[0] - w[1]).max().unwrap();
        assert!(2 * (side[0] - side[1]) < steepest, "pointed peak {side:?}");
        assert!(
            2 * (side[width - 1] - DEPTH) < steepest,
            "hard shoulder {side:?}"
        );
    } else {
        assert!(formed.is_some());
        assert!(desk.balls().next().unwrap().r > NEW_RADIUS + 1.);
    }
}

#[test]
fn make_and_roll() {
    sweep(false, None);
}

#[test]
fn pause_and_return() {
    sweep(true, None);
}

#[test]
fn reduced_motion_on_the_dock() {
    let dock = Some(SHELF);
    sweep(false, dock);
    sweep(true, dock);
}

#[test]
fn metered_sweep_to_the_left() {
    let mut stage = Stage::new(1);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    let depth = 8 * 256;
    stage.snow.set_pointer(0., [240., 269.]);
    stage.paint(&[], &[seed(&stage, 0, depth)]);
    for i in 1..=30 {
        let now = f64::from(i) / 60.;
        sample(&mut stage, &mut desk, now, [240. - 3. * f64::from(i), 269.]);
    }
    check_trail(&stage.scene.test_heights(&stage.queue)[0][78..116], depth);
}

#[test]
fn lifting_the_pointer_above_snow_leaves_the_segment_intact() {
    let mut stage = Stage::new(1);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    stage.snow.set_pointer(0., [120., 269.]);
    stage.paint(&[], &[seed(&stage, 0, DEPTH)]);
    sample(&mut stage, &mut desk, 0.1, [140., 267.]);
    assert_eq!(stage.snow.params().gather_slot, 0);
    assert_eq!(stage.scene.scooped(), 0);
    assert_eq!(
        stage.scene.test_heights(&stage.queue)[0][60..70],
        [DEPTH; 10]
    );
}

#[test]
fn small_clumps_and_overflow_return_every_unit() {
    for (slot, dock, limit) in [(0, None, 22), (DOCK, Some(SHELF), 12)] {
        for (depth, travel) in [(DEPTH, 6.), (limit * 256, 40.)] {
            let mut stage = Stage::new(1);
            let mut desk = Desk::new(W as f64, H as f64, &[]);
            let y = dock.map_or(H as f64, |d| d.y) - 1.;
            stage.snow.set_dock(dock);
            stage.snow.set_pointer(0., [180., y]);
            stage.snow.step(&[], &[]);
            stage.paint(&[], &[seed(&stage, slot, depth)]);
            let before = stage.scene.test_heights(&stage.queue)[slot];
            let at = [180. + travel, y];
            sample(&mut stage, &mut desk, travel / 200., at);
            let cut = stage.scene.test_heights(&stage.queue)[slot];
            sample(&mut stage, &mut desk, 0.5, at);
            let p = stage.snow.params();
            let after = stage.scene.test_heights(&stage.queue)[slot];
            let total = before.iter().sum::<u32>();
            assert!(p.return_units > 0);
            assert_eq!(p.return_units, total - cut.iter().sum::<u32>());
            assert_eq!(after.iter().sum::<u32>(), total);
            let raised = after.iter().filter(|&&h| h > depth).count();
            if depth == DEPTH {
                assert!(
                    (3..=8).contains(&raised),
                    "tiny mound spans {raised} columns"
                );
            } else {
                assert_eq!(after.iter().max(), Some(&(depth + 320)));
                assert!(raised > 16, "no spill beyond the mound");
            }
        }
    }
}
