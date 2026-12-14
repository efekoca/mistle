//! The visitor's posed joints in paint order, between the plow and the snow.

use super::*;
use effects_core::visit::{BACK, FRONT, HEIGHT as VISITOR_HEIGHT, SCALE};
use effects_core::visitor::{PARTS, Pose};
use objc2_metal::{
    MTLGPUFamily, MTLOrigin, MTLRegion, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

#[cfg(test)]
mod tests;

const WIDTH: usize = 468;
const HEIGHT: usize = 240;
static PIXELS: &[u8; WIDTH * HEIGHT * 4] =
    include_bytes!(concat!(env!("OUT_DIR"), "/visitor.bgra"));

// [x, y, width, height] in atlas points. The last three replace a tile in place.
const TILES: [[f32; 4]; PARTS + 3] = [
    [87., 49., 31., 16.],  // scarf tail
    [120., 49., 24., 13.], // far arm
    [43., 24., 22., 22.],  // light
    [91., 24., 16., 22.],  // lantern
    [31., 61., 11., 8.],   // hand
    [55., 64., 7., 15.],   // far thigh
    [147., 24., 7., 20.],  // far shin
    [16., 61., 13., 11.],  // far boot
    [64., 64., 7., 15.],   // near thigh
    [146., 49., 7., 20.],  // near shin
    [1., 61., 13., 11.],   // near boot
    [109., 24., 21., 20.], // torso
    [1., 24., 40., 23.],   // cloak
    [132., 24., 13., 20.], // near arm
    [1., 1., 32., 21.],    // head
    [103., 1., 52., 21.],  // hat
    [1., 49., 52., 10.],   // snow
    [44., 61., 5., 5.],    // glint
    [55., 49., 30., 13.],  // scarf
    [35., 1., 32., 21.],   // blink
    [69., 1., 32., 21.],   // happy
    [67., 24., 22., 22.],  // steady light
];

pub(super) struct Resources {
    pipeline: Render,
    atlas: Texture,
}

impl Resources {
    fn new(library: &ProtocolObject<dyn MTLLibrary>) -> Self {
        let device = library.device();
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                FORMAT, WIDTH, HEIGHT, false,
            )
        };
        desc.setUsage(MTLTextureUsage::ShaderRead);
        desc.setStorageMode(if device.supportsFamily(MTLGPUFamily::Apple1) {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let atlas = device
            .newTextureWithDescriptor(&desc)
            .expect("visitor atlas");
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width: WIDTH,
                height: HEIGHT,
                depth: 1,
            },
        };
        unsafe {
            atlas.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                0,
                NonNull::from(PIXELS).cast(),
                WIDTH * 4,
            );
        }
        Self {
            pipeline: render_pipeline_with_source(
                library,
                "visitor_vs",
                "visitor_fs",
                MTLBlendFactor::BlendAlpha,
            ),
            atlas,
        }
    }
}

// Mirrors VisitorSprite. The pose already includes all parent and pivot transforms.
#[repr(C)]
struct Sprite {
    origin: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    rotation: [f32; 2],
    clip: [f32; 2],
    opacity: f32,
    feather: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pose: Pose,
    anchor: [f32; 2],
    clip: [f32; 2],
}

impl Frame {
    fn hidden(&self, p: &Params) -> bool {
        // Swept bounds include the lantern, filtered sole edges and room for
        // a full snow bed. Leave partial coverage to the fragment shader.
        let [x, y] = self.anchor;
        let left = (x - BACK as f32).max(self.clip[0]).max(0.);
        let right = (x + FRONT as f32).min(self.clip[1]).min(p.screen[0]);
        let top = (y - VISITOR_HEIGHT as f32 - 32.).max(0.);
        let bottom = (y + 2.).min(p.screen[1]);
        let covers =
            |[x, y, w, h]: [f32; 4]| x <= left && x + w >= right && y <= top && y + h >= bottom;
        left >= right
            || top >= bottom
            || (p.fade == 1. && covers(p.fade_rect))
            || p.rect[..p.rects as usize].iter().copied().any(covers)
    }
}

impl Scene {
    pub(crate) fn set_visitor(&self, pose: Option<Pose>, anchor: [f32; 2], clip: [f32; 2]) {
        self.visitor
            .set(pose.map(|pose| Frame { pose, anchor, clip }));
        self.visitor_opacity.set(1.);
    }

    pub(crate) fn set_visitor_opacity(&self, opacity: f32) {
        self.visitor_opacity.set(opacity.clamp(0., 1.));
    }

    pub(super) fn draw_visitor(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
        params: &Params,
    ) {
        let Some(frame) = self.visitor.get() else {
            return;
        };
        let opacity = self.visitor_opacity.get();
        if opacity == 0.
            || frame.hidden(params)
            || !frame.pose.parts.iter().any(|part| part.opacity > 0.)
        {
            return;
        }
        let Frame { pose, anchor, clip } = frame;
        let scale = SCALE as f32;
        // Taper only where the moving silhouette can cross a Dock end. Even
        // on a narrow shelf the scarf and lantern stay solid during the stop.
        let feather = if params.boots[3] == (effects_render::DOCK + 1) as f32 {
            let left = BACK as f32 - (anchor[0] - clip[0]);
            let right = FRONT as f32 - (clip[1] - anchor[0]);
            left.max(right).clamp(0., 16.)
        } else {
            0.
        };
        let parts = pose.parts.map(|part| {
            let [u, v, w, h] = TILES[part.tile];
            Sprite {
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
        });
        let gpu = self
            .visitor_gpu
            .get_or_init(|| Resources::new(&self.library));
        enc.setRenderPipelineState(&gpu.pipeline);
        // Keep overlapping joints opaque to each other as the whole figure fades.
        enc.setBlendColorRed_green_blue_alpha(0., 0., 0., opacity);
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&parts).cast(),
                size_of_val(&parts),
                15,
            );
            enc.setFragmentTexture_atIndex(Some(&gpu.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                parts.len(),
            );
        }
    }
}
