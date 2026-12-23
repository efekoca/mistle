//! Multi-display and Dock ownership/landing verification for the real 3D Black cat on Metal.
use super::*;
use objc2_metal::MTLCommandBufferStatus;

const SIZE: [usize; 2] = [320, 180];
const FPS: usize = 30;
const DOCK: Rect = Rect::new(32., 132., 256., 48.);

#[derive(Clone, Copy, Debug)]
struct FrameMetrics {
    top: usize,
    bottom: usize,
}

fn attach_black(screen: &ScreenRender, bytes: &[u8]) {
    let captures = FrameSet::parse(bytes.to_vec()).expect("valid black.mcat");
    screen.scene.with_cat(|resident| {
        resident
            .expect("expected resident before attaching 3D frames")
            .set_frames(Some(captures));
    });
}

fn sync_owner(screens: &[ScreenRender; 2], index: usize) {
    let s = &screens[index];
    let dock = *s.dock.lock().unwrap();
    let mut snow = s.snow.borrow_mut();
    crate::dock::set_snow_dock(&mut snow, dock);
    s.update_cat_in(screens.iter(), &snow, dock, CatCoat::Black);
}

fn step_screen(
    screens: &[ScreenRender; 2],
    desks: &mut [Desk; 2],
    index: usize,
    now: f64,
) -> Option<(State, f32, usize)> {
    let s = &screens[index];
    let mut snow = s.snow.borrow_mut();
    s.scene.with_cat(|resident| {
        let visit = s.visit.borrow();
        let plow = s.plow.borrow();
        let play = resident.map(|cat| effects_render::cat::Play {
            cat,
            idle: IDLE,
            visit: &visit,
            plow: &plow,
        });
        snow.step_objects_with_cat(
            &mut desks[index],
            ObjectLayer::Moving,
            &[],
            now,
            s.scene.try_scooped(),
            play,
        );
    });
    s.scene.with_cat(|resident| {
        resident.map(|cat| {
            let index = cat
                .drawing
                .preview_frame()
                .expect("3D black capture must stay active")
                .0;
            (cat.state(), cat.drawing.uniforms.anchor[1], index)
        })
    })
}

fn tick(
    screens: &[ScreenRender; 2],
    desks: &mut [Desk; 2],
    index: usize,
    now: f64,
) -> Option<(State, f32, usize)> {
    sync_owner(screens, index);
    step_screen(screens, desks, index, now)
}

/// A new resident first jumps down onto the Dock, which leaves no floor beside it here.
fn settle(screens: &[ScreenRender; 2], desks: &mut [Desk; 2], index: usize, frame: &mut usize) {
    let seated = (0..30 * FPS).any(|_| {
        *frame += 1;
        let step = step_screen(screens, desks, index, *frame as f64 / FPS as f64);
        step.unwrap().0 == State::Sit
    });
    assert!(seated, "the resident never sat down");
}

fn draw_screen(screen: &ScreenRender, scale: usize, expect_cat: bool) -> Option<FrameMetrics> {
    let mut snow = screen.snow.borrow_mut();
    snow.step(&[], &[]);
    screen.scene.sync_cat_window(&snow);
    let params = snow.params();
    assert!(screen.target.present(|texture| screen.scene.render(
        &screen.queue,
        texture,
        params,
        &[]
    )));
    drop(snow);
    let fence = screen.queue.commandBuffer().unwrap();
    fence.commit();
    fence.waitUntilCompleted();
    assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
    assert_eq!(screen.scene.scooped(), 0);

    let (width, pixels) = screen.target.front_pixels();
    let expected_w = SIZE[0] * scale;
    let expected_h = SIZE[1] * scale;
    assert_eq!(
        (width, pixels.len()),
        (expected_w, expected_w * expected_h * 4)
    );
    let (edges, over) = effects_render::premultiplied_check(&pixels);
    assert_eq!(over, 0, "scale={scale}x expect_cat={expect_cat}");

    if !expect_cat {
        assert!(
            pixels.iter().all(|&b| b == 0),
            "passive display at {scale}x drew non-empty pixels"
        );
        return None;
    }

    assert!(
        edges > 100,
        "active display at {scale}x missing 3D cat silhouette"
    );
    let mut top = None;
    let mut bottom = 0;
    for (y, row) in pixels.chunks_exact(expected_w * 4).enumerate() {
        if row.chunks_exact(4).any(|p| p[3] > 180) {
            top.get_or_insert(y);
            bottom = y;
        }
    }
    let top = top.expect("active display had no opaque cat pixels");
    assert!(top < bottom && bottom < expected_h);
    Some(FrameMetrics { top, bottom })
}

fn assert_owner(screens: &[ScreenRender; 2], owner: usize, context: &str) {
    assert_eq!(
        [screens[0].scene.has_cat(), screens[1].scene.has_cat()],
        [owner == 0, owner == 1],
        "{context}: expected single owner on display {owner}"
    );
}

fn land_on_floor(
    screens: &[ScreenRender; 2],
    desks: &mut [Desk; 2],
    scales: [usize; 2],
    owner: usize,
    frame: &mut usize,
    dock_metrics: FrameMetrics,
    context: &str,
) -> FrameMetrics {
    let passive = 1 - owner;
    let scale = scales[owner];
    let drop_pt = SIZE[1] as f64 - DOCK.y;
    let max_ms = CatTiming::fall_ms(drop_pt) + CatTiming::desktop().clip(State::Land).duration[0];
    let limit = (max_ms as usize * FPS).div_ceil(1000) + 12;

    let mut prev_y = DOCK.y as f32;
    let mut land_frames = 0usize;
    let mut land_indices = Vec::new();
    let mut landed = None;

    for step in 0..limit {
        *frame += 1;
        let now = *frame as f64 / FPS as f64;
        // Tick the passive screen first so it has every chance to steal or duplicate.
        assert!(tick(screens, desks, passive, now).is_none());
        let (state, anchor_y, preview_index) =
            tick(screens, desks, owner, now).expect("owner lost cat");
        assert_owner(screens, owner, context);

        if step == 0 {
            assert_eq!(
                state,
                State::Land,
                "{context}: Dock loss must start Land immediately"
            );
        }
        assert!(
            anchor_y.is_finite()
                && anchor_y >= prev_y - 1e-3
                && (DOCK.y as f32 - 0.5..=SIZE[1] as f32 + 0.5).contains(&anchor_y),
            "{context} step {step}: anchor_y={anchor_y} prev_y={prev_y}"
        );
        prev_y = anchor_y;

        let metrics = draw_screen(&screens[owner], scale, true).unwrap();
        if step == 0 || step % 6 == 0 || state == State::Stand {
            draw_screen(&screens[passive], scales[passive], false);
        }
        assert!(
            metrics.top + 8 * scale >= dock_metrics.top,
            "{context} step {step}: silhouette jumped above Dock ({} vs {})",
            metrics.top,
            dock_metrics.top
        );

        if state == State::Land {
            land_frames += 1;
            if land_indices.last() != Some(&preview_index) {
                land_indices.push(preview_index);
            }
        }
        if state == State::Stand {
            assert!(
                (anchor_y - SIZE[1] as f32).abs() <= 0.1,
                "{context}: Stand anchor_y={anchor_y}"
            );
            landed = Some(metrics);
            break;
        }
    }

    let landed = landed.unwrap_or_else(|| panic!("{context}: cat never reached Stand on floor"));
    assert!(
        land_frames >= 5 && land_indices.len() >= 4,
        "{context}: landing did not animate 3D frames ({land_frames} frames, {land_indices:?})"
    );
    assert!(
        landed.top > dock_metrics.top + 25 * scale,
        "{context}: landed top {} did not descend from Dock top {}",
        landed.top,
        dock_metrics.top
    );
    assert!(
        landed.bottom >= (SIZE[1] - 2) * scale,
        "{context}: landed bottom {} did not reach floor at {scale}x",
        landed.bottom
    );
    landed
}

fn verify_mixed_scale_pair(scales: [usize; 2], black_mcat: &[u8]) {
    let windows = Windows::default();
    let screens = [
        Stage::new(SIZE, scales[0], FPS, Some(DOCK)).display(0, windows.clone()),
        Stage::new(SIZE, scales[1], FPS, None).display(1, windows),
    ];
    let mut desks = [
        Desk::new(SIZE[0] as f64, SIZE[1] as f64, &[]),
        Desk::new(SIZE[0] as f64, SIZE[1] as f64, &[]),
    ];
    let mut frame = 0usize;

    // 1. Primary takes initial ownership on its Dock with real 3D Black frames.
    sync_owner(&screens, 0);
    assert_owner(&screens, 0, "initial primary ownership");
    attach_black(&screens[0], black_mcat);
    settle(&screens, &mut desks, 0, &mut frame);
    let now = frame as f64 / FPS as f64;
    let (state, y, _) = step_screen(&screens, &mut desks, 0, now).unwrap();
    assert_eq!(state, State::Sit);
    assert!((y - DOCK.y as f32).abs() <= 0.1);
    assert!(tick(&screens, &mut desks, 1, now).is_none());
    assert_owner(&screens, 0, "after passive secondary initial tick");

    let primary_dock = draw_screen(&screens[0], scales[0], true).unwrap();
    draw_screen(&screens[1], scales[1], false);
    assert!(
        primary_dock.bottom <= (DOCK.y as usize + 2) * scales[0],
        "scales={scales:?}: primary cat not perched on Dock (bottom={})",
        primary_dock.bottom
    );

    // 2. Auto-hide Dock appearing and disappearing on passive secondary never steals or recreates.
    for secondary_dock in [Some(DOCK), None] {
        *screens[1].dock.lock().unwrap() = secondary_dock;
        frame += 1;
        let now = frame as f64 / FPS as f64;
        assert!(tick(&screens, &mut desks, 1, now).is_none());
        let (state, y, _) = tick(&screens, &mut desks, 0, now).unwrap();
        assert_owner(&screens, 0, "passive secondary Dock toggle");
        assert_eq!(state, State::Sit);
        assert!((y - DOCK.y as f32).abs() <= 0.1);
        draw_screen(&screens[0], scales[0], true);
        draw_screen(&screens[1], scales[1], false);
    }

    // 3. Hiding primary's Dock while secondary has a Dock keeps ownership sticky on primary
    //    and lands safely; showing primary's Dock again returns the same 3D resident to the Dock.
    *screens[1].dock.lock().unwrap() = Some(DOCK);
    *screens[0].dock.lock().unwrap() = None;
    let _primary_floor = land_on_floor(
        &screens,
        &mut desks,
        scales,
        0,
        &mut frame,
        primary_dock,
        "primary Dock hide while secondary docked",
    );

    *screens[0].dock.lock().unwrap() = Some(DOCK);
    *screens[1].dock.lock().unwrap() = None;
    frame += 1;
    let now = frame as f64 / FPS as f64;
    assert!(tick(&screens, &mut desks, 1, now).is_none());
    let (_, y, _) = tick(&screens, &mut desks, 0, now).unwrap();
    assert_owner(&screens, 0, "primary Dock restored");
    assert!((y - DOCK.y as f32).abs() <= 0.1);
    let restored = draw_screen(&screens[0], scales[0], true).unwrap();
    draw_screen(&screens[1], scales[1], false);
    assert!(restored.bottom <= (DOCK.y as usize + 2) * scales[0]);

    // 4. Disabling primary transfers ownership cleanly to secondary (on secondary's Dock),
    //    with no duplication and with the old primary surface cleared on the GPU.
    *screens[1].dock.lock().unwrap() = Some(DOCK);
    screens[0].enabled.store(false, Relaxed);
    if scales[0] == 2 {
        // Also cover the order where the disabled primary prunes before secondary ticks.
        sync_owner(&screens, 0);
        assert!(!screens[0].scene.has_cat() && !screens[1].scene.has_cat());
    }
    sync_owner(&screens, 1);
    assert_owner(&screens, 1, "primary disabled transfer to secondary");
    attach_black(&screens[1], black_mcat);
    settle(&screens, &mut desks, 1, &mut frame);
    frame += 1;
    let now = frame as f64 / FPS as f64;
    let (state, y, _) = step_screen(&screens, &mut desks, 1, now).unwrap();
    assert_eq!(state, State::Sit);
    assert!((y - DOCK.y as f32).abs() <= 0.1);

    draw_screen(&screens[0], scales[0], false);
    let secondary_dock = draw_screen(&screens[1], scales[1], true).unwrap();
    assert!(
        secondary_dock.bottom <= (DOCK.y as usize + 2) * scales[1],
        "scales={scales:?}: secondary cat not perched on Dock (bottom={})",
        secondary_dock.bottom
    );
    let primary_pt = (primary_dock.bottom - primary_dock.top) as f64 / scales[0] as f64;
    let secondary_pt = (secondary_dock.bottom - secondary_dock.top) as f64 / scales[1] as f64;
    assert!(
        (primary_pt - secondary_pt).abs() <= 2.5,
        "scales={scales:?}: 1x/2x logical height diverged ({primary_pt:.1} pt vs {secondary_pt:.1} pt)"
    );

    // 5. Re-enabling primary (still docked) leaves primary passive; secondary keeps the 3D cat.
    screens[0].enabled.store(true, Relaxed);
    frame += 1;
    let now = frame as f64 / FPS as f64;
    assert!(tick(&screens, &mut desks, 0, now).is_none());
    let (state, y, _) = tick(&screens, &mut desks, 1, now).unwrap();
    assert_owner(&screens, 1, "primary re-enabled remains passive");
    assert_eq!(state, State::Sit);
    assert!((y - DOCK.y as f32).abs() <= 0.1);
    draw_screen(&screens[0], scales[0], false);
    draw_screen(&screens[1], scales[1], true);

    // 6. Losing Dock support on secondary keeps ownership on secondary (passive primary still
    //    docked) and performs a safe 3D landing to secondary's floor.
    *screens[1].dock.lock().unwrap() = None;
    land_on_floor(
        &screens,
        &mut desks,
        scales,
        1,
        &mut frame,
        secondary_dock,
        "secondary Dock loss safe landing",
    );

    // Passive primary toggling its Dock afterwards still cannot steal or duplicate the resident.
    for primary_dock in [None, Some(DOCK)] {
        *screens[0].dock.lock().unwrap() = primary_dock;
        frame += 1;
        let now = frame as f64 / FPS as f64;
        assert!(tick(&screens, &mut desks, 0, now).is_none());
        let (_, y, _) = tick(&screens, &mut desks, 1, now).unwrap();
        assert_owner(
            &screens,
            1,
            "passive primary Dock toggle after secondary landing",
        );
        assert!((y - SIZE[1] as f32).abs() <= 0.1);
        draw_screen(&screens[0], scales[0], false);
        draw_screen(&screens[1], scales[1], true);
    }
}

#[test]
fn mixed_scale_displays_and_dock_transitions_keep_single_3d_black_cat() {
    let dir = testing::require_cat_frames!();
    let black_mcat = testing::read_coat(&dir, CatCoat::Black);
    for scales in [[1, 2], [2, 1]] {
        verify_mixed_scale_pair(scales, &black_mcat);
    }
}
