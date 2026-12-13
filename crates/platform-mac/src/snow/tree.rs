//! One back-to-front batch in the desktop pass. Only a visible tree needs the atlas.

use super::*;
use effects_core::tree::{Lights, Tree};
use objc2_metal::{
    MTLGPUFamily, MTLOrigin, MTLRegion, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

#[cfg(test)]
mod tests;

const WIDTH: usize = 1200;
const HEIGHT: usize = 732;
static PIXELS: &[u8; WIDTH * HEIGHT * 4] = include_bytes!(concat!(env!("OUT_DIR"), "/tree.bgra"));

// Body centres in tree.svg, in slot order.
const SLOTS: [[f32; 2]; 13] = [
    [53., 52.],
    [75., 53.],
    [42., 79.],
    [66., 86.],
    [87., 79.],
    [34., 107.5],
    [62., 117.],
    [94., 110.],
    [26., 136.],
    [67., 148.],
    [96., 141.],
    [37., 168.],
    [93., 168.],
];

// Tile origins along the wire, with palette index (warm, ruby, sapphire, gold, mint).
const BULBS: [([f32; 2], u8); 17] = [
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
        let atlas = device.newTextureWithDescriptor(&desc).expect("tree atlas");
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
            pipeline: render_pipeline(library, "tree_vs", "tree_fs"),
            atlas,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    tree: Tree,
    origin: [f32; 2],
    scale: f32,
    now: f64,
    reduced: bool,
}

// Base, snow, wire, star, bulbs and an ornament/foreground branch pair per slot.
const CAPACITY: usize = 4 + BULBS.len() + 2 * SLOTS.len();
// Mirrors TreeSprite in tree.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Sprite {
    origin: [f32; 2],
    size: [f32; 2],
    tile: [f32; 2],
    glow: f32,
    scale: f32,
}

impl Frame {
    fn fill(self, sprites: &mut [Sprite; CAPACITY]) -> usize {
        let mut count = 0;
        let mut push = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4], glow| {
            sprites[count] = Sprite {
                origin: [
                    self.origin[0] + x * self.scale,
                    self.origin[1] + y * self.scale,
                ],
                size: [w, h],
                tile: [u, v],
                glow,
                scale: self.scale,
            };
            count += 1;
        };
        push([0., 0.], [1., 1., 130., 200.], 0.);
        if self.tree.snow {
            push([0., 0.], [133., 1., 130., 200.], 0.);
        }
        if self.tree.lights != Lights::Off {
            push([0., 0.], [265., 1., 130., 200.], 0.);
            for (i, (at, color)) in BULBS.into_iter().enumerate() {
                let j = if self.tree.lights == Lights::Warm {
                    0
                } else {
                    color
                };
                let glow = if self.reduced {
                    0.
                } else {
                    // Stagger both phase and period. Keep the uptime clock in double precision.
                    let speed = 0.95 + 0.09 * ((i * 3) % 7) as f64;
                    0.62 + 0.32 * (self.now * speed + i as f64 * 2.4).sin() as f32
                };
                push(at, [1. + 18. * f32::from(j), 225., 16., 16.], glow);
            }
        }
        for (i, ([x, y], id)) in SLOTS.into_iter().zip(self.tree.ornaments).enumerate() {
            if (1..=12).contains(&id) {
                let at = [x - 7., y - 10.];
                // Shorter twigs and recessed branches take the smaller atlas row.
                let (u, v) = match i {
                    0 | 1 | 4 | 5 | 7 | 11 => (193., 225.),
                    _ => (1., 204.),
                };
                push(at, [u + 16. * f32::from(id - 1), v, 14., 17.], 0.);
                // The foreground needles cover the hanger and vary by slot.
                let col = (i % 7) as f32;
                let row = (i / 7) as f32;
                push(at, [230. + 16. * col, 204. + 10. * row, 14., 8.], 0.);
            }
        }
        if self.tree.star {
            push([54., -19.], [200., 204., 22., 22.], 0.);
        }
        count
    }
}

impl Scene {
    /// Scale about the bottom centre in screen points. Media time is in seconds.
    pub fn set_tree(
        &self,
        tree: Tree,
        base: Option<[f64; 2]>,
        scale: f64,
        now: f64,
        reduced: bool,
    ) {
        let scale = scale.clamp(0.6, 1.5);
        self.tree
            .set(base.filter(|_| tree.enabled).map(|[x, y]| Frame {
                tree,
                origin: [(x - 65. * scale) as f32, (y - 200. * scale) as f32],
                scale: scale as f32,
                now,
                reduced,
            }));
    }

    pub(super) fn draw_tree(&self, enc: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
        let Some(frame) = self.tree.get() else {
            return;
        };
        let gpu = self.tree_gpu.get_or_init(|| Resources::new(&self.library));
        let mut sprites = [Sprite::default(); CAPACITY];
        let count = frame.fill(&mut sprites);
        enc.setRenderPipelineState(&gpu.pipeline);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&sprites).cast(),
                size_of_val(&sprites),
                8,
            );
            enc.setFragmentTexture_atIndex(Some(&gpu.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
            );
        }
    }
}
