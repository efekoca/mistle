//! Wallpaper motion has its own surface and no simulation state.

use super::*;
use effects_core::wallpaper::motion::UNIFORM_FLOATS;
use effects_core::wallpaper::skein;

impl Scene {
    /// Visible HEIC rect, full size, lighthouse flash envelope, strength, motion level,
    /// motion seconds, scene, wind and the lanes of air.wgsl (see Aurora in aurora.wgsl).
    pub(crate) fn draw_motion(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        mut params: [f32; UNIFORM_FLOATS],
        detail_mix: f32,
        active: impl FnOnce() -> bool,
    ) -> bool {
        let Some(commands) = queue.commandBuffer() else {
            return false;
        };
        let Some(enc) = transparent_pass(&commands, target) else {
            return false;
        };
        let bind = |values: &[f32; UNIFORM_FLOATS]| {
            let bytes = NonNull::from(values).cast::<c_void>();
            unsafe {
                enc.setVertexBytes_length_atIndex(bytes, size_of_val(values), 7);
                enc.setFragmentBytes_length_atIndex(bytes, size_of_val(values), 7);
            }
        };
        let strips = |pipeline: &Render, vertices, count| {
            enc.setRenderPipelineState(pipeline);
            unsafe {
                enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    vertices,
                    count,
                );
            }
        };
        let lit = params[7] > 0.0;
        bind(&params);
        strips(&self.air, 4, 126);
        match params[10] {
            // Strips: 0 lantern flash, 1..4 aurora curtains + reflection, 5 water shimmer.
            0.0 if lit => strips(&self.aurora, 2 * (64 + 1), 6),
            0.0 => {}
            // Lantern Bridge has two extra lights in the ultrawide drawing.
            3.0 if params[4] == 5120.0 => strips(&self.cozy, 4, 18),
            _ => strips(&self.cozy, 4, 16),
        }
        // Draw into the same surface. Only the short crossfade needs a second set of uniforms.
        if detail_mix > 0.0 && lit {
            if detail_mix < 1.0 {
                params[7] *= detail_mix;
                bind(&params);
            }
            if params[10] == 0.0 || params[10] == 2.0 {
                strips(&self.water_detail, 4, 16);
            } else {
                strips(&self.snow_detail, 4, 48);
            }
        }
        enc.endEncoding();
        if !active() {
            return false;
        }
        commands.commit();
        #[cfg(test)]
        self.submissions.set(self.submissions.get() + 1);
        commands.waitUntilScheduled();
        true
    }

    /// The geese, on a strip of sky at the full resolution of the screen.
    pub(crate) fn draw_skein(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: [f32; skein::UNIFORM_FLOATS],
        active: impl FnOnce() -> bool,
    ) -> bool {
        let Some(commands) = queue.commandBuffer() else {
            return false;
        };
        let Some(enc) = transparent_pass(&commands, target) else {
            return false;
        };
        let bytes = NonNull::from(&params).cast::<c_void>();
        enc.setRenderPipelineState(&self.skein);
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of_val(&params), 7);
            enc.setFragmentBytes_length_atIndex(bytes, size_of_val(&params), 7);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                params[15] as usize,
            );
        }
        enc.endEncoding();
        if !active() {
            return false;
        }
        commands.commit();
        commands.waitUntilScheduled();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::Target;
    use effects_core::wallpaper::motion::{LIGHTHOUSE_PERIOD, lighthouse_flash};
    use objc2_core_foundation::CGSize;
    use objc2_metal::MTLCreateSystemDefaultDevice;

    mod air;
    mod cozy;
    mod film;
    mod skein;
    mod snow_details;
    mod water_details;

    struct Canvas {
        scene: Scene,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        target: Target,
    }

    impl Canvas {
        fn new(width: usize, height: usize) -> Self {
            let device = MTLCreateSystemDefaultDevice().unwrap();
            let queue = device.newCommandQueue().unwrap();
            let scene = Scene::new(&device);
            let target = Target::new(&device, CGSize::new(width as f64, height as f64), 1.0);
            Self {
                scene,
                queue,
                target,
            }
        }

        fn pixels(&self) -> Vec<u8> {
            let fence = self.queue.commandBuffer().unwrap();
            fence.commit();
            fence.waitUntilCompleted();
            self.target.front_pixels().1
        }

        fn draw(&self, params: [f32; UNIFORM_FLOATS]) -> Vec<u8> {
            self.draw_mix(params, 0.)
        }

        fn draw_with_details(&self, params: [f32; UNIFORM_FLOATS]) -> Vec<u8> {
            self.draw_mix(params, 1.)
        }

        fn draw_mix(&self, params: [f32; UNIFORM_FLOATS], mix: f32) -> Vec<u8> {
            assert!(self.target.present_if(|tex| self.scene.draw_motion(
                &self.queue,
                tex,
                params,
                mix,
                || true
            )));
            self.pixels()
        }
    }

    const PERIODS: [f32; 3] = [20., 14., 10.];

    fn params(
        [x, y, w, h]: [f32; 4],
        [width, height]: [f32; 2],
        time: f32,
        strength: f32,
        level: usize,
    ) -> [f32; UNIFORM_FLOATS] {
        let period = PERIODS[level];
        let beacon = lighthouse_flash(f64::from(time), false);
        let curtain = time.rem_euclid(period) * (20. / period);
        [
            x,
            y,
            w,
            h,
            width,
            height,
            beacon,
            strength,
            level as f32,
            curtain,
            0.,
            0.,
            0.,
            0.,
            0.,
            0.,
        ]
    }

    #[test]
    fn details_fade_separately_and_never_reach_dawn() {
        let canvas = Canvas::new(1152, 720);
        for code in 0..=3 {
            let mut sky = params([0., 0., 3840., 2400.], [3840., 2400.], 2., 1., 1);
            sky[10] = code as f32;
            sky[11] = 1. / 3.;
            let base = canvas.draw(sky);
            let energy = |mix| -> usize {
                canvas
                    .draw_mix(sky, mix)
                    .iter()
                    .zip(&base)
                    .map(|(a, b)| usize::from(a.abs_diff(*b)))
                    .sum()
            };
            let half = energy(0.5);
            let full = energy(1.);
            assert!(half > 0 && full > half, "scene {code}: {half} vs {full}");
            assert!(base == canvas.draw(sky));
            sky[7] = 0.;
            assert!(canvas.draw(sky) == canvas.draw_with_details(sky));
        }
    }

    #[test]
    fn lighthouse_flashes_in_the_lantern_halo_and_holds_steady_under_reduce_motion() {
        let meta: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../assets/art/wallpapers/winter/aurora-fjord/scene-meta.json"
        ))
        .unwrap();
        let canvas = Canvas::new(521, 441);
        for (name, w, h) in [
            ("landscape", 3840., 2160.),
            ("laptop", 3840., 2400.),
            ("ultrawide", 5120., 2160.),
        ] {
            let lens = &meta["lighthouse"][name];
            let x = lens["x"].as_f64().unwrap() * w;
            let y = lens["y"].as_f64().unwrap() * h;
            let draw = |t, level, reduced| {
                let mut p = params(
                    [x as f32 - 260.5, y as f32 - 220.5, 521., 441.],
                    [w as f32, h as f32],
                    t,
                    1.,
                    level,
                );
                p[6] = lighthouse_flash(f64::from(t), reduced);
                canvas.draw(p)
            };
            let peak = draw(0., 0, false);
            let centre = (220 * 521 + 260) * 4;
            let [b, g, r, a]: [u8; 4] = peak[centre..centre + 4].try_into().unwrap();
            assert!(
                b < g && g < r && r == a && (168..=179).contains(&a),
                "{name}: [{b},{g},{r},{a}]"
            );
            // Soft outer halo fades gently past the lantern glass without a harsh flare.
            let halo_a = peak[centre + 60 * 4 + 3];
            assert!(
                (34..=56).contains(&halo_a),
                "{name}: horizontal halo at r=60 is {halo_a}"
            );
            for (n, pixel) in peak.chunks_exact(4).enumerate() {
                let dx = (n % 521) as f64 - 260.;
                let dy = (n / 521) as f64 - 220.;
                if (dx / 197.).hypot(dy / 167.) >= 1.0 && (dx.abs() > 197. || dy.abs() > 167.) {
                    assert_eq!(pixel, [0; 4]);
                }
            }
            let low = draw(LIGHTHOUSE_PERIOD as f32 * 0.5, 0, false);
            assert!(low[centre + 3] <= 20, "{name}: trough {}", low[centre + 3]);
            assert_eq!(low[centre + 112 * 4 + 3], 0);
            for level in 0..3 {
                assert!(low == draw(LIGHTHOUSE_PERIOD as f32 * 0.5, level, false));
                assert!(peak == draw(LIGHTHOUSE_PERIOD as f32, level, false));
            }
            // Reduce Motion keeps a steady, gentle light with no flashing.
            let steady = draw(0., 1, true);
            let steady_a = steady[centre + 3];
            assert!(steady_a > low[centre + 3] && steady_a < peak[centre + 3]);
            for t in [0.5, 1.5, 3.0, 4.5, 6.0] {
                assert!(steady == draw(t, 1, true), "{name} at {t}s");
            }
        }
    }

    #[test]
    fn the_sky_and_its_reflection_stay_faint_and_clear_of_the_ridges() {
        for (width, height, left, top) in [
            (3840, 2160, 0, 0),
            (3840, 2400, 0, 144),
            (5120, 2160, 640, 0),
        ] {
            let canvas = Canvas::new(width / 4, height / 4);
            let (w, h) = (width as f32, height as f32);
            for (level, period) in PERIODS.into_iter().enumerate() {
                for (phase, strength) in [
                    (0., 1.),
                    (0.1875, 1.),
                    (0.375, 1.),
                    (0., 0.75),
                    (0., 0.),
                    (0.625, 0.75),
                    (0.75, 0.75),
                ] {
                    let t = phase * period;
                    let pixels = canvas.draw(params([0., 0., w, h], [w, h], t, strength, level));
                    let mut sky = 0;
                    let mut water = 0;
                    let mut shimmer = 0;
                    let mut total = 0usize;
                    for (n, px) in pixels.chunks_exact(4).enumerate() {
                        let a = px[3];
                        assert!(px[..3].iter().all(|&c| c <= a));
                        if a == 0 {
                            continue;
                        }
                        total += usize::from(a);
                        let x = 4 * (n % (width / 4)) + 2 - left;
                        let y = 4 * (n / (width / 4)) + 2 - top;
                        match (x, y) {
                            (735..=1900, 30..=810) | (1901..=2550, 30..=350) => sky = sky.max(a),
                            (668..=1208, 863..=1195) => assert!(a <= 184),
                            (775..=1101, 1490..=1682) => shimmer = shimmer.max(a),
                            (1430..=1900, 1400..=1720) => water = water.max(a),
                            _ => panic!("unexpected light at {x}, {y}"),
                        }
                    }
                    assert!(total < pixels.len() / 2, "mean alpha above 2/255");
                    if strength == 0. {
                        assert_eq!((sky, water, shimmer), (0, 0, 0));
                    } else {
                        let peak = [67.0..=98.0, 76.0..=122.0, 90.0..=146.0];
                        assert!(
                            peak[level].contains(&(f32::from(sky) / strength)),
                            "level {level}, sky {sky}, strength {strength}"
                        );
                        assert!((1..=9).contains(&water), "level {level}, water {water}");
                        if lighthouse_flash(f64::from(t), false) > 0.9 {
                            assert!(
                                (15..=54).contains(&shimmer),
                                "level {level}, shimmer {shimmer}, strength {strength}"
                            );
                        }
                    }
                }
            }
        }
    }

    // A 1512 × 982 desktop filled by the laptop HEIC at 21:15.
    fn dusk(time: f32, level: usize) -> [f32; UNIFORM_FLOATS] {
        let width = 1512. / 982. * 2400.;
        params(
            [(3840. - width) * 0.5, 0., width, 2400.],
            [3840., 2400.],
            time,
            0.75,
            level,
        )
    }

    #[derive(Default, Debug)]
    struct Travel {
        up: usize,
        down: usize,
        distance: usize,
        changed: usize,
    }

    fn travel(frame: &[u8], next: &[u8], background_green: u16) -> Travel {
        // Follow the lower edge of the green fold, away from the two returns.
        let alpha = |x: usize, y: usize| (y * 1152 + x) * 4 + 3;
        let hem = |frame: &[u8], x| (178..290).rev().find(|&y| frame[alpha(x, y)] >= 2).unwrap();
        // A moving transparency mask alone can disappear against the HEIC.
        let green = |p: &[u8], i: usize| {
            u16::from(p[i - 2]) + (255 - u16::from(p[i])) * background_green / 255
        };
        let mut travel = Travel::default();
        for x in 300..520 {
            let a = hem(frame, x);
            let b = hem(next, x);
            travel.distance += a.abs_diff(b);
            travel.up += usize::from(a >= b + 8);
            travel.down += usize::from(b >= a + 8);
            for y in 178..290 {
                let i = alpha(x, y);
                travel.changed += usize::from(green(frame, i).abs_diff(green(next, i)) >= 8);
            }
        }
        travel
    }

    #[test]
    fn the_main_curtain_travels_at_dusk() {
        let canvas = Canvas::new(1152, 749);
        let mut frame = canvas.draw(dusk(0., 0));
        for step in 1..=8 {
            let next = canvas.draw(dusk(step as f32 * 2.5, 0));
            let delta = travel(&frame, &next, 155);
            // Neighbouring parts must move in opposite directions, with a visible
            // change across the body of the fold as well as its faint edge.
            assert!(delta.up >= 40 && delta.down >= 40, "step {step}: {delta:?}");
            assert!(delta.changed >= 4000, "step {step}: {delta:?}");
            frame = next;
        }
    }

    #[test]
    fn stronger_folds_move_visibly_in_one_second_even_over_bright_dusk() {
        let canvas = Canvas::new(1152, 749);
        // Sample throughout each loop, including the fastest part of the wave.
        // Count green changes of 8/255 over a bright part of the laptop HEIC.
        for step in 0..8 {
            let phase = step as f32 / 8.;
            let start = phase * PERIODS[0];
            let mut previous = travel(
                &canvas.draw(dusk(start, 0)),
                &canvas.draw(dusk(start + 1., 0)),
                185,
            );
            for (level, min_travel, min_changed, max_jump) in [(1, 9, 1200, 12), (2, 17, 3400, 23)]
            {
                let draw = |time| canvas.draw(dusk(time, level));
                let t = phase * PERIODS[level];
                let frame = draw(t);
                let delta = travel(&frame, &draw(t + 1.), 185);
                assert!(
                    delta.up >= 50 && delta.down >= 50,
                    "level {level} at {t}s: {delta:?}"
                );
                assert!(
                    delta.distance >= 220 * min_travel
                        && delta.distance * 2 >= previous.distance * 3,
                    "level {level} at {t}s: {delta:?}"
                );
                assert!(
                    delta.changed >= min_changed && delta.changed > previous.changed,
                    "level {level} at {t}s: {delta:?}"
                );
                previous = delta;

                // One 15 Hz frame, including the step across the clock wrap.
                let adjacent = draw(t - 1. / 15.);
                assert!(
                    frame
                        .iter()
                        .zip(adjacent)
                        .all(|(&a, b)| a.abs_diff(b) <= max_jump.max(20)),
                    "jump at level {level}, {t}s"
                );
            }
        }
    }

    #[test]
    fn the_curtain_clock_and_fractional_level_are_independent_of_the_lamp() {
        let canvas = Canvas::new(960, 540);
        let landscape = |t, level| params([0., 0., 3840., 2160.], [3840., 2160.], t, 0.75, level);
        for level in 0..3 {
            let mut values = landscape(0., level);
            let first = canvas.draw(values);
            values[9] = 20.;
            // Intel Macs round the sine of a full turn a little differently.
            let looped = canvas.draw(values);
            let seam = (first.iter().zip(looped))
                .map(|(&a, b)| a.abs_diff(b))
                .max();
            assert!(seam <= Some(1), "level {level}: {seam:?}");
            values[9] = 0.;
            values[6] = lighthouse_flash(3.0, false);
            let low = canvas.draw(values);
            let sky = 960 * 204 * 4;
            let lamp = 960 * 207 * 4..960 * 308 * 4;
            let shimmer = 960 * 372 * 4..960 * 421 * 4;
            assert!(first[..sky] == low[..sky]);
            assert!(first[lamp.end..shimmer.start] == low[lamp.end..shimmer.start]);
            assert!(first[shimmer.end..] == low[shimmer.end..]);
            assert!(first[lamp.clone()] != low[lamp]);
            assert!(first[shimmer.clone()] != low[shimmer]);
        }

        let at = |amount| {
            let mut values = landscape(3., 1);
            values[8] = amount;
            canvas.draw(values)
        };
        for amount in [0.5, 1., 1.5] {
            let before = at(amount - 0.01);
            let after = at(amount + 0.01);
            assert!(before != after);
            assert!(before.iter().zip(after).all(|(&a, b)| a.abs_diff(b) <= 6));
        }
    }

    #[test]
    fn the_light_moves_smoothly_loops_and_can_be_cancelled_before_submission() {
        let canvas = Canvas::new(960, 540);
        let params = |t| params([0., 0., 3840., 2160.], [3840., 2160.], t, 1., 0);
        let first = canvas.draw(params(0.));
        for t in [1. / 15., 60. - 1. / 15.] {
            let adjacent = canvas.draw(params(t));
            assert!(
                first
                    .iter()
                    .zip(adjacent)
                    .all(|(&a, b)| a.abs_diff(b) <= 20)
            );
        }
        let sky = 960 * 204 * 4;
        let later = canvas.draw(params(5.));
        let changed = first[..sky]
            .chunks_exact(4)
            .zip(later.chunks_exact(4))
            .filter(|(a, b)| a[3].abs_diff(b[3]) >= 4)
            .count();
        assert!(changed > 5000);
        let looped = canvas.draw(params(20.));
        let aurora_water_start = 960 * 350 * 4;
        assert!(first[..sky] == looped[..sky]);
        // At t = 20 s the 6 s lighthouse cycle is at phase 2/6 (quiet), while the 20 s aurora loops.
        assert!(
            first[aurora_water_start..]
                .chunks_exact(4)
                .enumerate()
                .filter(|(n, _)| (n % 960) >= 357)
                .all(|(n, px)| px == &looped[aurora_water_start + n * 4..][..4])
        );
        // lcm(20, 6) = 60 s closes both clocks simultaneously.
        assert!(first == canvas.draw(params(60.)));

        // Reuse the very same texture so an accidental commit would overwrite the first frame.
        let scene = &canvas.scene;
        assert!(canvas.target.present_if(|tex| {
            assert!(scene.draw_motion(&canvas.queue, tex, params(0.), 0., || true));
            assert!(!scene.draw_motion(&canvas.queue, tex, params(5.), 1., || false));
            true
        }));
        assert!(first == canvas.pixels());
        assert_eq!(scene.current.get(), 0);
        assert!(scene.pending.take().is_none() && scene.last.borrow().is_none());
    }
}
