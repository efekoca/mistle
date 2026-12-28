//! The string of lights on the tree. Both hosts draw it from here.

use std::f64::consts::TAU;

use effects_core::tree::{LightMode, Lights, Tree};

/// Tile origins along the wire, with palette index (warm, ruby, sapphire, gold, mint).
pub const BULBS: [([f32; 2], u8); 17] = [
    ([49., 20.], 0),
    ([61., 34.5], 1),
    ([62.5, 54.5], 4),
    ([48.5, 64.], 3),
    ([44., 75.5], 1),
    ([63.5, 87.5], 0),
    ([78., 93.], 2),
    ([77., 105.], 1),
    ([63.5, 112.5], 3),
    ([38., 116.], 2),
    ([27.5, 122.], 0),
    ([29., 134.], 1),
    ([39.5, 141.], 3),
    ([52., 147.5], 4),
    ([64., 151.5], 0),
    ([77., 154.], 2),
    ([97., 154.], 1),
];

/// How far a lit bulb lights the branches around it, in points, and how strongly.
const REACH: f32 = 24.;
const THROWN: f32 = 0.62;

/// Seconds each part of the mix plays, and how long one takes to melt into the next.
const MIX: (f64, f64) = (16., 2.);

/// Origin and atlas tile, as `[u, v, w, h]`, of the light every bulb throws on the tree, and then
/// of the bulbs themselves. `base` is where the tile of the tree starts.
pub fn sprites(lights: Lights, base: f32) -> impl Iterator<Item = ([f32; 2], [f32; 4])> {
    let thrown = BULBS.map(|([x, y], _)| {
        // The middle of the glass.
        let at = [x + 8. - REACH, y + 8.5 - REACH];
        (at, [base + at[0], 1. + at[1], 2. * REACH, 2. * REACH])
    });
    let bulbs = BULBS.map(|(at, color)| (at, [1. + 18. * palette(lights, color), 225., 16., 16.]));
    thrown.into_iter().chain(bulbs)
}

/// One warm string, or every colour.
fn palette(lights: Lights, color: u8) -> f32 {
    if lights == Lights::Color {
        f32::from(color)
    } else {
        0.
    }
}

/// `TreeSprite::glow` in `tree.wgsl` for the light bulb `i` throws, and for the bulb itself.
/// Reduce Motion keeps every bulb lit.
pub fn glow(tree: &Tree, reduced: bool, i: usize, now: f64) -> [f32; 2] {
    let mode = if reduced {
        LightMode::Steady
    } else {
        tree.light_mode
    };
    let level = light(mode, i, now);
    [
        -1. - palette(tree.lights, BULBS[i].1) - THROWN * level,
        level,
    ]
}

/// How brightly bulb `i` burns at `now` seconds, from 0 to 1. Nothing jumps: even a twinkle takes
/// a quarter of a second to light up.
pub fn light(mode: LightMode, i: usize, now: f64) -> f32 {
    let level = match mode {
        LightMode::Steady => 1.,
        LightMode::Twinkle => twinkle(i, now),
        LightMode::Fade => fade(i, now),
        LightMode::Chase => chase(i, now),
        LightMode::Mix => {
            let parts = [twinkle, chase, fade];
            let at = (now / MIX.0).rem_euclid(parts.len() as f64);
            let (part, left) = (at as usize, (1. - at.fract()) * MIX.0);
            let next = parts[(part + 1) % parts.len()](i, now);
            next + (parts[part](i, now) - next) * ease(left / MIX.1)
        }
    };
    level as f32
}

/// 0 below 0, 1 above 1, and no corner at either end.
fn ease(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// Each bulb goes out in its own time, comes back at full strength and settles a little lower.
fn twinkle(i: usize, now: f64) -> f64 {
    let period = 2.6 + 0.2 * ((i * 5) % 7) as f64;
    let since = (now + i as f64 * 1.7).rem_euclid(period);
    let settled = 1. - 0.15 * ease((since - 0.25) / 0.9);
    settled * ease(since / 0.25) * ease((period - since) / 0.6)
}

/// Every other bulb fades out while the rest fade in.
fn fade(i: usize, now: f64) -> f64 {
    ease(0.5 + 0.5 * (TAU * (now / 5. + i as f64 / 2.)).cos())
}

/// Three lights run down the wire at five bulbs a second, each with a tail.
fn chase(i: usize, now: f64) -> f64 {
    let apart = BULBS.len() as f64 / 3.;
    let behind = (now * 5. - i as f64).rem_euclid(apart);
    ease(1. - (apart - behind)).max((-behind / 1.8).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVING: [LightMode; 4] = [
        LightMode::Twinkle,
        LightMode::Fade,
        LightMode::Chase,
        LightMode::Mix,
    ];
    const N: usize = BULBS.len();

    fn frames(secs: f64) -> impl Iterator<Item = f64> {
        // Uptime grows for months.
        (0..(secs * 60.) as u32).map(|f| 8_000_000. + f64::from(f) / 60.)
    }

    fn levels(mode: LightMode, now: f64) -> [f32; N] {
        std::array::from_fn(|i| light(mode, i, now))
    }

    #[test]
    fn no_mode_makes_a_bulb_jump_or_flash() {
        for mode in MOVING {
            let mut last = levels(mode, 8_000_000.);
            let mut flashes = [const { Vec::new() }; N];
            for now in frames(60.).skip(1) {
                let next = levels(mode, now);
                for i in 0..N {
                    assert!((0. ..=1.).contains(&next[i]), "{mode:?} {i}: {}", next[i]);
                    let step = (next[i] - last[i]).abs();
                    assert!(step < 0.14, "{mode:?} {i} jumps by {step} at {now}");
                    if last[i] < 0.5 && next[i] >= 0.5 {
                        flashes[i].push(now);
                    }
                }
                last = next;
            }
            for (i, flashes) in flashes.iter().enumerate() {
                let many = flashes.len();
                assert!((10..=90).contains(&many), "{mode:?} {i}: {many} a minute");
                // No second of any minute holds more than two.
                let crowded = flashes.windows(3).find(|f| f[2] - f[0] < 1.);
                assert_eq!(crowded, None, "{mode:?} {i}");
            }
        }
    }

    #[test]
    fn steady_and_reduced_lights_stay_fully_lit() {
        for now in frames(3.) {
            assert_eq!(levels(LightMode::Steady, now), [1.; N]);
            for light_mode in MOVING {
                let tree = Tree {
                    light_mode,
                    ..Tree::default()
                };
                assert!((0..N).all(|i| glow(&tree, true, i, now) == [-1. - THROWN, 1.]));
            }
        }
    }

    #[test]
    fn twinkling_leaves_most_of_the_string_lit() {
        for now in frames(60.) {
            let lit = levels(LightMode::Twinkle, now);
            assert!(lit.iter().filter(|&&l| l > 0.5).count() >= 10, "{now}");
        }
    }

    #[test]
    fn fading_hands_the_light_from_one_half_to_the_other() {
        let mut full = [false; 2];
        for now in frames(5.) {
            let lit = levels(LightMode::Fade, now);
            for i in 0..N - 1 {
                assert!((lit[i] + lit[i + 1] - 1.).abs() < 1e-4);
            }
            for (half, full) in full.iter_mut().enumerate() {
                *full |= lit[half] > 0.999;
            }
        }
        assert_eq!(full, [true; 2]);
    }

    #[test]
    fn a_chase_runs_down_the_wire() {
        let first = |now: f64| {
            let lit = levels(LightMode::Chase, now);
            // The brightest of the topmost third.
            (0..6).max_by(|&a, &b| lit[a].total_cmp(&lit[b])).unwrap()
        };
        let mut at = first(8_000_000.);
        let mut runs = 0;
        for now in frames(10.) {
            let next = first(now);
            assert!(next == at || next == at + 1 || next == 0, "{at} to {next}");
            runs += u32::from(next < at);
            at = next;
            let heads = levels(LightMode::Chase, now)
                .iter()
                .filter(|&&l| l > 0.7)
                .count();
            assert!((2..=6).contains(&heads), "{heads} at {now}");
        }
        assert!((7..=10).contains(&runs), "{runs}");
    }

    #[test]
    fn the_mix_plays_every_part_in_turn() {
        let start = (8_000_000_f64 / (3. * MIX.0)).ceil() * 3. * MIX.0;
        for (part, mode) in [LightMode::Twinkle, LightMode::Chase, LightMode::Fade]
            .into_iter()
            .enumerate()
        {
            for secs in [0.1, MIX.0 / 2., MIX.0 - MIX.1 - 0.1] {
                let now = start + part as f64 * MIX.0 + secs;
                for i in 0..N {
                    assert!((light(LightMode::Mix, i, now) - light(mode, i, now)).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn thrown_light_stays_on_the_tile_of_the_tree() {
        // The shader reads the tree under the light from the same tile.
        for base in [1., 133.] {
            for ([x, y], [u, v, w, h]) in sprites(Lights::Color, base).take(N) {
                assert_eq!([u - base, v - 1.], [x, y]);
                assert!(x >= 0. && y >= 0. && x + w <= 130. && y + h <= 200.);
            }
        }
    }

    #[test]
    fn a_warm_string_has_one_colour() {
        let tiles =
            |lights| -> Vec<f32> { sprites(lights, 1.).skip(N).map(|(_, t)| t[0]).collect() };
        assert_eq!(tiles(Lights::Warm), [1.; N]);
        let mut tree = Tree {
            lights: Lights::Warm,
            light_mode: LightMode::Steady,
            ..Tree::default()
        };
        assert!((0..N).all(|i| glow(&tree, false, i, 0.)[0] == -1. - THROWN));
        tree.lights = Lights::Color;
        for (i, (tile, (_, color))) in tiles(Lights::Color).into_iter().zip(BULBS).enumerate() {
            assert_eq!(tile, 1. + 18. * f32::from(color));
            assert_eq!(
                glow(&tree, false, i, 0.)[0],
                -1. - f32::from(color) - THROWN
            );
        }
    }
}
