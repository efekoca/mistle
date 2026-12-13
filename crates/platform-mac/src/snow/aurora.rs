//! Wallpaper motion has its own surface and no simulation state.

use super::*;

impl Scene {
    /// Visible HEIC rect, full size, lamp seconds, strength, motion level,
    /// motion seconds, scene and wind (see Aurora in aurora.wgsl).
    pub(crate) fn draw_motion(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        mut params: [f32; 12],
        detail_mix: f32,
        active: impl FnOnce() -> bool,
    ) -> bool {
        let commands = queue.commandBuffer().expect("command buffer");
        let enc = transparent_pass(&commands, target);
        let (pipeline, vertices, strips) = if params[10] == 0.0 {
            // At dawn only the lighthouse remains.
            (
                &self.aurora,
                2 * (64 + 1),
                if params[7] > 0.0 { 5 } else { 1 },
            )
        } else if params[10] == 3.0 && params[4] == 5120.0 {
            // Lantern Bridge has two extra lights in the ultrawide drawing.
            (&self.cozy, 4, 18)
        } else {
            (&self.cozy, 4, 16)
        };
        enc.setRenderPipelineState(pipeline);
        let bind = |values: &[f32; 12]| {
            let bytes = NonNull::from(values).cast::<c_void>();
            unsafe {
                enc.setVertexBytes_length_atIndex(bytes, size_of_val(values), 7);
                enc.setFragmentBytes_length_atIndex(bytes, size_of_val(values), 7);
            }
        };
        bind(&params);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                vertices,
                strips,
            );
        }
        // Draw into the same surface. Only the short crossfade needs a second set of uniforms.
        if detail_mix > 0.0 && params[7] > 0.0 {
            let (detail, count) = if params[10] == 0.0 || params[10] == 2.0 {
                (&self.water_detail, 16)
            } else {
                (&self.snow_detail, 48)
            };
            enc.setRenderPipelineState(detail);
            if detail_mix < 1.0 {
                params[7] *= detail_mix;
                bind(&params);
            }
            unsafe {
                enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    count,
                );
            }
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
    use effects_core::DENSITIES;
    use effects_render::Snow;
    use objc2_core_foundation::CGSize;
    use objc2_metal::MTLCreateSystemDefaultDevice;

    mod cozy;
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
            let snow = Snow::new(width as f32, height as f32, DENSITIES[0].1, 30.0);
            let scene = Scene::new(&device, &queue, snow.params());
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

        fn draw(&self, params: [f32; 12]) -> Vec<u8> {
            self.draw_mix(params, 0.)
        }

        fn draw_with_details(&self, params: [f32; 12]) -> Vec<u8> {
            self.draw_mix(params, 1.)
        }

        fn draw_mix(&self, params: [f32; 12], mix: f32) -> Vec<u8> {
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
    ) -> [f32; 12] {
        let period = PERIODS[level];
        let lamp = time.rem_euclid(7.);
        let curtain = time.rem_euclid(period) * (20. / period);
        [
            x,
            y,
            w,
            h,
            width,
            height,
            lamp,
            strength,
            level as f32,
            curtain,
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
    fn dawn_breathes_only_in_the_cropped_lens_on_each_heic() {
        let meta: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../assets/art/wallpapers/winter/aurora-fjord/scene-meta.json"
        ))
        .unwrap();
        let canvas = Canvas::new(201, 201);
        for (name, w, h) in [
            ("landscape", 3840., 2160.),
            ("laptop", 3840., 2400.),
            ("ultrawide", 5120., 2160.),
        ] {
            let lens = &meta["lighthouse"][name];
            let x = lens["x"].as_f64().unwrap() * w;
            let y = lens["y"].as_f64().unwrap() * h;
            let radius = lens["radius"].as_f64().unwrap() * h;
            let draw = |t, level| {
                canvas.draw(params(
                    [x as f32 - 100.5, y as f32 - 100.5, 201., 201.],
                    [w as f32, h as f32],
                    t,
                    0.,
                    level,
                ))
            };
            let peak = draw(0., 0);
            let centre = (100 * 201 + 100) * 4;
            let [b, g, r, a]: [u8; 4] = peak[centre..centre + 4].try_into().unwrap();
            assert!(b < g && g < r && r == a && (19..=21).contains(&a));
            for (n, pixel) in peak.chunks_exact(4).enumerate() {
                let distance = ((n % 201) as f64 - 100.).hypot((n / 201) as f64 - 100.);
                if distance >= radius {
                    assert_eq!(pixel, [0; 4]);
                }
            }
            assert!((9..=11).contains(&peak[centre + 40 * 4 + 3]));
            let low = draw(3.5, 0);
            assert!(low[centre + 3] < 4);
            for level in 0..3 {
                assert!(low == draw(3.5, level));
                assert!(peak == draw(7., level));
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
                    let pixels = canvas.draw(params(
                        [0., 0., w, h],
                        [w, h],
                        phase * period,
                        strength,
                        level,
                    ));
                    let mut sky = 0;
                    let mut water = 0;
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
                            (780..=1093, 948..=1110) => assert!(a <= 21),
                            (1430..=1900, 1400..=1720) => water = water.max(a),
                            _ => panic!("unexpected light at {x}, {y}"),
                        }
                    }
                    assert!(total < pixels.len() / 2, "mean alpha above 2/255");
                    if strength == 0. {
                        assert_eq!((sky, water), (0, 0));
                    } else {
                        let peak = [67.0..=98.0, 76.0..=122.0, 90.0..=146.0];
                        assert!(
                            peak[level].contains(&(f32::from(sky) / strength)),
                            "level {level}, sky {sky}, strength {strength}"
                        );
                        assert!((1..=9).contains(&water), "level {level}, water {water}");
                    }
                }
            }
        }
    }

    // A 1512 × 982 desktop filled by the laptop HEIC at 21:15.
    fn dusk(time: f32, level: usize) -> [f32; 12] {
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
                        .all(|(&a, b)| a.abs_diff(b) <= max_jump),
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
            assert!(first == canvas.draw(values));
            values[6] = 3.5;
            let low = canvas.draw(values);
            let lamp = 960 * 235 * 4..960 * 280 * 4;
            assert!(first[..lamp.start] == low[..lamp.start]);
            assert!(first[lamp.end..] == low[lamp.end..]);
            assert!(first[lamp.clone()] != low[lamp]);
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
        for t in [1. / 12., 140. - 1. / 15.] {
            let adjacent = canvas.draw(params(t));
            assert!(first.iter().zip(adjacent).all(|(&a, b)| a.abs_diff(b) <= 8));
        }
        let sky = 960 * 210 * 4;
        let later = canvas.draw(params(5.));
        let changed = first[..sky]
            .chunks_exact(4)
            .zip(later.chunks_exact(4))
            .filter(|(a, b)| a[3].abs_diff(b[3]) >= 4)
            .count();
        assert!(changed > 5000);
        let looped = canvas.draw(params(20.));
        let water = 960 * 350 * 4;
        assert!(first[..sky] == looped[..sky]);
        assert!(first[water..] == looped[water..]);
        assert!(first == canvas.draw(params(140.)));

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
