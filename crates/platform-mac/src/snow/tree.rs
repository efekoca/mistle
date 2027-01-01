//! Desktop sprite batches. The tree and Cozy Box load their own atlases on first draw.

use super::*;
use effects_core::tree::{Lights, MAX_GIFTS, Tree, TreeGifts};
use effects_render::{
    atlas::{TreeSprite as Sprite, gift_sprite_spec},
    lights,
};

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

pub(super) struct Resources {
    pipeline: Render,
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    atlas: Lazy<Texture>,
    batch: Option<Batch>,
}

impl Resources {
    fn new(library: &ProtocolObject<dyn MTLLibrary>) -> Option<Self> {
        Some(Self {
            pipeline: render_pipeline(library, "tree_vs", "tree_fs")?,
            cache: RefCell::default(),
        })
    }
}

fn separate_boxes(gifts: TreeGifts) -> bool {
    gifts.enabled && !gifts.is_empty() && gifts != TreeGifts::default()
}

fn tree_texture(library: &ProtocolObject<dyn MTLLibrary>, gifts: TreeGifts) -> Option<Texture> {
    use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture};
    let texture = atlas_texture(library, WIDTH, HEIGHT, ATLAS)?;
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
    Some(texture)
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
    lights: std::ops::Range<usize>,
}

const BULBS: usize = lights::BULBS.len();
// Base, gifts, wire, star, the bulbs with their light and an ornament/foreground branch pair per
// slot.
const CAPACITY: usize = 3 + MAX_GIFTS + 2 * BULBS + 2 * SLOTS.len();

pub(super) struct BoxResources {
    pipeline: Render,
    atlas: Texture,
}

impl BoxResources {
    fn new(library: &ProtocolObject<dyn MTLLibrary>) -> Option<Self> {
        let [w, h] = atlas::COZY_BOX_SIZE;
        let data = include_bytes!(concat!(env!("OUT_DIR"), "/cozybox.deflate"));
        Some(Self {
            pipeline: render_pipeline(library, "tree_vs", "cozy_box_fs")?,
            atlas: atlas_texture(library, w, h, data)?,
        })
    }
}

impl Layout {
    fn build(self, gifts: TreeGifts) -> Batch {
        let mut batch = Batch {
            layout: self,
            sprites: [Sprite::default(); CAPACITY],
            count: 0,
            lights: 0..0,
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
            batch.lights = start..start + 2 * BULBS;
            for (at, tile) in lights::sprites(self.tree.lights, base) {
                push(at, tile);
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
                cache.atlas = Lazy::default();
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
        if let Some(frame) = self.tree.get()
            && self.draw_tree_frame(enc, frame).is_none()
        {
            self.miss(|unseen| unseen.tree = true);
        }
    }

    fn draw_tree_frame(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        frame: Frame,
    ) -> Option<()> {
        let gpu = self.tree_gpu.get_or(|| Resources::new(&self.library))?;
        let gifts = self.tree_gifts.get();
        let mut cache = gpu.cache.borrow_mut();
        let Cache { atlas, batch } = &mut *cache;
        let atlas = atlas.get_or(|| tree_texture(&self.library, gifts))?;
        let batch = match batch {
            Some(batch) if batch.layout == frame.layout => batch,
            slot => slot.insert(frame.layout.build(gifts)),
        };
        let Layout { tree, reduced, .. } = batch.layout;
        let sprites = &mut batch.sprites[batch.lights.clone()];
        for i in 0..sprites.len() / 2 {
            [sprites[i].glow, sprites[i + BULBS].glow] = lights::glow(&tree, reduced, i, frame.now);
        }
        draw_sprites(enc, &gpu.pipeline, atlas, &batch.sprites, batch.count);
        Some(())
    }

    /// It is drawn `scale` times as large as in its atlas.
    pub fn set_cozy_box(&self, base: Option<[f64; 2]>, scale: f64, inside: bool, foreground: bool) {
        if base.is_none() && self.cozy_box.get().is_some() {
            self.cozy_box_gpu.take();
        }
        self.cozy_box
            .set(base.map(|at| atlas::CozyBox::new(at, scale, inside, foreground)));
    }

    pub(super) fn draw_box(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        frame: atlas::CozyBox,
        after_cat: bool,
    ) {
        let slot = self.cozy_box_gpu.borrow();
        let Some(gpu) = slot.get_or(|| BoxResources::new(&self.library)) else {
            self.miss(|unseen| unseen.cozy_box = true);
            return;
        };
        let layers = frame.layers(after_cat);
        let mut sprites = [Sprite::default(); CAPACITY];
        sprites[..layers.len()].copy_from_slice(layers);
        draw_sprites(enc, &gpu.pipeline, &gpu.atlas, &sprites, layers.len());
    }
}

fn draw_sprites(
    enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    pipeline: &Render,
    atlas: &Texture,
    sprites: &[Sprite; CAPACITY],
    count: usize,
) {
    enc.setRenderPipelineState(pipeline);
    unsafe {
        enc.setVertexBytes_length_atIndex(NonNull::from(sprites).cast(), size_of_val(sprites), 8);
        enc.setFragmentTexture_atIndex(Some(atlas), 0);
        enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
            MTLPrimitiveType::TriangleStrip,
            0,
            4,
            count,
        );
    }
}
