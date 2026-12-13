//! The rear axle alone, without a blade, vehicle sprite or falling flakes.
use super::*;
use effects_core::Window;
use effects_render::{COLS, DOCK};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::ptr::NonNull;

const WIDTH: usize = 384;
const HEIGHT: usize = 160;
const SHELF: Rect = Rect::new(64.0, 96.0, 256.0, 44.0);
const START: usize = 112;
const END: usize = 272;

fn check_tread(plain: &[u8], marked: &[u8], scale: usize, base: usize) {
    let width = WIDTH * scale;
    let top = (base - 4) * scale;
    let mut contour = vec![0u8; width];
    let mut shadow = 0;
    for (i, (a, b)) in plain
        .chunks_exact(4)
        .zip(marked.chunks_exact(4))
        .enumerate()
    {
        if a == b {
            continue;
        }
        let (x, y) = (i % width, i / width);
        assert!(
            (START * scale..END * scale).contains(&x)
                && (top - 2 * scale..base * scale).contains(&y),
            "tire changed pixel ({x}, {y}) outside its path at {scale}x, base {base}"
        );
        if y < top {
            // A shallow indentation pulls the snow shader's 1.25 pt, 22% rim down.
            // It may only shrink the pre-existing rim, never add pixels above the snow.
            assert!(a[3] <= 57 && b[3] <= a[3]);
        } else if y == top {
            assert!(b[3] > 100 && b[3] <= a[3], "cut through the crest at {x}");
            contour[x] = a[3] - b[3];
        } else {
            // Below the silhouette opacity is unchanged. In BGRA the red
            // channel shows the largest drop as the snow takes on sky light.
            assert_eq!(a[3], b[3], "tire cut below the surface at ({x}, {y})");
            shadow = shadow.max(a[2].saturating_sub(b[2]));
            if y >= (base - 1) * scale {
                assert!(a[2].abs_diff(b[2]) <= 5, "stripe through the base at {x}");
            }
        }
    }
    assert!((25..=54).contains(&shadow), "unexpected shadow {shadow}");

    let middle = &contour[(START + 8) * scale..(END - 8) * scale];
    assert!(
        middle.windows(4 * scale).any(|w| w.iter().all(|&v| v > 20))
            && middle.windows(4 * scale).any(|w| w.iter().all(|&v| v < 5)),
        "expected both compressed and faint stretches at {scale}x, base {base}"
    );

    // Neighbours should be much more alike than any two stretches a
    // possible tread pitch apart. Repeated lugs and isolated dots fail this.
    let change = |gap: usize| {
        middle
            .iter()
            .zip(&middle[gap..])
            .map(|(&a, &b)| usize::from(a.abs_diff(b)))
            .sum::<usize>()
    };
    let nearby = change(scale);
    for gap in 5 * scale..=24 * scale {
        assert!(
            change(gap) > 2 * nearby,
            "rough or repeating contour at {gap} px, {scale}x, base {base}"
        );
    }
}

fn pass(slot: usize, scale: usize) {
    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let size = CGSize::new((WIDTH * scale) as f64, (HEIGHT * scale) as f64);
    let target = Target::new(&device, size, scale as f64);
    let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 15.0);
    snow.set_power_scale(0.0);
    snow.set_dock(Some(SHELF));
    let window = Window {
        id: 7,
        frame: Rect::new(SHELF.x, 16.0, SHELF.width, 60.0),
        seen: 0.0,
    };
    let scene = Scene::new(&device, &queue, snow.params());
    let mut frame = |path, copies: &[(Buffer, usize, usize)]| {
        snow.set_tire(path, slot == DOCK);
        let params = snow.step(&[window], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, params, copies)));
        let done = queue.commandBuffer().unwrap();
        done.commit();
        done.waitUntilCompleted();
        assert_eq!(scene.scooped(), 0, "tire credited a snowball");
    };
    let pile = |surface: usize, depth: u32| {
        let mut columns = [0u32; COLS];
        let n = if surface == 0 {
            WIDTH
        } else {
            SHELF.width as usize
        } / 2;
        // Taper only the ends so relaxation leaves all three piles still.
        for (i, h) in columns[..n].iter_mut().enumerate() {
            *h = (depth * 256).min((i + 1).min(n - i) as u32 * 128);
        }
        let seed = unsafe {
            device.newBufferWithBytes_length_options(
                NonNull::from(&columns).cast(),
                size_of_val(&columns),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .unwrap();
        (seed, 0, surface)
    };
    let path = (START..END).step_by(8).map(|x| [x as f32, (x + 8) as f32]);
    frame(None, &[]); // Assign the window and Dock slots before seeding them.
    for step in path.clone() {
        frame(Some(step), &[]);
        assert!(
            target.front_pixels().1.iter().all(|&v| v == 0),
            "tread on bare surface"
        );
    }

    // Reference images share the same window and the same untouched second lane.
    let other = if slot == DOCK { 0 } else { DOCK };
    frame(None, &[pile(1, 4), pile(other, 4), pile(slot, 7)]);
    let fresh = target.front_pixels().1;
    frame(None, &[pile(slot, 4)]);
    let (width, plain) = target.front_pixels();
    assert!(plain != fresh);
    for base in [HEIGHT, SHELF.y as usize, window.frame.y as usize] {
        let at = ((base - 2) * scale * width + START * scale) * 4;
        assert!(plain[at + 3] > 0, "missing reference pile at {base}");
    }
    for step in path {
        frame(Some(step), &[]);
    }
    frame(None, &[]);
    let marked = target.front_pixels().1;
    let base = if slot == DOCK {
        SHELF.y as usize
    } else {
        HEIGHT
    };
    check_tread(&plain, &marked, scale, base);
    for _ in 0..30 {
        frame(None, &[]);
    }
    assert!(
        target.front_pixels().1 == marked,
        "tread changed without snowfall"
    );
    // A copy alone must not erase the tread. Only the increase in depth should.
    frame(None, &[pile(slot, 4)]);
    assert!(
        target.front_pixels().1 == marked,
        "unchanged depth erased the tread"
    );
    // The same area of snow should lose tread contrast gradually under partial cover.
    let difference = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(&x, &y)| u64::from(x.abs_diff(y)))
            .sum::<u64>()
    };
    frame(None, &[pile(slot, 5)]);
    let partly_covered = target.front_pixels().1;
    frame(None, &[pile(slot, 7)]);
    assert!(
        target.front_pixels().1 == fresh,
        "3 pt of fresh snow left a visible tread"
    );
    frame(None, &[pile(slot, 4)]);
    assert!(target.front_pixels().1 == plain, "buried tread reappeared");
    frame(None, &[]);
    assert!(
        target.front_pixels().1 == plain,
        "tread returned after the buffer swap"
    );
    frame(None, &[pile(slot, 5)]);
    let changed = difference(&target.front_pixels().1, &partly_covered);
    assert!(
        changed > 0 && changed < difference(&plain, &marked),
        "partial cover must soften the tread"
    );
}

#[test]
fn floor_tread_lasts_until_fresh_snow_covers_it() {
    for scale in [1, 2] {
        pass(0, scale);
    }
}

#[test]
fn dock_tread_lasts_until_fresh_snow_covers_it() {
    for scale in [1, 2] {
        pass(DOCK, scale);
    }
}
