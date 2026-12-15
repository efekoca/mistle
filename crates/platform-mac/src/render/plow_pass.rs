//! Full pass through the production clock, height field and Metal draw order.
use super::*;
use effects_core::plow::{Frame, Plow};
use effects_render::{COLS, DOCK};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandBuffer, MTLCreateSystemDefaultDevice, MTLDevice, MTLResourceOptions};
use std::io::Write;
use std::ptr::NonNull;

mod window;

struct Stage {
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
    scene: Scene,
    snow: Snow,
    initial: Option<(Buffer, usize, usize)>,
    dock: Option<Rect>,
}

impl Stage {
    fn new(
        [w, h]: [f64; 2],
        scale: usize,
        fps: usize,
        dock: Option<Rect>,
        pile: [u32; COLS],
    ) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let scale = scale as f64;
        let mut snow = Snow::new(w as f32, h as f32, DENSITIES[0].1, fps as f32);
        if dock.is_some() {
            crate::dock::set_snow_dock(&mut snow, dock);
            snow.step(&[], &[]); // Assign the Dock before copying its pile.
        }
        let seed = unsafe {
            device.newBufferWithBytes_length_options(
                NonNull::from(&pile).cast(),
                size_of_val(&pile),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .unwrap();
        Self {
            queue: device.newCommandQueue().unwrap(),
            target: Target::new(&device, CGSize::new(w * scale, h * scale), scale),
            scene: Scene::new(&device),
            snow,
            initial: Some((seed, 0, if dock.is_some() { DOCK } else { 0 })),
            dock,
        }
    }

    fn step(
        &mut self,
        plow: &mut Plow,
        automatic: bool,
        reduced: bool,
        windows: &[effects_core::Window],
    ) -> Option<Frame> {
        let params = self.snow.params();
        let pass = plow.step(
            params.dt.into(),
            params.screen.map(f64::from),
            self.dock,
            automatic,
            reduced,
        );
        apply_plow(&self.scene, &mut self.snow, pass);
        let mut params = *self.snow.step(windows, &[]);
        params.count = 0;
        let initial = self.initial.take();
        assert!(self.target.present(|texture| self.scene.render(
            &self.queue,
            texture,
            &params,
            initial.as_slice()
        )));
        let done = self.queue.commandBuffer().unwrap();
        done.commit();
        done.waitUntilCompleted();
        pass
    }
}

#[test]
fn blade_carries_a_visible_bank_then_leaves_the_screen_and_the_snow_settles() {
    let mut capture =
        std::env::var_os("MISTLE_PLOW_FRAMES").map(|p| std::fs::File::create(p).unwrap());
    let fps = if capture.is_some() { 60 } else { 30 };
    let frames = fps * 20 / 3;
    let midpoint = fps * 3;
    let size = [600., 144.];
    let pile = std::array::from_fn(|i| {
        let x = i as f32;
        ((8. + (x * 0.31).cos() + 0.5 * (x * 0.08).sin()) * 256.) as u32
    });
    let mut stage = Stage::new(size, 2, fps, None, pile);
    let mut plow = Plow::default();
    plow.start(size, None);
    for i in 1..=frames {
        let pass = stage.step(&mut plow, false, false, &[]);
        if i != midpoint && i != frames && capture.is_none() {
            continue;
        }
        let (width, pixels) = stage.target.front_pixels();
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
            assert_eq!(stage.snow.params().plow_slot, effects_render::SLOTS as u32);
            assert_eq!(stage.scene.scooped(), 0);
        }
    }
}

#[test]
fn dock_pass_clears_the_snow_at_both_ends() {
    let mut capture =
        std::env::var_os("MISTLE_PLOW_DOCK_FRAMES").map(|p| std::fs::File::create(p).unwrap());
    if capture.is_none() {
        dock_pass(None, true);
    }
    dock_pass(capture.as_mut(), false);
}

fn dock_pass(mut capture: Option<&mut std::fs::File>, reduced: bool) {
    let (scale, fps) = if capture.is_some() { (2, 60) } else { (1, 15) };
    let size = [1512., 216.];
    let shelf = Rect::new(62., 131., 1388., 85.);
    let n = shelf.width as usize / 2;
    let mut pile = [0; COLS];
    for (i, h) in pile[..n].iter_mut().enumerate() {
        *h = (6 * 256).min((i + 1).min(n - i) as u32 * 128);
    }
    let mut stage = Stage::new(size, scale, fps, Some(shelf), pile);
    let mut plow = Plow::default();
    // Match the two-point gap above the Dock in the window capture.
    let window = (capture.is_some() && std::env::var_os("MISTLE_DOCK_WINDOW").is_some()).then_some(
        effects_core::Window {
            id: 1,
            frame: Rect::new(0., -600., size[0], 600. + shelf.y - 2.),
            seen: 0.,
        },
    );
    stage.snow.set_reduce_motion(reduced);
    let frames = if reduced { 11 } else { 13 } * fps;
    for i in 0..frames {
        // Leave half a second of undisturbed snow before the pass.
        if i == fps / 2 {
            plow.start(size, Some(shelf));
        }
        let pass = stage.step(&mut plow, false, reduced, window.as_slice());
        if i == frames / 2 {
            assert!(pass.unwrap().on_dock);
            assert_eq!(stage.snow.params().plow_slot, DOCK as u32);
        }
        let sample = i == 0 || i == frames - 1;
        // Sample 0.2 seconds into actual blade contact after the fir grows.
        let contact = if reduced { 0.2 } else { 0.92 };
        let entering = i + 1 == fps / 2 + (contact * fps as f64).round() as usize;
        if !sample && !entering && capture.is_none() {
            continue;
        }
        let (width, pixels) = stage.target.front_pixels();
        if let Some(file) = &mut capture {
            file.write_all(&pixels).unwrap();
        }
        if entering {
            // Above the six-point bed and beyond the lip, only moving snow is visible.
            let frame = pass.unwrap();
            let tip = frame.sweep.unwrap()[1].ceil() as usize;
            let peak = pixels
                .chunks_exact(4 * width)
                .take(122 * scale)
                .flat_map(|row| row.chunks_exact(4).skip((tip + 1) * scale).take(20 * scale))
                .map(|p| p[3])
                .max()
                .unwrap();
            assert_eq!(frame.stage.is_none(), reduced);
            let blade = (frame.pose.opacity * 255.).round() as u16;
            assert!(
                peak > 0 && u16::from(peak) <= blade + 1,
                "bank {peak}, blade {blade}"
            );
        }
        if sample {
            for x in [96, 1416] {
                let depth = (0..shelf.y as usize * scale)
                    .filter(|y| pixels[(y * width + x * scale) * 4 + 3] > 150)
                    .count();
                if i == 0 {
                    assert!(
                        (5 * scale..=7 * scale).contains(&depth),
                        "x={x}, bed={depth}px"
                    );
                } else {
                    assert!(depth <= 4 * scale, "x={x}, residual snow={depth}px");
                }
            }
        }
    }
    assert!(!plow.running());
    assert_eq!(stage.scene.scooped(), 0);
}
