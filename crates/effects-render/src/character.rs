//! Shared point-space rig instances. The atlas contains three texels per point.
use effects_core::visit::SCALE;
use effects_core::{visitor, visitor::Part};

use crate::Params;

pub fn shader() -> String {
    format!(
        "const VISITOR_PARTS: u32 = {}u;\nconst CAT_MAX_VERTICES: u32 = {}u;\n{}",
        visitor::PARTS,
        crate::cat::CAT_MAX_VERTICES,
        include_str!("../../../shaders/visitor.wgsl")
    )
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sprite {
    origin: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    rotation: [f32; 2],
    clip: [f32; 2],
    opacity: f32,
    feather: f32,
}

impl Sprite {
    pub fn new(
        part: Part,
        tiles: &[[f32; 4]],
        anchor: [f32; 2],
        scale: f32,
        clip: [f32; 2],
        feather: f32,
    ) -> Self {
        let [u, v, w, h] = tiles[part.tile];
        Self {
            origin: [
                anchor[0] + part.origin[0] * scale,
                anchor[1] + part.origin[1] * scale,
            ],
            size: [w, h],
            tile: [u, v],
            rotation: part.rotation,
            clip,
            opacity: part.opacity.clamp(0., 1.),
            feather,
        }
    }

    /// Where `visitor_vs` puts them.
    fn corners(&self) -> [[f32; 2]; 4] {
        let [cos, sin] = self.rotation;
        [[0., 0.], [1., 0.], [0., 1.], [1., 1.]].map(|corner| {
            let [x, y] = [0, 1].map(|i| corner[i] * (self.size[i] * SCALE as f32 + 1.) - 0.5);
            [
                self.origin[0] + cos * x - sin * y,
                self.origin[1] + sin * x + cos * y,
            ]
        })
    }
}

/// The pixels of the screen that a fading visitor is drawn for by itself first. Straight on the
/// screen either its joints would show through each other, or all behind it would fade with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    pub origin: [i32; 2],
    pub size: [u32; 2],
}

impl Layer {
    /// Holds all of `joints`, as high as the snow under the boots can lift them. `scale` is in
    /// pixels a point.
    pub fn new(joints: &[Sprite], params: &Params, scale: f32) -> Self {
        let (mut from, mut to) = ([f32::MAX; 2], [f32::MIN; 2]);
        for joint in joints.iter().filter(|joint| joint.opacity > 0.) {
            for at in joint.corners() {
                for i in 0..2 {
                    from[i] = from[i].min(at[i]);
                    to[i] = to[i].max(at[i]);
                }
            }
        }
        if let Some(slot) = (params.boots[3] as usize).checked_sub(1) {
            from[1] -= crate::max_height(slot) + params.heap.as_flattened()[slot];
        }
        let origin = from.map(|v| (v * scale).floor() as i32);
        let end = to.map(|v| (v * scale).ceil() as i32);
        Self {
            origin,
            size: [end[0] - origin[0], end[1] - origin[1]].map(|v| v.max(1) as u32),
        }
    }

    /// Only the first counts for `visitor_layer_vs`.
    pub fn sprites(self, scale: f32, opacity: f32) -> [Sprite; visitor::PARTS] {
        let mut sprites = [Sprite::default(); visitor::PARTS];
        sprites[0] = Sprite {
            origin: self.origin.map(|v| v as f32 / scale),
            size: self.size.map(|v| v as f32 / scale),
            tile: self.origin.map(|v| v as f32),
            opacity,
            ..Sprite::default()
        };
        sprites
    }
}
