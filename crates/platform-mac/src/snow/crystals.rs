//! Compare the actual Metal draw with the particles and deposits that produced it.
use super::*;
use crate::overlay::Target;
use effects_core::{DENSITIES, FlakeMode, FlakeSize, Rect, Window};
use effects_render::{DOCK, HEIGHT_BYTES, Snow};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLBuffer, MTLCreateSystemDefaultDevice};
use std::io::Write;

pub(super) struct Stage {
    pub scene: Scene,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    target: Target,
}

impl Stage {
    pub fn new(w: usize, h: usize, scale: usize) -> Self {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let size = CGSize::new((w * scale) as f64, (h * scale) as f64);
        Self {
            scene: Scene::new(&device),
            queue: device.newCommandQueue().unwrap(),
            target: Target::new(&device, size, scale as f64),
        }
    }

    pub fn draw(&self, p: &Params) {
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

    pub fn read(&self, src: &Buffer, bytes: usize) -> Vec<u8> {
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
    let particles: [[f32; 10]; 10] = std::array::from_fn(|i| {
        [
            16. + i as f32 * 32.,
            16.,
            0.,
            0.,
            0.93,
            2.,
            0.,
            f32::from_bits(seeds[i]),
            0.,
            0.,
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

#[test]
fn clock_wrap_and_30_day_uptime_keep_particles_crystals_and_clumps_smooth() {
    use effects_render::{CLOCK_PERIOD, DEBRIS, MAX_PARTICLES};

    let read_particles = |stage: &Stage, start: usize, count: usize| -> Vec<[f32; 10]> {
        let bytes = stage.read(&stage.scene.particles, (start + count) * PARTICLE_BYTES);
        bytes[start * PARTICLE_BYTES..]
            .chunks_exact(PARTICLE_BYTES)
            .map(|c| {
                std::array::from_fn(|k| {
                    f32::from_le_bytes(c[k * 4..(k + 1) * 4].try_into().unwrap())
                })
            })
            .collect()
    };

    // 1. Crystal rotation must be seamless across CLOCK_PERIOD (whole turns per period).
    let seeds = [89u32, 63, 126, 293, 129, 229, 492, 294, 328, 255];
    let row: [[f32; 10]; 10] = std::array::from_fn(|i| {
        [
            16. + i as f32 * 32.,
            16.,
            0.,
            0.,
            0.93,
            2.,
            0.,
            f32::from_bits(seeds[i]),
            0.,
            0.,
        ]
    });
    let stage = Stage::new(320, 32, 2);
    let mut snow = Snow::new(320., 32., DENSITIES[1].1, 30.);
    snow.set_flakes(FlakeMode::Rich, FlakeSize::Medium);
    stage.draw(snow.step(&[], &[]));
    let seed = |row: &[[f32; 10]; 10]| {
        let data = unsafe {
            stage
                .queue
                .device()
                .newBufferWithBytes_length_options(
                    NonNull::from(row).cast(),
                    size_of_val(row),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        stage.copy(&data, &stage.scene.particles, size_of_val(row));
    };
    seed(&row);
    let render_at = |t: f32| {
        let mut p = *snow.params();
        p.dt = 0.;
        p.count = seeds.len() as u32;
        p.crystal_time = t;
        stage.draw(&p);
        stage.target.front_pixels().1
    };
    let at_zero = render_at(0.0);
    let at_wrap = render_at(CLOCK_PERIOD as f32);
    let max_diff = at_zero
        .iter()
        .zip(&at_wrap)
        .map(|(&a, &b)| a.abs_diff(b))
        .max()
        .unwrap_or(0);
    assert!(
        max_diff <= 1,
        "crystal popped across wrap: max channel diff {max_diff}"
    );

    // So must the sway of every flake, whatever its rate.
    let swaying = std::array::from_fn(|i| {
        let mut flake = row[i];
        flake[6] = i as f32 * 0.61 + 1. / 64.;
        flake
    });
    let sway_at = |t: f32| {
        seed(&swaying);
        let mut p = *snow.params();
        p.count = swaying.len() as u32;
        p.time = t;
        stage.draw(&p);
        read_particles(&stage, 0, swaying.len())
    };
    for (a, b) in sway_at(0.).iter().zip(&sway_at(CLOCK_PERIOD as f32)) {
        assert_eq!(a[7], b[7], "a flake was replaced");
        assert!((a[2] - b[2]).abs() < 0.01, "sway jumped: {a:?} {b:?}");
    }

    // 2. Compare fresh start, crossing the wrap, and 30 days of uptime on the GPU:
    // flakes stay finite and smooth, piles accumulate, and spilled clumps fly across
    // the wrap and end cleanly.
    let simulate = |start: f64| {
        let stage = Stage::new(600, 480, 1);
        let mut snow = Snow::new(600., 480., DENSITIES[3].1, 30.);
        snow.set_flakes(FlakeMode::Rich, FlakeSize::Medium);
        snow.set_clock_for_test(start);
        let win = [Window {
            id: 1,
            frame: Rect::new(100., 80., 300., 60.),
            seen: 0.,
        }];
        // Build snow on window 1 for 57 frames, seed a 4 pt pile on slot 1 at frame 56 so
        // closing window 1 at frame 57 (0.1 s before the wrap when start = CLOCK_PERIOD - 2.0)
        // tosses real clumps across the wrap, then run 135 more frames (past DEBRIS_LIFE = 4 s).
        let pile = [4u32 * 256; COLS];
        let pile_buf = unsafe {
            stage
                .queue
                .device()
                .newBufferWithBytes_length_options(
                    NonNull::from(&pile).cast(),
                    size_of_val(&pile),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        let mut prev_flakes: Vec<[f32; 10]> = Vec::new();
        let mut max_vel_jump = 0.0_f32;
        let mut saw_clumps_after_wrap = false;
        for f in 0..192 {
            if f == 57 {
                let commands = stage.queue.commandBuffer().unwrap();
                let blit = commands.blitCommandEncoder().unwrap();
                unsafe {
                    blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                        &pile_buf,
                        0,
                        &stage.scene.piles(),
                        COLS * 4,
                        COLS * 4,
                    );
                }
                blit.endEncoding();
                commands.commit();
                commands.waitUntilCompleted();
            }
            let p = if f < 57 {
                *snow.step(&win, &[])
            } else {
                *snow.step(&[], &[])
            };
            stage.draw(&p);
            let flakes = read_particles(&stage, 0, p.count as usize);
            for (k, fl) in flakes.iter().enumerate() {
                assert!(
                    fl[..7].iter().all(|v| v.is_finite()),
                    "non-finite flake {k} at frame {f} (start {start}): {fl:?}"
                );
                if f == 61 && !prev_flakes.is_empty() {
                    // Right across the wrap (frame 60 -> 61): only non-respawned flakes.
                    let old = prev_flakes[k];
                    if (fl[1] - old[1]).abs() < 10.0 && fl[7].to_bits() == old[7].to_bits() {
                        let dv = (fl[2] - old[2]).hypot(fl[3] - old[3]);
                        max_vel_jump = max_vel_jump.max(dv);
                    }
                }
            }
            if f == 60 {
                prev_flakes = flakes;
            }
            if f == 62 {
                let debris = read_particles(&stage, MAX_PARTICLES, DEBRIS);
                saw_clumps_after_wrap = debris
                    .iter()
                    .any(|d| d[5] > 0.0 && d[6] > 0.0 && d[6] < 4.0);
                for d in &debris {
                    assert!(d[..7].iter().all(|v| v.is_finite()));
                }
            }
        }
        assert_eq!(snow.params().debris, 0);
        let debris = read_particles(&stage, MAX_PARTICLES, DEBRIS);
        assert!(
            debris.iter().all(|d| d[5] == 0.0),
            "clump survived past DEBRIS_LIFE (start {start})"
        );
        let piles = stage.read(&stage.scene.piles(), HEIGHT_BYTES);
        let floor_sum: u64 = piles[..COLS * 4]
            .chunks_exact(4)
            .map(|c| u64::from(u32::from_le_bytes(c.try_into().unwrap())))
            .sum();
        assert!(floor_sum > 0, "no floor snow accumulated (start {start})");
        (max_vel_jump, saw_clumps_after_wrap, floor_sum)
    };

    let (fresh_dv, fresh_clumps, fresh_floor) = simulate(0.0);
    let (wrap_dv, wrap_clumps, wrap_floor) = simulate(CLOCK_PERIOD - 2.0);
    let (late_dv, late_clumps, late_floor) = simulate(30.0 * 86_400.0);
    assert!(fresh_clumps && wrap_clumps && late_clumps);
    assert!(
        wrap_dv < 6.0 && late_dv < 6.0,
        "velocity jumped: fresh={fresh_dv}, wrap={wrap_dv}, 30d={late_dv}"
    );
    let ratio = |a: u64, b: u64| a as f64 / b as f64;
    assert!(
        (0.75..=1.25).contains(&ratio(wrap_floor, fresh_floor)),
        "wrap floor {wrap_floor} vs fresh {fresh_floor}"
    );
    assert!(
        (0.75..=1.25).contains(&ratio(late_floor, fresh_floor)),
        "30-day floor {late_floor} vs fresh {fresh_floor}"
    );

    // 3. A clump high above the screen expires by age (DEBRIS_LIFE) right across the wrap.
    let stage = Stage::new(600, 480, 1);
    let mut snow = Snow::new(600., 480., DENSITIES[0].1, 30.);
    snow.set_clock_for_test(CLOCK_PERIOD - 1.0);
    let win = [Window {
        id: 1,
        frame: Rect::new(100., 80., 300., 60.),
        seen: 0.,
    }];
    stage.draw(snow.step(&win, &[]));
    // Close window to enable params.debris for DEBRIS_LIFE across the wrap.
    let p = *snow.step(&[], &[]);
    assert_eq!(p.debris, 150);
    stage.draw(&p);
    // Seed clump 0 high enough that gravity cannot bring it on-screen within 4 s.
    let high_clump: [f32; 10] = [300.0, -20_000.0, 0.0, 0.0, 0.5, 2.0, 0.0, 0.0, 0.0, 0.0];
    let clump_buf = unsafe {
        stage
            .queue
            .device()
            .newBufferWithBytes_length_options(
                NonNull::from(&high_clump).cast(),
                PARTICLE_BYTES,
                MTLResourceOptions::StorageModeShared,
            )
            .unwrap()
    };
    let commands = stage.queue.commandBuffer().unwrap();
    let blit = commands.blitCommandEncoder().unwrap();
    unsafe {
        blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
            &clump_buf,
            0,
            &stage.scene.particles,
            MAX_PARTICLES * PARTICLE_BYTES,
            PARTICLE_BYTES,
        );
    }
    blit.endEncoding();
    commands.commit();
    commands.waitUntilCompleted();
    // Run 60 frames (2.0 s, crossing the wrap at 1.0 s): clump must still be alive.
    for _ in 0..60 {
        stage.draw(snow.step(&[], &[]));
    }
    let mid = read_particles(&stage, MAX_PARTICLES, 1)[0];
    assert!(mid[5] > 0.0 && mid[6] > 1.9 && mid[6] < 2.1, "mid: {mid:?}");
    // Past DEBRIS_LIFE = 4.0 s: clump must expire and clear size to 0 before clumps stop running.
    for _ in 0..65 {
        stage.draw(snow.step(&[], &[]));
    }
    assert_eq!(snow.params().debris, 0);
    let expired = read_particles(&stage, MAX_PARTICLES, 1)[0];
    assert_eq!(
        expired[5], 0.0,
        "clump did not expire across wrap: {expired:?}"
    );
}
