//! A media player's bar floats across the top edge of a window with a pile on it.

use super::*;
use effects_render::COLS;
use objc2_metal::MTLResourceOptions;

const SCREEN: [f32; 2] = [640.0, 260.0];
const BACK: Rect = Rect::new(60.0, 110.0, 520.0, 130.0);
/// Lower than a window that catches snow.
const BAR: Rect = Rect::new(190.0, 76.0, 260.0, 56.0);

/// One frame of a grown, uneven pile on `BACK`, behind whatever `front` holds. No flakes fall.
fn pile_behind(front: &[Window], panels: &[u32]) -> Image {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().expect("command queue");
    let size = CGSize::new(f64::from(SCREEN[0]) * SCALE, f64::from(SCREEN[1]) * SCALE);
    let target = Target::new(&device, size, SCALE);
    let mut snow = Snow::new(SCREEN[0], SCREEN[1], DENSITIES[1].1, 30.0);
    snow.set_power_scale(0.0);
    snow.set_window_corner_radius(16.0);
    snow.set_panels(panels);
    snow.adopt(WINDOW.id);
    let back = Window {
        frame: BACK,
        ..WINDOW
    };
    let mut p = *snow.step(&[front, &[back]].concat(), &[]);
    let slot = snow.adopted()[0].1;
    p.hold_mask |= 1 << slot;
    let heights: [u32; COLS] = std::array::from_fn(|c| {
        let x = c as f64 * 0.045;
        ((9.5 + 1.6 * x.sin() + 0.9 * (2.7 * x).sin()) * 256.0) as u32
    });
    // Metal copies one slot of fixed-point heights before returning.
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(&heights).cast(),
            size_of_val(&heights),
            MTLResourceOptions::StorageModeShared,
        )
    }
    .expect("pile buffer");
    let scene = Scene::new(&device);
    assert!(target.present(|texture| scene.render(&queue, texture, &p, &[(pile, 0, slot)])));
    let done = queue.commandBuffer().unwrap();
    done.commit();
    done.waitUntilCompleted();
    let (width, bgra) = target.front_pixels();
    Image { width, bgra }
}

/// Saved over the window and the bar, as the desktop shows them under the overlay.
fn save(image: &Image, name: &str) {
    image.save_over(name, |x, y| {
        let at = [x, y];
        let line = |y0: f64, height: f64, from: f64, to: f64| {
            Rect::new(BAR.x + from, BAR.y + y0, to - from, height).contains(at)
        };
        if line(12.0, 3.0, 20.0, 240.0) {
            if line(12.0, 3.0, 20.0, 110.0) {
                235.0
            } else {
                90.0
            }
        } else if [100.0, 124.0, 148.0]
            .iter()
            .any(|&x| line(26.0, 12.0, x, x + 12.0))
        {
            220.0
        } else if BAR.contains(at) {
            28.0
        } else if BACK.contains(at) {
            if y < BACK.y + 28.0 { 205.0 } else { 240.0 }
        } else {
            110.0
        }
    });
}

#[test]
fn a_bar_across_a_pile_hides_it_there_and_nowhere_else() {
    let bare = pile_behind(&[], &[]);
    save(&bare, "panel_unknown");
    let bar = Window {
        id: 8,
        frame: BAR,
        ..WINDOW
    };
    let crossing = Rect::new(BAR.x, BACK.y - 14.0, BAR.width, 14.0);
    let pile = bare.covered(crossing, 200);
    assert!(pile > 6000, "the pile runs under the bar: {pile} pixels");
    // Whether it floats over the windows or is one of them.
    for panels in [&[8][..], &[]] {
        let image = pile_behind(&[bar], panels);
        save(&image, "panel_over_pile");
        assert_eq!(image.covered(BAR, 1), 0, "snow inside the bar");
        for (i, (now, before)) in image
            .bgra
            .chunks_exact(4)
            .zip(bare.bgra.chunks_exact(4))
            .enumerate()
        {
            let at = [i % image.width, i / image.width].map(|v| (v as f64 + 0.5) / SCALE);
            assert!(BAR.contains(at) || now == before, "changed at {at:?}");
        }
    }
}
