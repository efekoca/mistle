//! Compare the actual Metal draw with the particles and deposits that produced it.
use super::*;
use crate::overlay::Target;
use effects_core::{DENSITIES, FlakeMode, FlakeSize, Rect, Window};
use effects_render::{DOCK, HEIGHT_BYTES, Snow};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLBuffer, MTLCreateSystemDefaultDevice};
use std::io::Write;

struct Stage {
    scene: Scene,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
}

impl Stage {
    fn new(w: usize, h: usize, scale: usize) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let size = CGSize::new((w * scale) as f64, (h * scale) as f64);
        Self {
            scene: Scene::new(&device),
            queue: device.newCommandQueue().unwrap(),
            target: Target::new(&device, size, scale as f64),
        }
    }

    fn draw(&self, p: &Params) {
        assert!(
            self.target
                .present(|t| self.scene.render(&self.queue, t, p, &[]))
        );
        let done = self.queue.commandBuffer().unwrap();
        done.commit();
        done.waitUntilCompleted();
    }

    fn copy(&self, src: &Buffer, dst: &Buffer, bytes: usize) {
        assert!(bytes <= src.length() && bytes <= dst.length());
        let commands = self.queue.commandBuffer().unwrap();
        let blit = commands.blitCommandEncoder().unwrap();
        unsafe {
            blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(src, 0, dst, 0, bytes)
        }
        blit.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
    }

    fn read(&self, src: &Buffer, bytes: usize) -> Vec<u8> {
        let out = self
            .queue
            .device()
            .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
            .unwrap();
        self.copy(src, &out, bytes);
        unsafe { std::slice::from_raw_parts(out.contents().cast::<u8>().as_ptr(), bytes).to_vec() }
    }
}

#[test]
fn switching_style_keeps_every_particle_and_every_pile() {
    let run = |switch: bool| {
        let stage = Stage::new(600, 240, 1);
        let mut snow = Snow::new(600., 240., DENSITIES[0].1, 30.);
        snow.set_flakes(FlakeMode::Natural, FlakeSize::Small);
        snow.set_dock(Some(Rect::new(150., 194., 300., 46.)));
        let windows = [Window {
            id: 1,
            frame: Rect::new(50., 84., 350., 70.),
            seen: 0.,
        }];
        for i in 0..180 {
            if switch && i == 20 {
                snow.set_flakes(FlakeMode::Subtle, FlakeSize::Small);
            }
            if switch && i == 90 {
                snow.set_flakes(FlakeMode::Rich, FlakeSize::Medium);
            }
            let p = snow.step(&windows, &[]);
            assert_eq!(p.count, 140);
            stage.draw(p);
        }
        let piles = stage.read(&stage.scene.piles(), HEIGHT_BYTES);
        for slot in [0, 1, DOCK] {
            let row = &piles[slot * COLS * 4..(slot + 1) * COLS * 4];
            assert!(row.iter().any(|&b| b != 0), "no snow on surface {slot}");
        }
        let particles = stage.read(&stage.scene.particles, 140 * PARTICLE_BYTES);
        (particles, piles, stage.target.front_pixels().1)
    };
    let (particles, piles, plain) = run(false);
    let (changed, deposits, mixed) = run(true);
    assert!(particles == changed, "particle trajectories changed");
    assert!(piles == deposits, "a deposit changed");
    assert!(plain != mixed);
}

#[test]
fn all_ten_crystals_have_distinct_coverage_on_each_display_scale() {
    // For successive particle indices these seeds select the ten accent slices in order.
    let seeds = [89, 63, 126, 293, 129, 229, 492, 294, 328, 255];
    let particles: [[f32; 8]; 10] = std::array::from_fn(|i| {
        [
            16. + i as f32 * 32.,
            16.,
            0.,
            0.,
            0.93,
            2.,
            0.,
            f32::from_bits(seeds[i]),
        ]
    });
    let bytes = size_of_val(&particles);
    assert_eq!(bytes, seeds.len() * PARTICLE_BYTES);
    for scale in 1..=3 {
        let stage = Stage::new(320, 32, scale);
        let mut snow = Snow::new(320., 32., DENSITIES[1].1, 30.);
        stage.draw(snow.step(&[], &[]));
        let data = unsafe {
            stage
                .queue
                .device()
                .newBufferWithBytes_length_options(
                    NonNull::from(&particles).cast(),
                    bytes,
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        stage.copy(&data, &stage.scene.particles, bytes);
        let mut row = |mode, size, time| {
            snow.set_flakes(mode, size);
            let mut p = *snow.params();
            p.dt = 0.;
            p.count = seeds.len() as u32;
            p.crystal_time = time;
            stage.draw(&p);
            let (width, pixels) = stage.target.front_pixels();
            let mut coverage = [0u32; 10];
            for (i, px) in pixels.chunks_exact(4).enumerate() {
                assert!(px[..3].iter().all(|&c| c <= px[3]));
                coverage[i % width / (32 * scale)] += u32::from(px[3]);
            }
            (coverage, pixels)
        };
        let natural = row(FlakeMode::Natural, FlakeSize::Small, 0.);
        assert!(natural == row(FlakeMode::Natural, FlakeSize::Medium, 1.));
        let (small, _) = row(FlakeMode::Rich, FlakeSize::Small, 0.);
        let (medium, pixels) = row(FlakeMode::Rich, FlakeSize::Medium, 0.);
        assert!(pixels != row(FlakeMode::Rich, FlakeSize::Medium, 1.).1);
        for (i, (&s, m)) in small.iter().zip(medium).enumerate() {
            let ratio = m as f32 / s as f32;
            assert!(
                (1.42..1.85).contains(&ratio),
                "{scale}x #{i}: ratio {ratio}"
            );
            assert!(s > 3 * natural.0[i]);
            assert!(!medium[..i].contains(&m), "duplicate crystal {i}");
        }
    }
}

#[test]
fn a_retina_screen_at_each_snowflake_setting() {
    use FlakeMode::*;
    use FlakeSize::*;
    let mut movie =
        std::env::var_os("MISTLE_FLAKE_FRAMES").map(|path| std::fs::File::create(path).unwrap());
    let frames = if movie.is_some() { 120 } else { 1 };
    // Replay the same four seconds for each choice so only the drawing changes.
    let counts = [
        (Natural, Small, 1),
        (Subtle, Small, 1),
        (Rich, Small, 1),
        (Rich, Medium, 1),
        (Subtle, Small, 0),
    ]
    .map(|(mode, size, density)| {
        let stage = Stage::new(1440, 810, 2);
        let mut snow = Snow::new(1440., 810., DENSITIES[density].1, 30.);
        snow.set_flakes(mode, size);
        let mut count = 0;
        for frame in 0..frames {
            stage.draw(snow.step(&[], &[]));
            let (width, pixels) = stage.target.front_pixels();
            if frame == 0 {
                // Discs are neutral. Count cool highlights away from the floor.
                count = pixels[..width * 1600 * 4]
                    .chunks_exact(4)
                    .filter(|px| px[0].saturating_sub(px[2]) > 2)
                    .count();
            }
            if let Some(out) = &mut movie {
                out.write_all(&pixels).unwrap();
            }
        }
        count
    });
    let [plain, subtle, rich, medium, sparse] = counts;
    assert_eq!(plain, 0);
    assert!(
        0 < sparse && sparse < subtle && subtle < rich && rich < medium,
        "{counts:?}"
    );
}
