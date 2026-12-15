use super::*;
use effects_render::SLOTS;
use objc2_metal::{MTLBlitCommandEncoder, MTLBuffer, MTLCommandBufferStatus, MTLCommandEncoder};

type Piles = [[u32; COLS]; SLOTS];
const BED: u32 = 6 * 256;

fn heights(stage: &Stage) -> Piles {
    let shared = stage
        .queue
        .device()
        .newBufferWithLength_options(size_of::<Piles>(), MTLResourceOptions::StorageModeShared)
        .unwrap();
    let done = stage.queue.commandBuffer().unwrap();
    let blit = done.blitCommandEncoder().unwrap();
    unsafe {
        blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
            &stage.scene.piles(),
            0,
            &shared,
            0,
            size_of::<Piles>(),
        );
    }
    blit.endEncoding();
    done.commit();
    done.waitUntilCompleted();
    assert_eq!(done.status(), MTLCommandBufferStatus::Completed);
    // The completed blit filled the entire shared buffer with 32-bit heights.
    unsafe { shared.contents().cast::<Piles>().read() }
}

fn landing(slot: usize, fps: usize, col_width: usize, depth: u32) {
    let width = COLS * col_width;
    let floor_col = 3 * COLS / 4;
    let x = (floor_col as f32 + 0.5) * col_width as f32;
    let dock_col = 64;
    let dock_x = f64::from(x) - (2 * dock_col + 1) as f64;
    let dock = Rect::new(dock_x, 96., 256., 48.);
    let mut stage = Stage::new([width, 144], 1, fps, Some(dock));
    let on_dock = slot == DOCK;
    let (floor_depth, dock_depth) = if on_dock { (BED, depth) } else { (depth, BED) };
    let floor = [floor_depth; COLS];
    let shelf = stage.dock_bed(dock_depth);
    stage.draw(&[(stage.pile(floor).0, 0, 0), stage.pile(shelf)]);

    let mut frame = stage.landing(x, on_dock, 0.5);
    stage.snow.set_visit(Some(&frame));
    stage.draw(&[]);
    frame.footprint = None;
    for _ in 0..(fps * 16).div_ceil(100) {
        stage.snow.set_visit(Some(&frame));
        stage.draw(&[]);
    }
    stage.snow.set_visit(None);
    stage.draw(&[]);

    let piles = heights(&stage);
    let case = format!("slot {slot}, {width} pt, {fps} fps");
    let (before, center) = if on_dock {
        assert!(piles[0] == floor, "changed floor, {case}");
        (&shelf, dock_col)
    } else {
        assert!(piles[DOCK] == shelf, "changed Dock, {case}");
        (&floor, floor_col)
    };
    let after = &piles[slot];
    if depth == 0 {
        assert!(after.iter().all(|&h| h == 0), "created snow, {case}");
        return;
    }
    assert_eq!(
        after.iter().sum::<u32>(),
        before.iter().sum::<u32>(),
        "{case}"
    );
    let sole = &after[center - 6..=center + 6];
    assert!(after[center] < depth, "no depression, {case}: {sole:?}");
    assert!(
        sole[..6].iter().any(|&h| h > depth),
        "no left bank, {case}: {sole:?}"
    );
    assert!(
        sole[7..].iter().any(|&h| h > depth),
        "no right bank, {case}: {sole:?}"
    );
}

#[test]
fn a_single_landing_moves_snow_to_both_sides_and_conserves_mass() {
    for fps in [15, 60] {
        landing(0, fps, 2, BED);
        landing(DOCK, fps, 2, BED);
        landing(0, fps, 4, BED);
    }
}

#[test]
fn a_landing_on_bare_ground_or_dock_creates_no_snow() {
    for fps in [15, 60] {
        landing(0, fps, 2, 0);
        landing(DOCK, fps, 2, 0);
    }
}

#[test]
fn dock_footprints_and_the_visit_survive_a_window_over_the_lane() {
    // Bottom 216 pt of a 1512 × 982 pt display. The window ends two points above the Dock.
    let mut file = std::env::var_os("MISTLE_DOCK_FRAMES")
        .map(|path| BufWriter::new(std::fs::File::create(path).unwrap()));
    let (scale, fps) = if file.is_some() { (2, 60) } else { (1, 15) };
    let shelf = Rect::new(62., 131., 1388., 85.);
    let dock = Some(shelf);
    let mut stage = Stage::new([1512, 216], scale, fps, dock);
    let size = stage.snow.params().screen.map(f64::from);
    let window = (file.is_none() || std::env::var_os("MISTLE_DOCK_WINDOW").is_some()).then_some(
        effects_core::Window {
            id: 1,
            frame: Rect::new(0., -600., size[0], 600. + shelf.y - 2.),
            seen: 0.,
        },
    );
    let windows = window.as_slice();
    let bed = stage.dock_bed(BED);
    stage.draw_with_windows(&[stage.pile(bed)], windows);
    stage.visit.start(size, dock, windows);
    assert!(stage.visit.running());
    let mut contacts = 0;
    let mut pressing = false;
    let mut expected = bed.iter().sum::<u32>();
    let mut piles = heights(&stage);
    let last = shelf.width as usize / 2 - 1;
    for i in 1..=52 * fps {
        // Both ends of the Dock are open. Each 2 pt column sheds a quarter of
        // the height above the half-point repose limit on the next settle.
        for edge in [0, last] {
            expected -= piles[DOCK][edge].saturating_sub(128) / 4;
        }
        let moving = advance_visit(&stage.scene, &mut stage.snow, &mut stage.visit, dock, false);
        stage.draw_with_windows(&[], windows);
        piles = heights(&stage);
        assert_eq!(piles[DOCK].iter().sum::<u32>(), expected, "frame {i}");
        assert!(piles[0].iter().all(|&h| h == 0));
        let p = stage.snow.params();
        if p.foot_load > 0. && !pressing {
            assert_eq!(p.boots[3], (DOCK + 1) as f32);
            assert!((p.foot_x - (65.9 + 13.8 * contacts as f32)).abs() < 0.001);
            contacts += 1;
        }
        pressing = p.foot_load > 0.;
        if i == 23 * fps {
            assert!(moving);
            assert_eq!(contacts, 51);
            let (width, pixels) = stage.target.front_pixels();
            let solid = (60 * scale..116 * scale)
                .filter(|y| pixels[(y * width + 749 * scale) * 4 + 3] > 180)
                .count();
            assert!(solid > 25 * scale);
        }
        if let Some(out) = &mut file {
            out.write_all(&stage.target.front_pixels().1).unwrap();
        }
    }
    if let Some(out) = &mut file {
        out.flush().unwrap();
    }
    assert_eq!(contacts, 101);
    assert!(!stage.visit.running());
    assert_eq!(stage.snow.params().boots, [0.; 4]);
    assert!(piles[DOCK][346] < BED, "no hollow next to the greeting");
}

#[test]
fn the_pose_follows_the_actual_hollow_and_a_deeper_bed_yields_further() {
    let mut stage = Stage::new([208, 128], 3, 30, None);
    let step = stage.landing(101., false, 1.);
    stage
        .scene
        .set_visitor(Some(step.pose), step.anchor, step.clip);
    let mut depression = |depth| {
        stage.snow.set_visit(Some(&Frame {
            footprint: None,
            ..step
        }));
        let level = stage.crown(depth);
        stage.snow.set_visit(Some(&step));
        for _ in 0..3 {
            stage.draw(&[]);
        }
        let top = stage.top();
        (depth * 256 - heights(&stage)[0][50], top - level)
    };
    let (thin, _) = depression(1);
    let (deep, drop) = depression(10);
    assert!(
        thin > 0 && deep > thin && (1..=6).contains(&drop),
        "{thin} {deep} {drop}"
    );
}

#[test]
fn full_snow_at_both_screen_edges_never_spills_into_another_slot() {
    let mut stage = Stage::new([2048, 128], 1, 60, None);
    let full = 22 * 256;
    stage.draw(&[stage.pile([full; COLS])]);
    for x in [0.1, 2047.9] {
        let step = stage.landing(x, false, 1.);
        stage.snow.set_visit(Some(&step));
        for _ in 0..6 {
            stage.draw(&[]);
        }
    }
    let piles = heights(&stage);
    let floor = &piles[0];
    assert!(floor[0] < full && floor[COLS - 1] < full);
    assert_eq!(floor.iter().sum::<u32>(), full * COLS as u32);
    assert!(piles[1..].iter().flatten().all(|&h| h == 0));
}

#[test]
fn snowfall_levels_the_trail_before_the_bed_is_full() {
    let mut stage = Stage::new([320, 120], 1, 30, None);
    stage.draw(&[stage.pile([BED; COLS])]);
    let centres = (10..150).step_by(7);
    for c in centres.clone() {
        let x = (2 * c + 1) as f32;
        let step = stage.landing(x, false, 1.);
        stage.snow.set_visit(Some(&step));
        for _ in 0..3 {
            stage.draw(&[]);
        }
    }
    stage.snow.set_visit(None);
    for _ in 0..30 {
        stage.draw(&[]);
    }
    // Compare the average difference between a hollow and its two banks.
    let depth = |floor: &[u32; COLS]| {
        centres
            .clone()
            .map(|c| (floor[c - 3] + floor[c + 3]) as f32 * 0.5 - floor[c] as f32)
            .sum::<f32>()
            / (centres.len() as f32 * 256.)
    };
    let before = depth(&heights(&stage)[0]);
    stage.snow.set_density(DENSITIES[2].1);
    stage.snow.set_power_scale(1.);
    for _ in 0..210 {
        stage.draw(&[]);
    }
    let floor = &heights(&stage)[0];
    let after = depth(floor);
    let avg = floor[..160].iter().sum::<u32>() as f32 / (160. * 256.);
    eprintln!("trail depth {before:.3} -> {after:.3}, bed 6 -> {avg:.3}");
    assert!((8.5..16.).contains(&avg));
    assert!(
        before > 0.5 && after.abs() < 0.25,
        "depth {before} -> {after}"
    );
}
