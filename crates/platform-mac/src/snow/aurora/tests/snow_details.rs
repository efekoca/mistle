use super::{Canvas, PERIODS, UNIFORM_FLOATS, params};

// The first four lamps translate with the bridge. The last two only exist
// in the separate forest clearings of the 21:9 painting.
const LAMPS: [(f32, f32, f32); 6] = [
    (1440., 1164., 126.),
    (2120., 1164., 126.),
    (1039., 1377., 103.),
    (2561., 1367., 103.),
    (393., 1412., 93.),
    (4667., 1404., 93.),
];

#[test]
fn only_the_foreground_rim_and_painted_lantern_halos_change() {
    for (w, h, top) in [(3840., 2160., 0.), (3840., 2400., 144.), (5120., 2160., 0.)] {
        let scale: f32 = w / 1152.;
        let canvas = Canvas::new(1152, (h / scale).round() as usize);
        let mut lamps = LAMPS;
        let count = if w == 5120. {
            for lamp in &mut lamps[..4] {
                lamp.0 += 640.;
            }
            6
        } else {
            4
        };
        for scene in [1., 3.] {
            for (time, strength, level) in [(0., 0., 1), (2., 0.75, 1), (0., 1., 2), (6., 1., 2)] {
                let mut p = params([0., 0., w, h], [w, h], time, strength, level);
                p[10] = scene;
                p[11] = 1.;
                let base = canvas.draw(p);
                let extra = canvas.draw_with_details(p);
                if strength == 0. {
                    assert!(base == extra);
                    continue;
                }
                let mut lit = [0; 6];
                let mut yellow = [0; 6];
                let mut powder = 0;
                for (n, (before, after)) in
                    base.chunks_exact(4).zip(extra.chunks_exact(4)).enumerate()
                {
                    if before == after {
                        continue;
                    }
                    let [b, g, r, a]: [u8; 4] = after.try_into().unwrap();
                    let x = (n % 1152) as f32 * scale + scale * 0.5;
                    let y = (n / 1152) as f32 * scale + scale * 0.5 - top;
                    if scene == 1. {
                        // Envelope of the two painted facets below the fence.
                        let u = x * 3840. / w;
                        let crest = 1636. + 0.145 * (u - 1100.).max(0.);
                        assert!(
                            (640.0..1760.).contains(&u) && (-62.0..16.).contains(&(y - crest)),
                            "{w}×{h}: stray powder at {x},{y}"
                        );
                        assert_eq!(before, [0; 4]);
                        assert!(r <= g && g <= b && b == a);
                        powder += usize::from(a >= 8);
                    } else {
                        let j = lamps[..count]
                            .iter()
                            .position(|&(cx, cy, radius)| (x - cx).hypot(y - cy) <= radius)
                            .unwrap_or_else(|| panic!("{w}×{h}: stray crystal at {x},{y}"));
                        assert!(b <= g && g <= r && r == a);
                        lit[j] += 1;
                        yellow[j] = yellow[j].max((g - b).saturating_sub(before[1] - before[0]));
                    }
                }
                if scene == 1. {
                    assert!((70..1400).contains(&powder), "{w}×{h}: {powder} pixels");
                } else {
                    for j in 0..count {
                        assert!(
                            (3..45).contains(&lit[j]) && yellow[j] >= 8,
                            "{w}×{h}, lamp {j}: {lit:?}, yellow {yellow:?}"
                        );
                    }
                }
            }
        }
    }
}

fn added_alpha(canvas: &Canvas, p: [f32; UNIFORM_FLOATS]) -> Vec<u8> {
    let base = canvas.draw(p);
    let extra = canvas.draw_with_details(p);
    extra
        .chunks_exact(4)
        .zip(base.chunks_exact(4))
        .map(|(a, b)| a[3] - b[3])
        .collect()
}

#[test]
fn powder_lifts_in_low_patches_and_travels_to_the_right() {
    let canvas = Canvas::new(500, 100);
    let draw = |time, wind| {
        let mut p = params([600., 1550., 1000., 200.], [3840., 2160.], time, 1., 1);
        p[10] = 1.;
        p[11] = wind;
        added_alpha(&canvas, p)
    };
    // Project onto the horizontal axis to follow the gust down the slope.
    let columns = |frame: &[u8]| {
        let mut sums = [0usize; 500];
        for (n, &a) in frame.iter().enumerate() {
            sums[n % 500] += usize::from(a);
        }
        sums
    };
    let mut right = 0;
    let mut left = 0;
    for time in [0., 3., 6., 9., 12.] {
        let frame = draw(time, 0.5);
        let now = columns(&frame);
        let next = columns(&draw(time + 1., 0.5));
        let mut raised = 0;
        for x in 25..475 {
            right += now[x].abs_diff(next[x + 25]);
            left += now[x].abs_diff(next[x - 25]);
            let thickness = frame[x..].iter().step_by(500).filter(|&&v| v >= 10).count();
            assert!(thickness <= 24, "{thickness} rows of powder at {x}");
            // At half scale a developed fold covers at least 16 drawing units.
            raised += usize::from(thickness >= 8);
        }
        assert!((20..240).contains(&raised), "{raised} columns at {time}s");
    }
    assert!(right * 3 < left * 2, "right {right}, left {left}");

    let centre = |wind| {
        let sums = columns(&draw(0., wind));
        sums.iter().enumerate().map(|(x, a)| x * a).sum::<usize>() / sums.iter().sum::<usize>()
    };
    assert!(centre(1.) > centre(0.) + 10);
}

#[test]
fn a_crystal_falls_at_constant_speed_and_brightens_near_the_glass() {
    // Follow a single flake just east of the left bridge lantern. At Natural
    // it traverses a 252-unit halo in seven seconds, or 45 units per sample.
    let canvas = Canvas::new(256, 256);
    let mut energy = [0usize; 5];
    let mut last = 0.;
    for (step, sum) in energy.iter_mut().enumerate() {
        let mut p = params(
            [1312., 1036., 256., 256.],
            [3840., 2160.],
            1.25 * step as f32,
            1.,
            1,
        );
        p[10] = 3.;
        let alpha = added_alpha(&canvas, p);
        let mut moment = 0;
        let mut area = 0;
        let start = 26 + 45 * step;
        for y in start..start + 24 {
            for &a in &alpha[y * 256 + 150..y * 256 + 180] {
                *sum += usize::from(a);
                moment += y * usize::from(a);
                area += usize::from(a > 0);
            }
        }
        assert!((6..=26).contains(&area), "crystal covers {area} pixels");
        let centre = moment as f32 / *sum as f32;
        if step > 0 {
            assert!((centre - last - 45.).abs() < 0.4, "{last} to {centre}");
        }
        last = centre;
    }
    assert!(energy[2] > 2 * energy[0].max(energy[4]), "{energy:?}");
}

#[test]
fn both_loops_close_smoothly_and_motion_grows_with_level_at_dusk() {
    let canvas = Canvas::new(600, 240);
    for scene in [1., 3.] {
        let mut previous = 0;
        for (level, period) in PERIODS.into_iter().enumerate() {
            let mut p = params([720., 960., 2000., 800.], [3840., 2160.], 0., 0.75, level);
            p[10] = scene;
            p[11] = 0.5;
            let start = added_alpha(&canvas, p);
            p[9] = 20.;
            assert!(start == added_alpha(&canvas, p));
            p[9] = 19.999;
            let adjacent = added_alpha(&canvas, p);
            assert!(start.iter().zip(adjacent).all(|(&a, b)| a.abs_diff(b) <= 5));
            p[9] = 20. / period;
            let next = added_alpha(&canvas, p);
            let delta: usize = start
                .iter()
                .zip(next)
                .map(|(&a, b)| usize::from(a.abs_diff(b)))
                .sum();
            assert!(
                delta > previous * 5 / 4 && delta > 500,
                "scene {scene}, level {level}: {delta} after {previous}"
            );
            previous = delta;
        }
    }
}
