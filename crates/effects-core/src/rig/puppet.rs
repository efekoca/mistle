//! 2D puppet mesh types, cubic Hermite shape keys, and volume-preserving skinning.
//!
//! All evaluation writes into caller-owned pre-allocated buffers with zero per-frame
//! heap allocations.

use super::{Joint, Part};

pub const MAX_WEIGHTS: usize = 4;
/// Sentinel joint index meaning "whichever rig joint is drawing this mesh".
pub const SELF_JOINT: u8 = u8::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Yaw,
    Sit,
    Blink,
    Happy,
    Drowsy,
    Startled,
    Yawn,
    Focus,
    Crouch,
    Bat,
    Hug,
    Front,
    Carry,
    Curl,
    Stretch,
}

const PARAMS: usize = 15;

#[derive(Clone, Copy, Debug)]
pub struct SkinWeights {
    pub joints: [u8; MAX_WEIGHTS],
    pub weights: [f32; MAX_WEIGHTS],
}

impl SkinWeights {
    pub const fn single(joint: u8) -> Self {
        Self {
            joints: [joint, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShapeKey {
    pub at: f32,
    /// Per-vertex offsets; empty when every offset is zero.
    pub offsets: &'static [[f32; 2]],
}

impl ShapeKey {
    #[inline]
    fn offset(&self, vertex: usize) -> [f32; 2] {
        self.offsets.get(vertex).copied().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ShapeKeyTrack {
    pub param: Param,
    pub keys: &'static [ShapeKey],
}

#[derive(Clone, Copy, Debug)]
pub struct Mesh {
    pub tile: usize,
    pub vertices: &'static [[f32; 2]],
    pub triangles: &'static [[u16; 3]],
    pub weights: &'static [SkinWeights],
    pub shape_keys: &'static [ShapeKeyTrack],
}

/// Posed 2D rigid transform for one rig joint, in both matrix and dual-complex form.
///
/// The dual-complex `(r, d)` represents `T(P) = R(theta) * P + t` where
/// `r = (cos(theta/2), sin(theta/2))` and `d = 0.5 * t * conj(r)` so `t = 2 * d * r`.
/// Linearly blending `(r, d)` and renormalizing preserves exact joint pivots and
/// limb thickness at arbitrary bend angles without joint thinning.
#[derive(Clone, Copy, Debug, Default)]
pub struct JointTransform {
    pub cos: f32,
    pub sin: f32,
    pub tx: f32,
    pub ty: f32,
    pub r: [f32; 2],
    pub d: [f32; 2],
}

impl JointTransform {
    pub fn identity() -> Self {
        Self {
            cos: 1.0,
            sin: 0.0,
            tx: 0.0,
            ty: 0.0,
            r: [1.0, 0.0],
            d: [0.0, 0.0],
        }
    }

    pub fn from_part(part: &Part, joint: &Joint) -> Self {
        let [c, s] = part.rotation;
        let [ox, oy] = joint.origin;
        let tx = part.origin[0] - (c * ox - s * oy);
        let ty = part.origin[1] - (s * ox + c * oy);
        Self::from_rigid(c, s, tx, ty)
    }

    pub fn from_pivots(rest_pivot: [f32; 2], world_pivot: [f32; 2], cos: f32, sin: f32) -> Self {
        let [rx, ry] = rest_pivot;
        let tx = world_pivot[0] - (cos * rx - sin * ry);
        let ty = world_pivot[1] - (sin * rx + cos * ry);
        Self::from_rigid(cos, sin, tx, ty)
    }

    pub fn from_rigid(cos: f32, sin: f32, tx: f32, ty: f32) -> Self {
        // Half-angle unit complex (cos(a/2), sin(a/2)) with rc >= 0.
        let half = sin.atan2(cos) * 0.5;
        let (rs, rc) = half.sin_cos();
        // d = 0.5 * t * conj(r)
        let dx = 0.5 * (tx * rc + ty * rs);
        let dy = 0.5 * (ty * rc - tx * rs);
        Self {
            cos,
            sin,
            tx,
            ty,
            r: [rc, rs],
            d: [dx, dy],
        }
    }

    /// Composes an outer rigid rotation about `pivot` onto this transform.
    pub fn rotate_about(self, pivot: [f32; 2], sin_a: f32, cos_a: f32) -> Self {
        let c = self.cos * cos_a - self.sin * sin_a;
        let s = self.sin * cos_a + self.cos * sin_a;
        let dx = self.tx - pivot[0];
        let dy = self.ty - pivot[1];
        let tx = pivot[0] + cos_a * dx - sin_a * dy;
        let ty = pivot[1] + sin_a * dx + cos_a * dy;
        Self::from_rigid(c, s, tx, ty)
    }

    #[inline]
    pub fn apply(self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            self.cos * x - self.sin * y + self.tx,
            self.sin * x + self.cos * y + self.ty,
        ]
    }
}

/// Deformed vertex ready for GPU upload or software rasterization.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeformedVertex {
    /// Posed anchor-relative position in screen points.
    pub world: [f32; 2],
    /// Fixed rest position in packed atlas point coordinates.
    pub atlas: [f32; 2],
    pub opacity: f32,
    /// Cat layers use positive values for snow masks and negative values
    /// for the distance in points inside a moving occlusion edge.
    pub feather: f32,
}

/// Reusable output buffer for deformed puppet geometry.
#[derive(Clone, Debug, Default)]
pub struct MeshBuffer {
    pub vertices: Vec<DeformedVertex>,
    pub indices: Vec<u16>,
}

impl MeshBuffer {
    pub fn with_capacity(vertices: usize, indices: usize) -> Self {
        Self {
            vertices: Vec::with_capacity(vertices),
            indices: Vec::with_capacity(indices),
        }
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }
}

/// Parameter values supplied to shape-key evaluation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Params {
    pub yaw: f32,
    pub sit: f32,
    pub blink: f32,
    pub happy: f32,
    pub drowsy: f32,
    pub startled: f32,
    pub yawn: f32,
    pub focus: f32,
    pub crouch: f32,
    pub bat: f32,
    pub hug: f32,
    pub front: f32,
    pub carry: f32,
    pub curl: f32,
    pub stretch: f32,
}

impl Params {
    #[inline]
    pub fn get(self, param: Param) -> f32 {
        match param {
            Param::Yaw => self.yaw,
            Param::Sit => self.sit,
            Param::Blink => self.blink,
            Param::Happy => self.happy,
            Param::Drowsy => self.drowsy,
            Param::Startled => self.startled,
            Param::Yawn => self.yawn,
            Param::Focus => self.focus,
            Param::Crouch => self.crouch,
            Param::Bat => self.bat,
            Param::Hug => self.hug,
            Param::Front => self.front,
            Param::Carry => self.carry,
            Param::Curl => self.curl,
            Param::Stretch => self.stretch,
        }
    }
}

/// Precomputed Hermite segment for one shape-key track at a fixed parameter value.
#[derive(Clone, Copy)]
enum ActiveTrack {
    Const(&'static [[f32; 2]]),
    Hermite {
        keys: &'static [ShapeKey],
        seg: usize,
        h: f32,
        h00: f32,
        h10: f32,
        h01: f32,
        h11: f32,
    },
}

impl ActiveTrack {
    fn prepare(track: &ShapeKeyTrack, value: f32) -> Option<Self> {
        let keys = track.keys;
        if keys.is_empty() {
            return None;
        }
        // A held all-zero key moves nothing, so the track is skipped.
        let hold = |key: &ShapeKey| (!key.offsets.is_empty()).then_some(Self::Const(key.offsets));
        if keys.len() == 1 || value <= keys[0].at {
            return hold(&keys[0]);
        }
        let last = keys.len() - 1;
        if value >= keys[last].at {
            return hold(&keys[last]);
        }
        let mut seg = 0;
        while seg + 1 < last && value > keys[seg + 1].at {
            seg += 1;
        }
        if value == keys[seg].at {
            return hold(&keys[seg]);
        }
        if value == keys[seg + 1].at {
            return hold(&keys[seg + 1]);
        }
        let h = keys[seg + 1].at - keys[seg].at;
        if h <= 1e-6 {
            return hold(&keys[seg]);
        }
        let t = ((value - keys[seg].at) / h).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        Some(Self::Hermite {
            keys,
            seg,
            h,
            h00: 2.0 * t3 - 3.0 * t2 + 1.0,
            h10: t3 - 2.0 * t2 + t,
            h01: -2.0 * t3 + 3.0 * t2,
            h11: t3 - t2,
        })
    }

    #[inline]
    fn sample(self, vertex: usize) -> [f32; 2] {
        match self {
            Self::Const(offsets) => offsets[vertex],
            Self::Hermite {
                keys,
                seg,
                h,
                h00,
                h10,
                h01,
                h11,
            } => {
                let y0 = keys[seg].offset(vertex);
                let y1 = keys[seg + 1].offset(vertex);
                let last = keys.len() - 1;
                let mut out = [0.0f32; 2];
                for axis in 0..2 {
                    let d = (y1[axis] - y0[axis]) / h;
                    let m0 = if seg == 0 {
                        0.5 * d
                    } else {
                        let prev = keys[seg - 1].offset(vertex)[axis];
                        let h_prev = keys[seg].at - keys[seg - 1].at;
                        let d_prev = (y0[axis] - prev) / h_prev;
                        catmull_slope(
                            d_prev,
                            d,
                            (y1[axis] - prev) / (keys[seg + 1].at - keys[seg - 1].at),
                        )
                    };
                    let m1 = if seg + 1 == last {
                        0.5 * d
                    } else {
                        let next = keys[seg + 2].offset(vertex)[axis];
                        let h_next = keys[seg + 2].at - keys[seg + 1].at;
                        let d_next = (next - y1[axis]) / h_next;
                        catmull_slope(
                            d,
                            d_next,
                            (next - y0[axis]) / (keys[seg + 2].at - keys[seg].at),
                        )
                    };
                    out[axis] = h00 * y0[axis] + h10 * h * m0 + h01 * y1[axis] + h11 * h * m1;
                }
                out
            }
        }
    }
}

/// Monotone-clamped Catmull-Rom tangent: matches central Catmull-Rom on smooth
/// runs while preventing overshoot on flat/collapsed segments.
#[inline]
fn catmull_slope(d_prev: f32, d_next: f32, central: f32) -> f32 {
    if d_prev * d_next <= 0.0 {
        return 0.0;
    }
    let limit = 3.0 * d_prev.abs().min(d_next.abs());
    central.clamp(-limit, limit)
}

#[inline]
fn resolve_joint(joint: u8, self_joint: usize) -> usize {
    if joint == SELF_JOINT {
        self_joint
    } else {
        usize::from(joint)
    }
}

/// Evaluates shape keys and skinning for `mesh` and appends to `out`.
///
/// `part_origin` is the rest-space top-left of this tile in art coordinates
/// (`joint.origin + expression_crop_delta`). `tile_uv` is `TEXTURE_TILES[mesh.tile][..2]`.
#[allow(clippy::too_many_arguments)]
pub fn deform_mesh(
    mesh: &Mesh,
    self_joint: usize,
    part_origin: [f32; 2],
    tile_uv: [f32; 2],
    transforms: &[JointTransform],
    params: Params,
    opacity: f32,
    feather: f32,
    out: &mut MeshBuffer,
) {
    if opacity <= 0.0 || mesh.vertices.is_empty() || mesh.triangles.is_empty() {
        return;
    }

    let mut active = [None; PARAMS];
    let mut active_len = 0usize;
    for track in mesh.shape_keys {
        if active_len < active.len()
            && let Some(prepared) = ActiveTrack::prepare(track, params.get(track.param))
        {
            active[active_len] = Some(prepared);
            active_len += 1;
        }
    }

    let base = out.vertices.len() as u16;
    for (vi, (&rest_local, sw)) in mesh.vertices.iter().zip(mesh.weights).enumerate() {
        let mut local = rest_local;
        for track in active[..active_len].iter().flatten() {
            let off = track.sample(vi);
            local[0] += off[0];
            local[1] += off[1];
        }
        let rest = [part_origin[0] + local[0], part_origin[1] + local[1]];
        let world = skin_point(rest, sw, self_joint, transforms);
        out.vertices.push(DeformedVertex {
            world,
            atlas: [tile_uv[0] + rest_local[0], tile_uv[1] + rest_local[1]],
            opacity,
            feather,
        });
    }
    for &[a, b, c] in mesh.triangles {
        out.indices.push(base + a);
        out.indices.push(base + b);
        out.indices.push(base + c);
    }
}

/// Evaluates shape keys and skinning with an explicit world-space offset/scale per vertex
/// or rigid part (used for detached snow flakes).
pub fn append_rigid_mesh(
    mesh: &Mesh,
    part: &Part,
    tile_uv: [f32; 2],
    feather: f32,
    out: &mut MeshBuffer,
) {
    if part.opacity <= 0.0 || mesh.vertices.is_empty() || mesh.triangles.is_empty() {
        return;
    }
    let [c, s] = part.rotation;
    let [ox, oy] = part.origin;
    let base = out.vertices.len() as u16;
    for &[lx, ly] in mesh.vertices {
        out.vertices.push(DeformedVertex {
            world: [ox + c * lx - s * ly, oy + s * lx + c * ly],
            atlas: [tile_uv[0] + lx, tile_uv[1] + ly],
            opacity: part.opacity,
            feather,
        });
    }
    for &[a, b, c] in mesh.triangles {
        out.indices.push(base + a);
        out.indices.push(base + b);
        out.indices.push(base + c);
    }
}

#[inline]
pub fn skin_point(
    rest: [f32; 2],
    sw: &SkinWeights,
    self_joint: usize,
    transforms: &[JointTransform],
) -> [f32; 2] {
    let j0 = transforms[resolve_joint(sw.joints[0], self_joint)];
    if sw.weights[1] == 0.0 {
        return j0.apply(rest);
    }
    let w0 = sw.weights[0];
    let mut rx = j0.r[0] * w0;
    let mut ry = j0.r[1] * w0;
    let mut dx = j0.d[0] * w0;
    let mut dy = j0.d[1] * w0;
    for m in 1..MAX_WEIGHTS {
        let w = sw.weights[m];
        if w == 0.0 {
            break;
        }
        let jm = transforms[resolve_joint(sw.joints[m], self_joint)];
        let sign = if j0.r[0] * jm.r[0] + j0.r[1] * jm.r[1] < 0.0 {
            -w
        } else {
            w
        };
        rx += jm.r[0] * sign;
        ry += jm.r[1] * sign;
        dx += jm.d[0] * sign;
        dy += jm.d[1] * sign;
    }
    let len = rx.hypot(ry);
    if len < 1e-6 {
        // Opposite 180-degree fallback: plain linear blend.
        let mut p = [0.0f32; 2];
        for m in 0..MAX_WEIGHTS {
            let w = sw.weights[m];
            if w == 0.0 {
                break;
            }
            let q = transforms[resolve_joint(sw.joints[m], self_joint)].apply(rest);
            p[0] += w * q[0];
            p[1] += w * q[1];
        }
        return p;
    }
    let inv = len.recip();
    rx *= inv;
    ry *= inv;
    dx *= inv;
    dy *= inv;
    let c = rx * rx - ry * ry;
    let s = 2.0 * rx * ry;
    let tx = 2.0 * (dx * rx - dy * ry);
    let ty = 2.0 * (dy * rx + dx * ry);
    [
        c * rest[0] - s * rest[1] + tx,
        s * rest[0] + c * rest[1] + ty,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_weight_matches_rigid_part_exactly() {
        let joint = Joint {
            parent: 1,
            pivot: [10.0, 20.0],
            origin: [6.0, 15.0],
            stand: 0.0,
            walk: [0.0; 8],
        };
        let rad = 37.0f32.to_radians();
        let (s, c) = rad.sin_cos();
        let part = Part {
            origin: [4.0, -9.0],
            rotation: [c, s],
            tile: 0,
            opacity: 1.0,
        };
        let jt = JointTransform::from_part(&part, &joint);
        let local = [3.5, 4.25];
        let rest = [joint.origin[0] + local[0], joint.origin[1] + local[1]];
        let posed = skin_point(rest, &SkinWeights::single(0), 0, &[jt]);
        let expected = [
            part.origin[0] + c * local[0] - s * local[1],
            part.origin[1] + s * local[0] + c * local[1],
        ];
        assert!((posed[0] - expected[0]).abs() < 1e-5);
        assert!((posed[1] - expected[1]).abs() < 1e-5);
    }

    #[test]
    fn dual_complex_skinning_preserves_thickness_at_90_and_120_degree_bends() {
        let pivot = [10.0f32, 20.0];
        let parent = JointTransform::identity();
        for deg in [45.0f32, 90.0, 120.0] {
            let (s, c) = deg.to_radians().sin_cos();
            let tx = pivot[0] - (c * pivot[0] - s * pivot[1]);
            let ty = pivot[1] - (s * pivot[0] + c * pivot[1]);
            let child = JointTransform::from_rigid(c, s, tx, ty);
            let transforms = [parent, child];
            let sw = SkinWeights {
                joints: [0, 1, 0, 0],
                weights: [0.5, 0.5, 0.0, 0.0],
            };
            // Pivot stays fixed.
            let p_piv = skin_point(pivot, &sw, 1, &transforms);
            assert!((p_piv[0] - pivot[0]).abs() < 1e-4);
            assert!((p_piv[1] - pivot[1]).abs() < 1e-4);
            // Cross-section points on opposite sides of pivot keep 100% distance (zero thinning).
            let a = skin_point([pivot[0] - 4.0, pivot[1]], &sw, 1, &transforms);
            let b = skin_point([pivot[0] + 4.0, pivot[1]], &sw, 1, &transforms);
            let width = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!((width - 8.0).abs() < 1e-4, "deg={deg}: width={width}");
        }
    }

    #[test]
    fn shape_keys_clamp_outside_ends_and_interpolate_smoothly_without_overshoot() {
        const K0: [[f32; 2]; 1] = [[0.0, 0.0]];
        const K1: [[f32; 2]; 1] = [[0.0, 0.0]];
        const K2: [[f32; 2]; 1] = [[10.0, -4.0]];
        const TRACK: ShapeKeyTrack = ShapeKeyTrack {
            param: Param::Yaw,
            keys: &[
                ShapeKey {
                    at: -90.0,
                    offsets: &K0,
                },
                ShapeKey {
                    at: 0.0,
                    offsets: &K1,
                },
                ShapeKey {
                    at: 90.0,
                    offsets: &K2,
                },
            ],
        };
        assert_eq!(
            ActiveTrack::prepare(&TRACK, -120.0).unwrap().sample(0),
            [0.0, 0.0]
        );
        assert_eq!(
            ActiveTrack::prepare(&TRACK, 120.0).unwrap().sample(0),
            [10.0, -4.0]
        );
        // Flat segment [-90, 0] must stay strictly at 0 with zero overshoot.
        for deg in [-80.0, -45.0, -10.0] {
            let v = ActiveTrack::prepare(&TRACK, deg).unwrap().sample(0);
            assert!(v[0].abs() < 1e-6 && v[1].abs() < 1e-6, "deg={deg}: {v:?}");
        }
        // Midpoint of [0, 90] is smooth and strictly between 0 and target (no overshoot).
        let mid = ActiveTrack::prepare(&TRACK, 45.0).unwrap().sample(0);
        assert!(
            mid[0] > 3.5 && mid[0] < 6.5,
            "unexpected mid[0]: {}",
            mid[0]
        );
        assert!(
            mid[1] < -1.0 && mid[1] > -3.0,
            "unexpected mid[1]: {}",
            mid[1]
        );
    }
}
