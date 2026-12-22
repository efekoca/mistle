//! One back-to-front batch in the desktop pass. Only a visible tree needs the atlas.

use super::*;
use effects_core::tree::{Lights, MAX_GIFTS, Tree, TreeGifts};
use effects_render::atlas::gift_sprite_spec;

#[cfg(test)]
mod tests;

const WIDTH: usize = 1200;
const HEIGHT: usize = 732;
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tree.deflate"));
#[cfg(test)]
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
    cache: RefCell<Cache>,
}

struct Cache {
    atlas: Texture,
    batch: Option<Batch>,
}

impl Resources {
    fn new(library: &ProtocolObject<dyn MTLLibrary>, gifts: TreeGifts) -> Self {
        Self {
            pipeline: render_pipeline(library, "tree_vs", "tree_fs"),
            cache: RefCell::new(Cache {
                atlas: tree_texture(library, gifts),
                batch: None,
            }),
        }
    }
}

fn separate_boxes(gifts: TreeGifts) -> bool {
    gifts.enabled && !gifts.is_empty() && gifts != TreeGifts::default()
}

fn tree_texture(library: &ProtocolObject<dyn MTLLibrary>, gifts: TreeGifts) -> Texture {
    use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture};
    let texture = atlas_texture(library, WIDTH, HEIGHT, ATLAS);
    if separate_boxes(gifts) {
        // Reuse the original strip, keeping the atlas dimensions and filtering identical.
        // Skip the two transparent points above and below the boxes.
        let data = include_bytes!(concat!(env!("OUT_DIR"), "/gifts.deflate"));
        let pixels = atlas::decompress(data, 324 * 132 * 4);
        let region = MTLRegion {
            origin: MTLOrigin {
                x: 265 * 3,
                y: 163 * 3,
                z: 0,
            },
            size: MTLSize {
                width: 324,
                height: 120,
                depth: 1,
            },
        };
        unsafe {
            texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                0,
                NonNull::from(&pixels[6 * 324 * 4..]).cast(),
                324 * 4,
            );
        }
    }
    texture
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    layout: Layout,
    now: f64,
}

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    tree: Tree,
    origin: [f32; 2],
    scale: f32,
    reduced: bool,
}

struct Batch {
    layout: Layout,
    sprites: [Sprite; CAPACITY],
    count: usize,
    bulbs: std::ops::Range<usize>,
}

// Base, gifts, wire, star, bulbs and an ornament/foreground branch pair per slot.
const CAPACITY: usize = 3 + MAX_GIFTS + BULBS.len() + 2 * SLOTS.len();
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

impl Layout {
    fn build(self, gifts: TreeGifts) -> Batch {
        let mut batch = Batch {
            layout: self,
            sprites: [Sprite::default(); CAPACITY],
            count: 0,
            bulbs: 0..0,
        };
        let mut push = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4]| {
            batch.sprites[batch.count] = Sprite {
                origin: [
                    self.origin[0] + x * self.scale,
                    self.origin[1] + y * self.scale,
                ],
                size: [w, h],
                tile: [u, v],
                glow: 0.,
                scale: self.scale,
            };
            batch.count += 1;
            batch.count
        };
        let base = if self.tree.snow { 133. } else { 1. };
        push([0., 0.], [base, 1., 130., 200.]);
        if self.tree.plain {
            return batch;
        }
        if gifts == TreeGifts::default() {
            // The separately rasterized ribbons differ from the original by up to 11/255.
            push([0., 160.], [265., 163., 130., 40.]);
        } else if gifts.enabled {
            for gift in gifts.items() {
                if let Some(([u, v, w, h], half, y)) = gift_sprite_spec(gift.style) {
                    push([gift.x - half, y], [265. + u, 163. + v - 2., w, h]);
                }
            }
        }
        if self.tree.lights != Lights::Off {
            let start = push([0., 0.], [265., 1., 130., 160.]);
            if !self.reduced {
                batch.bulbs = start..start + BULBS.len();
            }
            for (at, color) in BULBS {
                let j = if self.tree.lights == Lights::Warm {
                    0
                } else {
                    color
                };
                push(at, [1. + 18. * f32::from(j), 225., 16., 16.]);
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
                push(at, [u + 16. * f32::from(id - 1), v, 14., 17.]);
                // The foreground needles cover the hanger and vary by slot.
                let col = (i % 7) as f32;
                let row = (i / 7) as f32;
                push(at, [230. + 16. * col, 204. + 10. * row, 14., 8.]);
            }
        }
        if self.tree.star {
            push([54., -19.], [200., 204., 22., 22.]);
        }
        batch
    }
}

impl Scene {
    pub fn set_tree_gifts(&self, gifts: TreeGifts) {
        let old = self.tree_gifts.replace(gifts);
        if old != gifts
            && let Some(gpu) = self.tree_gpu.get()
        {
            let mut cache = gpu.cache.borrow_mut();
            cache.batch = None;
            // A previous frame can still be sampling the old texture.
            if separate_boxes(old) != separate_boxes(gifts) {
                cache.atlas = tree_texture(&self.library, gifts);
            }
        }
    }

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
                layout: Layout {
                    tree,
                    origin: [(x - 65. * scale) as f32, (y - 200. * scale) as f32],
                    scale: scale as f32,
                    reduced,
                },
                now,
            }));
    }

    pub(super) fn draw_tree(&self, enc: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
        let Some(frame) = self.tree.get() else {
            return;
        };
        let gpu = self
            .tree_gpu
            .get_or_init(|| Resources::new(&self.library, self.tree_gifts.get()));
        let mut cache = gpu.cache.borrow_mut();
        let Cache { atlas, batch } = &mut *cache;
        let batch = match batch {
            Some(batch) if batch.layout == frame.layout => batch,
            slot => slot.insert(frame.layout.build(self.tree_gifts.get())),
        };
        // Stagger both phase and period. Keep the uptime clock in double precision.
        for (i, bulb) in batch.sprites[batch.bulbs.clone()].iter_mut().enumerate() {
            let speed = 0.95 + 0.09 * ((i * 3) % 7) as f64;
            bulb.glow = 0.62 + 0.32 * (frame.now * speed + i as f64 * 2.4).sin() as f32;
        }
        enc.setRenderPipelineState(&gpu.pipeline);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&batch.sprites).cast(),
                size_of_val(&batch.sprites),
                8,
            );
            enc.setFragmentTexture_atIndex(Some(atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                batch.count,
            );
        }
    }
}
