use super::*;
use crate::overlay::Target;
use crate::still::off_glass;
use effects_core::visitor::{Motion, Petting, sample};
use effects_core::{DENSITIES, Rect, Window, plow, tree::Tree, visit::Visit};
use effects_render::Snow;
use objc2_core_foundation::CGSize;
use objc2_metal::MTLCopyAllDevices;

const W: usize = 128;
const H: usize = 96;
const GROUND: [f32; 2] = [64., 80.];
const SCREEN: [f32; 2] = [0., W as f32];
const STAND: Motion = Motion::Stand {
    seconds: 0.,
    blink: false,
};

#[test]
fn atlas_matches_the_rig_and_keeps_clear_gutters() {
    let rig: serde_json::Value =
        serde_json::from_str(include_str!("../../../../../assets/art/visitor-parts.json")).unwrap();
    let order = rig["paintOrder"].as_array().unwrap();
    assert_eq!(order.len(), PARTS);
    assert_eq!(size_of::<Sprite>(), 48);
    let names = order
        .iter()
        .map(|v| v.as_str().unwrap())
        .chain(["head", "head", "light"]);
    let mut occupied = vec![false; WIDTH * HEIGHT];
    for (name, rect) in names.zip(TILES) {
        let [x, y, w, h] = rect.map(|v| v as usize);
        let view = &rig["parts"][name]["viewBox"];
        assert_eq!(view[2], w, "{name}");
        assert_eq!(view[3], h, "{name}");
        let mut visible = 0;
        for row in 3 * (y - 1)..3 * (y + h + 1) {
            for col in 3 * (x - 1)..3 * (x + w + 1) {
                let i = row * WIDTH + col;
                assert!(!occupied[i], "overlap at {name}");
                occupied[i] = true;
                let a = PIXELS[4 * i + 3];
                if (x..x + w).contains(&(col / 3)) && (y..y + h).contains(&(row / 3)) {
                    visible += usize::from(a > 32);
                } else {
                    assert_eq!(a, 0, "gutter at {name}");
                }
            }
        }
        assert!(visible > w * h / 2 && visible < w * h * 9, "{name}");
    }
}

struct Canvas {
    scene: Scene,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    params: Params,
    copies: Vec<(Buffer, usize, usize)>,
    anchor: [f32; 2],
    clip: [f32; 2],
}

fn each_canvas(check: impl FnMut(&mut Canvas, usize)) {
    at_scales(&[1, 2, 3], check);
}

fn at_scales(scales: &[usize], mut check: impl FnMut(&mut Canvas, usize)) {
    let devices = MTLCopyAllDevices();
    assert!(devices.count() > 0);
    for device in devices.iter() {
        for &scale in scales {
            let queue = device.newCommandQueue().unwrap();
            let size = CGSize::new((W * scale) as f64, (H * scale) as f64);
            let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
            let mut params = *snow.step(&[], &[]);
            params.count = 0;
            let mut canvas = Canvas {
                scene: Scene::new(&device),
                queue,
                target: Target::new(&device, size, scale as f64),
                params,
                copies: Vec::new(),
                anchor: GROUND,
                clip: SCREEN,
            };
            check(&mut canvas, scale);
        }
    }
}

impl Canvas {
    fn draw(&self, pose: Option<Pose>) -> Vec<u8> {
        self.scene.set_visitor(pose, self.anchor, self.clip);
        self.render()
    }

    fn half_faded(&self, pose: Pose) -> Vec<u8> {
        self.scene.set_visitor(Some(pose), self.anchor, self.clip);
        self.scene.set_visitor_opacity(0.5);
        self.render()
    }

    /// Lays snow this many points deep on the floor before every frame.
    fn bury(&mut self, depth: u32) {
        let heights = [depth * 256; COLS];
        let pile = unsafe {
            self.queue.device().newBufferWithBytes_length_options(
                NonNull::from(&heights).cast(),
                size_of_val(&heights),
                MTLResourceOptions::StorageModeShared,
            )
        };
        self.copies = vec![(pile.unwrap(), 0, 0)];
        self.params.boots = [57., 71., 0.5, 1.];
    }

    fn render(&self) -> Vec<u8> {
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

#[test]
fn dock_visit_fades_the_whole_visitor_at_both_ends() {
    let size = [W as f64, H as f64];
    let dock = Some(Rect::new(8., 80., 112., 16.));
    let mut visit = Visit::default();
    visit.start(size, dock, &[]);
    let frames: Vec<_> = std::iter::from_fn(|| visit.step(1. / 30., size, dock, false)).collect();
    let middle = frames.len() / 2;
    let greeting = frames[middle];
    assert_eq!(frames[0].opacity(), 0.);
    assert_eq!(frames.last().unwrap().opacity(), 0.);
    assert_eq!(greeting.opacity(), 1.);
    for (i, pair) in frames.windows(2).enumerate() {
        let delta = pair[1].opacity() - pair[0].opacity();
        let gain = if i < middle { delta } else { -delta };
        assert!((0.0..=0.06).contains(&gain), "opacity jump at {i}: {delta}");
    }
    let edges = [0..middle, middle..frames.len()].map(|range| {
        let error = |i: &usize| (frames[*i].opacity() - 0.5).abs();
        frames[range.min_by(|a, b| error(a).total_cmp(&error(b))).unwrap()]
    });
    at_scales(&[1, 2], |canvas, s| {
        canvas.anchor = greeting.anchor;
        canvas.clip = greeting.clip;
        let plain = canvas.draw(Some(greeting.pose));
        assert!(plain.contains(&255));
        let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
        snow.set_power_scale(0.);
        snow.set_dock(dock);
        snow.set_visit(Some(&greeting));
        canvas.params = *snow.step(&[], &[]);
        canvas.scene.set_visitor_opacity(greeting.opacity());
        assert!(canvas.render() == plain, "greeting changed at {s}×");
        canvas.scene.set_visitor_opacity(0.);
        assert!(canvas.render().iter().all(|&b| b == 0));

        for frame in edges {
            let opacity = frame.opacity();
            assert!(frame.on_dock && (opacity - 0.5).abs() < 0.05);
            assert_eq!(frame.clip, [8., 120.]);
            snow.set_visit(Some(&frame));
            canvas.params = *snow.step(&[], &[]);
            canvas.anchor = frame.anchor;
            canvas.clip = frame.clip;
            let full = canvas.draw(Some(frame.pose));
            let [left, right] = frame.clip.map(|x| x as usize * s);
            let entering = frame.anchor[0] < greeting.anchor[0];
            let [rim, near, inner] = [0, 4 * s, 8 * s].map(|d| {
                let x = if entering { left + d } else { right - 1 - d };
                *full[4 * x + 3..].iter().step_by(4 * W * s).max().unwrap()
            });
            assert!(
                rim <= 4 && rim < near && near < inner,
                "{rim}, {near}, {inner}"
            );
            canvas.scene.set_visitor_opacity(opacity);
            let faded = canvas.render();
            for (i, (&a, b)) in faded.iter().zip(full).enumerate() {
                let expected = (f32::from(b) * opacity).round() as u8;
                assert!(
                    a.abs_diff(expected) <= 2,
                    "byte {i} at {s}×, x={}",
                    frame.anchor[0]
                );
            }
        }
    });
}

// Integrate the source texels directly. A one-texel box is a bilinear tap.
fn atlas_average(x: f32, y: f32, width: f32) -> [f32; 4] {
    let (x, y) = (x - width * 0.5, y - width * 0.5);
    let overlap = |start: f32, i: usize| (start + width).min(i as f32 + 1.) - start.max(i as f32);
    let mut sum = [0.; 4];
    for row in y.floor() as usize..((y + width).ceil() as usize).min(HEIGHT) {
        for col in x.floor() as usize..((x + width).ceil() as usize).min(WIDTH) {
            let area = overlap(x, col) * overlap(y, row);
            let i = (row * WIDTH + col) * 4;
            for c in 0..4 {
                sum[c] += area * f32::from(PIXELS[i + c]);
            }
        }
    }
    sum.map(|v| v / (width * width))
}

// Inverse-map each pixel centre through the scaled, articulated pose.
fn reference(pose: Pose, anchor: [f32; 2], s: usize) -> Vec<[u8; 4]> {
    let scale = SCALE as f32;
    let width = if s == 1 { 3. / scale } else { 1. };
    let gutter = 0.5 / scale;
    let mut image = vec![[0u8; 4]; W * H * s * s];
    for part in pose.parts {
        let [u, v, w, h] = TILES[part.tile];
        let [c, sin] = part.rotation;
        for (i, dst) in image.iter_mut().enumerate() {
            let point = |i: usize| (i as f32 + 0.5) / s as f32;
            let dx = (point(i % (W * s)) - anchor[0]) / scale - part.origin[0];
            let dy = (point(i / (W * s)) - anchor[1]) / scale - part.origin[1];
            let (x, y) = (c * dx + sin * dy, c * dy - sin * dx);
            if x < -gutter || x > w + gutter || y < -gutter || y > h + gutter {
                continue;
            }
            let color = atlas_average(3. * (u + x), 3. * (v + y), width);
            let src = color.map(|v| v * part.opacity);
            for c in 0..4 {
                dst[c] = (src[c] + (1. - src[3] / 255.) * f32::from(dst[c])).round() as u8;
            }
        }
    }
    image
}

#[test]
fn still_visitor_matches_posed_parts_at_all_three_scales() {
    each_canvas(|canvas, s| {
        let blank = canvas.draw(None);
        assert!(blank.iter().all(|&v| v == 0));
        for clip in [[80., 80.], [0., 20.], [110., W as f32]] {
            canvas.clip = clip;
            assert!(canvas.draw(Some(sample(STAND, false))) == blank);
        }
        canvas.clip = SCREEN;
        let mut invisible = sample(STAND, false);
        for part in &mut invisible.parts {
            part.opacity = 0.;
        }
        assert!(canvas.draw(Some(invisible)) == blank);
        assert!(canvas.scene.visitor_gpu.get().is_none());
        for (motion, reduced) in [
            (STAND, false),
            (
                Motion::Stand {
                    seconds: 0.9,
                    blink: true,
                },
                false,
            ),
            (Motion::Walk { distance: 8.2 }, false),
            (Motion::Blend { walk: 0.5 }, false),
            (Motion::Lift { seconds: 0.395 }, false),
            (Motion::Lift { seconds: 0.675 }, true),
        ] {
            let pose = sample(motion, reduced);
            let actual = canvas.draw(Some(pose));
            let expected = reference(pose, canvas.anchor, s);
            assert_eq!(actual.len(), expected.len() * 4);
            for (i, (p, q)) in actual.chunks_exact(4).zip(expected).enumerate() {
                assert!(p[..3].iter().all(|&v| v <= p[3]));
                assert!(
                    p.iter().zip(q).all(|(&a, b)| a.abs_diff(b) <= 4),
                    "{motion:?} at {}x{} ({s}×): {p:?} vs {q:?}",
                    i % (W * s),
                    i / (W * s)
                );
            }
            canvas.anchor = [64.25, 80.4];
        }
        assert!(canvas.scene.visitor_gpu.get().is_some());
        assert!(canvas.draw(None) == blank);
    });
}

#[test]
fn standing_height_and_lantern_reach_scale_about_the_ground_anchor() {
    each_canvas(|canvas, s| {
        let image = canvas.draw(Some(sample(STAND, false)));
        let solid = |p: &[u8]| p[3] >= 128;
        let top = image.chunks_exact(4).position(solid).unwrap() / (W * s);
        let bottom = image.chunks_exact(4).rposition(solid).unwrap() / (W * s) + 1;
        let px = 0.92 * s as f32;
        assert_eq!(bottom, GROUND[1] as usize * s);
        assert!(((bottom - top) as f32 - 64. * px).abs() <= 1.);

        // At the lens centre the glass spans x = 24..36 in the standing art.
        let y = (bottom as f32 - 16. * px) as usize;
        let row = image.chunks_exact(4 * W * s).nth(y).unwrap();
        let x = GROUND[0] as usize * s;
        let mut glass = row
            .chunks_exact(4)
            .enumerate()
            .skip(x + 18 * s)
            .filter_map(|(i, p)| solid(p).then_some(i - x));
        let left = glass.next().unwrap();
        let right = glass.next_back().unwrap() + 1;
        assert!((left as f32 - 24. * px).abs() <= 1.);
        assert!((right as f32 - 36. * px).abs() <= 1.);
    });
}

#[test]
fn fully_hidden_visitors_do_not_load_the_atlas() {
    each_canvas(|canvas, _| {
        let pose = Some(sample(STAND, false));
        let blank = canvas.draw(None);
        canvas.params.rect[0] = [26., 0., 80., H as f32];
        canvas.params.rects = 1;
        canvas.params.fade = 1.;
        canvas.params.fade_rect = canvas.params.rect[0];
        canvas.anchor[1] = -4.;
        assert!(canvas.draw(pose) == blank);
        assert!(canvas.scene.visitor_gpu.get().is_none(), "above screen");

        canvas.anchor = GROUND;
        assert!(canvas.draw(pose) != blank, "a window cannot hide the visit");
        assert!(canvas.scene.visitor_gpu.get().is_some());
    });
}

#[test]
fn the_lane_and_dock_clip_the_visit_even_in_front_of_a_dragged_window() {
    each_canvas(|canvas, s| {
        let pose = sample(Motion::Walk { distance: 12.25 }, false);
        let full = canvas.draw(Some(pose));
        let window = Window {
            id: 1,
            frame: Rect::new(62., -19., 120., 60.),
            seen: 0.,
        };
        let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 30.);
        snow.set_dock(Some(Rect::new(61., 69., 17., 27.)));
        snow.set_dock_glass([0.; 3], 8.);
        canvas.params = *snow.step(&[window], &[]);
        canvas.params.count = 0;
        assert_eq!(canvas.params.rects, 2);
        canvas.clip = [40.1, 96.9];
        let masked = canvas.draw(Some(pose));
        let mut covered = [0; 3];
        for (i, (a, b)) in full.chunks_exact(4).zip(masked.chunks_exact(4)).enumerate() {
            let point = |n: usize| (n as f64 + 0.5) / s as f64;
            let p = [point(i % (W * s)), point(i / (W * s))];
            let off = off_glass(&canvas.params, p) * s as f64;
            let masks = [p[0] < 40.1, p[0] >= 96.9, off <= -0.5];
            if let Some(mask) = masks.iter().position(|&hidden| hidden) {
                covered[mask] += usize::from(a[3] > 0);
                assert_eq!(b, [0; 4], "{p:?}");
            } else if off >= 0.5 {
                assert_eq!(a, b, "{p:?}");
            }
        }
        assert!(covered.iter().all(|&n| n > 0), "{covered:?}");

        canvas.params.fade = 1.;
        canvas.params.fade_rect = [0., 0., W as f32, H as f32];
        assert!(canvas.draw(Some(pose)) == masked);
    });
}

fn assert_over(front: &[u8], back: &[u8], both: &[u8]) {
    for (i, ((a, b), p)) in front
        .chunks_exact(4)
        .zip(back.chunks_exact(4))
        .zip(both.chunks_exact(4))
        .enumerate()
    {
        for c in 0..4 {
            let under = u16::from(b[c]) * u16::from(255 - a[3]);
            let expected = a[c].saturating_add(((under + 127) / 255) as u8);
            assert!(
                p[c].abs_diff(expected) <= 3,
                "pixel {i}: {a:?} over {b:?} gave {p:?}"
            );
        }
    }
}

#[test]
fn visitor_passes_in_front_of_everything_with_the_boots_in_the_snow() {
    each_canvas(|canvas, s| {
        canvas.anchor[1] = H as f32;
        let pose = Some(sample(STAND, false));
        let visitor = canvas.draw(pose);
        canvas.scene.set_plow(Some(plow::Pose {
            anchor: canvas.anchor,
            clip: SCREEN,
            wheel: 0.,
            lift: 0.,
            bob: 0.,
            beacon: 0.,
            opacity: 0.4,
            reduced: false,
        }));
        canvas.scene.set_tree(
            Tree {
                enabled: true,
                ..Tree::default()
            },
            Some([64., H as f64]),
            0.6,
            0.,
            true,
        );
        canvas.params.ball_count = 1;
        canvas.params.balls[0] = [70., 80., 10., 0.];
        let desktop = canvas.draw(None);
        assert_over(&visitor, &desktop, &canvas.draw(pose));

        canvas.scene.set_plow(None);
        canvas.scene.set_tree(Tree::default(), None, 0., 0., true);
        canvas.params.ball_count = 0;
        const DEPTH: usize = 8;
        canvas.bury(DEPTH as u32);
        let snow = canvas.draw(None);
        let standing = canvas.draw(pose);
        let row = 4 * W * s;
        let surface = (H - DEPTH) * s;
        // Nothing shows through the pile, and the soles rest right on it.
        for (a, b) in snow[(surface + s) * row..]
            .iter()
            .zip(&standing[(surface + s) * row..])
        {
            assert!(a.abs_diff(*b) <= 8, "{a} became {b}");
        }
        let soles = &standing[(surface - s) * row..][..row];
        assert!(soles.chunks_exact(4).filter(|p| p[3] > 240).count() > 8 * s);
    });
}

#[test]
fn what_stands_behind_a_fading_visitor_shows_through() {
    each_canvas(|canvas, _| {
        canvas.anchor[1] = H as f32;
        let pose = sample(STAND, false);
        let visitor = canvas.half_faded(pose);
        let tree = Tree {
            enabled: true,
            ..Tree::default()
        };
        let place = Some([64., H as f64]);
        canvas.scene.set_tree(tree, place, 0.6, 0., true);
        let desktop = canvas.draw(None);
        assert_over(&visitor, &desktop, &canvas.half_faded(pose));
    });
}

/// Often enough to catch the widest sweep of the scarf, the lantern and the arms.
fn every_motion() -> impl Iterator<Item = Motion> {
    let every = |step: f32, end: f32| (0..=(end / step) as u32).map(move |i| i as f32 * step);
    let pet = |approach, stroke| {
        Motion::Pet(Petting {
            approach,
            stroke,
            crown: [63., -30.],
            ground: 0.,
            breath: 0.,
        })
    };
    let stand = |seconds| Motion::Stand {
        seconds,
        blink: false,
    };
    every(1.4, 56.)
        .map(|distance| Motion::Walk { distance })
        .chain(every(0.25, 1.).map(|walk| Motion::Blend { walk }))
        .chain(every(0.4, 5.).map(stand))
        .chain(every(0.1, 2.5).map(|seconds| Motion::Lift { seconds }))
        .chain(every(0.1, 3.1).map(move |approach| pet(approach, 0.)))
        .chain(every(0.2, 3.).map(move |stroke| pet(3.1, stroke)))
}

#[test]
fn a_fading_visitor_loses_nothing_in_any_pose_or_snow() {
    fn check(canvas: &Canvas, pose: Pose, what: &dyn std::fmt::Debug) {
        let full = canvas.draw(Some(pose));
        let bare = canvas.draw(None);
        // The sleeve behind the cat fades on its own under the rest.
        let sleeve = pose.behind().is_some();
        for (i, (&a, b)) in canvas.half_faded(pose).iter().zip(&full).enumerate() {
            let expected = (u16::from(*b) + u16::from(bare[i])).div_ceil(2);
            let off = i32::from(a) - i32::from(expected);
            assert!(
                (-2..=if sleeve { 255 } else { 2 }).contains(&off),
                "{what:?}, byte {i}: {off}"
            );
        }
    }
    each_canvas(|canvas, _| {
        canvas.anchor = [52.3, 88.6];
        for motion in every_motion() {
            check(canvas, sample(motion, false), &motion);
        }
        // As deep as a broken snowman leaves it.
        canvas.anchor[1] = H as f32;
        canvas.params.heap[0][0] = 9.;
        canvas.bury(31);
        check(canvas, sample(STAND, false), &"deep snow");
    });
}
