//! Inspect the snow itself as each axle crosses the end of the lane.
use super::*;
use effects_core::plow::Plow;
use effects_render::{COLS, DOCK};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::ptr::NonNull;

#[test]
fn both_axles_exit_over_cleared_snow_and_neither_edge_keeps_a_bank() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let size = [600., 144.];
    let target = Target::new(&device, CGSize::new(600., 144.), 1.);
    let shelf = Rect::new(60., 104., 480., 40.);
    let columns = [9u32 * 256; COLS];
    let seed = unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(&columns).cast(),
            size_of_val(&columns),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap();

    for fps in [15, 60] {
        for dock in [None, Some(shelf)] {
            let (left, right, base, slot) = match dock {
                Some(d) => (d.x as usize, (d.x + d.width) as usize, d.y as usize, DOCK),
                None => (0, 600, 144, 0),
            };
            let mut snow = Snow::new(600., 144., DENSITIES[0].1, fps as f32);
            snow.set_power_scale(0.);
            snow.set_dock(dock);
            let scene = Scene::new(&device, &queue, snow.params());
            let render = |snow: &mut Snow, copies: &[(Buffer, usize, usize)]| {
                let mut params = *snow.step(&[], &[]);
                params.count = 0;
                assert!(target.present(|texture| scene.render(&queue, texture, &params, copies)));
                // Offscreen frames have no display link to pace reuse of the surfaces.
                let done = queue.commandBuffer().unwrap();
                done.commit();
                done.waitUntilCompleted();
            };
            let measure = || {
                let (width, pixels) = target.front_pixels();
                move |x: usize| {
                    (0..base)
                        .find(|&y| pixels[(y * width + x) * 4 + 3] > 150)
                        .map_or(0, |y| base - y)
                }
            };

            render(&mut snow, &[]); // Assign the Dock before copying its pile.
            render(&mut snow, &[(seed.clone(), 0, slot)]);
            let initial = measure();
            // The Dock shader tapers the outer 10 pt. Check full depth inside that radius.
            for x in [left + 22, right - 22] {
                assert!(
                    (8..=10).contains(&initial(x)),
                    "missing seed at {x}, slot {slot}"
                );
            }

            let mut plow = Plow::default();
            plow.start(size, dock);
            let mut axles = [33., -33.].into_iter().peekable();
            for _ in 0..=10 * fps {
                let pass = plow.step(f64::from(snow.params().dt), size, dock, false, false);
                apply_plow(&scene, &mut snow, pass);
                let crossing = pass.is_some_and(|frame| {
                    assert_eq!(frame.on_dock, dock.is_some());
                    axles
                        .next_if(|offset| frame.pose.anchor[0] + *offset >= (right - 22) as f32)
                        .is_some()
                });
                if crossing {
                    // Keep the simulation paths, but remove opaque vehicle pixels from this sample.
                    scene.set_plow(None);
                }
                render(&mut snow, &[]);
                if crossing || pass.is_none() {
                    let depth = measure();
                    let check = |x| {
                        let h = depth(x);
                        assert!(
                            h <= 5,
                            "{fps} fps, slot {slot}, x={x}, snow={h} pt, pass={pass:?}"
                        );
                    };
                    (right - 44..right).for_each(check);
                    if pass.is_none() {
                        (left..left + 44).for_each(check);
                        break;
                    }
                }
            }
            assert!(!plow.running() && axles.next().is_none());
        }
    }
}
