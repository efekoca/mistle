//! Full pass through the production clock, height field and Metal draw order.
use super::*;
use effects_core::plow::Plow;
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::io::Write;
use std::ptr::NonNull;

#[test]
fn blade_carries_a_visible_bank_then_leaves_the_screen_and_the_snow_settles() {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(1200., 288.), 2.);
    let mut capture =
        std::env::var_os("MISTLE_PLOW_FRAMES").map(|p| std::fs::File::create(p).unwrap());
    let fps = if capture.is_some() { 60 } else { 30 };
    let frames = fps * 20 / 3;
    let midpoint = fps * 3;
    let mut snow = Snow::new(600., 144., DENSITIES[0].1, fps as f32);
    let scene = Scene::new(&device, &queue, snow.params());
    let mut plow = Plow::default();
    let size = [600., 144.];
    let pile: [u32; effects_render::COLS] = std::array::from_fn(|i| {
        let x = i as f32;
        ((8. + (x * 0.31).cos() + 0.5 * (x * 0.08).sin()) * 256.) as u32
    });
    let seed = unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(&pile).cast(),
            size_of_val(&pile),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .unwrap();
    let initial = [(seed, 0, 0)];
    plow.start(size, None);
    for i in 1..=frames {
        let pass = plow.step(f64::from(snow.params().dt), size, None, false, false);
        apply_plow(&scene, &mut snow, pass);
        let mut params = *snow.step(&[], &[]);
        params.count = 0;
        let copies = if i == 1 { &initial[..] } else { &[] };
        assert!(target.present(|texture| scene.render(&queue, texture, &params, copies)));
        let done = queue.commandBuffer().unwrap();
        done.commit();
        done.waitUntilCompleted();
        if i != midpoint && i != frames && capture.is_none() {
            continue;
        }
        let (width, pixels) = target.front_pixels();
        if let Some(file) = capture.as_mut() {
            file.write_all(&pixels).unwrap();
        }
        let alpha = |x: usize, y: usize| pixels[(y * width + x) * 4 + 3];
        let depth = |x: usize| (0..288).filter(|y| alpha(2 * x, *y) > 150).count() / 2;
        if i == midpoint {
            // Tip at 360 pt. The cabin sits to the left, the bright bank to the right.
            let [x, y] = pass.unwrap().pose.anchor;
            assert!((x - 260.).abs() < 0.001 && y == 144.);
            assert!(depth(260) > 45);
            assert!(depth(145) <= 4);
            // An individual grain can leave a hollow at any one x. Test the bulk
            // next to the lip and ensure the simulation has not piled up snow far ahead.
            assert!((361..385).filter(|&x| depth(x) > 14).count() >= 12);
            assert!((5..=10).contains(&depth(565)));
        }
        if i == frames {
            assert!(pass.is_none() && !plow.running());
            assert!(depth(260) <= 4 && depth(370) <= 4);
            assert_eq!(params.plow_slot, effects_render::SLOTS as u32);
            assert_eq!(scene.scooped(), 0);
        }
    }
}
