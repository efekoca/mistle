use super::*;
use effects_render::COLS;
use objc2_metal::MTLResourceOptions;

fn check_glass(target: &Target, dock: Rect, depth: f64, scale: f64) {
    // The 85 pt Dock's straight edges in the 2x crop lie at x=102 and y=146 px.
    // Rim samples (113.5, 168), (122.5, 159) and (137.5, 150) fit a ~56 px radius.
    let radius = if objc2::available!(macos = 26.0) {
        28.0
    } else {
        10.0
    };
    let case = format!("{scale}x, {depth} pt on {dock:?}");
    let (width, bgra) = target.front_pixels();
    for i in 0..width {
        let x = (i as f64 + 0.5) / scale;
        let inset = (x - dock.x).min(dock.x + dock.width - x);
        // Half coverage excludes the shadow. The tapered tip can disappear first on thin piles.
        let mut rows = bgra
            .chunks_exact(width * 4)
            .enumerate()
            .filter_map(|(y, row)| (row[i * 4 + 3] >= 128).then_some(y));
        let Some(crest) = rows.next() else {
            let limit = if depth == 2.0 { 0.6 } else { 0.45 };
            assert!(inset < radius * limit, "{case}, x={x}: missing snow");
            continue;
        };
        assert!(inset >= 0.0, "{case}, x={x}: snow outside Dock");
        let mut base = crest + 1;
        for row in rows {
            assert_eq!(row, base, "{case}, x={x}: detached snow");
            base += 1;
        }

        let dx = (radius - inset).max(0.0);
        let edge = (dock.y + radius - (radius * radius - dx * dx).sqrt()) * scale;
        let gap = edge - base as f64;
        assert!(
            gap.abs() <= 0.75,
            "{case}, x={x}: gap {gap:.2} px (negative inside glass)"
        );
        let rise = edge - crest as f64 - depth * scale;
        assert!(rise <= 0.75, "{case}, x={x}: crest above profile");
        if inset >= radius {
            assert!(rise >= -0.75, "{case}, x={x}: dip on flat top");
        }
    }
}

#[test]
fn snow_follows_both_corners_of_the_bottom_dock() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().unwrap();
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256.0, 158.0, DENSITIES[1].1, 30.0);
    snow.set_power_scale(0.0);
    for depth in [2u32, 10] {
        let heights = [depth * 256; COLS];
        // Metal copies the full slot of fixed-point heights before returning.
        let pile = unsafe {
            device.newBufferWithBytes_length_options(
                std::ptr::NonNull::from(&heights).cast(),
                size_of_val(&heights),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .unwrap();
        let copies = [(pile, 0, DOCK)];
        for scale in [1.0, 2.0, 3.0] {
            let size = CGSize::new(256.0 * scale, 158.0 * scale);
            let target = Target::new(&device, size, scale);
            for dock in [
                Rect::new(51.0, 73.0, 154.0, 85.0),
                Rect::new(19.375, 73.375, 217.25, 84.625),
            ] {
                crate::dock::set_snow_dock(&mut snow, Some(dock));
                let mut params = *snow.step(&[], &[]);
                // Keep the seeded pile intact when the Dock changes width.
                params.hold_mask |= 1 << DOCK;
                params.debris = 0;
                assert!(target.present(|texture| scene.render(&queue, texture, &params, &copies)));
                let done = queue.commandBuffer().unwrap();
                done.commit();
                done.waitUntilCompleted();
                check_glass(&target, dock, f64::from(depth), scale);
            }
        }
    }
}
