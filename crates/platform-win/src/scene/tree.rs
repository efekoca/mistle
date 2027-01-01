//! Decorated desktop tree pass (one back-to-front instanced batch, lazily loaded).

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use effects_core::tree::{Lights, Tree, TreeGifts};
#[cfg(test)]
use effects_core::tree::{MIN_GIFT_X, TreeGift};
pub use effects_render::atlas::TreeSprite as Sprite;
use effects_render::atlas::{TREE_SIZE, gift_sprite_spec};
use effects_render::lights;

use super::plan::{ResourceId, StageBindings, bgra_atlas_bytes, core_resource, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

pub const ATLAS_WIDTH: usize = TREE_SIZE[0];
pub const ATLAS_HEIGHT: usize = TREE_SIZE[1];
pub const ATLAS_BYTES: usize = bgra_atlas_bytes(ATLAS_WIDTH, ATLAS_HEIGHT);
pub const ATLAS_MIP_LEVELS: u32 = 1;

pub const GIFTS_ATLAS_WIDTH: usize = 324;
pub const GIFTS_ATLAS_HEIGHT: usize = 132;
pub const GIFTS_ATLAS_BYTES: usize = bgra_atlas_bytes(GIFTS_ATLAS_WIDTH, GIFTS_ATLAS_HEIGHT);
const TREE_GIFTS_FILE_LIMIT: u64 = 4096;
static TREE_GIFTS_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
pub const MIN_SCALE: f64 = 0.6;
pub const MAX_SCALE: f64 = 1.5;
pub const DRAW_VERTICES: u32 = 4;

// Body centres in tree.svg, in slot order.
pub const SLOTS: [[f32; 2]; 13] = [
    [53.0, 52.0],
    [75.0, 53.0],
    [42.0, 79.0],
    [66.0, 86.0],
    [87.0, 79.0],
    [34.0, 107.5],
    [62.0, 117.0],
    [94.0, 110.0],
    [26.0, 136.0],
    [67.0, 148.0],
    [96.0, 141.0],
    [37.0, 168.0],
    [93.0, 168.0],
];

const BULBS: usize = lights::BULBS.len();
/// Base, gifts, wire, star, the bulbs with their light and an ornament/foreground branch pair per
/// slot.
pub const CAPACITY: usize = 3 + effects_core::tree::MAX_GIFTS + 2 * BULBS + 2 * SLOTS.len();
pub const SPRITE_BYTES: usize = size_of::<Sprite>();
pub const UNIFORM_BUFFER_BYTES: usize = CAPACITY * SPRITE_BYTES;

#[cfg(any(windows, test))]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tree.deflate"));
#[cfg(any(windows, test))]
static COZY_BOX_ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cozybox.deflate"));
#[cfg(any(windows, test))]
static GIFTS_ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/gifts.deflate"));

fn write_tenths(out: &mut String, x: f32) {
    let tenths = (x * 10.0).round() as i32;
    if tenths % 10 == 0 {
        let _ = write!(out, "{}", tenths / 10);
    } else if tenths < 0 {
        let abs = -tenths;
        let _ = write!(out, "-{}.{}", abs / 10, abs % 10);
    } else {
        let _ = write!(out, "{}.{}", tenths / 10, tenths % 10);
    }
}

pub fn format_tree_gifts_json(gifts: &TreeGifts) -> String {
    let mut out = String::with_capacity(32 + gifts.len() * 24);
    let _ = write!(out, "{{\"enabled\":{},\"items\":[", gifts.enabled);
    for (idx, gift) in gifts.items().iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(out, "{{\"style\":{},\"x\":", gift.style);
        write_tenths(&mut out, gift.x);
        out.push('}');
    }
    out.push_str("]}");
    out
}

pub fn parse_tree_gifts_json(input: &str) -> Option<TreeGifts> {
    serde_json::from_str(input).ok()
}

/// Companion persistence file inside `data_dir` beside `settings.json`.
pub fn tree_gifts_path(data_dir: &Path) -> PathBuf {
    data_dir.join("tree-gifts.json")
}

/// Loads persisted tree gifts from `data_dir/tree-gifts.json`, falling back to
/// `TreeGifts::default()` on missing, non-regular, oversized, unreadable, or corrupt files.
pub fn load_tree_gifts(data_dir: &Path) -> TreeGifts {
    let path = tree_gifts_path(data_dir);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return TreeGifts::default();
    };
    if !meta.is_file() {
        return TreeGifts::default();
    }
    let Ok(file) = File::open(&path) else {
        return TreeGifts::default();
    };
    let mut bytes = Vec::new();
    if file
        .take(TREE_GIFTS_FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return TreeGifts::default();
    }
    if bytes.len() as u64 > TREE_GIFTS_FILE_LIMIT {
        return TreeGifts::default();
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return TreeGifts::default();
    };
    parse_tree_gifts_json(text).unwrap_or_default()
}

/// Atomically persists `gifts` to `data_dir/tree-gifts.json` via a sibling temporary file.
pub fn save_tree_gifts(data_dir: &Path, gifts: &TreeGifts) -> io::Result<()> {
    let path = tree_gifts_path(data_dir);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "invalid tree gifts path"))?;
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let pid = std::process::id();
    let mut attempts = 0usize;
    let (temp_path, file) = loop {
        let seq = TREE_GIFTS_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = path.with_file_name(format!(".{file_name}.{pid}.{seq}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempts < 64 => {
                attempts += 1;
            }
            Err(e) => return Err(e),
        }
    };

    let payload = format!("{}\n", format_tree_gifts_json(gifts));
    let write_result = {
        let mut file = file;
        file.write_all(payload.as_bytes())
            .and_then(|()| file.sync_all())
    };
    let result = write_result.and_then(|()| fs::rename(&temp_path, &path));
    if let Err(err) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}

/// Compile-time check that `TreeSprite` satisfies D3D11 constant-buffer array packing rules.
pub const fn assert_tree_layout() {
    const {
        assert!(SPRITE_BYTES == 32);
        assert!(SPRITE_BYTES % 16 == 0);
        assert!(CAPACITY == 69);
        assert!(UNIFORM_BUFFER_BYTES == 2208);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(ATLAS_WIDTH == 1200 && ATLAS_HEIGHT == 732);
        assert!(GIFTS_ATLAS_WIDTH == 324 && GIFTS_ATLAS_HEIGHT == 132);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub tree: Tree,
    pub gifts: TreeGifts,
    pub origin: [f32; 2],
    pub scale: f32,
    pub reduced: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub layout: Layout,
    pub now: f64,
}

/// Builds a tree frame, or `None` when the tree is disabled or unplaced.
pub fn frame(
    tree: Tree,
    gifts: &TreeGifts,
    base: Option<[f64; 2]>,
    scale: f64,
    now: f64,
    reduced: bool,
) -> Option<Frame> {
    let scale = scale.clamp(MIN_SCALE, MAX_SCALE);
    base.filter(|_| tree.enabled).map(|[x, y]| Frame {
        layout: Layout {
            tree,
            gifts: *gifts,
            origin: [(x - 65.0 * scale) as f32, (y - 200.0 * scale) as f32],
            scale: scale as f32,
            reduced,
        },
        now,
    })
}

#[derive(Clone, Debug)]
pub struct Batch {
    pub layout: Layout,
    pub sprites: [Sprite; CAPACITY],
    pub count: usize,
    pub lights: Range<usize>,
}

#[derive(Clone, Debug)]
pub struct GiftBatch {
    pub sprites: [Sprite; CAPACITY],
    pub count: usize,
}

impl Layout {
    pub fn build(self) -> Batch {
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
                glow: 0.0,
                scale: self.scale,
            };
            batch.count += 1;
            batch.count
        };

        let base = if self.tree.snow { 133.0 } else { 1.0 };
        push([0.0, 0.0], [base, 1.0, 130.0, 200.0]);
        if self.tree.plain {
            return batch;
        }
        if self.tree.lights != Lights::Off {
            let start = push([0.0, 0.0], [265.0, 1.0, 130.0, 160.0]);
            batch.lights = start..start + 2 * BULBS;
            for (at, tile) in lights::sprites(self.tree.lights, base) {
                push(at, tile);
            }
        }
        for (i, ([x, y], id)) in SLOTS.into_iter().zip(self.tree.ornaments).enumerate() {
            if (1..=12).contains(&id) {
                let at = [x - 7.0, y - 10.0];
                // Shorter twigs and recessed branches take the smaller atlas row.
                let (u, v) = match i {
                    0 | 1 | 4 | 5 | 7 | 11 => (193.0, 225.0),
                    _ => (1.0, 204.0),
                };
                push(at, [u + 16.0 * f32::from(id - 1), v, 14.0, 17.0]);
                // Foreground needles cover the hanger and vary by slot.
                let col = (i % 7) as f32;
                let row = (i / 7) as f32;
                push(at, [230.0 + 16.0 * col, 204.0 + 10.0 * row, 14.0, 8.0]);
            }
        }
        if self.tree.star {
            push([54.0, -19.0], [200.0, 204.0, 22.0, 22.0]);
        }
        batch
    }

    pub fn build_gifts(&self) -> GiftBatch {
        let mut batch = GiftBatch {
            sprites: [Sprite::default(); CAPACITY],
            count: 0,
        };
        if self.tree.plain || !self.gifts.enabled {
            return batch;
        }
        for gift in self.gifts.items() {
            let Some(([u, v, w, h], half_w, top_y)) = gift_sprite_spec(gift.style) else {
                continue;
            };
            if batch.count >= CAPACITY {
                break;
            }
            batch.sprites[batch.count] = Sprite {
                origin: [
                    self.origin[0] + (gift.x - half_w) * self.scale,
                    self.origin[1] + top_y * self.scale,
                ],
                size: [w, h],
                tile: [u, v],
                glow: 0.0,
                scale: self.scale,
            };
            batch.count += 1;
        }
        batch
    }
}

impl Batch {
    pub fn update_glow(&mut self, now: f64) {
        let Layout { tree, reduced, .. } = self.layout;
        let sprites = &mut self.sprites[self.lights.clone()];
        for i in 0..sprites.len() / 2 {
            [sprites[i].glow, sprites[i + BULBS].glow] = lights::glow(&tree, reduced, i, now);
        }
    }
}

/// Caches the static sprite layout and updates only the lights per frame.
#[derive(Debug, Default)]
pub struct BatchCache(Option<Batch>);

impl BatchCache {
    pub fn prepare(&mut self, frame: Frame) -> (&Batch, bool) {
        let rebuilt = self
            .0
            .as_ref()
            .is_none_or(|batch| batch.layout != frame.layout);
        if rebuilt {
            self.0 = None;
        }
        let batch = self.0.get_or_insert_with(|| frame.layout.build());
        batch.update_glow(frame.now);
        (batch, rebuilt)
    }
}

/// Logical GPU resources bound by `tree_vs` and `tree_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TreeResource {
    Core(ResourceId),
    Sprites,
    Atlas,
    LinearSampler,
}

impl TreeResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Sprites => matches!(class, RegisterClass::Cbv),
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `tree_vs` / `tree_fs` to its resource.
pub const fn tree_resource(group: u32, binding: u32) -> Option<TreeResource> {
    match (group, binding) {
        (0, 8) => Some(TreeResource::Sprites),
        (1, 0) => Some(TreeResource::Atlas),
        (1, 1) => Some(TreeResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(TreeResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the tree graphics pipeline.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub tree_vs: StageBindings<TreeResource>,
    pub tree_fs: StageBindings<TreeResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        Self::with_fragment("tree_fs")
    }

    fn with_fragment(fragment: &str) -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                tree_resource(g, b).filter(|res| res.supports(class))
            })
        };
        let tree_vs = stage("tree_vs", Stage::Vertex)?;
        let tree_fs = stage(fragment, Stage::Fragment)?;
        Ok(Self {
            vs_srv_slots: tree_vs.srv_slots(),
            ps_srv_slots: tree_fs.srv_slots(),
            tree_vs,
            tree_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11SamplerState,
        ID3D11ShaderResourceView,
    };

    use super::{
        ATLAS, ATLAS_HEIGHT, ATLAS_MIP_LEVELS, ATLAS_WIDTH, BatchCache, BindPlan, CAPACITY,
        DRAW_VERTICES, Frame, GIFTS_ATLAS, GIFTS_ATLAS_HEIGHT, GIFTS_ATLAS_WIDTH, Sprite,
        TreeResource, UNIFORM_BUFFER_BYTES, assert_tree_layout,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics, create_bgra_atlas,
        create_dynamic_cbuffer, upload_cbuffer,
    };

    pub(crate) struct Pass {
        sprites: SpritePass,
        gifts: ID3D11ShaderResourceView,
        cache: BatchCache,
    }

    pub(crate) struct SpritePass {
        plan: BindPlan,
        pipeline: GraphicsPipeline,
        atlas: ID3D11ShaderResourceView,
        uniforms: ID3D11Buffer,
    }

    struct TreeFrame<'a> {
        shared: &'a Shared,
        next: usize,
        uniforms: &'a ID3D11Buffer,
        atlas_srv: &'a ID3D11ShaderResourceView,
    }

    impl BindResources<TreeResource> for TreeFrame<'_> {
        fn cbv(&self, resource: TreeResource) -> Option<ID3D11Buffer> {
            match resource {
                TreeResource::Core(core) => self.shared.core_cbv(core),
                TreeResource::Sprites => Some(self.uniforms.clone()),
                TreeResource::Atlas | TreeResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: TreeResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                TreeResource::Core(core) => self.shared.core_srv(core, self.next),
                TreeResource::Atlas => Some(self.atlas_srv.clone()),
                TreeResource::Sprites | TreeResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: TreeResource) -> Option<ID3D11SamplerState> {
            match resource {
                TreeResource::LinearSampler => Some(self.shared.linear_sampler()),
                TreeResource::Core(_) | TreeResource::Sprites | TreeResource::Atlas => None,
            }
        }
    }

    impl SpritePass {
        fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            [width, height]: [usize; 2],
            data: &[u8],
            name: &str,
            fragment: &str,
        ) -> Result<Self, String> {
            const { assert_tree_layout() };
            let plan = BindPlan::with_fragment(fragment)?;
            let pipeline = compile_graphics(device, "tree_vs", fragment)?;
            let (_, atlas) =
                create_bgra_atlas(device, context, width, height, data, ATLAS_MIP_LEVELS, name)?;
            let uniforms = create_dynamic_cbuffer(device, UNIFORM_BUFFER_BYTES)?;
            Ok(Self {
                plan,
                pipeline,
                atlas,
                uniforms,
            })
        }

        pub(crate) fn cozy_box(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            Self::new(
                device,
                context,
                effects_render::atlas::COZY_BOX_SIZE,
                super::COZY_BOX_ATLAS,
                "cozy box",
                "cozy_box_fs",
            )
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (0, self.plan.vs_srv_slots, self.plan.ps_srv_slots)
        }

        fn batch(
            &self,
            shared: &Shared,
            next: usize,
            atlas_srv: &ID3D11ShaderResourceView,
            sprites: &[Sprite; CAPACITY],
            count: usize,
        ) -> bool {
            if !upload_cbuffer(&shared.context, &self.uniforms, sprites, "TreeSprite") {
                return false;
            }
            let bindings = TreeFrame {
                shared,
                next,
                uniforms: &self.uniforms,
                atlas_srv,
            };
            shared.draw_strips(
                &self.pipeline,
                &self.plan.tree_vs,
                &self.plan.tree_fs,
                &bindings,
                DRAW_VERTICES,
                count as u32,
            );
            true
        }

        /// False when the sprites could not reach the GPU.
        pub(crate) fn draw(&self, shared: &Shared, next: usize, sprites: &[Sprite]) -> bool {
            let mut padded = [Sprite::default(); CAPACITY];
            padded[..sprites.len()].copy_from_slice(sprites);
            self.batch(shared, next, &self.atlas, &padded, sprites.len())
        }
    }

    impl Pass {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            let sprites = SpritePass::new(
                device,
                context,
                [ATLAS_WIDTH, ATLAS_HEIGHT],
                ATLAS,
                "tree",
                "tree_fs",
            )?;
            let (_, gifts) = create_bgra_atlas(
                device,
                context,
                GIFTS_ATLAS_WIDTH,
                GIFTS_ATLAS_HEIGHT,
                GIFTS_ATLAS,
                ATLAS_MIP_LEVELS,
                "gifts",
            )?;
            Ok(Self {
                sprites,
                gifts,
                cache: BatchCache::default(),
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            self.sprites.slot_counts()
        }

        /// False when the tree itself could not be drawn.
        pub(crate) fn draw(&mut self, shared: &Shared, next: usize, frame: Frame) -> bool {
            let gifts = frame.layout.build_gifts();
            let (batch, _) = self.cache.prepare(frame);
            let pass = &self.sprites;
            if gifts.count == 0 {
                return pass.batch(shared, next, &pass.atlas, &batch.sprites, batch.count);
            }
            // The gifts go between the base and the decorations.
            let drawn = pass.batch(shared, next, &pass.atlas, &batch.sprites, 1);
            if drawn
                && pass.batch(shared, next, &self.gifts, &gifts.sprites, gifts.count)
                && batch.count > 1
            {
                pass.draw(shared, next, &batch.sprites[1..batch.count]);
            }
            drawn
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::DENSITIES;
        use effects_core::tree::{LightMode, Lights, Tree, TreeGift, TreeGifts};
        use effects_render::Snow;

        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_seed_pile_buffer, create_warp_device, readback_bgra,
        };
        use crate::scene::{PileCopy, Scene};

        const FULL: Tree = Tree {
            enabled: true,
            snow: true,
            star: true,
            lights: Lights::Color,
            light_mode: LightMode::Twinkle,
            ornaments: [1, 7, 11, 2, 5, 6, 9, 4, 1, 8, 3, 12, 10],
            plain: false,
        };

        #[test]
        fn warp_the_tree_and_the_box_end_at_the_surface_of_the_snow() {
            const WIDTH: usize = 192;
            const HEIGHT: usize = 240;
            const SNOW: usize = 12;

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) =
                create_offscreen_target(&device, WIDTH as u32, HEIGHT as u32);
            let seed = create_seed_pile_buffer(&device, SNOW as u32 * 256);
            let draw = |place: &dyn Fn(&mut Scene)| {
                let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");
                place(&mut scene);
                let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
                snow.set_power_scale(0.0);
                for step in 0..3 {
                    let copy = (step == 0).then_some(PileCopy {
                        source: &seed,
                        src_slot: 0,
                        dst_slot: 0,
                    });
                    let params = *snow.step(&[], &[]);
                    assert!(scene.render(
                        &rtv,
                        WIDTH as u32,
                        HEIGHT as u32,
                        &params,
                        copy.as_slice()
                    ));
                }
                readback_bgra(&context, &target, &staging, WIDTH, HEIGHT)
            };
            let at = Some([96.0, HEIGHT as f64]);
            let alone = draw(&|_| {});
            let tree = draw(&|scene| {
                scene.set_tree(FULL, &TreeGifts::default(), at, 1.0, 2.0, false);
            });
            let cozy_box = draw(&|scene| scene.set_cozy_box(at, 1., false, false));
            let rows = |from: usize, to: usize| from * WIDTH * 4..to * WIDTH * 4;
            let surface = HEIGHT - SNOW;
            for (name, both) in [("The tree", tree), ("The box", cozy_box)] {
                let above = rows(surface - 8, surface - 4);
                assert!(both[above.clone()] != alone[above], "{name} is missing");
                let below = rows(surface + 2, HEIGHT);
                assert!(
                    both[below.clone()] == alone[below],
                    "{name} stands before the snow"
                );
            }
        }

        #[test]
        fn warp_tree_renders_premultiplied_and_stays_lazy_when_skipped() {
            const WIDTH: u32 = 192;
            const HEIGHT: u32 = 240;

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            snow.set_power_scale(0.0);
            let params = *snow.step(&[], &[]);
            let default_gifts = TreeGifts::default();

            // Disabled or unplaced tree submits no GPU work and keeps the pass uninitialized.
            scene.set_tree(
                Tree::default(),
                &default_gifts,
                Some([96.0, 232.0]),
                1.0,
                0.0,
                false,
            );
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_tree());
            scene.set_tree(FULL, &default_gifts, None, 1.0, 0.0, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_tree());
            let blank = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(blank.iter().all(|&b| b == 0));

            // Full decorated tree with default gifts draws premultiplied pixels.
            scene.set_tree(FULL, &default_gifts, Some([96.0, 232.0]), 1.0, 2.0, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(scene.has_tree());
            let decorated =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(decorated, blank, "tree pass did not change the image");
            let (translucent, over) = effects_render::premultiplied_check(&decorated);
            assert!(translucent > 0, "expected antialiased tree edges");
            assert_eq!(over, 0, "found {over} non-premultiplied tree pixels");

            // Disabling gifts changes the rendered image while keeping output premultiplied.
            let no_gifts = TreeGifts::new(false, default_gifts.items());
            scene.set_tree(FULL, &no_gifts, Some([96.0, 232.0]), 1.0, 2.0, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let without_gifts =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(without_gifts, decorated);
            assert_eq!(effects_render::premultiplied_check(&without_gifts).1, 0);

            // Custom gift layout renders distinctly and stays premultiplied.
            let custom_gifts = TreeGifts::new(true, &[TreeGift { style: 1, x: 65.0 }]);
            scene.set_tree(FULL, &custom_gifts, Some([96.0, 232.0]), 1.0, 2.0, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let with_custom =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(with_custom, without_gifts);
            assert_ne!(with_custom, decorated);
            assert_eq!(effects_render::premultiplied_check(&with_custom).1, 0);

            // Plain switch hides decorations and gifts without breaking premultiplied output.
            scene.set_tree(
                Tree {
                    plain: true,
                    ..FULL
                },
                &default_gifts,
                Some([96.0, 232.0]),
                1.0,
                2.0,
                true,
            );
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let plain = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(plain, blank);
            assert_ne!(plain, decorated);
            assert_eq!(effects_render::premultiplied_check(&plain).1, 0);

            // Clearing the tree restores a blank frame.
            scene.set_tree(FULL, &default_gifts, None, 1.0, 2.0, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let cleared =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(cleared, blank);

            scene.set_cozy_box(Some([96., 232.]), 1., false, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let empty_box =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(empty_box, blank);
            assert_eq!(effects_render::premultiplied_check(&empty_box).1, 0);
            scene.set_cozy_box(Some([96., 232.]), 1., true, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert_eq!(
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize),
                empty_box
            );
            scene.set_cozy_box(None, 1., false, false);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert_eq!(
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize),
                blank
            );
        }
    }
}

#[cfg(windows)]
pub(super) use sys::{Pass, SpritePass};

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::shaders;
    use effects_core::tree::LightMode;

    #[test]
    fn cozy_box_layers_use_the_same_ground_and_their_own_window_mask() {
        use effects_render::atlas::{COZY_BOX_SIZE, CozyBox, decompress};
        let [w, h] = COZY_BOX_SIZE;
        let pixels = decompress(COZY_BOX_ATLAS, w * h * 4);
        let plan = BindPlan::with_fragment("cozy_box_fs").unwrap();
        assert_eq!(
            plan.tree_fs.srv_slots(),
            BindPlan::build().unwrap().tree_fs.srv_slots()
        );
        for layer in pixels.chunks_exact(w * h * 2) {
            assert!(layer.chunks_exact(4).any(|p| p[3] == 255));
            assert_eq!(effects_render::premultiplied_check(layer).1, 0);
        }
        for (scale, front) in [(1., false), (1., true), (0.8, false), (2., true)] {
            let empty = CozyBox::new([300.5, 478.], scale, false, front);
            let nested = CozyBox::new([300.5, 478.], scale, true, front);
            assert!(empty.layers(true).is_empty());
            for (i, sprite) in empty.layers(false).iter().enumerate() {
                assert_eq!(
                    sprite.origin,
                    [300.5 - 52. * scale, 478. - 38. * scale].map(|v| v as f32)
                );
                assert_eq!(sprite.scale, scale as f32);
                assert_eq!(sprite.size, [108., 41.]);
                assert_eq!(sprite.tile, [0., 41. * i as f32]);
                assert_eq!(sprite.glow, f32::from(front));
                assert_eq!(nested.layers(i == 1), &[*sprite]);
            }
        }
    }

    const FULL: Tree = Tree {
        enabled: true,
        snow: true,
        star: true,
        lights: Lights::Color,
        light_mode: LightMode::Twinkle,
        ornaments: [1, 7, 11, 2, 5, 6, 9, 4, 1, 8, 3, 12, 10],
        plain: false,
    };

    const UNTRIMMED: Tree = Tree {
        snow: false,
        star: false,
        lights: Lights::Off,
        ornaments: [0; 13],
        ..FULL
    };

    #[test]
    fn tree_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_tree_layout();
        let check_field = |name: &str, offset: usize, size: usize| {
            assert_eq!(offset % 4, 0, "{name} not 4-byte aligned");
            assert_eq!(
                offset / 16,
                (offset + size - 1) / 16,
                "{name} ({size}B at {offset}) crosses a 16-byte HLSL cbuffer register boundary"
            );
        };
        check_field("Sprite::origin", offset_of!(Sprite, origin), 8);
        check_field("Sprite::size", offset_of!(Sprite, size), 8);
        check_field("Sprite::tile", offset_of!(Sprite, tile), 8);
        check_field("Sprite::glow", offset_of!(Sprite, glow), 4);
        check_field("Sprite::scale", offset_of!(Sprite, scale), 4);
        assert_eq!(offset_of!(Sprite, scale) + 4, SPRITE_BYTES);
        assert_eq!(ATLAS_BYTES, 1200 * 732 * 4);
        assert_eq!(
            effects_render::atlas::decompress(ATLAS, ATLAS_BYTES).len(),
            ATLAS_BYTES
        );
        assert_eq!(GIFTS_ATLAS_BYTES, 324 * 132 * 4);
        assert_eq!(
            effects_render::atlas::decompress(GIFTS_ATLAS, GIFTS_ATLAS_BYTES).len(),
            GIFTS_ATLAS_BYTES
        );

        let vs = shaders::entry_point("tree_vs").expect("tree_vs");
        assert!(
            vs.source
                .contains("cbuffer tree_sprites : register(b1) { TreeSprite tree_sprites[69]; }")
        );
    }

    #[test]
    fn tree_skip_conditions_and_scale_clamping_match_metal() {
        let gifts = TreeGifts::default();
        assert!(
            frame(
                Tree::default(),
                &gifts,
                Some([96.0, 232.0]),
                1.0,
                0.0,
                false
            )
            .is_none()
        );
        assert!(frame(FULL, &gifts, None, 1.0, 0.0, false).is_none());

        let normal = frame(FULL, &gifts, Some([96.0, 232.0]), 1.0, 3.5, false).expect("visible");
        assert_eq!(normal.layout.origin, [31.0, 32.0]);
        assert_eq!(normal.layout.scale, 1.0);
        assert_eq!(normal.layout.gifts, gifts);
        assert_eq!(normal.now, 3.5);
        assert!(!normal.layout.reduced);

        let small = frame(FULL, &gifts, Some([100.0, 200.0]), 0.1, 0.0, true).expect("clamped min");
        assert_eq!(small.layout.scale, 0.6);
        assert_eq!(
            small.layout.origin,
            [(100.0 - 65.0 * 0.6) as f32, (200.0 - 200.0 * 0.6) as f32]
        );

        let large = frame(FULL, &gifts, Some([100.0, 200.0]), 3.0, 0.0, true).expect("clamped max");
        assert_eq!(large.layout.scale, 1.5);
        assert_eq!(
            large.layout.origin,
            [(100.0 - 65.0 * 1.5) as f32, (200.0 - 200.0 * 1.5) as f32]
        );
    }

    #[test]
    fn tree_batch_builds_exact_sprites_paint_order_and_caches_layout() {
        let default_gifts = TreeGifts::default();

        // Plain tree emits only the base sprite and hides gifts, choosing snow vs bare tile.
        for (snow, expected_u) in [(false, 1.0), (true, 133.0)] {
            let layout = Layout {
                tree: Tree {
                    plain: true,
                    snow,
                    ..FULL
                },
                gifts: default_gifts,
                origin: [31.0, 32.0],
                scale: 1.0,
                reduced: false,
            };
            let batch = layout.build();
            assert_eq!(batch.count, 1);
            assert!(batch.lights.is_empty());
            assert_eq!(batch.sprites[0].tile, [expected_u, 1.0]);
            assert_eq!(batch.sprites[0].size, [130.0, 200.0]);
            assert_eq!(layout.build_gifts().count, 0);
        }

        // Untrimmed (not plain) emits only base in tree batch, and 3 default sprites in gift batch.
        let mut layout = Layout {
            tree: UNTRIMMED,
            gifts: default_gifts,
            origin: [31.0, 32.0],
            scale: 1.0,
            reduced: true,
        };
        let bare = layout.build();
        assert_eq!(bare.count, 1);
        let gift_batch = layout.build_gifts();
        assert_eq!(gift_batch.count, 3);
        assert_eq!(gift_batch.sprites[0].origin, [33.0, 192.0]);
        assert_eq!(gift_batch.sprites[0].tile, [37.0, 2.0]);
        assert_eq!(gift_batch.sprites[0].size, [28.0, 40.0]);
        assert_eq!(gift_batch.sprites[1].origin, [45.0, 202.0]);
        assert_eq!(gift_batch.sprites[1].tile, [67.0, 12.0]);
        assert_eq!(gift_batch.sprites[1].size, [40.0, 30.0]);
        assert_eq!(gift_batch.sprites[2].origin, [126.0, 198.0]);
        assert_eq!(gift_batch.sprites[2].tile, [1.0, 8.0]);
        assert_eq!(gift_batch.sprites[2].size, [34.0, 34.0]);

        // Disabled or empty gifts produce an empty gift batch.
        let disabled_gifts = Layout {
            gifts: TreeGifts::new(false, default_gifts.items()),
            ..layout
        };
        assert_eq!(disabled_gifts.build_gifts().count, 0);
        let empty_gifts = Layout {
            gifts: TreeGifts::new(true, &[]),
            ..layout
        };
        assert_eq!(empty_gifts.build_gifts().count, 0);

        // Only occupied ornament slots draw their foreground branch immediately after.
        for (i, id, ornament_tile, branch_tile) in [
            (0, 12, [369.0, 225.0], [230.0, 204.0]),
            (6, 1, [1.0, 204.0], [326.0, 204.0]),
            (7, 12, [369.0, 225.0], [230.0, 214.0]),
            (12, 1, [1.0, 204.0], [310.0, 214.0]),
        ] {
            layout.tree.ornaments[i] = id;
            let batch = layout.build();
            assert_eq!(batch.count, 3);
            let [x, y] = SLOTS[i];
            let ornament = batch.sprites[1];
            let branch = batch.sprites[2];
            assert_eq!(ornament.origin, [31.0 + x - 7.0, 32.0 + y - 10.0]);
            assert_eq!(ornament.tile, ornament_tile);
            assert_eq!(ornament.size, [14.0, 17.0]);
            assert_eq!(branch.origin, ornament.origin);
            assert_eq!(branch.tile, branch_tile);
            assert_eq!(branch.size, [14.0, 8.0]);
            assert_eq!(branch.glow, 0.0);
            layout.tree.ornaments[i] = 0;
        }

        // Gifts use a separate batch on Windows (base + wire + bulbs + ornaments/branches + star).
        let full = Layout {
            tree: FULL,
            gifts: default_gifts,
            origin: [31.0, 32.0],
            scale: 1.0,
            reduced: false,
        }
        .build();
        assert_eq!(full.count, CAPACITY - effects_core::tree::MAX_GIFTS);
        assert_eq!(full.lights, 2..2 + 2 * BULBS);
        assert_eq!(full.sprites[1].tile, [265.0, 1.0]);
        assert_eq!(full.sprites[full.count - 1].tile, [200.0, 204.0]);
        assert_eq!(full.sprites[full.count - 1].origin, [85.0, 13.0]);

        let warm = Layout {
            tree: Tree {
                lights: Lights::Warm,
                ..FULL
            },
            gifts: default_gifts,
            origin: [31.0, 32.0],
            scale: 1.0,
            reduced: true,
        }
        .build();
        for bulb in &warm.sprites[2 + BULBS..2 + 2 * BULBS] {
            assert_eq!(bulb.tile, [1.0, 225.0]);
        }

        // BatchCache reuses layout across clock ticks and updates the lights.
        let mut cache = BatchCache::default();
        let f0 = frame(
            FULL,
            &default_gifts,
            Some([96.0, 232.0]),
            1.0,
            8_000_000.0,
            false,
        )
        .unwrap();
        let (b0, rebuilt0) = cache.prepare(f0);
        assert!(rebuilt0);
        let glows = |b: &Batch| b.sprites[b.lights.clone()].iter().map(|s| s.glow).collect();
        let glows0: Vec<f32> = glows(b0);
        let (thrown, bulbs) = glows0.split_at(BULBS);
        assert!(thrown.iter().all(|&g| (-6.0..=-1.0).contains(&g)));
        assert!(bulbs.iter().all(|&g| (0.0..=1.0).contains(&g)));

        let f1 = Frame {
            now: f0.now + 1.0,
            ..f0
        };
        let (b1, rebuilt1) = cache.prepare(f1);
        assert!(!rebuilt1);
        assert_ne!(glows0, glows(b1));

        // Reduce Motion keeps every bulb fully lit.
        let mut still = BatchCache::default();
        let mut reduced = f0;
        reduced.layout.reduced = true;
        let (steady, _) = still.prepare(reduced);
        let lit = &steady.sprites[2 + BULBS..2 + 2 * BULBS];
        assert!(lit.iter().all(|s| s.glow == 1.0));

        let f2 = frame(
            FULL,
            &default_gifts,
            Some([106.5, 228.0]),
            1.0,
            f1.now,
            false,
        )
        .unwrap();
        let (_, rebuilt2) = cache.prepare(f2);
        assert!(rebuilt2);

        let alt_gifts = TreeGifts::new(false, default_gifts.items());
        let f3 = frame(FULL, &alt_gifts, Some([106.5, 228.0]), 1.0, f1.now, false).unwrap();
        let (_, rebuilt3) = cache.prepare(f3);
        assert!(rebuilt3);
    }

    #[test]
    fn tree_gifts_sanitize_json_round_trip_and_persistence() {
        assert_eq!(gift_sprite_spec(0), None);
        assert_eq!(
            gift_sprite_spec(1),
            Some(([1.0, 8.0, 34.0, 34.0], 17.0, 166.0))
        );
        assert_eq!(
            gift_sprite_spec(2),
            Some(([37.0, 2.0, 28.0, 40.0], 14.0, 160.0))
        );
        assert_eq!(
            gift_sprite_spec(3),
            Some(([67.0, 12.0, 40.0, 30.0], 20.0, 170.0))
        );
        assert_eq!(gift_sprite_spec(4), None);

        // Default arrangement matches original Tree.png gift positions and formats compactly.
        let default_gifts = TreeGifts::default();
        assert!(default_gifts.enabled);
        assert_eq!(
            default_gifts.items(),
            &[
                TreeGift { style: 2, x: 16.0 },
                TreeGift { style: 3, x: 34.0 },
                TreeGift { style: 1, x: 112.0 },
            ]
        );
        let default_json = format_tree_gifts_json(&default_gifts);
        assert_eq!(
            default_json,
            r#"{"enabled":true,"items":[{"style":2,"x":16},{"style":3,"x":34},{"style":1,"x":112}]}"#
        );
        assert_eq!(parse_tree_gifts_json(&default_json), Some(default_gifts));

        // Fractional, negative, and empty formatting round-trip cleanly.
        let fractional = TreeGifts::new(
            false,
            &[
                TreeGift { style: 1, x: -0.5 },
                TreeGift { style: 2, x: 16.5 },
                TreeGift { style: 3, x: -12.0 },
                TreeGift { style: 1, x: 0.0 },
            ],
        );
        assert_eq!(
            format_tree_gifts_json(&fractional),
            r#"{"enabled":false,"items":[{"style":1,"x":-0.5},{"style":2,"x":16.5},{"style":3,"x":-12},{"style":1,"x":0}]}"#
        );
        assert_eq!(
            parse_tree_gifts_json(&format_tree_gifts_json(&fractional)),
            Some(fractional)
        );
        let empty = TreeGifts::new(true, &[]);
        assert_eq!(
            format_tree_gifts_json(&empty),
            r#"{"enabled":true,"items":[]}"#
        );
        assert_eq!(
            parse_tree_gifts_json(r#"{"enabled":true,"items":[]}"#),
            Some(empty)
        );

        // Whitespace, reversed field orders, clamping, and 0.1 rounding are accepted.
        let parsed = parse_tree_gifts_json(
            "  { \"items\" : [ { \"x\" : -99.9 , \"style\" : 2 } , { \"x\" : 16.56 , \"style\" : 1 } ] , \"enabled\" : true } \n",
        )
        .unwrap();
        assert_eq!(
            parsed,
            TreeGifts::new(
                true,
                &[
                    TreeGift {
                        style: 2,
                        x: MIN_GIFT_X
                    },
                    TreeGift { style: 1, x: 16.6 },
                ],
            )
        );

        // Strict parser rejects malformed, unknown/duplicate keys, > MAX_GIFTS, invalid styles,
        // and non-finite or malformed numbers.
        let seven_items = r#"{"enabled":true,"items":[{"style":1,"x":0},{"style":1,"x":1},{"style":1,"x":2},{"style":1,"x":3},{"style":1,"x":4},{"style":1,"x":5},{"style":1,"x":6}]}"#;
        for bad in [
            "",
            "{}",
            "not json",
            r#"{"enabled":true}"#,
            r#"{"items":[]}"#,
            r#"{"enabled":true,"items":[],"extra":1}"#,
            r#"{"enabled":true,"enabled":false,"items":[]}"#,
            r#"{"enabled":true,"items":[],"items":[]}"#,
            r#"{"enabled":"true","items":[]}"#,
            r#"{"enabled":true,"items":null}"#,
            r#"{"enabled":true,"items":[{}]}"#,
            r#"{"enabled":true,"items":[{"style":0,"x":10}]}"#,
            r#"{"enabled":true,"items":[{"style":4,"x":10}]}"#,
            r#"{"enabled":true,"items":[{"style":1.0,"x":10}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"style":2,"x":10}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":10,"x":20}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":10,"extra":0}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":1e40}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":01}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":1.}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":+5}]}"#,
            r#"{"enabled":true,"items":[{"style":1,"x":10},]}"#,
            r#"{"enabled":true,"items":[],}"#,
            r#"{"enabled":true,"items":[]} trailing"#,
            seven_items,
        ] {
            assert_eq!(parse_tree_gifts_json(bad), None, "{bad}");
        }

        // Companion file persistence round-trips and falls back safely on bad files.
        let dir = std::env::temp_dir().join(format!(
            "mistle-win-tree-gifts-persist-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let data_dir = dir.join("nested");
        let path = tree_gifts_path(&data_dir);
        assert_eq!(path, data_dir.join("tree-gifts.json"));

        assert_eq!(load_tree_gifts(&data_dir), TreeGifts::default());
        save_tree_gifts(&data_dir, &fractional).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{}\n", format_tree_gifts_json(&fractional))
        );
        assert_eq!(load_tree_gifts(&data_dir), fractional);

        save_tree_gifts(&data_dir, &empty).unwrap();
        assert_eq!(load_tree_gifts(&data_dir), empty);

        fs::write(&path, b"corrupt").unwrap();
        assert_eq!(load_tree_gifts(&data_dir), TreeGifts::default());
        fs::write(&path, b"\xff\xfe").unwrap();
        assert_eq!(load_tree_gifts(&data_dir), TreeGifts::default());
        fs::write(
            &path,
            format!("{{\"enabled\":false,\"items\":[]}} {}", " ".repeat(5000)),
        )
        .unwrap();
        assert_eq!(load_tree_gifts(&data_dir), TreeGifts::default());

        let as_dir = dir.join("dir-case");
        fs::create_dir_all(tree_gifts_path(&as_dir)).unwrap();
        assert_eq!(load_tree_gifts(&as_dir), TreeGifts::default());
        assert!(save_tree_gifts(&as_dir, &fractional).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tree_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("tree bind plan");
        for (name, stage) in [("tree_vs", &plan.tree_vs), ("tree_fs", &plan.tree_fs)] {
            let entry = shaders::entry_point(name).expect(name);
            let planned =
                stage.cbvs.len() + stage.srvs.len() + stage.uavs.len() + stage.samplers.len();
            assert_eq!(planned, entry.bindings.len(), "binding count for {name}");
            for b in entry.bindings {
                let list = match b.class {
                    RegisterClass::Cbv => &stage.cbvs,
                    RegisterClass::Srv => &stage.srvs,
                    RegisterClass::Uav => &stage.uavs,
                    RegisterClass::Sampler => &stage.samplers,
                };
                assert!(
                    list.iter().any(|slot| slot.register == b.register),
                    "missing register {}{} in plan for {name}",
                    b.class.prefix(),
                    b.register
                );
            }
        }

        assert_eq!(plan.vs_srv_slots, 0);
        assert_eq!(plan.ps_srv_slots, 3);
        assert_eq!(
            tree_resource(0, 0),
            Some(TreeResource::Core(ResourceId::Params))
        );
        assert_eq!(tree_resource(0, 8), Some(TreeResource::Sprites));
        assert_eq!(tree_resource(1, 0), Some(TreeResource::Atlas));
        assert_eq!(tree_resource(1, 1), Some(TreeResource::LinearSampler));
        assert_eq!(tree_resource(1, 9), None);
        assert!(TreeResource::Sprites.supports(RegisterClass::Cbv));
        assert!(!TreeResource::Sprites.supports(RegisterClass::Srv));
        assert!(TreeResource::Atlas.supports(RegisterClass::Srv));
        assert!(TreeResource::LinearSampler.supports(RegisterClass::Sampler));
    }
}
