//! Check the snow against a reference window outline in points at both backing scales.

use super::*;
use effects_render::COLS;
use objc2::runtime::ProtocolObject;
use objc2_metal::MTLResourceOptions;

const RADIUS: f64 = 16.0;
const FIXED: u32 = 256;

fn check_outline(frame: Rect, depth: f64, scale: f64, width: usize, bgra: &[u8]) {
    let case = format!("{scale}x, {depth} pt at ({}, {})", frame.x, frame.y);
    let px = 1.0 / scale;
    for i in 0..width {
        let x = (i as f64 + 0.5) * px;
        let d = (x - frame.x).min(frame.x + frame.width - x);
        // Half coverage excludes the translucent rim and the contact shadow.
        let mut rows = bgra
            .chunks_exact(width * 4)
            .enumerate()
            .filter_map(|(j, row)| (row[i * 4 + 3] >= 128).then_some(j));
        let Some(first) = rows.next() else {
            // The tip can fade out, but the pile must extend well onto each arc.
            assert!(d < 0.65 * RADIUS, "{case}, x={x}: missing snow");
            continue;
        };
        let mut last = first;
        for j in rows {
            assert_eq!(j, last + 1, "{case}, x={x}: detached strip");
            last = j;
        }
        let crest = first as f64 * px;
        let base = (last + 1) as f64 * px;
        let flat = frame.y - depth;
        if d >= RADIUS {
            assert!(
                (base - frame.y).abs() <= 0.75 * px && (crest - flat).abs() <= 0.75 * px,
                "{case}, x={x}: flat snow spans {crest}..{base}, expected {flat}..{}",
                frame.y
            );
            continue;
        }

        assert!(d >= 0.0, "{case}, x={x}: snow past the window");
        let dx = RADIUS - d;
        let edge = frame.y + RADIUS - (RADIUS * RADIUS - dx * dx).sqrt();
        let gap = edge - base;
        assert!(gap <= px, "{case}, x={x}: floating {gap:.2} pt above arc");
        assert!(gap >= -px, "{case}, x={x}: {:.2} pt inside title bar", -gap);
        if d < 0.7 * RADIUS {
            assert!(
                crest > flat + 0.5 * px,
                "{case}, x={x}: flat crest over arc"
            );
        }
    }
}

fn render_pile(
    device: &ProtocolObject<dyn MTLDevice>,
    windows: &[Window],
    depth: u32,
    scale: f64,
) -> (usize, Vec<u8>) {
    let queue = device.newCommandQueue().expect("command queue");
    let target = Target::new(device, CGSize::new(256.0 * scale, 128.0 * scale), scale);
    let scene = Scene::new(device);
    let mut snow = Snow::new(256.0, 128.0, DENSITIES[1].1, 30.0);
    snow.set_window_corner_radius(RADIUS as f32);
    snow.set_power_scale(0.0);
    snow.adopt(WINDOW.id);
    let mut p = *snow.step(windows, &[]);
    let slot = snow.adopted()[0].1;
    // Keep even the outermost columns flat through the relaxation pass.
    p.hold_mask |= 1 << slot;
    let heights = [depth * FIXED; COLS];
    // Metal copies one slot of fixed-point heights before returning.
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(&heights).cast(),
            size_of_val(&heights),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .expect("pile buffer");
    let copies = [(pile, 0, slot)];
    assert!(target.present(|texture| scene.render(&queue, texture, &p, &copies)));
    let done = queue.commandBuffer().unwrap();
    done.commit();
    done.waitUntilCompleted();
    target.front_pixels()
}

#[test]
fn snow_follows_both_upper_corners() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    for scale in [1.0, 2.0] {
        for (x, y) in [(24.0, 32.0), (24.375, 32.625), (24.625, 32.375)] {
            let frame = Rect::new(x, y, 208.0, 80.0);
            for depth in [2, 6, 9] {
                let (width, bgra) =
                    render_pile(&device, &[Window { frame, ..WINDOW }], depth, scale);
                check_outline(frame, f64::from(depth), scale, width, &bgra);
            }
        }
    }
}

#[test]
fn an_overlapping_window_clips_snow_only_inside_its_outline() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let front = Window {
        id: 8,
        frame: Rect::new(48., 32., 160., 80.),
        ..WINDOW
    };
    let back = Window {
        frame: Rect::new(16., 38., 224., 80.),
        ..WINDOW
    };
    let (width, bgra) = render_pile(&device, &[front, back], 8, SCALE);
    let image = Image { width, bgra };
    // At 3 pt below the title bar, the first and last 6.67 pt are open.
    for x in [51., 204.] {
        assert!(
            image.pixel(x, 35.)[3] > 240,
            "corner hid the back pile at {x}"
        );
    }
    for x in [56., 128., 199.] {
        assert_eq!(image.pixel(x, 35.)[3], 0, "pile inside title bar at {x}");
    }
    // These pixel centres are about 0.05 pt outside the 16 pt arc. The
    // outline crosses both pixels, leaving about 60% of the back pile visible.
    for x in [54.25, 201.75] {
        let alpha = image.pixel(x, 35.25)[3];
        assert!((130..=170).contains(&alpha), "hard cut at {x}: {alpha}");
    }
}

#[test]
fn a_window_spanning_displays_has_one_right_corner() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    // The edge of the old 1,024-column grid lies at x = 48, well inside this screen.
    let frame = Rect::new(-2000., 32., 2232., 80.);
    let (width, bgra) = render_pile(&device, &[Window { frame, ..WINDOW }], 6, SCALE);
    check_outline(frame, 6., SCALE, width, &bgra);
}
