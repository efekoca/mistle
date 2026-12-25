use super::*;
use crate::snow::Buffer;
use effects_render::COLS;
use objc2::runtime::ProtocolObject;
use objc2_metal::MTLResourceOptions;

/// A pile on `slot` that is `depth` points deep all along.
fn even(device: &ProtocolObject<dyn MTLDevice>, depth: u32, slot: usize) -> (Buffer, usize, usize) {
    let heights = [depth * 256; COLS];
    // Metal copies the full slot of fixed-point heights before returning.
    let pile = unsafe {
        device.newBufferWithBytes_length_options(
            std::ptr::NonNull::from(&heights).cast(),
            size_of_val(&heights),
            MTLResourceOptions::StorageModeShared,
        )
    };
    (pile.unwrap(), 0, slot)
}

fn draw(
    scene: &Scene,
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    target: &Target,
    params: &Params,
    pile: &(Buffer, usize, usize),
) {
    let piles = std::slice::from_ref(pile);
    assert!(target.present(|texture| scene.render(queue, texture, params, piles)));
    let done = queue.commandBuffer().unwrap();
    done.commit();
    done.waitUntilCompleted();
}

fn check_glass(target: &Target, params: &Params, dock: Rect, depth: f64, scale: f64) {
    let [left, right, _, radius] = params.dock_glass.map(f64::from);
    let case = format!("{scale}x, {depth} pt on {dock:?}");
    let (width, bgra) = target.front_pixels();
    for i in 0..width {
        let x = (i as f64 + 0.5) / scale;
        let inset = (x - dock.x - left).min(dock.x + dock.width - right - x);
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

const BOTTOM: Rect = Rect::new(51.0, 73.0, 154.0, 85.0);
const LEFT: Rect = Rect::new(0.0, 40.0, 85.0, 100.0);
const RIGHT: Rect = Rect::new(171.0, 40.0, 85.0, 100.0);

#[test]
fn snow_follows_both_corners_of_the_dock() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().unwrap();
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256.0, 158.0, DENSITIES[1].1, 30.0);
    snow.set_power_scale(0.0);
    for depth in [2u32, 10] {
        let pile = even(&device, depth, DOCK);
        for scale in [1.0, 2.0, 3.0] {
            let size = CGSize::new(256.0 * scale, 158.0 * scale);
            let target = Target::new(&device, size, scale);
            for dock in [
                BOTTOM,
                Rect::new(19.375, 73.375, 217.25, 84.625),
                Rect::new(51.0, 123.0, 154.0, 35.0),
                LEFT,
                RIGHT,
            ] {
                crate::dock::set_snow_dock(&mut snow, Some(dock));
                let mut params = *snow.step(&[], &[]);
                // Keep the seeded pile intact when the Dock changes width.
                params.hold_mask |= 1 << DOCK;
                params.debris = 0;
                draw(&scene, &queue, &target, &params, &pile);
                check_glass(&target, &params, dock, f64::from(depth), scale);
            }
        }
    }
}

#[test]
fn the_floor_snow_ends_round_beside_the_bottom_dock() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().unwrap();
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256.0, 158.0, DENSITIES[1].1, 30.0);
    snow.set_power_scale(0.0);
    for depth in [2u32, 10, 22] {
        let pile = even(&device, depth, 0);
        for (scale, (dock, round)) in [1.0, 2.0, 3.0].into_iter().flat_map(|scale| {
            [
                (BOTTOM, 1.0),
                (Rect::new(75.375, 73.375, 117.25, 84.625), 1.0),
                // On its way out, and on the side, where it stops short of the floor.
                (Rect::new(75.375, 143.0, 117.25, 85.0), 0.5),
                (Rect::new(0.0, 20.0, 60.0, 100.0), 0.0),
            ]
            .map(|case| (scale, case))
        }) {
            let size = CGSize::new(256.0 * scale, 158.0 * scale);
            let target = Target::new(&device, size, scale);
            crate::dock::set_snow_dock(&mut snow, Some(dock));
            let params = *snow.step(&[], &[]);
            draw(&scene, &queue, &target, &params, &pile);
            let (width, bgra) = target.front_pixels();
            for i in 0..width {
                let x = (i as f64 + 0.5) / scale;
                let case = format!("{scale}x, {depth} pt beside {dock:?}, x={x}");
                let rows = || {
                    let rows = bgra.chunks_exact(width * 4).enumerate();
                    rows.filter(|(_, row)| row[i * 4 + 3] >= 128)
                };
                let beside = (dock.x - x).max(x - dock.x - dock.width);
                if round > 0.0 && beside < 0.0 {
                    // Some shows past the corners of one on its way out.
                    let hidden = |y: usize| {
                        let at = [x, (y as f64 + 0.5) / scale];
                        round == 1.0 || off_glass(&params, at) * scale <= -0.5
                    };
                    let under = rows().filter(|&(y, _)| hidden(y)).count();
                    assert_eq!(under, 0, "{case}: snow under the Dock");
                    continue;
                }
                let covered = rows().count() as f64 / scale;
                let rest = 1.0 - (beside / 30.0).clamp(0.0, 1.0);
                let share = 1.0 - round * (1.0 - (1.0 - rest * rest).sqrt());
                let expected = f64::from(depth) * share;
                // It is steep where it meets the floor, and its last half point fades out.
                let end = beside < 1.0 || expected < 0.75;
                let slack = 1.0 / scale + if end { 0.5 } else { 0.0 };
                assert!(
                    (covered - expected).abs() <= slack,
                    "{case}: {covered} {expected}"
                );
            }
        }
    }
}

#[test]
fn what_is_behind_the_dock_shows_up_to_its_glass() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().unwrap();
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256.0, 158.0, DENSITIES[0].1, 30.0);
    let pile = even(&device, 0, DOCK);
    for scale in [1.0, 2.0, 3.0] {
        let size = CGSize::new(256.0 * scale, 158.0 * scale);
        let target = Target::new(&device, size, scale);
        for (dock, foreground) in [BOTTOM, LEFT, RIGHT]
            .into_iter()
            .flat_map(|dock| [(dock, 0), (dock, 1)])
        {
            crate::dock::set_snow_dock(&mut snow, Some(dock));
            let mut params = *snow.step(&[], &[]);
            (params.count, params.debris) = (0, 0);
            // A ball that fills the screen.
            params.ball_count = 1;
            params.balls[0] = [128.0, 79.0, 400.0, 0.0];
            params.foreground_balls = foreground;
            let pixels = |params: &Params| {
                draw(&scene, &queue, &target, params, &pile);
                target.front_pixels()
            };
            let (width, shown) = pixels(&params);
            let mut clear = params;
            clear.rects = 0;
            clear.surface[DOCK].width = 0.0;
            let (_, bare) = pixels(&clear);
            let (mut corners, mut below) = (0, 0);
            for (i, (a, b)) in bare.chunks_exact(4).zip(shown.chunks_exact(4)).enumerate() {
                let at = [i % width, i / width].map(|n| (n as f64 + 0.5) / scale);
                let off = off_glass(&params, at) * scale;
                let share = if dock.contains(at) {
                    (0.5 + off).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                assert_eq!(a[3], 255);
                for (a, b) in a.iter().zip(b) {
                    let expected = f64::from(*a) * share;
                    assert!(
                        (expected - f64::from(*b)).abs() <= 2.0,
                        "{scale}x, {dock:?}, {at:?}: {b} instead of {expected}"
                    );
                }
                if dock.contains(at) && off >= 0.5 {
                    corners += usize::from(at[1] < dock.y + 10.0);
                    below += usize::from(at[1] > dock.y + dock.height - 4.0);
                }
            }
            assert!(corners > 20 && below > 20, "{corners} {below}");
        }
    }
}

#[test]
fn the_pointer_only_touches_the_snow_that_shows_beside_the_dock() {
    let dock = dock_at(450.0, 200.0);
    let floor = f64::from(HEIGHT);
    let start = SECONDS * 30;
    let run = |path: &[[f64; 2]]| {
        render_with(
            WIDTH,
            HEIGHT,
            start + 45,
            |f, snow| {
                snow.set_dock(Some(dock));
                if let Some(&at) = f.checked_sub(start).and_then(|i| path.get(i)) {
                    snow.set_pointer(f as f64 / 30.0, at);
                }
            },
            |_| Vec::new(),
            |_| Vec::new(),
            |f, params| {
                params.deposit *= 2.5;
                if f == start + 44 {
                    (params.count, params.debris) = (0, 0);
                }
            },
        )
    };
    let crest = |image: &Image, x: f64| image.opaque_from(x, floor - 24.0, floor).unwrap_or(floor);
    let still = run(&[]);
    // It reaches 4 pt around its path. The pile beside the Dock is deeper than it looks there.
    let over: Vec<_> = (0..12)
        .map(|i| 445.0 - f64::from(i))
        .map(|x| [x, crest(&still, x - 5.0) - 5.0])
        .collect();
    let through: Vec<_> = over.iter().map(|&[x, _]| [x, floor - 1.0]).collect();
    let height = |image: &Image| mean((432..446).map(|x| floor - crest(image, x.into())));
    let (untouched, passed, swept) = (height(&still), height(&run(&over)), height(&run(&through)));
    println!("{untouched:.2} pt beside the Dock, {passed:.2} passed over, {swept:.2} swept");
    assert!(untouched > 4.0 && (passed - untouched).abs() < 0.3);
    assert!(swept < 0.7 * untouched);
}

#[test]
fn flakes_fall_all_the_way_down_to_the_round_end() {
    let device = MTLCreateSystemDefaultDevice().expect("Metal device");
    let queue = device.newCommandQueue().unwrap();
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256.0, 158.0, DENSITIES[4].1, 30.0);
    let dock = Rect::new(51.0, 73.0, 154.0, 85.0);
    snow.set_dock(Some(dock));
    let pile = even(&device, 22, 0);
    let target = Target::new(&device, CGSize::new(256.0 * SCALE, 158.0 * SCALE), SCALE);
    // Below the pile's full depth but clear of what shows of it, and as large an area above both.
    let (mut below, mut above) = (0, 0);
    for _ in 0..400 {
        let params = *snow.step(&[], &[]);
        draw(&scene, &queue, &target, &params, &pile);
        let (width, bgra) = target.front_pixels();
        let image = Image { width, bgra };
        for x in [dock.x - 5.0, dock.x + dock.width + 1.0] {
            below += image.covered(Rect::new(x, 158.0 - 21.0, 4.0, 6.0), 64);
            above += image.covered(Rect::new(x, 158.0 - 34.0, 4.0, 6.0), 64);
        }
    }
    println!("flakes cover {above} px above the pile, {below} px beside its end");
    assert!(above > 1000 && below as f64 > 0.8 * above as f64);
}
