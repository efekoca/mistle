use super::*;
use crate::overlay::Target;
use effects_core::{DENSITIES, Rect, Window, plow::Plow, tree::Tree};
use effects_render::Snow;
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
const H: usize = 112;
const REST: Pose = Pose {
    anchor: [76., 100.],
    clip: [0., W as f32],
    wheel: 0.,
    lift: 0.,
    bob: 0.,
    beacon: 1.,
    opacity: 1.,
    reduced: false,
};

#[test]
fn matches_the_approved_rig_in_paint_order() {
    let rig: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../assets/art/parts.json")).unwrap();
    let order = rig["paintOrder"].as_array().unwrap();
    let parts = sprites(Pose {
        anchor: [0.; 2],
        ..REST
    });
    assert_eq!(size_of::<Sprite>(), 48);
    assert_eq!(parts.len(), order.len());
    for (name, sprite) in order.iter().zip(parts) {
        let part = &rig["parts"][name.as_str().unwrap()];
        let pair =
            |field: &str, i: usize| [i, i + 1].map(|j| part[field][j].as_f64().unwrap() as f32);
        assert_eq!(sprite.origin, pair("offset", 0), "{name}");
        assert_eq!(sprite.pivot, pair("pivot", 0), "{name}");
        assert_eq!(sprite.size, pair("viewBox", 2), "{name}");
    }
}

struct Canvas {
    scene: Scene,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    params: Params,
    copies: Vec<(Buffer, usize, usize)>,
}

impl Canvas {
    fn new(scale: usize) -> Self {
        Self::with_width(scale, W)
    }

    fn with_width(scale: usize, width: usize) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let size = CGSize::new((width * scale) as f64, (H * scale) as f64);
        let target = Target::new(&device, size, scale as f64);
        let mut snow = Snow::new(width as f32, H as f32, DENSITIES[0].1, 30.);
        let mut params = *snow.step(&[], &[]);
        params.count = 0;
        let scene = Scene::new(&device);
        Self {
            scene,
            queue,
            target,
            params,
            copies: Vec::new(),
        }
    }

    fn draw(&self, pose: Option<Pose>) -> Vec<u8> {
        self.scene.set_plow(pose);
        assert!(self.target.present(|texture| {
            self.scene
                .render(&self.queue, texture, &self.params, &self.copies);
        }));
        let fence = self.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        self.target.front_pixels().1
    }
}

fn pixel(frame: &[u8], s: usize, x: usize, y: usize) -> [u8; 4] {
    let i = ((y * s) * W * s + x * s) * 4;
    frame[i..i + 4].try_into().unwrap()
}

fn save(pixels: &[u8]) {
    let p3 = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })).unwrap();
    let data = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(pixels))).unwrap();
    let format = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    let image = unsafe {
        CGImage::new(
            W * 2,
            H * 2,
            8,
            32,
            W * 2 * 4,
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
    std::fs::write(format!("{dir}/plow-2x.png"), png.to_vec()).unwrap();
}

#[test]
fn still_plow_is_lazy_premultiplied_and_fades_as_one_object() {
    for s in [1, 2] {
        let canvas = Canvas::new(s);
        let blank = canvas.draw(None);
        assert!(blank.iter().all(|&v| v == 0));
        assert!(
            canvas.draw(Some(Pose {
                opacity: 0.,
                ..REST
            })) == blank
        );
        assert!(
            canvas.draw(Some(Pose {
                clip: [180., 192.],
                ..REST
            })) == blank
        );
        assert!(canvas.scene.plow_gpu.get().is_none());
        let full = canvas.draw(Some(REST));
        assert!(canvas.scene.plow_gpu.get().is_some());
        if s == 2 {
            save(&full);
        }
        let half = canvas.draw(Some(Pose {
            opacity: 0.5,
            ..REST
        }));
        for (i, p) in full.chunks_exact(4).enumerate() {
            assert!(p[..3].iter().all(|&v| v <= p[3]));
            if p[3] != 0 {
                assert!((16 * s..176 * s).contains(&(i % (W * s))));
                assert!((12 * s..100 * s).contains(&(i / (W * s))));
            }
            for c in 0..4 {
                assert!(half[4 * i + c].abs_diff(p[c] / 2) <= 2, "{i} at {s}×");
            }
        }
        for x in [43, 109, 172] {
            assert!(pixel(&full, s, x, 99)[3] > 230);
        }
        assert!(canvas.draw(None) == blank);
    }
}

#[test]
fn dock_pass_fades_the_whole_plow_at_both_ends() {
    let width = 352;
    let size = [width as f64, H as f64];
    let dock = Some(Rect::new(16., 100., 320., 12.));
    let mut plow = Plow::default();
    plow.start(size, dock);
    let poses: Vec<_> = std::iter::from_fn(|| plow.step(1. / 60., size, dock, false, false))
        .map(|frame| {
            assert!(frame.on_dock);
            frame.pose
        })
        .collect();
    let middle = poses.len() / 2;
    let centre = poses[middle];
    assert!(poses[0].opacity < 0.01 && poses.last().unwrap().opacity < 0.01);
    assert_eq!(centre.opacity, 1.);
    for (i, pair) in poses.windows(2).enumerate() {
        let delta = pair[1].opacity - pair[0].opacity;
        let gain = if i < middle { delta } else { -delta };
        assert!((0.0..=0.06).contains(&gain), "opacity jump at {i}: {delta}");
    }
    let edges = [0..middle, middle..poses.len()].map(|range| {
        let error = |i: &usize| (poses[*i].opacity - 0.5).abs();
        poses[range.min_by(|a, b| error(a).total_cmp(&error(b))).unwrap()]
    });
    let mut snow = Snow::new(width as f32, H as f32, DENSITIES[0].1, 60.);
    snow.set_dock(dock);
    snow.set_plow(None, true);
    snow.set_power_scale(0.);
    let params = *snow.step(&[], &[]);
    for s in [1, 2] {
        let mut canvas = Canvas::with_width(s, width);
        let plain = canvas.draw(Some(centre));
        assert!(plain.contains(&255));
        canvas.params = params;
        assert!(canvas.draw(Some(centre)) == plain);
        for pose in edges {
            assert_eq!(pose.clip, [16., 336.]);
            assert!((pose.opacity - 0.5).abs() < 0.05);
            let actual = canvas.draw(Some(pose));
            let full = canvas.draw(Some(Pose {
                opacity: 1.,
                ..pose
            }));
            let [left, right] = pose.clip.map(|x| x as usize * s);
            let entering = pose.anchor[0] < centre.anchor[0];
            let [rim, near, inner] = [0, 4 * s, 8 * s].map(|d| {
                let x = if entering { left + d } else { right - 1 - d };
                *full[4 * x + 3..]
                    .iter()
                    .step_by(4 * width * s)
                    .max()
                    .unwrap()
            });
            assert!(
                rim <= 4 && rim < near && near < inner,
                "{rim}, {near}, {inner}"
            );
            for (i, (&a, b)) in actual.iter().zip(full).enumerate() {
                let expected = (f32::from(b) * pose.opacity).round() as u8;
                assert!(a.abs_diff(expected) <= 2, "{pose:?}, byte {i} at {s}×");
            }
        }
    }
}

// A whole point at 1× averages nine texels. At 2× each axis is a quarter or
// three quarters of the way between two texel centres.
fn sample(x: usize, y: usize, s: usize) -> [u8; 4] {
    let weights = |i| match (s, i % 2) {
        (1, _) => [1u32; 3],
        (_, 0) => [3, 1, 0],
        _ => [0, 1, 3],
    };
    let mut sum = [0u32; 4];
    for (row, wy) in weights(y).into_iter().enumerate() {
        for (col, wx) in weights(x).into_iter().enumerate() {
            let i = ((3 * (y / s) + row) * WIDTH + 3 * (x / s) + col) * 4;
            for c in 0..4 {
                sum[c] += wx * wy * u32::from(PIXELS[i + c]);
            }
        }
    }
    let n = if s == 1 { 9 } else { 16 };
    sum.map(|v| ((v + n / 2) / n) as u8)
}

#[test]
fn both_rotors_turn_clockwise_under_stationary_shading() {
    for s in [1, 2] {
        let canvas = Canvas::new(s);
        let turned = canvas.draw(Some(Pose {
            wheel: std::f32::consts::FRAC_PI_2,
            ..REST
        }));
        for y in 0..34 * s {
            for x in 0..34 * s {
                let tire = sample(149 * s + y, 62 * s + 34 * s - 1 - x, s);
                if tire[3] < 255 {
                    continue;
                }
                let over = |top: [u8; 4], bottom: [u8; 4]| -> [u8; 4] {
                    std::array::from_fn(|c| {
                        let under = u16::from(bottom[c]) * u16::from(255 - top[3]);
                        top[c].saturating_add(((under + 127) / 255) as u8)
                    })
                };
                let wheel = over(sample(185 * s + x, 62 * s + y, s), tire);
                for left in [26, 92] {
                    let i = ((66 * s + y) * W * s + left * s + x) * 4;
                    // The headlight glow reaches the top of the front tyre.
                    let expected = if left == 92 && x >= 25 * s && y < 13 * s {
                        over(sample(128 * s + x, 44 * s + y, s), wheel)
                    } else {
                        wheel
                    };
                    let actual = &turned[i..i + 4];
                    assert!(
                        actual
                            .iter()
                            .zip(expected)
                            .all(|(&a, b)| a.abs_diff(b) <= 3),
                        "wheel {left} at {x},{y} ({s}×): {actual:?} vs {expected:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn suspension_moves_the_body_snow_and_lights_but_not_the_blade_or_axles() {
    for s in [1, 2] {
        let canvas = Canvas::new(s);
        let full = canvas.draw(Some(REST));
        let bob = canvas.draw(Some(Pose { bob: 1., ..REST }));
        let up = canvas.draw(Some(Pose { lift: 1., ..REST }));
        for (x, y) in [(31, 54), (34, 42), (86, 26), (131, 66)] {
            let p = pixel(&full, s, x, y);
            assert!(p[3] >= 240);
            assert_eq!(pixel(&bob, s, x, y - 1), p);
            assert_eq!(pixel(&up, s, x, y), p);
        }
        for (x, y) in [(43, 83), (109, 83), (172, 99)] {
            assert_eq!(pixel(&bob, s, x, y), pixel(&full, s, x, y));
        }
        assert_eq!(pixel(&up, s, 172, 99), [0; 4]);
        assert_eq!(pixel(&full, s, 175, 86), [0; 4]);
        assert_eq!(pixel(&up, s, 175, 86)[3], 255);
        assert_eq!(pixel(&up, s, 133, 81)[3], 255);
    }
}

#[test]
fn only_the_beacon_pulses_and_both_lamps_have_steady_art() {
    for s in [1, 2] {
        let canvas = Canvas::new(s);
        let frame = |beacon, reduced| {
            canvas.draw(Some(Pose {
                beacon,
                reduced,
                ..REST
            }))
        };
        let steady = frame(1., true);
        assert!(steady == frame(0., true));
        let dark = frame(0., false);
        let half = frame(0.5, false);
        let bright = frame(1., false);
        for (i, (&a, &b)) in dark.iter().zip(&bright).enumerate() {
            if a != b {
                assert!((72 * s..100 * s).contains(&(i / 4 % (W * s))));
                assert!((12 * s..40 * s).contains(&(i / 4 / (W * s))));
            }
            assert!(half[i].abs_diff(a.midpoint(b)) <= 2);
        }
        for (x, y) in [(86, 19), (139, 66)] {
            let intensity = |frame: &[u8]| pixel(frame, s, x, y)[3];
            assert!(intensity(&bright) > intensity(&steady));
            assert!(intensity(&steady) > 0);
        }
        assert_eq!(pixel(&dark, s, 86, 19), [0; 4]);
    }
}

#[test]
fn lane_clipping_window_dock_and_drag_fade_use_screen_points() {
    let window = Window {
        id: 1,
        frame: Rect::new(0., 0., 120., 60.),
        seen: 0.,
    };
    let dock = Rect::new(88., 77., 38., 35.);
    for s in [1, 2] {
        let mut canvas = Canvas::new(s);
        let pose = Pose {
            wheel: 0.4,
            lift: 0.6,
            bob: 1.5,
            ..REST
        };
        let full = canvas.draw(Some(pose));
        let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
        snow.set_dock(Some(dock));
        canvas.params = *snow.step(&[window], &[]);
        assert_eq!(canvas.params.rects, 2);
        canvas.params.count = 0;
        let clipped = canvas.draw(Some(Pose {
            clip: [42.6, 149.4],
            ..pose
        }));
        for (i, (a, b)) in full
            .chunks_exact(4)
            .zip(clipped.chunks_exact(4))
            .enumerate()
        {
            let point = |i: usize| (i as f64 + 0.5) / s as f64;
            let p = [point(i % (W * s)), point(i / (W * s))];
            if !(42.6..149.4).contains(&p[0]) || window.frame.contains(p) || dock.contains(p) {
                assert_eq!(b, [0; 4], "{p:?}");
            } else {
                assert_eq!(b, a, "{p:?}");
            }
        }
        canvas.params.rects = 0;
        canvas.params.fade = 1.;
        canvas.params.fade_rect = [0., 0., 32., H as f32];
        let faded = canvas.draw(Some(pose));
        assert_eq!(pixel(&faded, s, 30, 54), [0; 4]);
        assert!((130..=141).contains(&pixel(&faded, s, 40, 54)[3]));
        assert_eq!(pixel(&faded, s, 86, 26), pixel(&full, s, 86, 26));
    }
}

#[test]
fn real_pile_tree_balls_and_flakes_are_in_front() {
    let floor = Pose {
        anchor: [76., H as f32],
        ..REST
    };
    for s in [1, 2] {
        let mut canvas = Canvas::new(s);
        let bare = canvas.draw(Some(floor));
        let heights = [8 * 256u32; COLS];
        let pile = unsafe {
            canvas.queue.device().newBufferWithBytes_length_options(
                NonNull::from(&heights).cast(),
                size_of_val(&heights),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .unwrap();
        canvas.copies.push((pile, 0, 0));
        canvas.scene.set_tree(
            Tree {
                enabled: true,
                ..Tree::default()
            },
            Some([55., H as f64]),
            0.6,
            0.,
            true,
        );
        canvas.params.ball_count = 1;
        canvas.params.balls[0] = [122., 79., 11., 0.];
        let foreground = canvas.draw(None);
        let both = canvas.draw(Some(floor));
        for (x, y) in [(55, 77), (122, 79), (109, 110), (172, 110)] {
            let front = pixel(&foreground, s, x, y);
            assert!(
                front[3] >= 245 && pixel(&bare, s, x, y)[3] >= 245,
                "{x}, {y}"
            );
            assert!(
                pixel(&both, s, x, y)
                    .iter()
                    .zip(front)
                    .all(|(&a, b)| a.abs_diff(b) <= 10)
            );
        }
        canvas.params.count = 500;
        let flakes = canvas.draw(Some(floor));
        let mut changed = 0;
        for ((p, q), r) in both
            .chunks_exact(4)
            .zip(flakes.chunks_exact(4))
            .zip(foreground.chunks_exact(4))
        {
            if p[3] == 255 && r[3] == 0 && q[0] > p[0].saturating_add(10) {
                changed += 1;
            }
        }
        assert!(changed > 30);
    }
}
