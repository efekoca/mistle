use super::{Canvas, PERIODS, params};
use effects_core::wallpaper::motion::{LIGHTHOUSE_PERIOD, lighthouse_flash};

#[test]
fn only_the_gold_column_and_open_channel_change_on_each_heic() {
    for (w, h, top) in [(3840, 2160, 0), (3840, 2400, 144), (5120, 2160, 0)] {
        let canvas = Canvas::new(w / 4, h / 4);
        let (width, height) = (w as f32, h as f32);
        let lamp = if w == 5120 { 1504 } else { 1012 };
        let channel = if w == 5120 { 2030..2950 } else { 1665..2285 };
        for scene in [0., 2.] {
            for (time, strength, level) in [(0., 0., 1), (2., 0.75, 1), (0., 1., 2), (6., 1., 2)] {
                let mut p = params(
                    [0., 0., width, height],
                    [width, height],
                    time,
                    strength,
                    level,
                );
                p[10] = scene;
                p[11] = 1.;
                let base = canvas.draw(p);
                let extra = canvas.draw_with_details(p);
                if strength == 0. {
                    assert!(base == extra);
                    continue;
                }
                let mut peak = 0;
                for (n, (before, after)) in
                    base.chunks_exact(4).zip(extra.chunks_exact(4)).enumerate()
                {
                    if before == after {
                        continue;
                    }
                    let x = n % (w / 4) * 4 + 2;
                    let y = (n / (w / 4) * 4 + 2).checked_sub(top).unwrap();
                    let [b, g, r, a]: [u8; 4] = after.try_into().unwrap();
                    if scene == 0. {
                        assert!(
                            x.abs_diff(lamp) <= 70 && (1488..1684).contains(&y),
                            "{x},{y}"
                        );
                        assert!(b <= g && g <= r && r == a && a >= before[3]);
                    } else {
                        assert_eq!(before, [0; 4], "overlap with existing light at {x},{y}");
                        assert!(channel.contains(&x) && (1418..1550).contains(&y), "{x},{y}");
                        assert!(r <= g && g <= b && b == a);
                    }
                    peak = peak.max(a.saturating_sub(before[3]));
                }
                assert!(
                    (18..=190).contains(&peak),
                    "{w}×{h} scene {scene} peak {peak}"
                );
            }
        }
    }
}

#[test]
fn the_fjord_splits_into_thin_crests_and_tracks_the_lamp() {
    let canvas = Canvas::new(240, 240);
    let mut p = params([892., 1460., 240., 240.], [3840., 2160.], 0., 1., 1);
    let high = canvas.draw_with_details(p);
    let high_base = canvas.draw(p);
    p[6] = lighthouse_flash(LIGHTHOUSE_PERIOD * 0.5, false);
    let low = canvas.draw_with_details(p);
    let energy = |f: &[u8]| {
        f.chunks_exact(4)
            .map(|px| usize::from(px[3]))
            .sum::<usize>()
    };
    assert!(energy(&high) > 3 * energy(&low));
    assert!(energy(&low) > 0);
    p[6] = lighthouse_flash(LIGHTHOUSE_PERIOD, false);
    assert!(high == canvas.draw_with_details(p));

    let added: Vec<u8> = high
        .chunks_exact(4)
        .zip(high_base.chunks_exact(4))
        .map(|(a, b)| a[3].saturating_sub(b[3]))
        .collect();
    let mut split = 0;
    let mut thickness = 0;
    for row in added.chunks_exact(240) {
        let mut lit = false;
        let mut runs = 0;
        for &a in row {
            runs += usize::from(!lit && a >= 32);
            lit = a >= 32;
        }
        split += usize::from(runs >= 2);
        thickness = if runs > 0 { thickness + 1 } else { 0 };
        assert!(thickness <= 6);
    }
    assert!(split >= 15, "only {split} rows with broken highlights");
}

#[test]
fn the_mist_moves_sideways_in_separate_layers() {
    let canvas = Canvas::new(480, 160);
    let draw = |time| {
        let mut p = params([1735., 1400., 480., 160.], [3840., 2160.], time, 1., 1);
        p[10] = 2.;
        p[11] = 0.5;
        canvas.draw_with_details(p)
    };
    let mut right = 0usize;
    let mut left = 0usize;
    for t in [0., 3., 6., 9., 12.] {
        let frame = draw(t);
        let next = draw(t + 1.);
        let mut peaks = [0; 3];
        for (y, row) in frame.chunks_exact(480 * 4).enumerate() {
            let depth = match y {
                0..70 => 0,
                70..105 => 1,
                _ => 2,
            };
            for x in 60..420 {
                let a = row[x * 4 + 3];
                peaks[depth] = peaks[depth].max(a);
                let i = (y * 480 + x) * 4 + 3;
                right += usize::from(a.abs_diff(next[i + 16 * 4]));
                left += usize::from(a.abs_diff(next[i - 16 * 4]));
            }
        }
        assert!(peaks.into_iter().all(|a| a > 25), "{peaks:?}");
    }
    assert!(right * 2 < left, "right {right}, left {left}");
}

#[test]
fn dusk_motion_is_visible_at_natural_and_loops_at_every_level() {
    // Crops at desktop scale. Composite over the median red (fjord) and
    // blue (lake) of the dusk HEIC so alpha changes alone cannot pass.
    for (scene, x, width, channel, background) in
        [(0., 892., 240, 2, 169), (2., 1660., 640, 0, 139)]
    {
        let canvas = Canvas::new(width * 3 / 10, 72);
        let y = if scene == 0. { 1460. } else { 1360. };
        let values = |time, level| {
            let mut p = params(
                [x, y, width as f32, 240.],
                [3840., 2160.],
                time,
                0.75,
                level,
            );
            p[10] = scene;
            p[11] = 0.5;
            p
        };
        let mut previous = 0;
        for (level, period) in PERIODS.into_iter().enumerate() {
            let mut p = values(0., level);
            let first = canvas.draw_with_details(p);
            p[9] = 20.;
            assert!(first == canvas.draw_with_details(p));
            p[6] = lighthouse_flash(LIGHTHOUSE_PERIOD - 1. / 15., false);
            p[9] -= 20. / period / 15.;
            let adjacent = canvas.draw_with_details(p);
            let jump = first
                .iter()
                .zip(adjacent)
                .map(|(&a, b)| a.abs_diff(b))
                .max()
                .unwrap();
            assert!(jump <= 26, "scene {scene}, level {level}, jump {jump}");

            let mut wave_step = values(0., level);
            wave_step[9] = 20. / period;
            let next = canvas.draw_with_details(wave_step);
            let delta: usize = first
                .chunks_exact(4)
                .zip(next.chunks_exact(4))
                .map(|(a, b)| usize::from(a[3].abs_diff(b[3])))
                .sum();
            assert!(
                delta > previous * 5 / 4,
                "scene {scene}, {previous} then {delta}"
            );
            previous = delta;
        }

        let colour =
            |px: &[u8]| u16::from(px[channel]) + (255 - u16::from(px[3])) * background / 255;
        for t in [0., 3., 6., 9., 12.] {
            let a = canvas.draw_with_details(values(t, 1));
            let b = canvas.draw_with_details(values(t + 2., 1));
            let visible = a
                .chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(a, b)| colour(a).abs_diff(colour(b)) >= 6)
                .count();
            assert!(
                visible >= if scene == 0. { 60 } else { 500 },
                "scene {scene} at {t}s, {visible} visible changes"
            );
        }
    }
}
