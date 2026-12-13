use super::{Canvas, PERIODS, params};

// Glass centres and maximum reach in the two original drawings.
fn lights(scene: u8, wide: bool) -> &'static [(usize, usize, usize)] {
    match (scene, wide) {
        (1, false) => &[
            (1794, 1484, 104),
            (2261, 1401, 76),
            (1213, 1432, 71),
            (1282, 1432, 66),
            (1250, 1348, 50),
            (1414, 1421, 53),
            (871, 1410, 46),
            (844, 1350, 29),
            (1611, 1363, 35),
            (1649, 1365, 33),
        ],
        (1, true) => &[
            (2278, 1484, 104),
            (2888, 1401, 76),
            (1556, 1438, 73),
            (1627, 1438, 69),
            (1594, 1351, 52),
            (1765, 1427, 55),
            (1228, 1418, 47),
            (1200, 1357, 30),
            (2054, 1362, 37),
            (2094, 1364, 35),
        ],
        (2, false) => &[(1563, 1494, 96), (1173, 1504, 55), (1093, 1445, 21)],
        (2, true) => &[(1892, 1494, 96), (1495, 1503, 56), (1414, 1443, 21)],
        (3, false) => &[
            (1440, 1164, 126),
            (2120, 1164, 126),
            (1039, 1377, 103),
            (2561, 1367, 103),
        ],
        (3, true) => &[
            (2080, 1164, 126),
            (2760, 1164, 126),
            (1679, 1377, 103),
            (3201, 1367, 103),
            (393, 1412, 94),
            (4667, 1404, 94),
        ],
        _ => unreachable!(),
    }
}

#[test]
fn only_the_painted_lights_flues_and_separate_reflections_are_lit() {
    for (w, h, top) in [(3840, 2160, 0), (3840, 2400, 144), (5120, 2160, 0)] {
        let wide = w == 5120;
        let canvas = Canvas::new(w / 4, h / 4);
        for scene in 1..=3 {
            let (width, height) = (w as f32, h as f32);
            let mut p = params([0., 0., width, height], [width, height], 0., 1., 2);
            p[10] = f32::from(scene);
            p[11] = 1.;
            let sites = lights(scene, wide);
            let dx = if wide {
                [0, 348, 329, 640][scene as usize]
            } else {
                0
            };
            for t in [0., 6., 13.] {
                p[9] = t;
                let pixels = canvas.draw(p);
                for &(x, y, _) in sites {
                    let i = ((y + top) / 4 * (w / 4) + x / 4) * 4;
                    let [b, g, r, a]: [u8; 4] = pixels[i..i + 4].try_into().unwrap();
                    assert!(b < g && g < r && r == a && a >= 18, "{scene}: {x},{y}");
                }
                let mut smoke = 0;
                let mut water = [0; 2];
                for (n, px) in pixels.chunks_exact(4).enumerate() {
                    let a = px[3];
                    if px == [0; 4] {
                        continue;
                    }
                    assert!(a <= 150 && px[..3].iter().all(|&c| c <= a));
                    let x = n % (w / 4) * 4 + 2;
                    let y = (n / (w / 4) * 4 + 2).checked_sub(top).unwrap();
                    if sites
                        .iter()
                        .any(|&(cx, cy, r)| x.abs_diff(cx).pow(2) + y.abs_diff(cy).pow(2) <= r * r)
                    {
                        continue;
                    }
                    match (scene, x.checked_sub(dx).unwrap(), y) {
                        (1, 1315..=1485, 1055..=1238) | (2, 1100..=1265, 1142..=1354) => {
                            assert_eq!(px[0], a);
                            smoke = smoke.max(a);
                        }
                        (2, 1500..=1615, 1601..=1730) | (3, 1465..=1650, 1556..=1675) => {
                            assert_eq!(px[2], a);
                            water[0] = water[0].max(a)
                        }
                        (3, 1790..=1980, 1556..=1675) => {
                            assert_eq!(px[2], a);
                            water[1] = water[1].max(a)
                        }
                        _ => panic!("scene {scene} at {w}×{h}: stray light at {x},{y}"),
                    }
                }
                assert_eq!(smoke > 35, scene != 3);
                assert_eq!(water[0] > 20, scene != 1);
                assert_eq!(water[1] > 20, scene == 3);
            }
            p[7] = 0.;
            assert!(canvas.draw(p).iter().all(|&c| c == 0));
        }
    }
}

#[test]
fn smoke_follows_the_flue_and_wind_bends_only_the_upper_plume() {
    let canvas = Canvas::new(200, 200);
    for (scene, x, y) in [(1., 1358.6, 1238.), (2., 1123.4, 1354.1)] {
        let mut p = params([x - 50., y - 180., 200., 200.], [3840., 2160.], 0., 1., 1);
        p[10] = scene;
        let draw = |wind| {
            let mut values = p;
            values[11] = wind;
            canvas.draw(values)
        };
        let centre = |frame: &[u8], rise: usize| {
            let row = &frame[(180 - rise) * 800..][..800];
            let mut sum = 0.;
            let mut moment = 0.;
            for (x, px) in row.chunks_exact(4).enumerate() {
                sum += f32::from(px[3]);
                moment += (x as f32 - 49.5) * f32::from(px[3]);
            }
            moment / sum
        };
        let still = draw(0.);
        let gust = draw(1.);
        for frame in [&still, &gust] {
            assert!(centre(frame, 8).abs() < 3.);
            assert!(frame[180 * 800..].iter().all(|&v| v == 0));
        }
        let shift = |frame: &[u8]| centre(frame, 120) - centre(&still, 120);
        assert!(shift(&gust) > 7.);
        assert!((shift(&draw(0.5)) - shift(&gust) * 0.5).abs() < 0.25);

        // A dense curl should reach a higher row a second later. Compare
        // peak opacity across each row to ignore lateral displacement.
        let peak = |frame: &[u8], rise: usize| {
            frame[(180 - rise) * 800..][..800]
                .chunks_exact(4)
                .map(|px| px[3])
                .max()
                .unwrap()
        };
        let (mut up, mut down) = (0u32, 0u32);
        let mut last = still;
        for t in 1..=14 {
            p[9] = t as f32 * 20. / 14.;
            let next = canvas.draw(p);
            let dense = peak(&last, 49);
            up += u32::from(dense.abs_diff(peak(&next, 72)));
            down += u32::from(dense.abs_diff(peak(&next, 26)));
            last = next;
        }
        assert!(up * 2 < down, "{scene}: up {up}, down {down}");
    }
}

#[test]
fn natural_lights_breathe_out_of_phase_and_every_reflection_moves() {
    let canvas = Canvas::new(600, 240);
    for scene in 1..=3 {
        let draw = |t| {
            let mut p = params([720., 960., 2000., 800.], [3840., 2160.], t, 0.75, 1);
            p[10] = f32::from(scene);
            canvas.draw(p)
        };
        let frames: Vec<_> = (0..14).map(|t| draw(t as f32)).collect();
        let mut peaks = Vec::new();
        for &(x, y, _) in lights(scene, false) {
            let index = (((y - 960) * 3 / 10) * 600 + (x - 720) * 3 / 10) * 4 + 3;
            let alpha: Vec<_> = frames.iter().map(|f| f[index]).collect();
            let high = alpha.iter().max().unwrap();
            assert!(
                high - alpha.iter().min().unwrap() > 35,
                "{x},{y}: {alpha:?}"
            );
            peaks.push(alpha.iter().position(|a| a == high).unwrap());
        }
        assert_ne!(peaks[0], peaks[1]);

        // Count red changes over a moderately bright amber background, below
        // the pier and separately on either side of the stream.
        let regions: &[_] = match scene {
            2 => &[(234..269, 192..232)],
            3 => &[(224..280, 179..215), (321..378, 179..215)],
            _ => &[],
        };
        let red = |px: &[u8]| u16::from(px[2]) + (255 - u16::from(px[3])) * 145 / 255;
        for pair in frames.windows(2) {
            for (cols, rows) in regions {
                let changed = rows
                    .clone()
                    .flat_map(|y| cols.clone().map(move |x| (y * 600 + x) * 4usize))
                    .filter(|&i| red(&pair[0][i..]).abs_diff(red(&pair[1][i..])) >= 6)
                    .count();
                assert!(changed >= 6, "scene {scene}, {cols:?}: {changed}");
            }
        }
    }
}

#[test]
fn dusk_motion_is_continuous_and_grows_with_level() {
    // Same texel density as a 1152-wide desktop, cropped around the action.
    let canvas = Canvas::new(600, 240);
    for scene in [1., 2., 3.] {
        let mut previous = 0;
        for (level, period) in PERIODS.into_iter().enumerate() {
            let mut p = params([720., 960., 2000., 800.], [3840., 2160.], 0., 0.75, level);
            p[10] = scene;
            p[11] = 0.5;
            let frame = canvas.draw(p);
            p[6] = 3.5;
            p[9] = 20.;
            assert!(frame == canvas.draw(p));
            p[9] -= 20. / period / 15.;
            let jump = frame
                .iter()
                .zip(canvas.draw(p))
                .map(|(&a, b)| a.abs_diff(b))
                .max()
                .unwrap();
            assert!(jump <= 20, "scene {scene}, level {level}, jump {jump}");
            p[9] = 20. / period;
            let next = canvas.draw(p);
            let delta: usize = frame
                .chunks_exact(4)
                .zip(next.chunks_exact(4))
                .map(|(a, b)| usize::from(a[3].abs_diff(b[3])))
                .sum();
            assert!(
                delta > previous * 3 / 2,
                "scene {scene}, level {level}, delta {delta} after {previous}"
            );
            previous = delta;
        }

        let at = |level| {
            let mut p = params([720., 960., 2000., 800.], [3840., 2160.], 4., 1., 1);
            p[8] = level;
            p[10] = scene;
            canvas.draw(p)
        };
        for level in [0.5, 1., 1.5] {
            let before = at(level - 0.01);
            let after = at(level + 0.01);
            assert!(before != after);
            assert!(before.iter().zip(after).all(|(&a, b)| a.abs_diff(b) <= 6));
        }
    }
}
