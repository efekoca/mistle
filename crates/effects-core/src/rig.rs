//! Local channels in art units. Solve parents first and emit parts in paint order.

pub mod clip;
pub mod puppet;

#[derive(Clone, Copy)]
pub struct Joint {
    /// Paint index, or the part count for a child of the root.
    pub parent: usize,
    pub pivot: [f32; 2],
    pub origin: [f32; 2],
    pub stand: f32,
    pub walk: [f32; 8],
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Posed top left of the tile's viewBox, relative to the ground anchor.
    pub origin: [f32; 2],
    /// World [cos, sin], clockwise in screen coordinates (+y down).
    pub rotation: [f32; 2],
    pub tile: usize,
    pub opacity: f32,
}

impl Part {
    /// Rest-space point on this joint, relative to the posed ground anchor.
    pub fn point(&self, joint: &Joint, point: [f32; 2]) -> [f32; 2] {
        transform(self.origin, self.rotation, delta(point, joint.origin))
    }
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    (1. - t) * a + t * b
}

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

pub struct Rig<const N: usize> {
    pub joints: [Joint; N],
    pub order: [usize; N],
    pub anchor: [f32; 2],
    /// Screen points per art unit, applied by the caller about the anchor.
    pub scale: f64,
    pub cycle_distance: f32,
    pub walk_root: [[f32; 8]; 2],
}

#[derive(Clone, Copy)]
pub struct Channels<const N: usize> {
    pub root: [f32; 2],
    pub angles: [f32; N],
}

impl<const N: usize> Rig<N> {
    pub fn stand(&self) -> Channels<N> {
        Channels {
            root: [0.; 2],
            angles: self.joints.map(|j| j.stand),
        }
    }

    pub fn walk(&self, distance: f32) -> Channels<N> {
        let phase = distance.rem_euclid(self.cycle_distance) * 8. / self.cycle_distance;
        Channels {
            root: self.walk_root.map(|keys| catmull_rom(&keys, phase)),
            angles: self.joints.map(|j| catmull_rom(&j.walk, phase)),
        }
    }

    pub fn blend(&self, walk: f32) -> Channels<N> {
        let t = walk.clamp(0., 1.);
        Channels {
            root: self.walk_root.map(|keys| t * keys[0]),
            angles: self.joints.map(|j| lerp(j.stand, j.walk[0], t)),
        }
    }

    pub fn start(&self, progress: f32) -> Channels<N> {
        let t = progress.clamp(0., 1.);
        self.blend(0.5 * (1. - (std::f32::consts::PI * t).cos()))
    }

    pub fn stop(&self, progress: f32) -> Channels<N> {
        self.blend(1. - ease_out_cubic(progress))
    }

    /// An upright joint cancels the entire parent rotation at its pivot.
    pub fn solve(&self, channels: Channels<N>, upright: Option<usize>) -> [Part; N] {
        self.solve_active(channels, upright, N)
    }

    pub(crate) fn solve_active(
        &self,
        Channels { root, mut angles }: Channels<N>,
        upright: Option<usize>,
        count: usize,
    ) -> [Part; N] {
        let root = Part {
            origin: delta(root, self.anchor),
            rotation: [1., 0.],
            tile: N,
            opacity: 1.,
        };
        let mut parts = [root; N];
        for &i in &self.order[..count] {
            let j = &self.joints[i];
            let pivot = if j.parent == N {
                transform(root.origin, root.rotation, j.pivot)
            } else {
                let parent = parts[j.parent];
                angles[i] += angles[j.parent];
                parent.point(&self.joints[j.parent], j.pivot)
            };
            if upright == Some(i) {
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
}

// The authored curve is cubic-bezier(.22, 1, .36, 1). Invert x before evaluating y.
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let mut u = t;
    for _ in 0..5 {
        let x = u * (0.66 + u * (-0.24 + u * 0.58));
        u -= (x - t) / (0.66 + u * (-0.48 + u * 1.74));
    }
    1. - (1. - u).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIG: Rig<2> = Rig {
        joints: [
            Joint {
                parent: 1,
                pivot: [4., 1.],
                origin: [6., 1.],
                stand: 0.,
                walk: [170., -170., -170., 0., 0., 0., 0., 170.],
            },
            Joint {
                parent: 2,
                pivot: [2., 1.],
                origin: [1., 0.],
                stand: 90.,
                walk: [90.; 8],
            },
        ],
        order: [1, 0],
        anchor: [2., 1.],
        scale: 1.,
        cycle_distance: 32.,
        walk_root: [[4.; 8], [-1.; 8]],
    };

    #[test]
    fn local_angles_never_wrap_and_both_root_axes_move_the_socket() {
        let channels = RIG.walk(-30.);
        assert_eq!(channels.angles, [0., 90.]);
        let [child, parent] = RIG.solve(channels, None);
        assert_eq!([child.tile, parent.tile], [0, 1]);
        assert!((child.origin[0] - 4.).abs() < 1e-5);
        assert!((child.origin[1] - 3.).abs() < 1e-5);
        let [child, _] = RIG.solve(RIG.walk(2.), Some(0));
        assert_eq!(child.rotation, [1., 0.]);
        assert!((child.origin[0] - 6.).abs() < 1e-5);
        assert!((child.origin[1] - 1.).abs() < 1e-5);
    }

    #[test]
    fn start_and_stop_ease_local_channels_before_solving() {
        assert_eq!(RIG.start(0.).angles, RIG.stand().angles);
        assert_eq!(RIG.start(1.).angles, RIG.walk(0.).angles);
        assert_eq!(RIG.stop(0.).angles, RIG.walk(0.).angles);
        assert_eq!(RIG.stop(1.).angles, RIG.stand().angles);
        for i in 1..=5 {
            let t = i as f32 / 6.;
            let x = 3. * (1. - t).powi(2) * t * 0.22 + 3. * (1. - t) * t * t * 0.36 + t.powi(3);
            for (channels, weight) in [
                (
                    RIG.start(t),
                    (std::f32::consts::FRAC_PI_2 * t).sin().powi(2),
                ),
                (RIG.stop(x), (1. - t).powi(3)),
            ] {
                assert!((channels.angles[0] - 170. * weight).abs() < 0.0001);
                assert!((channels.root[0] - 4. * weight).abs() < 1e-5);
                assert!((channels.root[1] + weight).abs() < 1e-5);
            }
        }
    }
}
