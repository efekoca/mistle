mod cozy_box;

use super::*;
use crate::overlay::Target;
use crate::still::off_glass;
use effects_core::tree::{LightMode, TreeGift};
use effects_core::{DENSITIES, Rect, Window};
use effects_render::Snow;
use effects_render::lights::BULBS;
use objc2::AllocAnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::{CFData, CGSize};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceDisplayP3,
};
use objc2_foundation::NSDictionary;
use objc2_metal::MTLCreateSystemDefaultDevice;

const W: usize = 192;
const H: usize = 240;
const BASE: [f64; 2] = [96., 232.];
const FULL: Tree = Tree {
    enabled: true,
    snow: true,
    star: true,
    lights: Lights::Color,
    light_mode: LightMode::Twinkle,
    ornaments: [1, 7, 11, 2, 5, 6, 9, 4, 1, 8, 3, 12, 10],
    plain: false,
};
const UNLIT: Tree = Tree {
    lights: Lights::Off,
    ..FULL
};
const UNTRIMMED: Tree = Tree {
    snow: false,
    star: false,
    lights: Lights::Off,
    ornaments: [0; 13],
    ..FULL
};

const BARE: Tree = Tree {
    plain: true,
    ..UNTRIMMED
};
const PLAIN: Tree = Tree {
    plain: true,
    ..FULL
};

#[test]
fn only_occupied_slots_draw_their_foreground_branch_after_the_ornament() {
    let mut layout = Layout {
        tree: UNTRIMMED,
        origin: [31., 32.],
        scale: 1.,
        reduced: true,
    };
    assert_eq!(layout.build(TreeGifts::default()).count, 2);

    // Check both ends of each atlas row with all other slots empty.
    for (i, id, ornament_tile, tile) in [
        (0, 12, [369., 225.], [230., 204.]),
        (6, 1, [1., 204.], [326., 204.]),
        (7, 12, [369., 225.], [230., 214.]),
        (12, 1, [1., 204.], [310., 214.]),
    ] {
        layout.tree.ornaments[i] = id;
        let batch = layout.build(TreeGifts::default());
        assert_eq!(batch.count, 4);
        let [x, y] = SLOTS[i];
        let ornament = batch.sprites[2];
        let branch = batch.sprites[3];
        assert_eq!(ornament.origin, [31. + x - 7., 32. + y - 10.]);
        assert_eq!(ornament.tile, ornament_tile);
        assert_eq!(ornament.size, [14., 17.]);
        assert_eq!(branch.origin, ornament.origin);
        assert_eq!(branch.tile, tile);
        assert_eq!(branch.size, [14., 8.]);
        assert_eq!(branch.glow, 0.);
        layout.tree.ornaments[i] = 0;
    }

    layout.tree = FULL;
    let six = TreeGifts::new(true, &[TreeGift { style: 2, x: 5. }; MAX_GIFTS]);
    assert_eq!(layout.build(six).count, CAPACITY);
    assert_eq!(size_of::<Sprite>(), 32);
}

struct Canvas {
    scene: Scene,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    params: Params,
}

impl Canvas {
    fn new(scale: usize) -> Self {
        Self::sized(scale, W, H)
    }

    fn sized(scale: usize, width: usize, height: usize) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let size = CGSize::new((width * scale) as f64, (height * scale) as f64);
        let target = Target::new(&device, size, scale as f64);
        let mut snow = Snow::new(width as f32, height as f32, DENSITIES[0].1, 30.);
        let mut params = *snow.step(&[], &[]);
        params.count = 0;
        let scene = Scene::new(&device);
        Self {
            scene,
            queue,
            target,
            params,
        }
    }

    fn pixels(&self) -> Vec<u8> {
        assert!(self.target.present(|texture| {
            self.scene.render(&self.queue, texture, &self.params, &[]);
        }));
        let fence = self.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        self.target.front_pixels().1
    }

    fn draw(&self, tree: Tree, now: f64, reduced: bool) -> Vec<u8> {
        self.scene.set_tree(tree, Some(BASE), 1., now, reduced);
        self.pixels()
    }
}

fn save(name: &str, width: usize, height: usize, pixels: &[u8]) {
    assert_eq!(pixels.len(), width * height * 4);
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pixels))).unwrap();
    let format = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let image = unsafe {
        CGImage::new(
            width,
            height,
            8,
            32,
            width * 4,
            Some(&p3),
            CGBitmapInfo(format),
            Some(&data),
            std::ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
    .unwrap();
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
    let png = unsafe {
        rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .unwrap();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/stills");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(format!("{dir}/{name}.png"), png.to_vec()).unwrap();
}

#[test]
fn disabled_or_unplaced_trees_draw_nothing_and_do_not_load_the_atlas() {
    let canvas = Canvas::new(2);
    let blank = vec![0; W * H * 4 * 4];
    let check_blank = || {
        assert!(canvas.draw(Tree::default(), 0., false) == blank);
        canvas.scene.set_tree(FULL, None, 1., 0., false);
        assert!(canvas.pixels() == blank);
    };
    check_blank();
    assert!(canvas.scene.tree_gpu.get().is_none());
    assert!(canvas.draw(FULL, 0., false) != blank);
    assert!(canvas.scene.tree_gpu.get().is_some());
    check_blank();
}

#[test]
fn still_decorated_tree_keeps_its_point_geometry_and_premultiplied_edges() {
    for scale in [1, 2] {
        let canvas = Canvas::new(scale);
        let pixels = canvas.draw(FULL, 2., false);
        save(&format!("tree-{scale}x"), W * scale, H * scale, &pixels);
        let mut coverage = 0;
        let mut bounds = [W * scale, H * scale, 0, 0];
        for (i, pixel) in pixels.chunks_exact(4).enumerate() {
            assert!(pixel[..3].iter().all(|&c| c <= pixel[3]));
            if pixel[3] > 0 {
                let (x, y) = (i % (W * scale), i / (W * scale));
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x);
                bounds[3] = bounds[3].max(y);
                coverage += usize::from(pixel[3] >= 240);
            }
        }
        assert!(
            (9000..15000).contains(&(coverage / scale.pow(2))),
            "{coverage}"
        );
        assert!(
            bounds[0] >= 31 * scale && bounds[0] < 40 * scale,
            "{bounds:?}"
        );
        assert!(
            bounds[2] >= 153 * scale && bounds[2] < 161 * scale,
            "{bounds:?}"
        );
        assert_eq!(bounds[1], 13 * scale);
        assert_eq!(bounds[3], 232 * scale - 1);
    }
}

// The first Retina pixel at this point, a quarter point into the tile.
fn pixel(frame: &[u8], x: f32, y: f32) -> [u8; 4] {
    let i = ((2. * y) as usize * W * 2 + (2. * x) as usize) * 4;
    frame[i..i + 4].try_into().unwrap()
}

#[test]
fn plain_switch_hides_all_decorations_without_affecting_branch_snow() {
    let canvas = Canvas::new(2);
    let decorated = canvas.draw(FULL, 0., false);
    let unlit = canvas.draw(UNLIT, 0., false);
    for snow in [false, true] {
        let plain = canvas.draw(Tree { snow, ..PLAIN }, 0., false);
        assert!(plain == canvas.draw(Tree { snow, ..BARE }, 2., false));
        assert_eq!(pixel(&plain, 96., 24.), [0; 4]);
        for x in [40., 70., 144.] {
            assert_eq!(pixel(&plain, x, 220.), [0; 4]);
            assert_eq!(pixel(&decorated, x, 220.)[3], 255);
        }
        assert_eq!(pixel(&plain, 54., 182.) == pixel(&unlit, 54., 182.), snow);
    }
    assert!(decorated == canvas.draw(FULL, 0., false));
}

#[test]
fn still_gifts_and_plain_tree_follow_window_layers() {
    let mut canvas = Canvas::new(2);
    let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
    let window = Window {
        id: 1,
        frame: Rect::new(0., 110., 120., 130.),
        seen: 0.,
    };
    for (layer, foreground, offset) in [
        ("behind", false, 0.),
        ("moving", true, -12.),
        ("front", true, 0.),
    ] {
        snow.set_foreground(0, foreground);
        canvas.params = *snow.step(&[window], &[]);
        canvas.params.count = 0;
        for (name, tree) in [("gifts", FULL), ("plain", PLAIN)] {
            canvas
                .scene
                .set_tree(tree, Some([BASE[0] + offset, BASE[1]]), 1., 0., true);
            let pixels = canvas.pixels();
            save(&format!("tree-{name}-{layer}"), W * 2, H * 2, &pixels);
            let opaque = |x| pixel(&pixels, x + offset as f32, 220.)[3] == 255;
            assert_eq!(opaque(96.), foreground);
            assert_eq!(opaque(40.), foreground && !tree.plain);
            assert_eq!(opaque(70.), foreground && !tree.plain);
            assert_eq!(opaque(144.), !tree.plain);
        }
    }
}

#[test]
fn bare_tree_at_one_x_averages_the_source_without_wire_or_decorations() {
    let canvas = Canvas::new(1);
    let pixels = canvas.draw(BARE, 1., false);
    for y in 0..200 {
        for x in 0..130 {
            let dst = ((y + 32) * W + x + 31) * 4;
            let src = ((y + 1) * WIDTH + x + 1) * 3 * 4;
            for c in 0..4 {
                let mut sum = 0u16;
                for row in 0..3 {
                    for col in 0..3 {
                        sum += u16::from(PIXELS[src + (row * WIDTH + col) * 4 + c]);
                    }
                }
                let expected = ((sum + 4) / 9) as u8;
                assert!(pixels[dst + c].abs_diff(expected) <= 2, "at {x}, {y}");
            }
        }
    }
    assert!(pixels[..32 * W * 4].iter().all(|&v| v == 0));
}

// Exact coverage of the source texels in one screen pixel, including partial edges.
fn atlas_average(x: f64, y: f64, width: f64) -> [u8; 4] {
    let overlap = |start: f64, i: usize| (start + width).min(i as f64 + 1.) - start.max(i as f64);
    let mut sum = [0.; 4];
    for row in y.floor() as usize..(y + width).ceil() as usize {
        for col in x.floor() as usize..(x + width).ceil() as usize {
            let area = overlap(y, row) * overlap(x, col);
            let i = (row * WIDTH + col) * 4;
            for c in 0..4 {
                sum[c] += f64::from(PIXELS[i + c]) * area;
            }
        }
    }
    sum.map(|v| (v / width.powi(2)).round() as u8)
}

#[test]
fn scaled_tree_samples_the_source_at_fractional_positions() {
    const WIDTH_PT: usize = 224;
    let [x, y] = [112.375, 344.375];
    for density in [1, 2] {
        let canvas = Canvas::sized(density, WIDTH_PT, 360);
        let d = density as f64;
        for scale in [0.6, 0.8, 1.5] {
            canvas.scene.set_tree(BARE, Some([x, y]), scale, 0., true);
            let pixels = canvas.pixels();
            let left = (x - 65. * scale) * d;
            let top = (y - 200. * scale) * d;
            let width = 3. / (scale * d);
            for row in top.ceil() as usize..(y * d) as usize {
                for col in left.ceil() as usize..((x + 65. * scale) * d) as usize {
                    let u = 3. + (col as f64 - left) * width;
                    let v = 3. + (row as f64 - top) * width;
                    let expected = atlas_average(u, v, width);
                    let i = (row * WIDTH_PT * density + col) * 4;
                    let actual = &pixels[i..i + 4];
                    assert!(
                        actual
                            .iter()
                            .zip(expected)
                            .all(|(&a, b)| a.abs_diff(b) <= 2),
                        "{scale} at {density}× ({col}, {row}): {actual:?} vs {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn still_warm_trees_scale_about_their_base_with_every_decoration() {
    const WIDTH_PT: usize = 512;
    const HEIGHT_PT: usize = 360;
    let tree = Tree {
        lights: Lights::Warm,
        ..FULL
    };
    let mut strip = vec![0; WIDTH_PT * HEIGHT_PT * 2 * 2 * 4];
    for density in [1, 2] {
        let canvas = Canvas::sized(density, WIDTH_PT, HEIGHT_PT);
        let stride = WIDTH_PT * density;
        let d = density as f64;
        let y = 344.375;
        for (scale, x) in [(0.6, 66.375), (1., 197.375), (1.5, 387.375)] {
            let draw = |design| {
                canvas
                    .scene
                    .set_tree(design, Some([x, y]), scale, 2., false);
                canvas.pixels()
            };
            let full = draw(tree);
            let untrimmed = draw(Tree {
                ornaments: [0; 13],
                ..tree
            });
            let unlit = draw(Tree {
                lights: Lights::Off,
                ..tree
            });
            let at = |u: f32, v: f32| {
                let col = ((x + (f64::from(u) - 65.) * scale) * d) as usize;
                let row = ((y + (f64::from(v) - 200.) * scale) * d) as usize;
                let i = (row * stride + col) * 4;
                i..i + 4
            };
            for [u, v] in SLOTS {
                assert_ne!(full[at(u, v)], untrimmed[at(u, v)]);
            }
            for ([u, v], _) in BULBS {
                assert_ne!(full[at(u + 8., v + 9.)], unlit[at(u + 8., v + 9.)]);
            }
            assert_eq!(full[at(65., -8.)][3], 255);
            assert_eq!(full[at(65., 194.)][3], 255);
            for u in [9., 39., 113.] {
                assert_eq!(full[at(u, 188.)][3], 255);
            }
            let mut top = HEIGHT_PT * density;
            let mut bottom = 0;
            for (i, px) in full.chunks_exact(4).enumerate() {
                assert!(px[..3].iter().all(|&c| c <= px[3]));
                if px[3] == 0 {
                    continue;
                }
                top = top.min(i / stride);
                bottom = bottom.max(i / stride);
                if density == 2 {
                    // The three Metal frames have disjoint bounds. Copy without resampling.
                    assert_eq!(strip[4 * i + 3], 0);
                    strip[4 * i..4 * i + 4].copy_from_slice(px);
                }
            }
            assert!(top.abs_diff(((y - 219. * scale) * d).round() as usize) <= 1);
            assert_eq!(bottom + 1, (y * d).round() as usize);
        }
    }
    save("tree-scales-2x", WIDTH_PT * 2, HEIGHT_PT * 2, &strip);
}

#[test]
fn each_ornament_is_distinct_and_stays_on_its_branch() {
    let [x, y] = SLOTS[0];
    for scale in [1, 2] {
        let canvas = Canvas::new(scale);
        let bare = canvas.draw(UNTRIMMED, 0., true);
        let mut seen = std::collections::HashSet::new();
        // The 14 × 17 pt cell includes the hanger. Allow one pixel for filtering.
        let s = scale as f32;
        let left = (31. + x - 7.) * s;
        let top = (32. + y - 10.) * s;
        let cols = left - 1. ..left + 14. * s + 1.;
        let rows = top - 1. ..top + 17. * s + 1.;
        for id in 1..=12 {
            let mut tree = UNTRIMMED;
            tree.ornaments[0] = id;
            let frame = canvas.draw(tree, 0., true);
            let mut changes = Vec::new();
            let pixels = frame.as_chunks::<4>().0.iter().zip(bare.as_chunks::<4>().0);
            for (i, (&a, &b)) in pixels.enumerate() {
                if a == b {
                    continue;
                }
                let (px, py) = (i % (W * scale), i / (W * scale));
                assert!(
                    cols.contains(&(px as f32 + 0.5)) && rows.contains(&(py as f32 + 0.5)),
                    "ornament {id} at {scale}× changed pixel ({px}, {py}) outside its cell"
                );
                changes.push((i, a));
            }
            assert!(!changes.is_empty(), "invisible ornament {id} at {scale}×");
            assert!(seen.insert(changes), "duplicate ornament {id} at {scale}×");
        }
    }
}

#[test]
fn decorations_land_on_their_hooks_and_sockets_and_move_with_the_trunk() {
    let canvas = Canvas::new(2);
    let full = canvas.draw(FULL, 0., true);
    let untrimmed = canvas.draw(
        Tree {
            ornaments: [0; 13],
            ..FULL
        },
        0.,
        true,
    );
    let warm = canvas.draw(
        Tree {
            lights: Lights::Warm,
            ..FULL
        },
        0.,
        true,
    );
    let check_over = |px: [u8; 4], u: usize, v: usize, behind: [u8; 4]| {
        // A Retina pixel centre at +0.25 pt lies 0.75 texels into the 3× atlas.
        // Its linear sample is a quarter of the way between texel centres in both axes.
        let i = (v * WIDTH + u) * 3 * 4;
        let stride = WIDTH * 4;
        let source: [u8; 4] = std::array::from_fn(|c| {
            let sample = |offset: usize| u16::from(PIXELS[i + offset + c]);
            let sum = 9 * sample(0) + 3 * sample(4) + 3 * sample(stride) + sample(stride + 4);
            ((sum + 8) / 16) as u8
        });
        // The gap between the ends of a tied ribbon can reveal the branch.
        let expected: [u8; 4] = std::array::from_fn(|c| {
            let rest = u16::from(behind[c]) * u16::from(255 - source[3]);
            source[c].saturating_add(((rest + 127) / 255) as u8)
        });
        assert!(
            px.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 2),
            "tile sample at ({u}, {v}): {px:?} vs {expected:?}"
        );
    };
    let check = |px, u, v| check_over(px, u, v, [0; 4]);
    check(pixel(&full, 96., 24.), 211, 215);
    check(pixel(&full, 96., 226.), 66, 195);
    check(pixel(&canvas.draw(UNLIT, 0., true), 54., 182.), 156, 151);
    for (x, y) in [(9, 184), (39, 190), (113, 186)] {
        check(
            pixel(&full, 31. + x as f32, 32. + y as f32),
            265 + x,
            163 + y - 160,
        );
    }
    for (i, ([x, y], id)) in SLOTS.into_iter().zip(FULL.ornaments).enumerate() {
        let small = [0, 1, 4, 5, 7, 11].contains(&i);
        check_over(
            pixel(&full, 31. + x, 32. + y),
            (if small { 200 } else { 8 }) + 16 * usize::from(id - 1),
            if small { 235 } else { 214 },
            pixel(&untrimmed, 31. + x, 32. + y),
        );
    }
    for ([x, y], j) in BULBS {
        check(
            pixel(&full, 39. + x, 41. + y),
            109 + 18 * usize::from(j),
            234,
        );
        check(pixel(&warm, 39. + x, 41. + y), 109, 234);
    }
    canvas
        .scene
        .set_tree(FULL, Some([106.5, 228.]), 1., 0., true);
    let moved = canvas.pixels();
    for (x, y) in [
        (96., 24.),
        (84., 84.),
        (88., 61.),
        (96., 226.),
        (40., 216.),
        (70., 222.),
        (144., 218.),
    ] {
        assert_eq!(pixel(&moved, x + 10.5, y - 4.), pixel(&full, x, y));
    }
}

#[test]
fn windows_dock_and_balls_cover_the_tree_and_drags_fade_it() {
    let mut canvas = Canvas::new(2);
    let full = canvas.draw(FULL, 0., true);
    let window = Window {
        id: 1,
        frame: Rect::new(0., 50., 120., 68.),
        seen: 0.,
    };
    let dock = Rect::new(60., 190., 85., 50.);
    let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
    snow.set_dock(Some(dock));
    canvas.params = *snow.step(&[window], &[]);
    canvas.params.count = 0;
    let rects = canvas.params.rects;
    for scale in [0.6, 1., 1.5] {
        canvas
            .scene
            .set_tree(FULL, Some([96.375, 205.375]), scale, 0., true);
        canvas.params.rects = 0;
        let clear = canvas.pixels();
        canvas.params.rects = rects;
        let masked = canvas.pixels();
        for (i, (a, b)) in clear
            .chunks_exact(4)
            .zip(masked.chunks_exact(4))
            .enumerate()
        {
            let at = [i % (W * 2), i / (W * 2)].map(|n| (n as f64 + 0.5) / 2.);
            let off = 2. * off_glass(&canvas.params, at);
            if window.frame.contains(at) || off <= -0.5 {
                assert_eq!(b, [0; 4]);
            } else if off >= 0.5 {
                assert_eq!(b, a);
            }
        }
    }
    canvas.params.ball_count = 1;
    canvas.params.balls[0] = [96., 160., 16., 0.];
    let both = canvas.draw(FULL, 0., true);
    let ball = canvas.draw(Tree::default(), 0., true);
    assert_ne!(pixel(&full, 96., 160.), pixel(&ball, 96., 160.));
    assert_eq!(pixel(&both, 96., 160.), pixel(&ball, 96., 160.));

    canvas.params.ball_count = 0;
    canvas.params.rects = 0;
    canvas.params.fade = 1.;
    canvas.params.fade_rect = [0., 0., 96., 240.];
    let faded = canvas.draw(FULL, 0., true);
    assert_eq!(pixel(&faded, 84., 84.), [0; 4]);
    assert_eq!(pixel(&faded, 70., 220.), [0; 4]);
    assert_eq!(pixel(&faded, 144., 220.), pixel(&full, 144., 220.));
    // The trunk, where no light adds to it.
    assert!((130..=137).contains(&pixel(&faded, 104., 226.)[3]));
    assert_eq!(pixel(&faded, 118., 111.), pixel(&full, 118., 111.));
}

#[test]
fn only_the_lights_change_and_reduced_motion_keeps_them_steady() {
    let canvas = Canvas::new(2);
    let now = 8_000_000.;
    for lights in [Lights::Warm, Lights::Color] {
        let draw = |light_mode, now, reduced| {
            let tree = Tree {
                lights,
                light_mode,
                ..FULL
            };
            canvas.draw(tree, now, reduced)
        };
        let steady = draw(LightMode::Steady, now, false);
        assert!(steady == draw(LightMode::Steady, now + 2., false));
        for mode in [
            LightMode::Twinkle,
            LightMode::Fade,
            LightMode::Chase,
            LightMode::Mix,
        ] {
            assert!(steady == draw(mode, now, true));
            assert!(steady == draw(mode, now + 2., true));
            let (first, later) = (draw(mode, now, false), draw(mode, now + 2., false));
            let (mut brighter, mut dimmer) = (0, 0);
            for (i, (a, b)) in first.chunks_exact(4).zip(later.chunks_exact(4)).enumerate() {
                if a == b {
                    continue;
                }
                let x = (i % (W * 2)) as f32 / 2. - 31.;
                let y = (i / (W * 2)) as f32 / 2. - 32.;
                assert!(lights::sprites(lights, 133.).any(|([u, v], [.., w, h])| {
                    (u..u + w).contains(&x) && (v..v + h).contains(&y)
                }));
                brighter += usize::from(b[2] > a[2].saturating_add(3));
                dimmer += usize::from(a[2] > b[2].saturating_add(3));
            }
            assert!(
                brighter > 100 && dimmer > 100,
                "{mode:?}: {brighter}, {dimmer}"
            );
        }
    }
}

#[test]
fn lit_bulbs_throw_their_own_colour_on_the_branches() {
    let canvas = Canvas::new(2);
    let [dark, lit] = [Lights::Off, Lights::Color].map(|lights| {
        let tree = Tree {
            lights,
            ..UNTRIMMED
        };
        canvas.draw(tree, 0., true)
    });
    // Ruby, sapphire and mint, with their strongest channel in BGRA.
    for (i, strongest) in [(1, 2), (6, 0), (2, 1)] {
        let [x, y] = BULBS[i].0;
        let beside = |frame: &[u8]| pixel(frame, 39. + x + 9., 40.5 + y);
        let gained = [0, 1, 2].map(|c| i16::from(beside(&lit)[c]) - i16::from(beside(&dark)[c]));
        assert!(gained[strongest] > 20, "{i}: {gained:?}");
        assert_eq!(gained.iter().max(), Some(&gained[strongest]), "{i}");
    }
}

#[test]
fn light_thrown_past_the_branches_stays_premultiplied() {
    for density in [1, 2] {
        let canvas = Canvas::sized(density, 224, 360);
        for (scale, lights, tree) in [0.6, 0.8, 1., 1.25, 1.5]
            .into_iter()
            .flat_map(|scale| [Lights::Warm, Lights::Color].map(|lights| (scale, lights)))
            .flat_map(|(scale, lights)| [FULL, UNTRIMMED].map(|tree| (scale, lights, tree)))
        {
            let tree = Tree { lights, ..tree };
            // Reduce Motion lights every bulb at once.
            canvas
                .scene
                .set_tree(tree, Some([112.375, 344.375]), scale, 0., true);
            let (translucent, over) = effects_render::premultiplied_check(&canvas.pixels());
            assert!(translucent > 0);
            assert_eq!(over, 0, "{lights:?}, scale {scale} at {density}×");
        }
    }
}

#[test]
fn default_gifts_match_the_original_metal_frame() {
    for density in [1, 2, 3] {
        let base = Some([112., 344.]);
        let original = Canvas::sized(density, 224, 360);
        let current = Canvas::sized(density, 224, 360);
        let library = &original.scene.library;
        let gpu = original.scene.tree_gpu.get_or_init(|| Resources {
            pipeline: render_pipeline(library, "tree_vs", "tree_fs"),
            cache: RefCell::new(Cache {
                atlas: atlas_texture(library, WIDTH, HEIGHT, ATLAS),
                batch: None,
            }),
        });
        for scale in [0.6, 1., 1.5] {
            // Recreate the original base and fixed gift sprite independently of the new layout.
            original.scene.set_tree(UNTRIMMED, base, scale, 0., true);
            let layout = original.scene.tree.get().unwrap().layout;
            let mut batch = layout.build(TreeGifts::new(false, &[]));
            batch.sprites[1] = Sprite {
                origin: [layout.origin[0], layout.origin[1] + 160. * layout.scale],
                size: [130., 40.],
                tile: [265., 163.],
                scale: layout.scale,
                glow: 0.,
            };
            batch.count = 2;
            gpu.cache.borrow_mut().batch = Some(batch);
            let before = original.pixels();
            current.scene.set_tree(UNTRIMMED, base, scale, 0., true);
            let after = current.pixels();
            let mut changes = 0;
            let mut max_delta = 0;
            let mut bounds = [usize::MAX, usize::MAX, 0, 0];
            for (i, (a, b)) in before
                .chunks_exact(4)
                .zip(after.chunks_exact(4))
                .enumerate()
            {
                if a != b {
                    changes += 1;
                    let x = i % (224 * density);
                    let y = i / (224 * density);
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x),
                        bounds[3].max(y),
                    ];
                    for (&lhs, &rhs) in a.iter().zip(b) {
                        max_delta = max_delta.max(lhs.abs_diff(rhs));
                    }
                }
            }
            assert_eq!(
                changes, 0,
                "{density}x, scale {scale}, {bounds:?}, max delta {max_delta}"
            );
        }
    }
}

#[test]
fn still_tree_gifts_follow_edits_without_changing_the_plain_tree() {
    let canvas = Canvas::new(2);
    let render = |gifts| {
        canvas.scene.set_tree_gifts(gifts);
        canvas.draw(FULL, 0., true)
    };
    let classic = TreeGifts::default();
    let six = TreeGifts::new(
        true,
        &[
            TreeGift { style: 1, x: -12. },
            TreeGift { style: 2, x: 21.5 },
            TreeGift { style: 1, x: 48. },
            TreeGift { style: 3, x: 79. },
            TreeGift { style: 2, x: 113. },
            TreeGift { style: 1, x: 142. },
        ],
    );
    let plain = canvas.draw(PLAIN, 0., true);
    let empty = render(TreeGifts::new(true, &[]));
    assert!(empty == render(TreeGifts::new(false, six.items())));
    let defaults = render(classic);
    let full = render(six);
    assert!(plain == canvas.draw(PLAIN, 0., true));
    assert!(defaults == render(classic));
    for gift in six.items() {
        let x = 31. + gift.x;
        assert_eq!(pixel(&full, x, 222.)[3], 255);
        assert_ne!(pixel(&full, x, 222.), pixel(&empty, x, 222.));
    }
    for (count, pixels) in [(0, empty), (3, defaults), (6, full)] {
        save(&format!("tree-gifts-{count}"), W * 2, H * 2, &pixels);
    }
}
