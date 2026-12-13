//! The visitor's posed joints in paint order, between the plow and the snow.

use super::*;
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
            pipeline: render_pipeline(library, "visitor_vs", "visitor_fs"),
            atlas,
        }
    }
}

// Mirrors VisitorSprite. The pose already includes all parent and pivot transforms.
#[repr(C)]
#[derive(Clone, Copy)]
struct Sprite {
    origin: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    rotation: [f32; 2],
    clip: [f32; 2],
    opacity: f32,
    _pad: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Frame([Sprite; PARTS]);

impl Scene {
    pub(crate) fn set_visitor(&self, pose: Option<Pose>, anchor: [f32; 2], clip: [f32; 2]) {
        let [left, right] = clip;
        // Conservative swept bounds in visitor-parts.json, relative to the ground anchor.
        let frame = pose.filter(|p| {
            left < right
                && anchor[0] + 45. > left
                && anchor[0] - 41. < right
                && p.parts.iter().any(|part| part.opacity > 0.)
        });
        self.visitor.set(frame.map(|pose| {
            Frame(pose.parts.map(|part| {
                let [u, v, w, h] = TILES[part.tile];
                Sprite {
                    origin: [anchor[0] + part.origin[0], anchor[1] + part.origin[1]],
                    size: [w, h],
                    tile: [u, v],
                    rotation: part.rotation,
                    clip,
                    opacity: part.opacity.clamp(0., 1.),
                    _pad: 0.,
                }
            }))
        }));
    }

    pub(super) fn draw_visitor(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
    ) {
        let Some(Frame(parts)) = self.visitor.get() else {
            return;
        };
        let gpu = self
            .visitor_gpu
            .get_or_init(|| Resources::new(&self.library));
        enc.setRenderPipelineState(&gpu.pipeline);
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
