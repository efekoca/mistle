use super::*;
use effects_core::objects::{NEW_RADIUS, SNOWBALL_AREA};
use effects_render::{COLS, DOCK};
use objc2_metal::MTLResourceOptions;
use std::io::Write;
use std::ptr::NonNull;

mod replay;

const SCALE: usize = 3;
const DEPTH: u32 = 640; // 2.5 pt of loose snow.
const SHELF: Rect = Rect::new(30., 210., 420., 60.);

fn seed(stage: &Stage, slot: usize, depth: u32) -> (Buffer, usize, usize) {
    let mut heights = [depth; COLS];
    if slot == DOCK {
        // Taper to the angle of repose so nothing slides off the shelf.
        let n = stage.snow.dock().unwrap().width as usize / 2;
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
    assert!(trail.iter().all(|&h| h < depth));
    let step = trail.windows(2).map(|w| w[0].abs_diff(w[1])).max().unwrap();
    assert!(step < 2 * 256, "step of {step}/256 pt in {trail:?}");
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
            let [px, py] = [x, y].map(|v| (v * SCALE as f64) as usize);
            if py + row >= H * SCALE || px + col >= W * SCALE {
                continue;
            }
            let i = (py + row) * W * SCALE + px + col;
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
        if (1..=if abort { 22 } else { 60 }).contains(&frame) {
            at[0] += 3.;
        }
        if !abort && frame == 70 {
            let b = desk.balls().next().unwrap();
            assert!(b.r > NEW_RADIUS + 1. && b.x > at[0]);
            assert!(!desk.holding());
            let cut = effects_render::scooped_area(before - pile(&stage));
            assert!((cut - effects_core::objects::ball_snow_area(b.r)).abs() < 1e-8);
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
        stage
            .snow
            .step_objects(&mut desk, ObjectLayer::Behind, &[], now, Some(delta));
        // This frame consumes the last completed cut.
        let gathered = before - pile(&stage);
        let mut pixels = stage.paint(&[], &[]);
        let p = stage.snow.params();
        assert_eq!(p.debris, 0, "double emission at frame {frame}");
        if p.return_units > 0 {
            assert!(abort);
            returned = true;
        }
        if frame == 22 {
            let start = ((120. - p.surface[slot].x0) / 2.) as usize;
            let heights = stage.scene.test_heights(&stage.queue);
            check_trail(&heights[slot][start + 4..start + 31], DEPTH);
        }
        if p.ball_count > 0 {
            let [x, y, r, _] = p.balls[0];
            assert_eq!(
                *material.get_or_insert(p.ball_shape[0][3]),
                p.ball_shape[0][3]
            );
            assert!(r >= radius || returned);
            radius = radius.max(r);
            if desk.count() == 0 {
                assert!(desk.ball_at([x.into(), y.into()]).is_none());
                assert!(desk.saved().is_empty());
                let behind = x - (r - 1.).max(0.);
                assert!(
                    returned || (behind - at[0] as f32).abs() < 0.01,
                    "the clump left the pointer"
                );
            } else if formed.is_none() {
                assert!(frame > 22, "thin snow must take longer");
                let ball = desk.balls().next().unwrap();
                assert!((ball.y + ball.r - base).abs() < 1e-6);
                assert!((NEW_RADIUS..NEW_RADIUS + 0.001).contains(&ball.r));
                assert_eq!(desk.saved()[0].radii, [ball.r]);
                assert_eq!(gathered, (SNOWBALL_AREA * 128.).ceil() as u32);
                let removed = effects_render::scooped_area(gathered);
                assert!((removed - SNOWBALL_AREA * (ball.r / NEW_RADIUS).powi(2)).abs() < 1e-8);
                formed = Some(frame);
            }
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
        // The trail behind the clump can tip the peak over by a column.
        let peak = (center..=center + 1).max_by_key(|&i| heights[slot][i]);
        let side = &heights[slot][peak.unwrap()..];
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
fn a_ball_in_the_cats_paws_does_not_block_front_layer_gathering() {
    let mut stage = Stage::new(1);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    let windows = [Window {
        id: 1,
        frame: Rect::new(80., 60., 180., 170.),
        seen: 0.,
    }];
    stage.snow.set_dock(Some(SHELF));
    stage.snow.step(&windows, &[]);
    stage.snow.set_pointer(0., [120., SHELF.y - 1.]);
    stage.paint(&windows, &[seed(&stage, DOCK, DEPTH)]);
    stage.snow.set_pointer(0.1, [140., SHELF.y - 1.]);
    stage
        .snow
        .step_objects(&mut desk, ObjectLayer::Front, &windows, 0.1, Some(0));
    // The cat draws the first ball itself, clearing its bit in the front layer.
    stage.snow.set_foreground(!1, true);
    stage.paint(&windows, &[]);
    assert_eq!(stage.snow.params().gather_slot, DOCK as u32);
    assert!(stage.scene.scooped() > 1);
}

#[test]
fn a_wide_cut_leaves_the_snow_under_a_window_intact() {
    let mut stage = Stage::new(1);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    let windows = [Window {
        id: 1,
        frame: Rect::new(50., 50., 96., 230.),
        seen: 0.,
    }];
    stage.snow.set_pointer(0., [152., 269.]);
    stage.paint(&windows, &[seed(&stage, 0, DEPTH)]);
    stage.snow.set_pointer(0.05, [164., 269.]);
    stage
        .snow
        .step_objects(&mut desk, ObjectLayer::Behind, &windows, 0.05, Some(0));
    stage.paint(&windows, &[]);
    let heights = stage.scene.test_heights(&stage.queue);
    assert!(heights[0][66..73].iter().all(|&h| h == DEPTH));
    assert!(heights[0][76..82].iter().all(|&h| h < DEPTH));
}

#[test]
fn metered_sweep_to_the_left() {
    let mut stage = Stage::new(1);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    let depth = 8 * 256;
    stage.snow.set_pointer(0., [240., 269.]);
    stage.paint(&[], &[seed(&stage, 0, depth)]);
    for i in 1..=20 {
        let now = f64::from(i) / 60.;
        sample(&mut stage, &mut desk, now, [240. - 3. * f64::from(i), 269.]);
    }
    check_trail(&stage.scene.test_heights(&stage.queue)[0][93..116], depth);
}

#[test]
fn lifting_the_pointer_above_snow_leaves_the_segment_intact() {
    for (dock, depth, [from, to]) in [
        (None, DEPTH, [[120., 259.], [140., 258.]]),
        // Beside the Dock, less of the pile shows.
        (
            Some(Rect::new(30., 210., 300., 60.)),
            10 * 256,
            [[333., 253.], [346., 253.]],
        ),
    ] {
        let mut stage = Stage::new(1);
        let mut desk = Desk::new(W as f64, H as f64, &[]);
        stage.snow.set_dock(dock);
        stage.snow.step(&[], &[]);
        stage.snow.set_pointer(0., from);
        stage.paint(&[], &[seed(&stage, 0, depth)]);
        sample(&mut stage, &mut desk, 0.1, to);
        assert_eq!(stage.snow.params().gather_slot, 0);
        assert_eq!(stage.scene.scooped(), 0);
        let columns = (from[0].min(to[0]) / 2.) as usize..(from[0].max(to[0]) / 2.) as usize;
        let heights = &stage.scene.test_heights(&stage.queue)[0][columns];
        assert!(heights.iter().all(|&h| h == depth), "{dock:?}: {heights:?}");
    }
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
            assert_eq!(stage.snow.params().return_units, 0);
            let mut returned = 0;
            for i in 0..24 {
                sample(&mut stage, &mut desk, 1.3 + f64::from(i) / 60., at);
                returned += stage.snow.params().return_units;
            }
            let after = stage.scene.test_heights(&stage.queue)[slot];
            let total = before.iter().sum::<u32>();
            assert!(returned > 0);
            assert_eq!(returned, total - cut.iter().sum::<u32>());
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

fn sloppy_stroke_waypoints() -> Vec<[f64; 2]> {
    let base = H as f64;
    let mut pts = Vec::new();
    // 30 fps frames: warmup, jittered start, slow 18..24 pt/s crawl, 0.6 s hesitation,
    // resume, 5 pt back-step, drift to 30 pt above floor (above 10 pt snow), finish, settle.
    let push_lerp = |pts: &mut Vec<[f64; 2]>, from: [f64; 2], to: [f64; 2], n: usize| {
        for i in 1..=n {
            let u = i as f64 / n as f64;
            pts.push([
                from[0] + (to[0] - from[0]) * u,
                from[1] + (to[1] - from[1]) * u,
            ]);
        }
    };
    let start = [110., base - 4.];
    for _ in 0..8 {
        pts.push(start);
    }
    // Sweep right with +-3 pt vertical jitter (110 -> 130, ~100 pt/s).
    let mut cur = start;
    for &(dx, dy) in &[
        (3.5, -1.5),
        (3.5, -1.5),
        (3.5, 1.5),
        (3.5, 1.5),
        (3.0, -1.5),
        (3.0, -1.5),
    ] {
        cur = [cur[0] + dx, cur[1] + dy];
        pts.push(cur);
    }
    // Slow deliberate stretch (~18 pt/s = 0.6 pt/frame at 30 fps, 130 -> 135.4).
    for _ in 0..9 {
        cur = [cur[0] + 0.6, cur[1]];
        pts.push(cur);
    }
    // 0.6 s hesitation (18 frames at 30 fps): clump parks in front of cursor.
    for _ in 0..18 {
        pts.push(cur);
    }
    // Resume sweeping with +-3 pt vertical jitter (135.4 -> 147.4, ~120 pt/s).
    for &(dx, dy) in &[(4.0, 1.5), (4.0, 1.5), (4.0, -1.5)] {
        cur = [cur[0] + dx, cur[1] + dy];
        pts.push(cur);
    }
    // 5 pt back-step over four frames.
    let back = [cur[0] - 5.0, cur[1] - 1.5];
    push_lerp(&mut pts, cur, back, 4);
    cur = back;
    // Drift up to 30 pt above the floor (y = 240, well above 7 pt snow), glide, dip back down.
    let high_a = [cur[0] + 6.0, base - 30.];
    push_lerp(&mut pts, cur, high_a, 4);
    let high_b = [high_a[0] + 12.0, base - 30.];
    push_lerp(&mut pts, high_a, high_b, 4);
    let dipped = [high_b[0] + 6.0, base - 3.];
    push_lerp(&mut pts, high_b, dipped, 4);
    cur = dipped;
    // Finish in snow at ~180..270 pt/s with +-3 pt jitter.
    for &(dx, dy) in &[
        (6.0, -1.5),
        (6.0, -1.5),
        (7.5, 1.5),
        (7.5, 1.5),
        (8.5, -1.5),
        (8.5, -1.5),
        (8.5, 1.5),
        (8.5, 1.5),
        (7.0, -1.5),
        (7.0, -1.5),
    ] {
        cur = [cur[0] + dx, cur[1] + dy];
        pts.push(cur);
    }
    // Hold briefly so the finished snowball is clearly visible.
    for _ in 0..24 {
        pts.push(cur);
    }
    pts
}

#[test]
fn sloppy_human_stroke_gathers_one_ball_on_metal() {
    let mut capture =
        std::env::var_os("MISTLE_SLOPPY_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let depth = 7 * 256;
    let waypoints = sloppy_stroke_waypoints();
    let cases: &[bool] = if capture.is_some() {
        &[false]
    } else {
        &[false, true]
    };
    for &reduced in cases {
        let mut stage = Stage::new(if capture.is_some() { SCALE } else { 1 });
        stage.snow.set_fps(30.);
        stage.snow.set_reduce_motion(reduced);
        let mut desk = Desk::new(W as f64, H as f64, &[]);
        stage.snow.set_pointer(0., waypoints[0]);
        stage.snow.step(&[], &[]);
        stage.paint(&[], &[seed(&stage, 0, depth)]);
        let pile = |stage: &Stage| {
            stage.scene.test_heights(&stage.queue)[0]
                .iter()
                .sum::<u32>()
        };
        let before = pile(&stage);
        let mut parked_x = None;
        let mut parked_r = None;
        let mut saw_high_drift = false;
        let mut formed = None;

        for (frame, &raw_at) in waypoints.iter().enumerate() {
            let at = if let Some(stop_at) = formed {
                stop_at
            } else {
                raw_at
            };
            let now = f64::from((frame + 1) as u32) / 30.;
            stage.snow.set_pointer(now, at);
            let delta = stage.scene.try_scooped().expect("completed draw");
            stage
                .snow
                .step_objects(&mut desk, ObjectLayer::Behind, &[], now, Some(delta));
            let gathered = before - pile(&stage);
            let mut pixels = stage.paint(&[], &[]);
            let p = stage.snow.params();
            assert_eq!(p.return_units, 0, "clump collapsed at frame {frame}");
            if desk.count() == 0 || reduced {
                assert_eq!(p.debris, 0, "unexpected debris at frame {frame}");
            }
            // Hesitation frames (23..41): clump must stay parked with no growth.
            if (25..40).contains(&frame) {
                assert_eq!(
                    p.ball_count, 1,
                    "clump missing during hesitation at {frame}"
                );
                assert_eq!(desk.count(), 0, "formed too early at {frame}");
                let [bx, _, br, _] = p.balls[0];
                assert_eq!(*parked_x.get_or_insert(bx), bx);
                assert_eq!(*parked_r.get_or_insert(br), br);
            }
            if at[1] <= H as f64 - 29.5 {
                assert_eq!(p.ball_count, 1, "clump lost during 30 pt drift at {frame}");
                assert_eq!(desk.count(), 0, "formed before drift finished at {frame}");
                saw_high_drift = true;
            }
            if desk.count() == 1 && formed.is_none() {
                let ball = desk.balls().next().unwrap();
                assert!((NEW_RADIUS..NEW_RADIUS + 0.001).contains(&ball.r));
                assert_eq!(desk.saved()[0].radii, [ball.r]);
                assert_eq!(gathered, (SNOWBALL_AREA * 128.).ceil() as u32);
                let removed = effects_render::scooped_area(gathered);
                assert!((removed - SNOWBALL_AREA * (ball.r / NEW_RADIUS).powi(2)).abs() < 1e-8);
                formed = Some(at);
            }
            if let Some(file) = &mut capture {
                cursor(&mut pixels, at);
                file.write_all(&pixels).unwrap();
            }
        }
        assert!(parked_x.is_some());
        assert!(saw_high_drift);
        assert!(formed.is_some());
        assert_eq!(desk.count(), 1);
    }
}

#[test]
fn crossing_makes_no_ball_but_a_horizontal_flick_makes_one_on_metal() {
    let mut capture = std::env::var_os("MISTLE_ACCIDENTAL_FRAMES")
        .map(|path| std::fs::File::create(path).unwrap());
    let depth = 10 * 256;
    let base = H as f64;
    let mut stage = Stage::new(if capture.is_some() { SCALE } else { 1 });
    stage.snow.set_fps(30.);
    let mut desk = Desk::new(W as f64, H as f64, &[]);
    stage.snow.step(&[], &[]);
    stage.paint(&[], &[seed(&stage, 0, depth)]);

    let mut frame = 0u32;
    let mut saw_gather = false;
    let mut step_frame = |stage: &mut Stage, desk: &mut Desk, at: Option<[f64; 2]>| {
        frame += 1;
        let now = f64::from(frame) / 30.;
        if let Some(pt) = at {
            stage.snow.set_pointer(now, pt);
        } else {
            stage.snow.hide_pointer();
        }
        let delta = stage.scene.try_scooped().expect("completed draw");
        stage
            .snow
            .step_objects(desk, ObjectLayer::Behind, &[], now, Some(delta));
        let mut pixels = stage.paint(&[], &[]);
        let p = stage.snow.params();
        if frame <= 69 {
            assert_eq!(p.gather_slot, effects_render::SLOTS as u32);
            assert_eq!(p.ball_count, 0);
            assert_eq!(desk.count(), 0);
        } else {
            saw_gather |= p.gather_slot == 0;
            assert!(desk.count() <= 1);
        }
        if let Some(file) = &mut capture {
            if let Some(pt) = at {
                cursor(&mut pixels, pt);
            }
            file.write_all(&pixels).unwrap();
        }
    };

    // Part 1: diagonal crossing down through the snow band and back up.
    for i in 0..=24 {
        let u = f64::from(i) / 24.;
        step_frame(
            &mut stage,
            &mut desk,
            Some([90. + 96. * u, 110. + 158. * u]),
        );
    }
    for _ in 0..6 {
        step_frame(&mut stage, &mut desk, Some([186., base - 2.]));
    }
    for i in 1..=22 {
        let u = f64::from(i) / 22.;
        step_frame(
            &mut stage,
            &mut desk,
            Some([186. + 88. * u, 268. - 148. * u]),
        );
    }

    // Brief reset off-path so the cursor repositions cleanly for the fast flick.
    for _ in 0..8 {
        step_frame(&mut stage, &mut desk, None);
    }
    for _ in 0..8 {
        step_frame(&mut stage, &mut desk, Some([60., base - 3.]));
    }

    // Part 2: a flick of 360 pt in 9 frames, or 1200 pt/s.
    for i in 1..=9 {
        let u = f64::from(i) / 9.;
        step_frame(&mut stage, &mut desk, Some([60. + 360. * u, base - 3.]));
    }
    // Leave the pointer at rest.
    for _ in 0..36 {
        step_frame(&mut stage, &mut desk, Some([420., base - 3.]));
    }
    assert!(saw_gather);
    assert_eq!(desk.count(), 1);
    assert!(desk.balls().next().unwrap().x < 370.);
}

#[test]
fn the_last_bite_leaves_excess_snow_in_the_pile() {
    use effects_core::objects::{MAX_RADIUS, ball_snow_area};
    let mut stage = Stage::new(1);
    let r = MAX_RADIUS - 0.1;
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[Saved {
            x: 120.,
            radii: vec![r],
        }],
    );
    stage.paint(&[], &[seed(&stage, 0, 12 * 256)]);
    let total = |stage: &Stage| {
        stage.scene.test_heights(&stage.queue)[0]
            .iter()
            .sum::<u32>()
    };
    let before = total(&stage);
    let y = H as f64 - r;
    assert!(desk.grab([120., y], 0.));
    for (i, x) in [160., 200., 240.].into_iter().enumerate() {
        let now = (i + 1) as f64 / 60.;
        desk.drag([x, y], now);
        sample(&mut stage, &mut desk, now, [x, y]);
    }
    assert_eq!(desk.balls().next().unwrap().r, MAX_RADIUS);
    let cut = effects_render::scooped_area(before - total(&stage));
    assert!((cut - (ball_snow_area(MAX_RADIUS) - ball_snow_area(r))).abs() < 1. / 128.);
}
