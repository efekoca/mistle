//! Shared point-space rig instances. The atlas contains three texels per point.
use bytemuck::{Pod, Zeroable};
use effects_core::{visitor, visitor::Part};

pub fn shader() -> String {
    format!(
        "const VISITOR_PARTS: u32 = {}u;\nconst CAT_MAX_VERTICES: u32 = {}u;\n{}",
        visitor::PARTS,
        crate::cat::CAT_MAX_VERTICES,
        include_str!("../../../shaders/visitor.wgsl")
    )
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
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
}
