//! Headless Metal tests for 3D cat paw prints across floor, Dock, and window piles.
use super::*;
use effects_render::cat::{PawPrint, PawSlot};
use objc2_metal::MTLResourceOptions;
use std::ptr::NonNull;

fn walk_timing(walk_ms: u64) -> CatTiming {
    CatTiming {
        sit_to_loaf: [1; 2],
        loaf_to_lie_down: [1; 2],
        sleep_to_wake: [1; 2],
        stand_hold: [1; 2],
        after_stop: [1; 2],
        after_turn: [1; 2],
        walk_stroll: [walk_ms; 2],
        rise_percent: 100,
        stroll_percent: 100,
        ..CatTiming::desktop()
    }
}

fn flat_pile(stage: &Stage, slot: usize, width_pt: usize, depth_pt: f32) -> (Buffer, usize, usize) {
    let mut columns = [0u32; COLS];
    let n = (width_pt / 2).min(COLS);
    let units = (depth_pt * 256.0).round() as u32;
    for (i, h) in columns[..n].iter_mut().enumerate() {
        // Taper the outer ends so relaxation keeps the interior completely flat.
        *h = units.min((i + 1).min(n - i) as u32 * 128);
    }
    let buf = unsafe {
        stage.queue.device().newBufferWithBytes_length_options(
            NonNull::from(&columns).cast(),
            size_of_val(&columns),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap();
    (buf, 0, slot)
}

fn render_once(stage: &mut Stage, windows: &[Window], copies: &[(Buffer, usize, usize)]) {
    let params = stage.snow.step(windows, &[]);
    assert!(stage.target.present(|texture| stage.scene.render(
        &stage.queue,
        texture,
        params,
        copies
    )));
    let fence = stage.queue.commandBuffer().unwrap();
    fence.commit();
    fence.waitUntilCompleted();
    assert_eq!(
        fence.status(),
        objc2_metal::MTLCommandBufferStatus::Completed
    );
}

fn tick_cat(
    stage: &mut Stage,
    desk: &mut Desk,
    windows: &[Window],
    now: f64,
    copies: &[(Buffer, usize, usize)],
) -> State {
    let state = stage.scene.with_cat(|resident| {
        let cat = resident.unwrap();
        stage.snow.step_objects_with_cat(
            desk,
            ObjectLayer::Moving,
            windows,
            now,
            Some(0),
            Some(effects_render::cat::Play {
                cat,
                idle: IDLE,
                visit: &stage.visit,
                plow: &Plow::default(),
            }),
        );
        cat.state()
    });
    render_once(stage, windows, copies);
    stage.scene.sync_cat_window(&stage.snow);
    state
}

fn pixel_diff(a: &[u8], b: &[u8]) -> u64 {
    a.iter()
        .zip(b)
        .map(|(&x, &y)| u64::from(x.abs_diff(y)))
        .sum()
}

#[test]
fn paw_prints_respect_snow_depth_and_leave_none_on_bare_or_thin_snow() {
    for scale in [1usize, 2] {
        let mut stage = Stage::new([384, 160], scale, 30, None);
        stage.snow.set_power_scale(0.0);
        render_once(&mut stage, &[], &[]);

        // Bare ground (0 pt): no dent, no pixels.
        stage.snow.set_paw_prints([PawPrint {
            x: 160.0,
            slot: PawSlot::Floor,
        }]);
        render_once(&mut stage, &[], &[]);
        assert!(stage.target.front_pixels().1.iter().all(|&v| v == 0));

        // Very thin snow (0.5 pt < 0.75 pt threshold): untouched height and pixels.
        let thin = flat_pile(&stage, 0, 384, 0.5);
        render_once(&mut stage, &[], &[thin]);
        let before_h = stage.scene.test_heights(&stage.queue)[0];
        let before_px = stage.target.front_pixels().1;
        stage.snow.set_paw_prints([PawPrint {
            x: 160.0,
            slot: PawSlot::Floor,
        }]);
        render_once(&mut stage, &[], &[]);
        assert_eq!(stage.scene.test_heights(&stage.queue)[0], before_h);
        assert_eq!(stage.target.front_pixels().1, before_px);

        // Shallow (1.2 pt) vs medium (4.0 pt) vs deep (10.0 pt):
        // dent depth is strictly bounded by snow depth, leaves snow underneath, and adds subtle shading.
        let mut dips = Vec::new();
        for depth in [1.2f32, 4.0, 10.0] {
            let pile = flat_pile(&stage, 0, 384, depth);
            render_once(&mut stage, &[], &[pile]);
            let plain_h = stage.scene.test_heights(&stage.queue)[0];
            let plain_px = stage.target.front_pixels().1;

            stage.snow.set_paw_prints([PawPrint {
                x: 180.0,
                slot: PawSlot::Floor,
            }]);
            render_once(&mut stage, &[], &[]);
            let marked_h = stage.scene.test_heights(&stage.queue)[0];
            let marked_px = stage.target.front_pixels().1;
            assert_eq!(effects_render::premultiplied_check(&marked_px).1, 0);

            let c = 90usize;
            let dip = plain_h[c].saturating_sub(marked_h[c]);
            assert!(dip > 0, "scale={scale} depth={depth}: expected height dent");
            assert!(
                marked_h[c] >= 64,
                "scale={scale} depth={depth}: print dug through snow ({})",
                marked_h[c]
            );
            assert!(
                f32::from(dip as u16) / 256.0 <= depth.min(1.2),
                "scale={scale} depth={depth}: dip too deep ({dip})"
            );
            // Adjacent bank columns receive displaced rim snow (mass conservation).
            let before_sum: u64 = plain_h[c - 5..=c + 5].iter().map(|&v| u64::from(v)).sum();
            let after_sum: u64 = marked_h[c - 5..=c + 5].iter().map(|&v| u64::from(v)).sum();
            assert_eq!(before_sum, after_sum, "snow mass not conserved");
            assert!(
                marked_h[c - 2] > plain_h[c - 2] || marked_h[c + 2] > plain_h[c + 2],
                "expected raised rim on bank columns"
            );

            // Visual check: subtle cool tint (no dark holes), strictly localized around x=180.
            let mut max_red_drop = 0u8;
            let mut changed = 0usize;
            let width = 384 * scale;
            for (idx, (a, b)) in plain_px
                .chunks_exact(4)
                .zip(marked_px.chunks_exact(4))
                .enumerate()
            {
                if a == b {
                    continue;
                }
                let px_x = idx % width;
                assert!(
                    (170 * scale..=190 * scale).contains(&px_x),
                    "print leaked outside footprint at x={px_x}"
                );
                changed += 1;
                // Measure shading tint on interior snow pixels below the depressed crest.
                if a[3] > 200 && b[3] > 200 {
                    max_red_drop = max_red_drop.max(a[2].saturating_sub(b[2]));
                    assert!(b[0] > 140 && b[1] > 130 && b[2] > 120, "dark hole {b:?}");
                }
            }
            assert!(
                changed > 0 && (10..=80).contains(&max_red_drop),
                "scale={scale} depth={depth} drop={max_red_drop}"
            );
            dips.push(dip);
        }
        assert!(dips[0] < dips[1] && dips[1] <= dips[2], "dips={dips:?}");
    }
}

#[test]
fn paw_prints_fill_in_naturally_under_snowfall() {
    let mut stage = Stage::new([384, 160], 2, 30, None);
    stage.snow.set_power_scale(0.0);
    let base = flat_pile(&stage, 0, 384, 4.0);
    render_once(&mut stage, &[], &[base]);
    let plain = stage.target.front_pixels().1;

    stage.snow.set_paw_prints([PawPrint {
        x: 180.0,
        slot: PawSlot::Floor,
    }]);
    render_once(&mut stage, &[], &[]);
    let fresh_print = stage.target.front_pixels().1;
    let initial_diff = pixel_diff(&plain, &fresh_print);
    assert!(initial_diff > 0);

    // Partial cover (+0.75 pt) softens the print without erasing it yet.
    let partial = flat_pile(&stage, 0, 384, 4.75);
    render_once(&mut stage, &[], &[partial]);
    let partly_filled = stage.target.front_pixels().1;
    let ref_partial = {
        let mut ref_stage = Stage::new([384, 160], 2, 30, None);
        ref_stage.snow.set_power_scale(0.0);
        let p = flat_pile(&ref_stage, 0, 384, 4.75);
        render_once(&mut ref_stage, &[], &[p]);
        ref_stage.target.front_pixels().1
    };
    let partial_diff = pixel_diff(&ref_partial, &partly_filled);
    assert!(
        partial_diff > 0 && partial_diff < initial_diff,
        "partial cover should soften print: {partial_diff} vs {initial_diff}"
    );

    // Real falling snow fills the print completely and keeps it gone.
    stage.snow.set_density(DENSITIES[2].1);
    stage.snow.set_power_scale(1.0);
    for _ in 0..900 {
        render_once(&mut stage, &[], &[]);
    }
    stage.snow.set_power_scale(0.0);
    // Reset height back to 4.0 pt: a buried print must never reappear.
    let check_pile = flat_pile(&stage, 0, 384, 4.0);
    render_once(&mut stage, &[], &[check_pile]);
    assert_eq!(
        stage.target.front_pixels().1,
        plain,
        "filled-in print reappeared"
    );
}

#[test]
fn walking_cat_leaves_prints_on_floor_dock_and_window_and_closing_window_clears_them() {
    if !source().is_dir() {
        return;
    }

    // 1. Floor and Dock walking with real 3D cat frames.
    for dock in [None, Some(Rect::new(40.0, 128.0, 400.0, 52.0))] {
        let slot = if dock.is_some() { DOCK } else { 0 };
        let width_pt = if dock.is_some() { 400 } else { 480 };
        let mut stage = Stage::new([480, 180], 2, 30, dock);
        let mut desk = Desk::new(480.0, 180.0, &[]);
        stage.snow.set_power_scale(0.0);
        resident(&stage, CatCoat::Ginger, walk_timing(1600));
        // First step assigns the Dock slot; seed the snow pile on the next frame.
        tick_cat(&mut stage, &mut desk, &[], 0.0, &[]);
        let pile = flat_pile(&stage, slot, width_pt, 4.5);
        render_once(&mut stage, &[], &[pile]);
        let before = stage.scene.test_heights(&stage.queue)[slot];

        let mut stamped_frames = 0usize;
        let mut walked = false;
        for i in 1..750 {
            let state = tick_cat(&mut stage, &mut desk, &[], f64::from(i) / 30.0, &[]);
            if stage.snow.params().has_paw_prints() {
                assert_eq!(stage.snow.params().paw_prints[0][1], (slot + 1) as f32);
                stamped_frames += 1;
            }
            walked |= state == State::Walk;
            if walked && state == State::StandToSit {
                break;
            }
        }
        assert!(
            walked && stamped_frames >= 15,
            "slot={slot} stamped={stamped_frames}"
        );
        let after = stage.scene.test_heights(&stage.queue)[slot];
        let dented_cols = before
            .iter()
            .zip(after.iter())
            .filter(|&(&a, &b)| b + 20 < a)
            .count();
        assert!(dented_cols >= 12, "slot={slot} dented_cols={dented_cols}");
    }

    // 2. Window top walking, then closing the window removes its prints with its pile.
    let mut stage = Stage::new([480, 240], 2, 30, None);
    let mut desk = Desk::new(480.0, 240.0, &[]);
    stage.snow.set_power_scale(0.0);
    resident(&stage, CatCoat::Black, walk_timing(1500));
    let windows = [Window {
        id: 42,
        frame: Rect::new(40.0, 108.0, 360.0, 110.0),
        seen: 0.0,
    }];
    stage.snow.set_pointer(0.0, [148.0, 216.0]);
    tick_cat(&mut stage, &mut desk, &[], 0.0, &[]);
    let target = stage.cat_target();
    let head = target.parts()[0].center;
    desk.set_cat(Some(target));
    assert!(desk.grab(head, 0.0));
    desk.drag([head[0] + 150.0 - target.anchor[0], head[1] - 132.0], 0.1);
    desk.release(0.1);
    for i in 0..45 {
        tick_cat(
            &mut stage,
            &mut desk,
            &windows,
            0.1 + f64::from(i) / 30.0,
            &[],
        );
    }
    let win_pile = flat_pile(&stage, 1, 360, 4.5);
    render_once(&mut stage, &windows, &[win_pile]);
    let before_win = stage.scene.test_heights(&stage.queue)[1];

    let mut win_stamps = 0usize;
    let mut walked = false;
    for i in 0..750 {
        let state = tick_cat(
            &mut stage,
            &mut desk,
            &windows,
            1.6 + f64::from(i) / 30.0,
            &[],
        );
        if stage.snow.params().has_paw_prints() {
            assert_eq!(stage.snow.params().paw_prints[0][1], 2.0);
            win_stamps += 1;
        }
        walked |= state == State::Walk;
        if walked && state == State::StandToSit {
            break;
        }
    }
    assert!(walked && win_stamps >= 10, "window stamps={win_stamps}");
    let after_win = stage.scene.test_heights(&stage.queue)[1];
    assert!(
        before_win
            .iter()
            .zip(after_win.iter())
            .any(|(&a, &b)| b + 20 < a),
        "expected paw dents on window snow pile"
    );

    // Close the window: its pile spills and its prints are cleared.
    stage.scene.remove_cat();
    render_once(&mut stage, &[], &[]);
    render_once(&mut stage, &[], &[]);
    assert!(
        stage.scene.test_heights(&stage.queue)[1]
            .iter()
            .all(|&h| h == 0)
    );
    while stage.snow.params().debris > 0 {
        render_once(&mut stage, &[], &[]);
    }

    // Reopen a new window in the same slot with fresh snow: zero ghost prints remain.
    let fresh_window = [Window {
        id: 99,
        frame: Rect::new(40.0, 108.0, 360.0, 110.0),
        seen: 0.0,
    }];
    // Assign the slot on the first frame, then seed fresh snow on the next.
    render_once(&mut stage, &fresh_window, &[]);
    let clean_pile = flat_pile(&stage, 1, 360, 4.5);
    render_once(&mut stage, &fresh_window, &[clean_pile]);
    let (w, reopened) = stage.target.front_pixels();

    let mut ref_stage = Stage::new([480, 240], 2, 30, None);
    ref_stage.snow.set_power_scale(0.0);
    render_once(&mut ref_stage, &fresh_window, &[]);
    let ref_pile = flat_pile(&ref_stage, 1, 360, 4.5);
    render_once(&mut ref_stage, &fresh_window, &[ref_pile]);
    let (_, expected) = ref_stage.target.front_pixels();
    // Compare the window-top snow band (y in 94..116 pt at 2x).
    let band = (94 * 2 * w * 4)..(116 * 2 * w * 4);
    assert!(reopened[band.clone()].iter().any(|&v| v > 200));
    assert!(
        reopened[band.clone()] == expected[band],
        "closed window left ghost prints on reused slot"
    );
}

#[test]
fn walking_prints_in_metal_match_across_15_30_and_60_hz() {
    if !source().is_dir() {
        return;
    }
    let mut totals = Vec::new();
    for hz in [15usize, 30, 60] {
        let mut stage = Stage::new([480, 180], 2, hz, None);
        let mut desk = Desk::new(480.0, 180.0, &[]);
        stage.snow.set_power_scale(0.0);
        resident(&stage, CatCoat::Ginger, walk_timing(1500));
        let pile = flat_pile(&stage, 0, 480, 4.5);
        tick_cat(&mut stage, &mut desk, &[], 0.0, &[pile]);
        let before = stage.scene.test_heights(&stage.queue)[0];

        let mut stamps = 0usize;
        let mut walked = false;
        for i in 1..(25 * hz) {
            let state = tick_cat(&mut stage, &mut desk, &[], i as f64 / hz as f64, &[]);
            for stamp in stage.snow.params().paw_prints {
                stamps += usize::from(stamp[1] > 0.0);
            }
            walked |= state == State::Walk;
            if walked && state == State::StandToSit {
                break;
            }
        }
        assert!(walked);
        let after = stage.scene.test_heights(&stage.queue)[0];
        let dented = before
            .iter()
            .zip(after.iter())
            .filter(|&(&a, &b)| b + 20 < a)
            .count();
        assert!(dented >= 12, "{hz} Hz dented={dented}");
        totals.push(stamps);
    }
    assert_eq!(totals, [23, 23, 23], "footfall counts across 15/30/60 Hz");
}

#[test]
fn snowfall_start_plays_3d_watch_on_metal_after_delay() {
    if !source().is_dir() {
        return;
    }
    let mut stage = Stage::new([320, 180], 2, 30, None);
    let mut desk = Desk::new(320.0, 180.0, &[]);
    stage.snow.set_power_scale(0.0);
    resident(&stage, CatCoat::Ginger, CatTiming::desktop());

    let working = Some(IdleSample {
        idle_ms: 0,
        stale: false,
    });
    let step = |stage: &mut Stage, desk: &mut Desk, now: f64| {
        let index = stage.scene.with_cat(|resident| {
            let cat = resident.unwrap();
            stage.snow.step_objects_with_cat(
                desk,
                ObjectLayer::Moving,
                &[],
                now,
                Some(0),
                Some(effects_render::cat::Play {
                    cat,
                    idle: working,
                    visit: &stage.visit,
                    plow: &Plow::default(),
                }),
            );
            cat.drawing.preview_frame().unwrap().0
        });
        render_once(stage, &[], &[]);
        index
    };

    // Measure the Sit idle breathing span and the `watch` clip range from the live FrameSet.
    let (sit_max, watch_range) = {
        let probe = Stage::new([320, 180], 2, 30, None);
        resident(&probe, CatCoat::Ginger, CatTiming::desktop());
        let put = |ms: f64, beat: Option<(Beat, f64)>| {
            let mut f = video::frame(State::Sit, Facing::Right);
            f.stage = effects_core::cat::Stage::Hold;
            f.x = 160.;
            f.local_ms = ms;
            f.beat = beat;
            probe.scene.with_cat(|c| {
                let d = &mut c.unwrap().drawing;
                d.update(&f, 180.);
                d.preview_frame().unwrap().0
            })
        };
        let sit_end = put(3199., None);
        let watch_start = put(0., Some((Beat::Watch, 0.)));
        let watch_end = put(0., Some((Beat::Watch, 5200.)));
        assert!(watch_start > sit_end && watch_end > watch_start + 100);
        (sit_end, watch_start..=watch_end)
    };

    for i in 0..10 {
        assert!(step(&mut stage, &mut desk, f64::from(i) / 30.0) <= sit_max);
    }

    // Snowfall starts: after 0.6-1.5 s delay, the cat plays the full 5.2 s `watch` clip once.
    stage.snow.set_power_scale(0.8);
    let mut indices = Vec::new();
    for i in 10..260 {
        let idx = step(&mut stage, &mut desk, f64::from(i) / 30.0);
        if i % 10 == 0 {
            let (_, pixels) = stage.target.front_pixels();
            assert_eq!(effects_render::premultiplied_check(&pixels).1, 0);
        }
        indices.push(idx);
    }
    let first_watch = indices
        .iter()
        .position(|idx| watch_range.contains(idx))
        .expect("expected watch clip frames after snowfall start");
    let last_watch = indices
        .iter()
        .rposition(|idx| watch_range.contains(idx))
        .unwrap();
    assert!(
        (18..=46).contains(&first_watch),
        "first_watch={first_watch}"
    );
    assert!(
        (150..=162).contains(&(last_watch - first_watch)),
        "watch span={}",
        last_watch - first_watch
    );
    assert!(indices[last_watch + 1..].iter().all(|&idx| idx <= sit_max));
}
