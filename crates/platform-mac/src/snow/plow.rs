//! Nine rigid parts in one draw, behind the simulated snow.

use super::*;
use effects_core::plow::Pose;
use objc2_metal::{
    MTLGPUFamily, MTLOrigin, MTLRegion, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

#[cfg(test)]
mod tests;

const WIDTH: usize = 660;
const HEIGHT: usize = 309;
static PIXELS: &[u8; WIDTH * HEIGHT * 4] = include_bytes!(concat!(env!("OUT_DIR"), "/plow.bgra"));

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
        let atlas = device.newTextureWithDescriptor(&desc).expect("plow atlas");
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
                "plow_vs",
                "plow_fs",
                MTLBlendFactor::BlendAlpha,
            ),
            atlas,
        }
    }
}

// Mirrors PlowSprite. All distances, including atlas coordinates, are in points.
#[repr(C)]
struct Sprite {
    origin: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    pivot: [f32; 2],
    angle: f32,
    glow: f32,
    clip: [f32; 2],
}

fn sprites(pose: Pose) -> [Sprite; 9] {
    let bob = pose.bob.clamp(0., 1.5);
    let lift = (-16_f32).to_radians() * pose.lift.clamp(0., 1.);
    let part = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4], pivot, angle| Sprite {
        origin: [pose.anchor[0] + x, pose.anchor[1] + y],
        size: [w, h],
        tile: [u, v],
        pivot,
        angle,
        glow: 0.,
        clip: pose.clip,
    };
    let rotor = |x| part([x, -34.], [149., 62., 34., 34.], [17., 17.], pose.wheel);
    let shade = |x| part([x, -34.], [185., 62., 34., 34.], [17., 17.], 0.);
    let (beacon, lamp, glow) = if pose.reduced {
        (183., 183., 0.)
    } else {
        (123., 153., pose.beacon.clamp(0., 1.))
    };
    // parts.json paint order. Only the chassis and its attachments ride the suspension.
    [
        part([-60., -70. - bob], [1., 1., 120., 59.], [60., 53.], 0.),
        part([-58., -72. - bob], [1., 62., 94., 17.], [68., 4.], 0.),
        part([50., -40.], [97., 62., 50., 40.], [7., 21.], lift),
        rotor(-50.),
        shade(-50.),
        rotor(16.),
        shade(16.),
        Sprite {
            glow,
            ..part([-4., -88. - bob], [beacon, 1., 28., 28.], [14., 14.], 0.)
        },
        part([41., -47. - bob], [lamp, 31., 28., 26.], [14., 13.], 0.),
    ]
}

impl Scene {
    pub fn set_plow(&self, pose: Option<Pose>) {
        self.plow.set(pose);
    }

    pub(super) fn draw_plow(&self, enc: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
        let Some(pose) = self.plow.get() else {
            return;
        };
        let [left, right] = pose.clip;
        let x = pose.anchor[0];
        if pose.opacity <= 0. || left >= right || x + 104. <= left || x - 60. >= right {
            return;
        }
        let gpu = self.plow_gpu.get_or_init(|| Resources::new(&self.library));
        let parts = sprites(pose);
        enc.setRenderPipelineState(&gpu.pipeline);
        // First on a cleared target. Scale the source but retain its full occlusion
        // of earlier parts so overlapping wheels and body fade as one vehicle.
        enc.setBlendColorRed_green_blue_alpha(0., 0., 0., pose.opacity.clamp(0., 1.));
        unsafe {
            enc.setVertexBytes_length_atIndex(NonNull::from(&parts).cast(), size_of_val(&parts), 9);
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
