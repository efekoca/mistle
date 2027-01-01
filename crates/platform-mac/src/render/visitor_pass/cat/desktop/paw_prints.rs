//! Headless Metal tests for 3D cat paw prints across floor, Dock, and window piles.
use super::*;
use effects_render::cat::{Impression, PawPrint, PawSlot};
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

fn seated_timing(ms: u64) -> CatTiming {
    let mut timing = walk_timing(1500);
    // Isolate the seated pose and rise from the intervening sleep cycle.
    timing.sit_to_loaf = [ms; 2];
    timing.loaf_to_lie_down = [0; 2];
    timing.sleep_to_wake = [0; 2];
    for state in [State::Loaf, State::LieDown, State::WakeUp, State::Yawn] {
        timing.clips[state as usize].duration = [0; 2];
    }
    timing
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

fn stamp_floor(stage: &mut Stage) {
    stage.snow.set_paw_prints([PawPrint {
        x: 180.,
        slot: PawSlot::Floor,
        shape: Impression::Paw { near: true },
    }]);
    render_once(stage, &[], &[]);
}

#[test]
fn paw_hollows_soften_only_the_visible_crest_in_deep_snow() {
    for scale in [1usize, 2] {
        let mut stage = Stage::new([384, 160], scale, 30, None);
        for depth in [0., 0.5, 1.25, 2.5, 4., 6., 10.] {
            let pile = flat_pile(&stage, 0, 384, depth);
            render_once(&mut stage, &[], &[pile]);
            let plain_h = stage.scene.test_heights(&stage.queue)[0];
            let (width, plain) = stage.target.front_pixels();
            stamp_floor(&mut stage);
            let mut diff = 0;
            for _ in 0..4 {
                let current = pixel_diff(&plain, &stage.target.front_pixels().1);
                if depth <= 2.5 {
                    assert_eq!(current, 0);
                } else {
                    assert!(current >= diff);
                }
                diff = current;
                render_once(&mut stage, &[], &[]);
            }
            assert_eq!(stage.scene.test_heights(&stage.queue)[0], plain_h);
            let marked = stage.target.front_pixels().1;
            if depth <= 2.5 {
                assert_eq!(pixel_diff(&plain, &marked), 0);
                continue;
            }
            let full = pixel_diff(&plain, &marked);
            assert!(
                diff > 0 && diff <= full,
                "{scale}x {depth} pt: {diff} of {full}"
            );
            assert_eq!(effects_render::premultiplied_check(&marked).1, 0);
            let mut loss = 0;
            let crest = (160 - depth as usize) * scale;
            for (i, (a, b)) in plain
                .chunks_exact(4)
                .zip(marked.chunks_exact(4))
                .enumerate()
            {
                if a != b {
                    assert!((177 * scale..183 * scale).contains(&(i % width)));
                    assert!((crest - 2 * scale..crest + 4 * scale).contains(&(i / width)));
                    assert!(a[3] >= b[3], "unexpected raised rim");
                    loss += u32::from(a[3] - b[3]);
                }
            }
            // The missing area is a shallow hollow, without any raised banks.
            let area = loss as f32 / (255 * scale * scale) as f32;
            assert!((0.1..3.0).contains(&area), "{scale}x {depth} pt: {area}");
            // Melted prints must not return when the pile builds back up.
            let clear = flat_pile(&stage, 0, 384, 0.);
            render_once(&mut stage, &[], &[clear]);
            let reset = flat_pile(&stage, 0, 384, depth);
            render_once(&mut stage, &[], &[reset]);
            assert_eq!(pixel_diff(&plain, &stage.target.front_pixels().1), 0);
        }
    }
}

#[test]
fn snow_also_fills_paw_prints_at_the_height_limit() {
    let mut stage = Stage::new([384, 160], 2, 30, None);
    let full = flat_pile(&stage, 0, 384, 22.);
    render_once(&mut stage, &[], &[full]);
    let plain = stage.target.front_pixels().1;
    stamp_floor(&mut stage);
    for _ in 0..30 {
        render_once(&mut stage, &[], &[]);
    }
    assert!(pixel_diff(&plain, &stage.target.front_pixels().1) > 0);
    stage.snow.set_density(DENSITIES[2].1);
    stage.snow.set_power_scale(1.);
    for _ in 0..300 {
        render_once(&mut stage, &[], &[]);
    }
    stage.snow.set_power_scale(0.);
    let full = flat_pile(&stage, 0, 384, 22.);
    render_once(&mut stage, &[], &[full]);
    assert_eq!(pixel_diff(&plain, &stage.target.front_pixels().1), 0);
}

#[test]
fn paw_prints_fill_in_naturally_under_snowfall() {
    let mut stage = Stage::new([384, 160], 2, 30, None);
    stage.snow.set_power_scale(0.0);
    let base = flat_pile(&stage, 0, 384, 4.0);
    render_once(&mut stage, &[], &[base]);
    let plain = stage.target.front_pixels().1;

    stamp_floor(&mut stage);
    for _ in 0..4 {
        render_once(&mut stage, &[], &[]);
    }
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

fn check_trail(stage: &mut Stage, windows: &[Window], slot: usize, width: usize, depth: f32) {
    stage.scene.remove_cat();
    render_once(stage, windows, &[]);
    let marked = stage.target.front_pixels().1;
    let [w, h] = stage.snow.params().screen;
    let mut reference = Stage::new([w as usize, h as usize], 2, 30, stage.dock);
    render_once(&mut reference, windows, &[]);
    let pile = flat_pile(&reference, slot, width, depth);
    render_once(&mut reference, windows, &[pile]);
    let plain = reference.target.front_pixels().1;
    let mut cuts = vec![0u32; w as usize * 2];
    for (i, (a, b)) in plain
        .chunks_exact(4)
        .zip(marked.chunks_exact(4))
        .enumerate()
    {
        let column = i % cuts.len();
        cuts[column] += u32::from(a[3].saturating_sub(b[3]));
    }
    let peaks: Vec<_> = cuts
        .split(|loss| *loss < 6)
        .filter_map(|span| span.iter().max())
        .collect();
    assert!(peaks.len() >= 8, "missing trail on {slot}: {peaks:?}");
    assert_ne!(peaks.iter().max(), peaks.iter().min(), "identical hollows");
}

#[test]
fn walking_cat_leaves_prints_on_floor_dock_and_window_and_closing_window_clears_them() {
    testing::require_cat_frames!();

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
        let mut hollows = 0;
        let mut walked = false;
        for i in 1..750 {
            let state = tick_cat(&mut stage, &mut desk, &[], f64::from(i) / 30.0, &[]);
            if stage.snow.params().has_paw_prints() {
                assert_eq!(stage.snow.params().paw_prints[0][1], (slot + 1) as f32);
                if state == State::WakeUp {
                    assert!(stage.snow.params().paw_prints[0][3] > 0.);
                    hollows += 1;
                } else {
                    stamped_frames += 1;
                }
            }
            walked |= state == State::Walk;
            if walked && state == State::StandToSit {
                break;
            }
        }
        assert_eq!(hollows, 1);
        assert!(
            walked && stamped_frames == 11,
            "slot={slot} stamped={stamped_frames}"
        );
        let after = stage.scene.test_heights(&stage.queue)[slot];
        assert_eq!(before, after);
        check_trail(&mut stage, &[], slot, width_pt, 4.5);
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
    let [head, ..] = stage.cat_parts(&target);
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
    assert!(walked && win_stamps >= 8, "window stamps={win_stamps}");
    let after_win = stage.scene.test_heights(&stage.queue)[1];
    assert_eq!(before_win, after_win);
    check_trail(&mut stage, &windows, 1, 360, 4.5);

    // Close the window: its pile spills and its prints are cleared.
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
fn a_pile_from_another_display_does_not_inherit_old_paw_prints() {
    let mut stage = Stage::new([480, 240], 2, 30, None);
    let old = Window {
        id: 7,
        frame: Rect::new(40., 108., 360., 110.),
        seen: 0.,
    };
    let incoming = Window { id: 8, ..old };
    render_once(&mut stage, &[old], &[]);
    let pile = flat_pile(&stage, 1, 360, 6.);
    render_once(&mut stage, &[old], &[pile]);
    let plain = stage.target.front_pixels().1;
    stage.snow.set_paw_prints([PawPrint {
        x: 180.,
        slot: PawSlot::Window(old.id),
        shape: Impression::Paw { near: true },
    }]);
    for _ in 0..5 {
        render_once(&mut stage, &[old], &[]);
    }
    assert!(pixel_diff(&plain, &stage.target.front_pixels().1) > 0);

    // The two windows trade screens in the same frame, reusing the slot.
    stage.snow.hand_over(old.id);
    stage.snow.adopt(incoming.id);
    let fresh = flat_pile(&stage, 1, 360, 6.);
    render_once(&mut stage, &[incoming], &[fresh]);
    assert_eq!(stage.snow.adopted(), &[(incoming.id, 1)]);
    assert_eq!(pixel_diff(&plain, &stage.target.front_pixels().1), 0);
    render_once(&mut stage, &[incoming], &[]);
    assert_eq!(pixel_diff(&plain, &stage.target.front_pixels().1), 0);
}

#[test]
fn walking_prints_in_metal_match_across_15_30_and_60_hz() {
    testing::require_cat_frames!();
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
        let mut hollows = 0;
        let mut walked = false;
        for i in 1..(25 * hz) {
            let state = tick_cat(&mut stage, &mut desk, &[], i as f64 / hz as f64, &[]);
            for stamp in stage.snow.params().paw_prints {
                if stamp[3] > 0. {
                    assert_eq!(state, State::WakeUp);
                    hollows += 1;
                } else {
                    stamps += usize::from(stamp[1] > 0.0);
                }
            }
            walked |= state == State::Walk;
            if walked && state == State::StandToSit {
                break;
            }
        }
        assert!(walked);
        let after = stage.scene.test_heights(&stage.queue)[0];
        assert_eq!(before, after);
        check_trail(&mut stage, &[], 0, 480, 4.5);
        assert_eq!(hollows, 1);
        totals.push(stamps);
    }
    assert_eq!(totals, [11, 11, 11], "footfall counts across 15/30/60 Hz");
}

#[test]
fn snowfall_start_plays_3d_watch_on_metal_after_delay() {
    testing::require_cat_frames!();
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
            let mut f = frame(State::Sit, Facing::Right);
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

fn compare_cat_layers(plain: &Stage, printed: &Stage, i: i32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let inspect = |stage: &Stage| {
        let bed = stage.scene.test_heights(&stage.queue);
        // Use this exact GPU frame for the hit target, even with the pointer away.
        let anchor = stage.scene.with_cat(|resident| {
            let cat = resident.unwrap();
            cat.set_bed(
                &[bed[0], bed[DOCK]],
                cat.bed_frame(stage.snow.params(), stage.snow.frame()),
            );
            cat.hit_target(&stage.snow, &[], &stage.visit, &Plow::default(), None)
                .unwrap()
                .anchor
        });
        let composite = stage.target.front_pixels().1;
        assert!(stage.target.present(|texture| stage.scene.test_cat_layer(
            &stage.queue,
            texture,
            stage.snow.params()
        )));
        (bed[0], anchor, stage.target.front_pixels().1, composite)
    };
    plain.scene.with_cat(|ra| {
        printed.scene.with_cat(|rb| {
            let d = &ra.unwrap().drawing;
            let e = &rb.unwrap().drawing;
            assert_eq!(d.preview_frame().unwrap().0, e.preview_frame().unwrap().0);
            assert_eq!(d.uniforms(), e.uniforms());
        })
    });
    let (ha, aa, pa, ca) = inspect(plain);
    let (hb, ab, pb, cb) = inspect(printed);
    assert_eq!(ha, hb, "bed at frame {i}");
    assert_eq!(aa, ab, "lifted anchor at frame {i}");
    assert!(pa == pb, "cat or shadow at frame {i}");
    (pa, ca, cb)
}

#[test]
fn walk_on_marked_snow_matches_the_unmarked_cat_layer() {
    testing::require_cat_frames!();
    const WIDTH: usize = 480;
    const HEIGHT: usize = 180;
    const DEPTH: usize = 6;
    const SCALE: usize = 2;
    let crest = (HEIGHT - DEPTH) * SCALE;
    let band = crest - 2 * SCALE..crest + 4 * SCALE;
    let setup = || {
        let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, 30, None);
        let mut desk = Desk::new(480., 180., &[]);
        resident(&stage, CatCoat::Ginger, seated_timing(1));
        let pile = flat_pile(&stage, 0, WIDTH, DEPTH as f32);
        tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
        (stage, desk)
    };
    let (mut plain, mut desk_a) = setup();
    let (mut printed, mut desk_b) = setup();
    let mut walked = false;
    let mut count = 0;
    let mut marked = 0;
    for i in 1..750 {
        let now = f64::from(i) / 30.;
        let state = plain.step_cat_with_idle(&mut desk_a, now, IDLE);
        plain.snow.set_paw_prints([]);
        render_once(&mut plain, &[], &[]);
        assert_eq!(state, tick_cat(&mut printed, &mut desk_b, &[], now, &[]));
        walked |= state == State::Walk;
        if !matches!(state, State::Start | State::Walk | State::Stop) {
            if walked {
                break;
            }
            continue;
        }
        count += 1;
        let (pa, ca, cb) = compare_cat_layers(&plain, &printed, i);
        assert!(
            ca.chunks_exact(4)
                .zip(cb.chunks_exact(4))
                .zip(pa.chunks_exact(4))
                .enumerate()
                .all(|(j, ((x, y), cat))| x == y
                    || (band.contains(&(j / (WIDTH * SCALE))) && cat[3] < 128)),
            "changed a visible paw or a pixel outside the crest at frame {i}"
        );
        marked += usize::from(ca != cb);
    }
    assert_eq!(count, 120);
    // The first print eases in from zero immediately after the first step lifts.
    assert_eq!(marked, 95);
}

#[test]
fn planted_soles_have_no_gap_above_snow_and_liftoff_reveals_prints_under_the_cat() {
    testing::require_cat_frames!();
    const WIDTH: usize = 320;
    const HEIGHT: usize = 120;
    const SCALE: usize = 2;
    let row_px = WIDTH * SCALE;

    for (coat, depth) in [
        (CatCoat::Ginger, 4.5f32),
        (CatCoat::Black, 6.0),
        (CatCoat::Ginger, 10.0),
    ] {
        let crest = ((HEIGHT as f32 - depth).round() as usize) * SCALE;
        let band = crest - 2 * SCALE..crest + 4 * SCALE;
        let setup = || {
            let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, 30, None);
            let mut desk = Desk::new(WIDTH as f64, HEIGHT as f64, &[]);
            stage.snow.set_power_scale(0.0);
            resident(&stage, coat, seated_timing(1));
            let pile = flat_pile(&stage, 0, WIDTH, depth);
            tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
            (stage, desk)
        };
        let (mut plain, mut da) = setup();
        let (mut printed, mut db) = setup();
        let mut walked = false;
        let mut planted_checks = 0usize;
        let mut under_belly_frames = 0usize;
        for i in 1..400 {
            let now = f64::from(i) / 30.;
            let state = plain.step_cat_with_idle(&mut da, now, IDLE);
            plain.snow.set_paw_prints([]);
            render_once(&mut plain, &[], &[]);
            assert_eq!(state, tick_cat(&mut printed, &mut db, &[], now, &[]));
            walked |= state == State::Walk;
            if !matches!(state, State::Start | State::Walk | State::Stop) {
                if walked {
                    break;
                }
                continue;
            }
            let (cat, pa, pb) = compare_cat_layers(&plain, &printed, i);
            // Every opaque cat pixel and every pixel outside the snow crest stays identical.
            if let Some((j, ((x, y), z))) = pa
                .chunks_exact(4)
                .zip(pb.chunks_exact(4))
                .zip(cat.chunks_exact(4))
                .enumerate()
                .find(|&(j, ((x, y), z))| !(x == y || (band.contains(&(j / row_px)) && z[3] < 128)))
            {
                panic!(
                    "depth={depth} frame={i} state={state:?} px=({},{}) cat={z:?} plain={x:?} printed={y:?}",
                    j % row_px,
                    j / row_px,
                );
            }
            let (anchor, paws, weights) = printed.scene.with_cat(|r| {
                let u = r.unwrap().drawing.uniforms();
                (u.anchor[0], u.paws, u.weights)
            });
            // Directly under every planted sole, the snow crest line must match unmarked snow
            // with zero hollow dip (no floating paw / visible gap).
            for foot in 0..4 {
                if weights[foot] < 0.30 {
                    continue;
                }
                let cx = ((anchor + paws[foot]) * SCALE as f32).round() as isize;
                let x0 = (cx - 2 * SCALE as isize).max(0) as usize;
                let x1 = (cx + 2 * SCALE as isize + 1).min(row_px as isize) as usize;
                for x in x0..x1 {
                    let has_sole = (crest - 3 * SCALE..crest + SCALE)
                        .any(|y| cat[(y * row_px + x) * 4 + 3] >= 128);
                    if !has_sole {
                        continue;
                    }
                    planted_checks += 1;
                    for y in band.clone() {
                        let o = (y * row_px + x) * 4;
                        assert_eq!(
                            &pa[o..o + 4],
                            &pb[o..o + 4],
                            "gap under planted foot {foot} at depth={depth} frame={i} px=({x},{y})"
                        );
                    }
                }
            }
            // Check whether a front-paw print is already visible strictly between the
            // trailing hind paw and the leading front paw (under the cat's belly).
            if state == State::Walk {
                let lo = ((anchor + paws.into_iter().fold(f32::INFINITY, f32::min) + 2.0)
                    * SCALE as f32)
                    .round()
                    .max(0.) as usize;
                let hi = ((anchor + paws.into_iter().fold(f32::NEG_INFINITY, f32::max) - 2.0)
                    * SCALE as f32)
                    .round()
                    .min(row_px as f32) as usize;
                let under_belly = band.clone().any(|y| {
                    (lo..hi).any(|x| {
                        let o = (y * row_px + x) * 4;
                        pa[o..o + 4] != pb[o..o + 4]
                    })
                });
                under_belly_frames += usize::from(under_belly);
            }
        }
        assert!(walked);
        assert!(
            planted_checks > 500,
            "depth={depth} planted_checks={planted_checks}"
        );
        assert!(
            under_belly_frames >= 10,
            "depth={depth} expected prints visible under belly during walk, got {under_belly_frames}"
        );
    }
}

#[test]
fn rest_hollows_reveal_progressively_as_kiri_rises_from_sit_and_sleep() {
    testing::require_cat_frames!();
    const WIDTH: usize = 320;
    const HEIGHT: usize = 120;
    const DEPTH: f32 = 6.0;
    const SCALE: usize = 2;
    let row_px = WIDTH * SCALE;
    let crest = (HEIGHT - DEPTH as usize) * SCALE;
    let band = crest - 2 * SCALE..crest + 4 * SCALE;

    let sit_timing = || seated_timing(1500);
    let sleep_timing = || {
        let mut t = walk_timing(1600);
        t.sleep_to_wake = [1500; 2];
        t
    };

    for (label, timing, trigger) in [
        ("sit", sit_timing as fn() -> CatTiming, State::SitToStand),
        ("sleep", sleep_timing as fn() -> CatTiming, State::WakeUp),
    ] {
        let setup = || {
            let mut stage = Stage::new([WIDTH, HEIGHT], SCALE, 30, None);
            let mut desk = Desk::new(WIDTH as f64, HEIGHT as f64, &[]);
            stage.snow.set_power_scale(0.0);
            resident(&stage, CatCoat::Ginger, timing());
            let pile = flat_pile(&stage, 0, WIDTH, DEPTH);
            tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
            (stage, desk)
        };
        let (mut plain, mut da) = setup();
        let (mut printed, mut db) = setup();
        let mut released = false;
        let mut rest_anchor = 0f32;
        let mut visible_before_walk = 0usize;
        let mut max_before_walk = 0usize;
        let mut visible_after_clear = 0usize;
        let mut walked = false;
        for i in 1..900 {
            let now = f64::from(i) / 30.;
            let state = plain.step_cat_with_idle(&mut da, now, IDLE);
            plain.snow.set_paw_prints([]);
            render_once(&mut plain, &[], &[]);
            assert_eq!(state, tick_cat(&mut printed, &mut db, &[], now, &[]));
            let (cat, pa, pb) = compare_cat_layers(&plain, &printed, i);
            if let Some((j, ((x, y), z))) = pa
                .chunks_exact(4)
                .zip(pb.chunks_exact(4))
                .zip(cat.chunks_exact(4))
                .enumerate()
                .find(|&(j, ((x, y), z))| !(x == y || (band.contains(&(j / row_px)) && z[3] < 128)))
            {
                panic!(
                    "{label} frame={i} state={state:?} px=({},{}) cat={z:?} plain={x:?} printed={y:?}",
                    j % row_px,
                    j / row_px,
                );
            }
            if state == trigger && !released {
                released = true;
                rest_anchor = printed
                    .scene
                    .with_cat(|r| r.unwrap().drawing.uniforms().anchor[0]);
            }
            if !released {
                assert!(pa == pb, "{label} stamped before {trigger:?} at frame {i}");
                continue;
            }
            // Count changed crest columns within the resting zone around `rest_anchor`.
            let x0 = ((rest_anchor - 20.0) * SCALE as f32).round().max(0.) as usize;
            let x1 = ((rest_anchor + 20.0) * SCALE as f32)
                .round()
                .min(row_px as f32) as usize;
            let uncovered_cols = (x0..x1)
                .filter(|&x| {
                    band.clone().any(|y| {
                        let o = (y * row_px + x) * 4;
                        pa[o..o + 4] != pb[o..o + 4]
                    })
                })
                .count();
            if matches!(
                state,
                State::WakeUp | State::Yawn | State::SitToStand | State::Stand
            ) {
                if uncovered_cols > 0 {
                    visible_before_walk += 1;
                }
                max_before_walk = max_before_walk.max(uncovered_cols);
            }
            walked |= state == State::Walk;
            if walked && state == State::Stop {
                visible_after_clear = uncovered_cols;
                break;
            }
        }
        assert!(released && walked, "{label} did not finish cycle");
        assert!(
            visible_before_walk >= 3 && max_before_walk >= 6,
            "{label} rest hollow waited until walk: frames={visible_before_walk} cols={max_before_walk}"
        );
        assert!(
            visible_after_clear > max_before_walk,
            "{label} rest hollow should continue revealing as Kiri leaves: before={max_before_walk} after={visible_after_clear}"
        );
    }
}

#[test]
fn returning_to_the_same_seat_keeps_the_cat_and_shadow_pixel_identical() {
    testing::require_cat_frames!();
    // One 80 pt stroll fits in each direction. On the second outing Kiri
    // has to turn, retrace her steps and sit down in her first hollow.
    let setup = || {
        let mut stage = Stage::new([224, 120], 2, 15, None);
        let mut desk = Desk::new(224., 120., &[]);
        resident(&stage, CatCoat::Ginger, seated_timing(1100));
        let pile = flat_pile(&stage, 0, 224, 6.);
        tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
        (stage, desk)
    };
    let (mut a, mut da) = setup();
    let (mut b, mut db) = setup();
    let mut seats = Vec::new();
    let mut returned = 0;
    for i in 1..500 {
        let now = f64::from(i) / 15.;
        let state = a.step_cat_with_idle(&mut da, now, IDLE);
        a.snow.set_paw_prints([]);
        render_once(&mut a, &[], &[]);
        assert_eq!(state, tick_cat(&mut b, &mut db, &[], now, &[]));
        let (cat, plain, marked) = compare_cat_layers(&a, &b, i);
        let stamps = b.snow.params().paw_prints;
        if stamps[0][3] > 0. {
            assert_eq!(state, State::SitToStand);
            assert_eq!(stamps.iter().filter(|s| s[1] > 0.).count(), 3);
            seats.push(
                b.scene
                    .with_cat(|r| r.unwrap().drawing.uniforms().anchor[0]),
            );
        }
        if state == State::Sit {
            assert!(!b.snow.params().has_paw_prints());
            if seats.is_empty() {
                assert!(plain == marked);
            } else if seats.len() == 2 {
                assert_eq!(
                    b.scene
                        .with_cat(|r| r.unwrap().drawing.uniforms().anchor[0]),
                    seats[0]
                );
                assert!(plain != marked);
                returned += 1;
                if returned == 10 {
                    break;
                }
            }
        }
        if let Some((j, ((x, y), z))) = plain
            .chunks_exact(4)
            .zip(marked.chunks_exact(4))
            .zip(cat.chunks_exact(4))
            .enumerate()
            .find(|&(j, ((x, y), z))| !(x == y || ((224..236).contains(&(j / 448)) && z[3] < 128)))
        {
            let px = j % 448;
            let py = j / 448;
            let contact = b.snow.params().cat_contact;
            let anchor = b.scene.with_cat(|r| r.unwrap().drawing.uniforms().anchor);
            panic!(
                "frame {i} state={state:?} anchor={anchor:?} pixel=({px},{py}) (pt {:.1},{:.1}) cat={z:?} plain={x:?} marked={y:?} contact={contact:?}",
                px as f32 * 0.5,
                py as f32 * 0.5,
            );
        }
    }
    assert_eq!(seats, [80., 160.]);
    assert_eq!(returned, 10);
}

#[test]
fn resting_hollows_ease_in_repress_and_fill_without_altering_the_bed() {
    for scale in [1, 2] {
        let mut stage = Stage::new([256, 120], scale, 30, None);
        let body = PawPrint {
            slot: PawSlot::Floor,
            x: 128.,
            shape: Impression::Rest {
                radius: 16.,
                depth: 0.9,
            },
        };
        let press = |stage: &mut Stage| {
            stage.snow.set_paw_prints([body]);
            render_once(stage, &[], &[]);
        };
        let bed = |stage: &mut Stage, height| {
            let pile = flat_pile(stage, 0, 256, height);
            render_once(stage, &[], &[pile]);
            stage.target.front_pixels().1
        };
        let thin = bed(&mut stage, 2.5);
        press(&mut stage);
        for _ in 0..5 {
            render_once(&mut stage, &[], &[]);
        }
        assert!(thin == stage.target.front_pixels().1);
        let covered = bed(&mut stage, 7.);
        let plain = bed(&mut stage, 6.);
        let heights = stage.scene.test_heights(&stage.queue)[0];
        press(&mut stage);
        assert!(plain == stage.target.front_pixels().1);
        let mut total = 0;
        for _ in 0..4 {
            render_once(&mut stage, &[], &[]);
            let next = pixel_diff(&plain, &stage.target.front_pixels().1);
            assert!(next > total);
            total = next;
        }
        assert_eq!(heights, stage.scene.test_heights(&stage.queue)[0]);
        let partial = bed(&mut stage, 7.);
        let diff = pixel_diff(&covered, &partial);
        assert!(diff > 0 && diff < total);
        press(&mut stage);
        assert!(pixel_diff(&partial, &stage.target.front_pixels().1) < diff / 3);
        for _ in 0..4 {
            render_once(&mut stage, &[], &[]);
        }
        assert!(pixel_diff(&covered, &stage.target.front_pixels().1) > diff);
        bed(&mut stage, 9.);
        assert!(covered == bed(&mut stage, 7.));
        press(&mut stage);
        for _ in 0..4 {
            render_once(&mut stage, &[], &[]);
        }
        assert!(covered != stage.target.front_pixels().1);
        bed(&mut stage, 6.);
        assert!(covered == bed(&mut stage, 7.));
    }
}

#[test]
#[ignore = "records walk paw-print timing BGRA frames when asked"]
fn capture_walk_timing_video() {
    let Some(path) = std::env::var_os("MISTLE_PAW_TIMING_BGRA") else {
        return;
    };
    testing::require_cat_frames!(true);
    let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
    let mut stage = Stage::new([320, 120], 2, 60, None);
    let mut desk = Desk::new(320., 120., &[]);
    stage.snow.set_power_scale(0.0);
    let mut timing = seated_timing(1);
    timing.walk_stroll = [2600; 2];
    resident(&stage, CatCoat::Ginger, timing);
    let pile = flat_pile(&stage, 0, 320, 6.0);
    tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
    let mut walked = false;
    let mut recording = false;
    let mut tail = 0usize;
    let mut frames = 0usize;
    for i in 1..1200 {
        let state = tick_cat(&mut stage, &mut desk, &[], f64::from(i) / 60., &[]);
        if state == State::Start {
            recording = true;
        }
        walked |= state == State::Walk;
        if recording {
            let (_, pixels) = stage.target.front_pixels();
            out.write_all(&pixels).unwrap();
            frames += 1;
            if walked && !matches!(state, State::Start | State::Walk | State::Stop) {
                tail += 1;
                if tail >= 45 {
                    break;
                }
            }
        }
    }
    out.flush().unwrap();
    eprintln!("capture_walk_timing_video: wrote {frames} frames (640x240 @ 60fps)");
}

#[test]
#[ignore = "records rest hollow BGRA frames when asked"]
fn capture_rest_imprint_video() {
    let sit_path = std::env::var_os("MISTLE_PAW_REST_SIT_BGRA");
    let sleep_path = std::env::var_os("MISTLE_PAW_REST_SLEEP_BGRA");
    if sit_path.is_none() && sleep_path.is_none() {
        return;
    }
    testing::require_cat_frames!(true);
    let record = |path: std::ffi::OsString,
                  timing: CatTiming,
                  rest_state: State,
                  hold_frames: usize| {
        let mut out = BufWriter::new(std::fs::File::create(path).unwrap());
        let mut stage = Stage::new([320, 120], 2, 60, None);
        let mut desk = Desk::new(320., 120., &[]);
        stage.snow.set_power_scale(0.0);
        resident(&stage, CatCoat::Ginger, timing);
        let pile = flat_pile(&stage, 0, 320, 6.0);
        tick_cat(&mut stage, &mut desk, &[], 0., &[pile]);
        let mut in_rest = 0usize;
        let mut recording = false;
        let mut walked = false;
        let mut tail = 0usize;
        let mut frames = 0usize;
        for i in 1..2000 {
            let state = tick_cat(&mut stage, &mut desk, &[], f64::from(i) / 60., &[]);
            if state == rest_state {
                in_rest += 1;
                if in_rest >= hold_frames {
                    recording = true;
                }
            }
            walked |= state == State::Walk;
            if recording {
                let (_, pixels) = stage.target.front_pixels();
                out.write_all(&pixels).unwrap();
                frames += 1;
                if walked && !matches!(state, State::Start | State::Walk | State::Stop) {
                    tail += 1;
                    if tail >= 45 {
                        break;
                    }
                }
            }
        }
        out.flush().unwrap();
        eprintln!(
            "capture_rest_imprint_video({rest_state:?}): wrote {frames} frames (640x240 @ 60fps)"
        );
    };
    if let Some(path) = sit_path {
        let mut timing = seated_timing(2500);
        timing.walk_stroll = [2600; 2];
        // Hold for 100 frames (1.67 s) first, then record final ~0.83 s of Sit + rise + walk.
        record(path, timing, State::Sit, 100);
    }
    if let Some(path) = sleep_path {
        let mut timing = walk_timing(2600);
        timing.sleep_to_wake = [2500; 2];
        record(path, timing, State::Sleep, 100);
    }
}
