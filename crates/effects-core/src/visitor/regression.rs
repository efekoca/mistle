//! Original Hesper arithmetic, including platform-local sin_cos rounding.

use super::*;

fn catmull_rom(keys: &[f32; 8], phase: f32) -> f32 {
    let i = phase as usize;
    let t = phase.fract();
    let [a, b, c, d] = [7, 0, 1, 2].map(|offset| keys[(i + offset) % 8]);
    b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
}

fn delta([x, y]: [f32; 2], [u, v]: [f32; 2]) -> [f32; 2] {
    [x - u, y - v]
}

fn transform([x, y]: [f32; 2], [c, s]: [f32; 2], [dx, dy]: [f32; 2]) -> [f32; 2] {
    [x + c * dx - s * dy, y + s * dx + c * dy]
}

fn solve(mut angles: [f32; PARTS], bob: f32, reduced: bool) -> [Part; PARTS] {
    let root = Part {
        origin: [-ANCHOR[0], bob - ANCHOR[1]],
        rotation: [1., 0.],
        tile: ROOT,
        opacity: 1.,
    };
    let mut parts = [root; PARTS];
    for i in ORDER {
        let j = &JOINTS[i];
        let pivot = if j.parent == ROOT {
            transform(root.origin, root.rotation, j.pivot)
        } else {
            let parent = parts[j.parent];
            angles[i] += angles[j.parent];
            let offset = delta(j.pivot, JOINTS[j.parent].origin);
            transform(parent.origin, parent.rotation, offset)
        };
        if reduced && i == LANTERN {
            angles[i] = 0.;
        }
        let (sin, cos) = angles[i].to_radians().sin_cos();
        parts[i] = Part {
            origin: transform(pivot, [cos, sin], delta(j.origin, j.pivot)),
            rotation: [cos, sin],
            tile: i,
            opacity: 1.,
        };
    }
    parts
}

#[test]
fn walk_and_blend_match_original_bits() {
    for reduced in [false, true] {
        for i in 0..=4096 {
            let t = i as f32 / 4096.;
            let distance = (3. * t - 1.) * CYCLE;
            let phase = distance.rem_euclid(CYCLE) * 8. / CYCLE;
            for (motion, angles, bob) in [
                (
                    Motion::Walk { distance },
                    JOINTS.map(|j| catmull_rom(&j.walk, phase)),
                    catmull_rom(&BOB, phase),
                ),
                (
                    Motion::Blend { walk: t },
                    JOINTS.map(|j| (1. - t) * j.stand + t * j.walk[0]),
                    t * BOB[0],
                ),
            ] {
                let mut original = solve(angles, bob, reduced);
                original[GLINT].opacity = 0.;
                if reduced {
                    original[LIGHT].tile = STEADY;
                }
                for (a, b) in sample(motion, reduced).parts.into_iter().zip(original) {
                    assert_eq!(a.origin.map(f32::to_bits), b.origin.map(f32::to_bits));
                    assert_eq!(a.rotation.map(f32::to_bits), b.rotation.map(f32::to_bits));
                    assert_eq!(a.tile, b.tile);
                    assert_eq!(a.opacity.to_bits(), b.opacity.to_bits());
                }
            }
        }
    }
}
