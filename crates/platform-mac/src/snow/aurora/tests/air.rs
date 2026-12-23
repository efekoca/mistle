use effects_core::wallpaper::Light;

use super::{Canvas, UNIFORM_FLOATS, params};

const FRAMES: [(usize, usize, usize); 3] = [(3840, 2160, 0), (3840, 2400, 144), (5120, 2160, 0)];
const HOURS: [u16; 4] = [480, 780, 1200, 0];
const GEESE_OVERHEAD: f32 = 0.1;

/// The scene at `minute` without its lamps, `lap` through the slow clock.
fn sky(
    scene: usize,
    (w, h, _): (usize, usize, usize),
    minute: u16,
    lap: f32,
) -> [f32; UNIFORM_FLOATS] {
    let (w, h) = (w as f32, h as f32);
    let light = Light::at(minute);
    let mut p = params([0., 0., w, h], [w, h], 900. * lap, 0., 1);
    p[10] = scene as f32;
    p[11] = 1. / 3.;
    p[12..].copy_from_slice(&[light.daylight, light.stars, lap, 1.]);
    p
}

/// The ridge line air.wgsl keeps the sky behind, read from the shader itself.
fn skyline(scene: usize, wide: bool, x: usize) -> f32 {
    let source = include_str!("../../../../../../shaders/air.wgsl");
    let name = if wide {
        "const WIDE_RIDGES = array("
    } else {
        "const RIDGES = array("
    };
    let table = source.split(name).nth(1).unwrap();
    let ridge: Vec<f32> = table[..table.find(";").unwrap()]
        .split("vec4f(")
        .skip(1)
        .map(|step| {
            step.split([',', ')'])
                .nth(scene)
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        })
        .collect();
    assert_eq!(ridge.len(), 33);
    let step = x as f32 / if wide { 160. } else { 120. };
    let i = step as usize;
    ridge[i] + step.fract() * (ridge[i + 1] - ridge[i])
}

/// Mist, water and chimney smoke: the only places lit below the ridges.
fn grounds(scene: usize, wide: bool) -> Vec<[usize; 4]> {
    match (scene, wide) {
        (0, false) => vec![
            [920, 2520, 1110, 1270],
            [1140, 2500, 1240, 1750],
            [890, 1040, 1040, 1170],
        ],
        (0, true) => vec![
            [1330, 3280, 1110, 1270],
            [1710, 3070, 1240, 1750],
            [1380, 1530, 1040, 1170],
        ],
        (1, _) => vec![[0, 5120, 930, 1290]],
        (2, false) => vec![
            [930, 3000, 1240, 1390],
            [1660, 2980, 1350, 1730],
            [1110, 1390, 1140, 1370],
        ],
        (2, true) => vec![
            [1330, 3790, 1240, 1390],
            [2130, 3750, 1350, 1730],
            [1430, 1710, 1140, 1370],
        ],
        (_, false) => vec![[580, 3020, 940, 1300], [1520, 2050, 1520, 1760]],
        (_, true) => vec![[1020, 3860, 940, 1300], [2160, 2690, 1520, 1760]],
    }
}

#[test]
fn the_air_stays_behind_the_ridges_and_on_the_water() {
    for frame @ (w, h, top) in FRAMES {
        let canvas = Canvas::new(w / 4, h / 4);
        for scene in 0..4 {
            let grounds = grounds(scene, w == 5120);
            let ridge: Vec<_> = (0..w / 4)
                .map(|x| skyline(scene, w == 5120, 4 * x + 2) as usize)
                .collect();
            for minute in HOURS {
                for lap in [0., 0.13, GEESE_OVERHEAD, 0.38, 0.62, 0.87] {
                    let mut lit = 0;
                    for (n, px) in canvas
                        .draw(sky(scene, frame, minute, lap))
                        .chunks_exact(4)
                        .enumerate()
                    {
                        assert!(px[..3].iter().all(|&c| c <= px[3]), "not premultiplied");
                        if px[3] < 2 {
                            continue;
                        }
                        lit += 1;
                        let (x, y) = (
                            4 * (n % (w / 4)) + 2,
                            (4 * (n / (w / 4)) + 2).saturating_sub(top),
                        );
                        assert!(
                            y < ridge[x / 4] + 8
                                || grounds
                                    .iter()
                                    .any(|&[l, r, t, b]| (l..=r).contains(&x)
                                        && (t..=b).contains(&y)),
                            "scene {scene} {w}x{h} at {minute}, lap {lap}: light {px:?} at {x}, {y}"
                        );
                    }
                    let share = lit as f32 / (w * h / 16) as f32;
                    assert!(
                        (0.01..0.32).contains(&share),
                        "scene {scene} at {minute}: {share}"
                    );
                }
            }
        }
    }
}

#[test]
fn every_hour_is_alive_and_starts_from_the_painting() {
    let canvas = Canvas::new(1152, 648);
    for scene in 0..4 {
        for minute in HOURS {
            let start = sky(scene, FRAMES[0], minute, 0.4);
            let mut unborn = start;
            unborn[15] = 0.;
            assert!(canvas.draw(unborn).iter().all(|&byte| byte == 0));

            // Ten seconds on: 150 frames of the curtain clock and of the slow one.
            let mut later = start;
            later[9] = (start[9] + 10. * 20. / 14.) % 20.;
            later[14] += 10. * 1.6 / 900.;
            let moved = canvas
                .draw(start)
                .chunks_exact(4)
                .zip(canvas.draw(later).chunks_exact(4))
                .filter(|(a, b)| a[3].abs_diff(b[3]) >= 8)
                .count();
            assert!(
                moved > 1152 * 648 / 100,
                "scene {scene} at {minute}: {moved} pixels"
            );
        }
    }
}

/// Mean light of each 8 x 8 patch, so a drifting glint is not taken for a flash.
fn blocks(pixels: &[u8]) -> Vec<u32> {
    let mut sums = vec![0; 144 * 81];
    for (n, px) in pixels.chunks_exact(4).enumerate() {
        sums[n / 1152 / 8 * 144 + n % 1152 / 8] += u32::from(px[3]);
    }
    sums.iter().map(|sum| sum / 64).collect()
}

#[test]
fn both_clocks_close_without_a_jump_and_no_frame_flashes() {
    let canvas = Canvas::new(1152, 648);
    for scene in 0..4 {
        for minute in [780, 0] {
            let still = |a: &[u8], b: &[u8]| {
                let jump = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
                assert!(jump <= 2, "scene {scene} at {minute}: {jump}");
            };
            let start = sky(scene, FRAMES[0], minute, 0.);
            let mut lap = start;
            lap[14] = 0.999_999;
            still(&canvas.draw(start), &canvas.draw(lap));
            let mut curtain = start;
            curtain[9] = 19.999_9;
            still(&canvas.draw(start), &canvas.draw(curtain));

            // One frame at 15 fps, clear of the geese.
            let mut from = sky(scene, FRAMES[0], minute, 0.45 - 0.31 * scene as f32 / 3.);
            for _ in 0..12 {
                let mut to = from;
                to[9] = (from[9] + 20. / 14. / 15.) % 20.;
                to[14] += 1.6 / 900. / 15.;
                let flash = blocks(&canvas.draw(from))
                    .iter()
                    .zip(blocks(&canvas.draw(to)))
                    .map(|(a, b)| a.abs_diff(b))
                    .max()
                    .unwrap();
                assert!(flash <= 16, "scene {scene} at {minute}: {flash}");
                from[9] = (from[9] + 1.7) % 20.;
            }
        }
    }
}

#[test]
fn one_hour_turns_into_the_next_without_a_flash() {
    let canvas = Canvas::new(1152, 648);
    for scene in 0..4 {
        let draw = |light: Light| {
            let mut p = sky(scene, FRAMES[0], 0, 0.45);
            p[7] = light.lamps;
            p[12] = light.daylight;
            p[13] = light.stars;
            blocks(&canvas.draw_with_details(p))
        };
        for (n, minute) in HOURS.into_iter().enumerate() {
            let (mut light, next) = (Light::at(minute), Light::at(HOURS[(n + 1) % 4]));
            let (start, end) = (draw(light), draw(next));
            let mut from = start.clone();
            while light != next {
                light = light.toward(next, 1. / 15.);
                let to = draw(light);
                for (i, &now) in to.iter().enumerate() {
                    assert!(
                        now.abs_diff(from[i]) <= 6 && now <= start[i].max(end[i]) + 6,
                        "scene {scene} after {minute}, patch {i}: {} to {now}",
                        from[i]
                    );
                }
                from = to;
            }
        }
    }
}

#[test]
fn geese_cross_only_while_it_is_light() {
    let canvas = Canvas::new(1152, 648);
    let dark = |scene: usize, minute, flight: f32| {
        let lap = (flight - 0.31 * scene as f32).rem_euclid(1.) / 3.;
        canvas
            .draw(sky(scene, FRAMES[0], minute, lap))
            .chunks_exact(4)
            .filter(|px| px[3] > 40 && px[2] < px[3] / 3)
            .count()
    };
    for scene in 0..4 {
        for minute in [480, 780] {
            assert!(
                dark(scene, minute, GEESE_OVERHEAD) > 40,
                "scene {scene} at {minute}"
            );
            assert_eq!(dark(scene, minute, 0.5), 0);
        }
        assert_eq!(dark(scene, 0, GEESE_OVERHEAD), 0);
    }
}
