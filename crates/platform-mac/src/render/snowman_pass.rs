//! Saved stacks and live drags through the same object submission and Metal pass.
use super::*;
use effects_core::{
    SnowmanStyle,
    objects::{Ball, Saved},
};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice};

mod press;
mod shatter;
mod soft;
mod sweep;

const W: usize = 480;
const H: usize = 270;

fn pixel(frame: &[u8], scale: usize, x: f64, y: f64) -> [u8; 4] {
    let px = |a: f64| (a * scale as f64) as usize;
    let i = 4 * (px(y) * W * scale + px(x));
    frame[i..i + 4].try_into().unwrap()
}

fn brim_y(head: Ball) -> f64 {
    head.center_y() - 0.60 * head.axes()[1]
}

// Locate the scarf independently of the shader's quadratic by bisecting
// the overlap until both silhouettes have the same width.
fn neck(head: Ball, body: Ball) -> (f64, f64) {
    let half_width = |ball: Ball, y: f64| {
        let [rx, ry] = ball.axes();
        rx * (1. - ((y - ball.center_y()) / ry).powi(2)).max(0.).sqrt()
    };
    let mut top = body.center_y() - body.axes()[1];
    let mut bottom = head.center_y() + head.axes()[1];
    assert!(top < bottom);
    for _ in 0..16 {
        let y = (top + bottom) * 0.5;
        if half_width(head, y) > half_width(body, y) {
            top = y;
        } else {
            bottom = y;
        }
    }
    let y = (top + bottom) * 0.5;
    (half_width(head, y), y)
}

fn assert_accessories(frame: &[u8], scale: usize, h: Ball, b: Ball, style: SnowmanStyle) {
    let [hx, hy] = h.axes();
    let sample = |x, y| pixel(frame, scale, x, y);
    assert!(
        sample(h.x, brim_y(h) - 0.75 * h.r)[3] > 180,
        "missing hat {scale}× at radius {}",
        h.r
    );
    for x in [-0.30, 0.40] {
        assert!(
            sample(h.x + hx * x, h.center_y() - 0.10 * hy)[2] < 190,
            "eye {scale}× at radius {}",
            h.r
        );
    }
    for y in [-0.35, 0.05, 0.45] {
        assert!(
            sample(b.x, b.center_y() + b.axes()[1] * y)[2] < 170,
            "button {scale}× at radius {}",
            b.r
        );
    }
    let nose_y = h.center_y() + 0.20 * hy;
    let [blue, _, red, _] = sample(h.x + 0.16 * h.r, nose_y + 0.04 * h.r);
    assert!(red > blue, "carrot {scale}× at radius {}", h.r);
    let (half_width, y) = neck(h, b);
    for x in [h.x, h.x - 0.8 * half_width, h.x + 0.8 * half_width] {
        let [blue, _, red, _] = sample(x, y);
        assert!(
            match style {
                SnowmanStyle::TopHat => red > blue,
                SnowmanStyle::Beanie => blue > red,
                SnowmanStyle::Plain => unreachable!(),
            },
            "scarf {scale}× at {x},{y} for radius {}",
            h.r
        );
    }
}

struct Stage {
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
}

impl Stage {
    fn new(scale: usize) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let size = CGSize::new((W * scale) as f64, (H * scale) as f64);
        let mut snow = Snow::new(W as f32, H as f32, DENSITIES[0].1, 60.);
        snow.set_power_scale(0.);
        Self {
            queue: device.newCommandQueue().unwrap(),
            target: Target::new(&device, size, scale as f64),
            scene: Scene::new(&device),
            snow,
        }
    }

    fn draw(
        &mut self,
        desk: &mut Desk,
        style: SnowmanStyle,
        layer: ObjectLayer,
        windows: &[Window],
    ) -> Vec<u8> {
        self.snow.set_snowman_style(style);
        self.snow.set_desktop(desk, layer);
        self.scene.set_snowmen(desk.snowman_heads(), style);
        self.paint(windows, &[])
    }

    fn paint(&mut self, windows: &[Window], copies: &[(Buffer, usize, usize)]) -> Vec<u8> {
        self.snow.step(windows, &[]);
        self.scene.set_shatter(self.snow.shatter_frame());
        let p = self.snow.params();
        assert!(
            self.target
                .present(|texture| self.scene.render(&self.queue, texture, p, copies))
        );
        let fence = self.queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        self.target.front_pixels().1
    }
}

#[test]
fn the_wearer_follows_the_stack_and_each_accessory_scales_with_its_own_ball() {
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[
            Saved {
                x: 48.,
                radii: vec![28.],
            },
            Saved {
                x: 130.,
                radii: vec![12., 8.],
            },
            Saved {
                x: 210.,
                radii: vec![20., 13.],
            },
            Saved {
                x: 290.,
                radii: vec![22., 14.],
            },
            Saved {
                x: 394.,
                radii: vec![44., 32., 24.],
            },
        ],
    );
    for scale in 1..=3 {
        let mut stage = Stage::new(scale);
        let mut draw = |style| stage.draw(&mut desk, style, ObjectLayer::Behind, &[]);
        let plain = draw(SnowmanStyle::Plain);
        let hat = draw(SnowmanStyle::TopHat);
        let beanie = draw(SnowmanStyle::Beanie);
        assert_eq!(plain, draw(SnowmanStyle::Plain));
        let balls: Vec<_> = desk.balls().collect();
        for &i in &[2, 4, 6, 9] {
            let h = balls[i];
            let b = balls[i - 1];
            let crown = |f: &[u8]| pixel(f, scale, h.x, brim_y(h) - 0.75 * h.r);
            assert_eq!(crown(&plain)[3], 0);
            assert_ne!(crown(&hat), crown(&beanie));
            assert_accessories(&hat, scale, h, b, SnowmanStyle::TopHat);
            assert_accessories(&beanie, scale, h, b, SnowmanStyle::Beanie);
        }
        for frame in [&hat, &beanie] {
            for (n, p) in frame.chunks_exact(4).enumerate() {
                let x = n % (W * scale) / scale;
                let y = n / (W * scale) / scale;
                if x < 90 || (x > 340 && y > H - 55) {
                    assert_eq!(
                        p,
                        &plain[n * 4..n * 4 + 4],
                        "single ball or base at {x},{y}"
                    );
                }
            }
        }
    }
}

#[test]
fn hats_follow_the_window_layer_even_after_an_interrupted_first_frame() {
    let mut stage = Stage::new(2);
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[Saved {
            x: 220.,
            radii: vec![40., 20.],
        }],
    );
    let style = SnowmanStyle::TopHat;
    let window = [Window {
        id: 42,
        frame: Rect::new(4., 0., 472., 270.),
        seen: 0.,
    }];
    let dock = Rect::new(20., 224., 440., 46.);
    stage.snow.set_dock(Some(dock));
    desk.step_on_desktop(1. / 60., Some(dock), &[]);
    stage.snow.set_desktop(&mut desk, ObjectLayer::Behind);
    stage.scene.set_snowmen(desk.snowman_heads(), style);
    let p = stage.snow.step(&[], &[]);
    assert!(!stage.target.present_if(|texture| stage.scene.render_while(
        &stage.queue,
        texture,
        p,
        &[],
        || false
    )));
    assert!(
        stage
            .scene
            .resume(&stage.queue, || true, || (*p, Vec::new()))
    );
    let visible = stage.draw(&mut desk, style, ObjectLayer::Behind, &[]);
    let head = desk.balls().last().unwrap();
    let crown = |frame: &[u8]| pixel(frame, 2, head.x, brim_y(head) - 0.95 * head.r);
    assert!(crown(&visible)[3] > 220);
    let pixels = |frame: &[u8]| frame.chunks_exact(4).filter(|p| p[3] > 64).count();
    for layer in [ObjectLayer::Behind, ObjectLayer::Moving] {
        let covered = stage.draw(&mut desk, style, layer, &window);
        assert_eq!(pixels(&covered), 0);
    }
    let front = stage.draw(&mut desk, style, ObjectLayer::Front, &window);
    assert_eq!(pixels(&front), pixels(&visible));
    assert_eq!(crown(&front), crown(&visible));
    assert_eq!(stage.target.premultiplied_check().1, 0);
    assert!(desk.grab([220., 184.], 0.));
    let moving = stage.draw(&mut desk, style, ObjectLayer::Moving, &window);
    assert_eq!(pixels(&moving), pixels(&visible));
    // Move the Dock over the hat without changing the already submitted stack.
    stage.snow.set_dock(Some(Rect::new(20., 80., 440., 190.)));
    let clipped = stage.draw(&mut desk, style, ObjectLayer::Front, &window);
    assert_eq!(pixels(&clipped), 0);
}

#[test]
fn the_last_ball_can_pass_in_front_of_a_dressed_snowman() {
    let mut stage = Stage::new(2);
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[
            Saved {
                x: 220.,
                radii: vec![40., 20.],
            },
            Saved {
                x: 360.,
                radii: vec![12.],
            },
        ],
    );
    let head = desk.balls().nth(1).unwrap();
    let y = brim_y(head) - 0.95 * head.r;
    let over = |frame: &[u8]| pixel(frame, 2, head.x, y)[2];
    let mut draw =
        |desk: &mut Desk| stage.draw(desk, SnowmanStyle::TopHat, ObjectLayer::Behind, &[]);
    assert!(over(&draw(&mut desk)) < 130);
    let ball = desk.balls().last().unwrap();
    assert!(desk.grab([ball.x, ball.center_y()], 0.));
    desk.drag([head.x, y], 0.5);
    assert!(over(&draw(&mut desk)) > 200);
}

#[test]
fn build_a_snowman_one_ball_at_a_time() {
    use std::io::Write;
    let mut capture =
        std::env::var_os("MISTLE_SNOWMAN_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let mut stage = Stage::new(3);
    let mut desk = Desk::new(
        W as f64,
        H as f64,
        &[
            Saved {
                x: 240.,
                radii: vec![48.],
            },
            Saved {
                x: 90.,
                radii: vec![34.],
            },
            Saved {
                x: 392.,
                radii: vec![24.],
            },
        ],
    );
    let mut last = None;
    let mut check_landing = None;
    let mut landings = 0;
    for frame in 0..480 {
        let now = f64::from(frame) / 60.;
        for (start, x, y, drop) in [(24, 90., 236., 112.), (186, 392., 246., 62.)] {
            let step = frame - start;
            if step == 0 {
                assert!(desk.grab([x, y], now));
            } else if (1..=84).contains(&step) {
                let t = f64::from(step) / 84.;
                let f = t * t * (3. - 2. * t);
                desk.drag(
                    [
                        x + (240. - x) * f,
                        y + (drop - y) * f - 58. * (t * std::f64::consts::PI).sin().powi(2),
                    ],
                    now,
                );
            } else if step == 90 {
                desk.release(now);
            }
        }
        if desk.step_on_desktop(1. / 60., None, &[]) {
            // Sample while the join is bedding in, even if the head keeps its draw index.
            check_landing = Some(frame + 4);
        }
        let style = if frame < 360 {
            SnowmanStyle::TopHat
        } else {
            SnowmanStyle::Beanie
        };
        let state = (desk.snowman_heads(), style);
        if frame == 150 {
            assert_eq!(desk.saved().iter().map(|s| s.radii.len()).max(), Some(2));
        }
        if frame == 330 {
            assert_eq!(
                desk.saved(),
                [Saved {
                    x: 240.,
                    radii: vec![48., 34., 24.]
                }]
            );
        }
        if capture.is_some() || last != Some(state) || check_landing == Some(frame) {
            let pixels = stage.draw(&mut desk, style, ObjectLayer::Behind, &[]);
            if check_landing == Some(frame) {
                assert!(state.0.is_power_of_two());
                let i = state.0.trailing_zeros() as usize;
                let balls: Vec<_> = desk.balls().collect();
                assert_accessories(&pixels, 3, balls[i], balls[i - 1], style);
                landings += 1;
            }
            if last != Some(state) {
                let mut red = 0;
                let mut blue = 0;
                for pixel in pixels.chunks_exact(4) {
                    red += usize::from(pixel[2].saturating_sub(pixel[0]) > 60);
                    blue += usize::from(pixel[0].saturating_sub(pixel[2]) > 60);
                }
                assert_eq!(
                    red > 500,
                    state.0 != 0 && style == SnowmanStyle::TopHat,
                    "red scarf at {frame}"
                );
                assert_eq!(
                    blue > 500,
                    state.0 != 0 && style == SnowmanStyle::Beanie,
                    "blue scarf at {frame}"
                );
            }
            if let Some(file) = &mut capture {
                file.write_all(&pixels).unwrap();
            }
        }
        last = Some(state);
    }
    assert_eq!(landings, 2);
}
