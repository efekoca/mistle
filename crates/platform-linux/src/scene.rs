//! Draws `effects_render`'s snow with Vulkan: what every screen shares, and one screen's
//! simulation with the picture it makes.

use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use ash::vk;
use effects_core::star_path::Stage;
use effects_core::{SnowmanStyle, plow::Pose as PlowPose, visit::Frame as VisitFrame};
use effects_render::cat::{self, CAT_MAX_VERTICES, FrameSet};
use effects_render::character::{Joints, Layer};
use effects_render::shatter::{
    ShatterAccessories, ShatterClumps, ShatterDeposits, ShatterFrame, ShatterPowders,
};
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, PEAK_BYTES, PEAKS_OFFSET, Params, SLOTS,
    WORKGROUP, atlas, ball_runs, flake_atlas, has_heap, plow, star_path, tree, visitor,
};

use crate::shaders::PLOW_SCALE;
use crate::vulkan::{
    Buffer, Gpu, Image, Pipeline, Resource, Result, Work, barrier, colour_range, extent,
};
use wayland_client::Connection;

/// Bytes B, G, R, A in memory.
pub const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// One slot's row of heights or slopes.
const ROW: usize = COLS * size_of::<u32>();

/// What the snowmen wear, the parts of the tree, the snowplow and Hesper, and the Cozy Box:
/// B, G, R, A, premultiplied.
static OUTFITS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/snowman.deflate"));
static TREE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/tree.deflate"));
static PLOW: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plow.deflate"));
static VISITOR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/visitor.deflate"));
static COZY_BOX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cozybox.deflate"));
/// The firs at the ends of the panel, the same way.
static FIR: &[u8] = include_bytes!("../../../assets/art/baked/star-fir.deflate");
/// A snowman's ball and the eight things on it.
const PARTS: usize = 9;

/// The kinds of work a frame may take. `SHADERS` lists them in the same order.
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Seed,
    Move,
    Settle,
    Gather,
    /// Hesper's boots leave prints.
    Boots,
    /// The cat's paws and belly press the snow.
    Paws,
    Deposit,
    /// The snow in front of the snowplow's blade.
    Push,
    /// What stands at the ends of the panel, behind what passes there.
    FirsBehind,
    Plow,
    Piles,
    Pushed,
    Tree,
    CozyBox,
    Balls,
    Snowmen,
    /// The pieces of a broken snowman.
    Chunks,
    Accessories,
    /// Hesper's sleeve around the cat.
    HesperBehind,
    Cat,
    /// The ball between her paws.
    CatBall,
    /// Snow knocked off something.
    Clumps,
    Powder,
    Hesper,
    /// The same two as one picture, while he fades.
    FadedBehind,
    Faded,
    FirsBefore,
    Flakes,
}

const PASSES: usize = 28;
/// A compute shader, or a vertex and a fragment shader.
const SHADERS: [&[&str]; PASSES] = [
    &["init"],
    &["update"],
    &["relax"],
    &["gather"],
    &["press_boot"],
    &["press_paw"],
    &["deposit_shatter"],
    &["plow_step"],
    &["path_vs", "path_fs"],
    &["plow_vs", "plow_fs"],
    &["snow_vs", "snow_fs"],
    &["plow_snow_vs", "plow_snow_fs"],
    &["tree_vs", "tree_fs"],
    &["tree_vs", "cozy_box_fs"],
    &["ball_vs", "ball_fs"],
    &["snowman_vs", "snowman_fs"],
    &["shatter_clump_vs", "shatter_clump_fs"],
    &["shatter_acc_vs", "shatter_acc_fs"],
    &["visitor_vs", "visitor_fs"],
    &["cat_vs", "cat_fs"],
    &["ball_vs", "cat_ball_fs"],
    &["shatter_clump_vs", "shatter_clump_fs"],
    &["shatter_powder_vs", "shatter_powder_fs"],
    &["visitor_vs", "visitor_fs"],
    &["visitor_layer_vs", "visitor_layer_fs"],
    &["visitor_layer_vs", "visitor_layer_fs"],
    &["path_vs", "path_fs"],
    &["flake_vs", "flake_fs"],
];

/// What `cell` holds, made the first time it is asked for.
fn once<T>(cell: &OnceCell<T>, make: impl FnOnce() -> Result<T>) -> Result<&T> {
    if let Some(made) = cell.get() {
        return Ok(made);
    }
    let made = make()?;
    Ok(cell.get_or_init(|| made))
}

/// The device and what all screens share. Most of it waits until something that needs it shows.
pub struct Painter {
    pub gpu: Rc<Gpu>,
    /// Leaves the picture to be read back, or to be shown.
    pass: vk::RenderPass,
    /// Leaves it to be drawn with.
    layer_pass: vk::RenderPass,
    pub screen_pass: vk::RenderPass,
    /// By `Pass`.
    pipelines: [OnceCell<Pipeline>; PASSES],
    crystals: OnceCell<Image>,
    outfits: OnceCell<Image>,
    tree: OnceCell<Image>,
    plow: OnceCell<Image>,
    fir: OnceCell<Image>,
    visitor: OnceCell<Image>,
    cozy_box: OnceCell<Image>,
    sampler: vk::Sampler,
}

impl Painter {
    /// With a `connection`, pictures can go straight to its surfaces if the GPU can do that.
    /// `card` is the device number of the one the compositor draws with.
    pub fn new(connection: Option<&Connection>, card: Option<u64>) -> Result<Rc<Self>> {
        let gpu = Rc::new(Gpu::new(connection, card)?);
        let pass = gpu.render_pass(FORMAT, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)?;
        let screen_pass = if gpu.presenter.is_some() {
            gpu.render_pass(FORMAT, vk::ImageLayout::PRESENT_SRC_KHR)?
        } else {
            vk::RenderPass::null()
        };
        Ok(Rc::new(Self {
            pipelines: Default::default(),
            crystals: OnceCell::new(),
            outfits: OnceCell::new(),
            tree: OnceCell::new(),
            plow: OnceCell::new(),
            fir: OnceCell::new(),
            visitor: OnceCell::new(),
            cozy_box: OnceCell::new(),
            sampler: gpu.linear_sampler()?,
            layer_pass: gpu.render_pass(FORMAT, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)?,
            pass,
            screen_pass,
            gpu,
        }))
    }

    /// Strips of premultiplied colour, for any target.
    pub fn graphics(&self, vs: &str, fs: &str) -> Result<Pipeline> {
        (self.gpu).graphics(vs, fs, self.pass, vk::BlendFactor::ONE)
    }

    /// What `draw` makes, as bytes B, G, R, A.
    #[cfg(test)]
    pub fn picture(
        &self,
        size: [u32; 2],
        draw: impl FnOnce(&Target) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let canvas = Canvas::new(self, size)?;
        let (image, picture) = (canvas.image.image, canvas.picture.buffer);
        draw(&canvas.target)?;
        self.gpu.run(|d, c| read_back(d, c, image, picture, size))?;
        let bytes = self.gpu.read(&canvas.picture).to_vec();
        canvas.destroy(&self.gpu);
        Ok(bytes)
    }

    fn pipeline(&self, pass: Pass) -> Result<&Pipeline> {
        let source = match pass {
            // Its parts overlap, and must fade as one thing.
            Pass::Plow => vk::BlendFactor::CONSTANT_ALPHA,
            _ => vk::BlendFactor::ONE,
        };
        once(&self.pipelines[pass as usize], || {
            match SHADERS[pass as usize] {
                [compute] => self.gpu.compute(compute),
                [vs, fs] => self.gpu.graphics(vs, fs, self.pass, source),
                other => unreachable!("{other:?}"),
            }
        })
    }

    /// What `pass` paints with.
    fn art(&self, pass: Pass) -> Result<Option<&Image>> {
        let unpack = |packed, [width, height]: [usize; 2], levels| {
            let pixels = atlas::decompress(packed, width * height * 4);
            let size = [width as u32, height as u32];
            image(&self.gpu, &pixels, size, 1, levels, FORMAT)
        };
        match pass {
            Pass::Flakes => once(&self.crystals, || crystals(&self.gpu)),
            // Down to a sixteenth, for a new snowball on a coarse screen.
            Pass::Snowmen | Pass::Accessories => {
                once(&self.outfits, || unpack(OUTFITS, atlas::SNOWMAN_SIZE, 5))
            }
            // The shader makes its own smaller sizes.
            Pass::Tree => once(&self.tree, || {
                let [width, height] = atlas::TREE_SIZE;
                unpack(TREE, [width, height + atlas::GIFTS_SIZE[1]], 1)
            }),
            Pass::Plow => once(&self.plow, || unpack(PLOW, atlas::PLOW_SIZE, 1)),
            Pass::Hesper | Pass::HesperBehind => {
                once(&self.visitor, || unpack(VISITOR, atlas::VISITOR_SIZE, 1))
            }
            Pass::CozyBox => once(&self.cozy_box, || unpack(COZY_BOX, atlas::COZY_BOX_SIZE, 1)),
            Pass::FirsBehind | Pass::FirsBefore => {
                once(&self.fir, || unpack(FIR, atlas::STAR_FIR_SIZE, 1))
            }
            _ => return Ok(None),
        }
        .map(Some)
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        for pipeline in self.pipelines.iter().filter_map(OnceCell::get) {
            self.gpu.destroy_pipeline(pipeline);
        }
        let art = [
            &self.crystals,
            &self.outfits,
            &self.tree,
            &self.plow,
            &self.fir,
            &self.visitor,
            &self.cozy_box,
        ];
        for image in art.into_iter().filter_map(OnceCell::get) {
            self.gpu.destroy_image(image);
        }
        // SAFETY: `run` waits for the GPU, and every scene is gone by now.
        unsafe {
            self.gpu.device.destroy_sampler(self.sampler, None);
            for pass in [self.pass, self.layer_pass, self.screen_pass] {
                self.gpu.device.destroy_render_pass(pass, None);
            }
        }
    }
}

/// The flakes' crystals, one layer each, with their own smaller copies so that neighbours never
/// bleed into the smallest flakes.
fn crystals(gpu: &Gpu) -> Result<Image> {
    let side = flake_atlas::SIDE as u32;
    let (layers, levels) = (flake_atlas::COUNT as u32, side.ilog2() + 1);
    let format = vk::Format::R8G8B8A8_UNORM;
    let pixels = flake_atlas::bake();
    image(gpu, &pixels, [side, side], layers, levels, format)
}

/// An image to sample from, with `levels` of ever smaller copies after the first.
fn image(
    gpu: &Gpu,
    pixels: &[u8],
    size: [u32; 2],
    layers: u32,
    levels: u32,
    format: vk::Format,
) -> Result<Image> {
    let usage = vk::ImageUsageFlags::SAMPLED
        | vk::ImageUsageFlags::TRANSFER_DST
        | vk::ImageUsageFlags::TRANSFER_SRC;
    let atlas = gpu.image(size, layers, levels, format, usage)?;
    let staging = gpu.buffer(pixels.len(), vk::BufferUsageFlags::TRANSFER_SRC)?;
    gpu.write(&staging, 0, pixels);

    const EMPTY: vk::ImageLayout = vk::ImageLayout::UNDEFINED;
    const TO: vk::ImageLayout = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
    const FROM: vk::ImageLayout = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    const READ: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
    let access = |layout| match layout {
        TO => vk::AccessFlags::TRANSFER_WRITE,
        FROM => vk::AccessFlags::TRANSFER_READ,
        READ => vk::AccessFlags::SHADER_READ,
        _ => vk::AccessFlags::empty(),
    };
    let turn = |d: &ash::Device, c, levels, old, new| {
        let stage = |layout| match layout {
            EMPTY => vk::PipelineStageFlags::TOP_OF_PIPE,
            READ => vk::PipelineStageFlags::FRAGMENT_SHADER,
            _ => vk::PipelineStageFlags::TRANSFER,
        };
        let image = [vk::ImageMemoryBarrier::default()
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(access(old))
            .dst_access_mask(access(new))
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(atlas.image)
            .subresource_range(colour_range(layers, levels))];
        let none = vk::DependencyFlags::empty();
        // SAFETY: `c` is recording and the image belongs to this device.
        unsafe { d.cmd_pipeline_barrier(c, stage(old), stage(new), none, &[], &[], &image) };
    };
    let part = |level| {
        vk::ImageSubresourceLayers::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .mip_level(level)
            .layer_count(layers)
    };
    gpu.run(|d, c| {
        turn(d, c, 0..levels, EMPTY, TO);
        let copy = [vk::BufferImageCopy::default()
            .image_subresource(part(0))
            .image_extent(extent(size).into())];
        // SAFETY: as above, and the staging buffer holds every layer.
        unsafe { d.cmd_copy_buffer_to_image(c, staging.buffer, atlas.image, TO, &copy) };
        let corners = |level: u32| {
            let [x, y] = size.map(|n| (n >> level).max(1) as i32);
            [vk::Offset3D::default(), vk::Offset3D { x, y, z: 1 }]
        };
        for level in 1..levels {
            turn(d, c, level - 1..level, TO, FROM);
            let halve = [vk::ImageBlit::default()
                .src_subresource(part(level - 1))
                .src_offsets(corners(level - 1))
                .dst_subresource(part(level))
                .dst_offsets(corners(level))];
            let (image, linear) = (atlas.image, vk::Filter::LINEAR);
            // SAFETY: as above; the two levels are in the layouts named.
            unsafe { d.cmd_blit_image(c, image, FROM, image, TO, &halve, linear) };
            turn(d, c, level - 1..level, FROM, READ);
        }
        turn(d, c, levels - 1..levels, TO, READ);
    })?;
    gpu.destroy_buffer(&staging);
    Ok(atlas)
}

/// What a screen's snow is drawn into, in its own pixels.
#[derive(Clone, Copy)]
pub struct Target {
    pub pass: vk::RenderPass,
    pub framebuffer: vk::Framebuffer,
    pub size: [u32; 2],
    /// To wait for before drawing, and to signal once it is drawn.
    pub between: Option<[vk::Semaphore; 2]>,
}

/// A target whose picture the CPU can read.
struct Canvas {
    target: Target,
    image: Image,
    picture: Buffer,
}

impl Canvas {
    fn new(painter: &Painter, size: [u32; 2]) -> Result<Self> {
        let gpu = &painter.gpu;
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let image = gpu.image(size, 1, 1, FORMAT, usage)?;
        Ok(Self {
            target: Target {
                pass: painter.pass,
                framebuffer: gpu.framebuffer(painter.pass, image.view, size)?,
                size,
                between: None,
            },
            picture: gpu.readback_buffer(size[0] as usize * size[1] as usize * 4)?,
            image,
        })
    }

    /// Only once the GPU is done with it.
    fn destroy(&self, gpu: &Gpu) {
        // SAFETY: the caller waited for the GPU.
        unsafe {
            gpu.device
                .destroy_framebuffer(self.target.framebuffer, None)
        };
        gpu.destroy_image(&self.image);
        gpu.destroy_buffer(&self.picture);
    }
}

/// One step of the snow, and what lies in it.
#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub params: &'a Params,
    /// Piles to take over: a buffer, the slot there and the slot here.
    pub copies: &'a [(vk::Buffer, usize, usize)],
    pub shatter: ShatterFrame<'a>,
    pub outfit: [u32; 2],
    /// The pieces of the tree, back to front.
    pub tree: &'a [tree::Sprite],
    pub cozy_box: Option<atlas::CozyBox>,
    pub cat: Option<Look<'a>>,
    pub plow: Option<PlowPose>,
    /// Hesper and how far he shows. He and the snowplow never come at once.
    pub visitor: Option<(VisitFrame, f32)>,
    /// The ends of the panel while something passes between them.
    pub stage: Option<Stage>,
}

/// The cat as a frame shows her.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub drawing: &'a cat::Drawing,
    /// The slot whose snow she wants to know about besides the floor's, if any.
    pub bed: Option<usize>,
}

impl<'a> From<&'a Params> for Frame<'a> {
    fn from(params: &'a Params) -> Self {
        Self {
            params,
            copies: &[],
            shatter: ShatterFrame::default(),
            outfit: [0, 0],
            tree: &[],
            cozy_box: None,
            cat: None,
            plow: None,
            visitor: None,
            stage: None,
        }
    }
}

/// How the shader is told what the snowmen wear: a bit for each ball that is a head, and the cloth.
pub fn outfit(heads: u32, style: SnowmanStyle) -> [u32; 2] {
    match style {
        SnowmanStyle::Plain => [0, 0],
        SnowmanStyle::TopHat => [heads, 0],
        SnowmanStyle::Beanie => [heads, 1],
    }
}

/// The picture of the cat, on the GPU and on its way there.
struct Pose {
    image: Image,
    staging: Buffer,
    /// Which of her frames it is.
    shown: Option<usize>,
}

impl Pose {
    const SIZE: [u32; 2] = [FrameSet::SIZE[0] as u32, FrameSet::SIZE[1] as u32];

    fn new(gpu: &Gpu) -> Result<Self> {
        let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        let bytes = FrameSet::SIZE[0] * FrameSet::SIZE[1] * 4;
        Ok(Self {
            image: gpu.image(Self::SIZE, 1, 1, FORMAT, usage)?,
            staging: gpu.buffer(bytes, vk::BufferUsageFlags::TRANSFER_SRC)?,
            shown: None,
        })
    }

    /// Whether frame `index` with its `pixels` has to be uploaded; then they wait in `staging`.
    fn change(&mut self, gpu: &Gpu, index: usize, pixels: &[u8]) -> bool {
        if self.shown.replace(index) == Some(index) {
            return false;
        }
        gpu.write(&self.staging, 0, pixels);
        // Some frames are shorter than others, and the shader looks a little past their edge.
        let margin = 2 * FrameSet::SIZE[0] * 4;
        let below = pixels.len()..(pixels.len() + margin).min(self.staging.size);
        gpu.write(&self.staging, below.start, &vec![0; below.len()]);
        true
    }
}

/// What the shaders read about the cat, the tree, broken snowmen and what whole ones wear.
struct Loose {
    cat: Buffer,
    cat_vertices: Buffer,
    tree: Buffer,
    cozy_box: Buffer,
    plow: Buffer,
    /// Behind, then before.
    visitor: [Buffer; 2],
    faded: [Buffer; 2],
    firs: [Buffer; 2],
    outfit: Buffer,
    deposits: Buffer,
    chunks: Buffer,
    clumps: Buffer,
    powder: Buffer,
    accessories: Buffer,
}

impl Loose {
    fn new(gpu: &Gpu) -> Result<Self> {
        let uniform = |size| gpu.buffer(size, vk::BufferUsageFlags::UNIFORM_BUFFER);
        let vertices = CAT_MAX_VERTICES * size_of::<cat::Vertex>();
        Ok(Self {
            cat: uniform(size_of::<cat::Uniforms>())?,
            cat_vertices: gpu.buffer(vertices, vk::BufferUsageFlags::STORAGE_BUFFER)?,
            tree: uniform(size_of::<[tree::Sprite; tree::CAPACITY]>())?,
            // As long as the shader's list, though a box has only two parts.
            cozy_box: uniform(size_of::<[tree::Sprite; tree::CAPACITY]>())?,
            plow: uniform(size_of::<[plow::Sprite; plow::PARTS]>())?,
            visitor: [uniform(size_of::<Joints>())?, uniform(size_of::<Joints>())?],
            faded: [uniform(size_of::<Joints>())?, uniform(size_of::<Joints>())?],
            firs: [
                uniform(size_of::<star_path::Uniforms>())?,
                uniform(size_of::<star_path::Uniforms>())?,
            ],
            outfit: uniform(size_of::<[u32; 2]>())?,
            deposits: uniform(size_of::<ShatterDeposits>())?,
            chunks: uniform(size_of::<ShatterClumps>())?,
            clumps: uniform(size_of::<ShatterClumps>())?,
            powder: uniform(size_of::<ShatterPowders>())?,
            accessories: uniform(size_of::<ShatterAccessories>())?,
        })
    }

    fn all(&self) -> impl Iterator<Item = &Buffer> {
        let halves = [&self.visitor, &self.faded, &self.firs];
        let others = [
            &self.plow,
            &self.cozy_box,
            &self.cat,
            &self.cat_vertices,
            &self.tree,
            &self.outfit,
            &self.deposits,
            &self.chunks,
            &self.clumps,
            &self.powder,
            &self.accessories,
        ];
        halves.into_iter().flatten().chain(others)
    }
}

/// Hesper as a frame shows him.
struct Figure {
    halves: visitor::Halves,
    /// While he fades: the pixels he takes, how many there are in a point, and how far he shows.
    fading: Option<(Layer, f32, f32)>,
}

impl Figure {
    /// For a target `width` pixels wide.
    fn new(frame: &Frame<'_>, width: u32) -> Option<Self> {
        let (visit, opacity) = frame.visitor.filter(|(_, opacity)| *opacity > 0.0)?;
        let params = frame.params;
        let halves = visitor::halves(&visit, params, frame.stage.is_some())?;
        let fading = (opacity < 1.0).then(|| {
            let scale = width as f32 / params.screen[0];
            let layer = Layer::new(&halves.front, halves.behind.as_ref(), params, scale);
            (layer, scale, opacity)
        });
        Some(Self { halves, fading })
    }

    /// His half `behind` the cat, or the one before her.
    fn half(&self, behind: bool) -> Option<&Joints> {
        if behind {
            self.halves.behind.as_ref()
        } else {
            Some(&self.halves.front)
        }
    }
}

/// Where Hesper is drawn by himself while he fades, to be laid on the screen as one picture.
struct Alone {
    image: Image,
    framebuffer: vk::Framebuffer,
    size: [u32; 2],
    pool: vk::DescriptorPool,
    /// What lays it there: behind the cat, then before her.
    sets: [OnceCell<Vec<vk::DescriptorSet>>; 2],
}

impl Alone {
    /// With some room to spare, as he moves.
    fn new(painter: &Painter, needed: [u32; 2]) -> Result<Self> {
        let gpu = &painter.gpu;
        let size = needed.map(|n| n.next_multiple_of(64));
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
        let image = gpu.image(size, 1, 1, FORMAT, usage)?;
        Ok(Self {
            framebuffer: gpu.framebuffer(painter.layer_pass, image.view, size)?,
            pool: gpu.descriptor_pool(2)?,
            sets: Default::default(),
            size,
            image,
        })
    }

    fn holds(&self, needed: [u32; 2]) -> bool {
        (0..2).all(|i| self.size[i] >= needed[i])
    }

    /// Only once the GPU is done with it.
    fn destroy(&self, gpu: &Gpu) {
        // SAFETY: the caller waited for the GPU.
        unsafe {
            gpu.device.destroy_descriptor_pool(self.pool, None);
            gpu.device.destroy_framebuffer(self.framebuffer, None);
        }
        gpu.destroy_image(&self.image);
    }
}

/// A strip or more of four vertices each.
struct Stroke {
    pass: Pass,
    vertex: usize,
    instances: Range<usize>,
}

impl Stroke {
    fn new(pass: Pass, instances: Range<usize>) -> Self {
        Self {
            pass,
            vertex: 0,
            instances,
        }
    }
}

/// One screen's snow.
pub struct Scene {
    painter: Rc<Painter>,
    /// Only for pictures that are read back.
    canvas: Option<Canvas>,
    params: Buffer,
    particles: Buffer,
    /// Heights before and after settling; they trade places every frame.
    heights: [Buffer; 2],
    /// Counts up, and wraps; `taken` is what `scooped` last read.
    scooped: Buffer,
    taken: u32,
    /// How high each packed pile stands.
    peaks: Buffer,
    tracks: Buffer,
    /// The snow under the cat: the floor's row, then the one she asked for.
    bed: Buffer,
    /// Once there has been a cat.
    pose: Option<Pose>,
    /// The grains the snowplow pushes and a map of them, once there has been a plow.
    grains: Option<[Buffer; 2]>,
    /// While Hesper fades.
    alone: Option<Alone>,
    loose: Loose,
    pool: vk::DescriptorPool,
    /// By `Pass`, for either of `heights` coming first.
    sets: [[OnceCell<Vec<vk::DescriptorSet>>; PASSES]; 2],
    /// Which of `heights` the last frame settled from.
    current: usize,
    seeded: bool,
}

impl Scene {
    pub fn new(painter: &Rc<Painter>) -> Result<Self> {
        let gpu = &painter.gpu;
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let copied =
            storage | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
        let heights = || gpu.private_buffer(BED_SIZE * size_of::<u32>(), copied);
        let params = gpu.buffer(size_of::<Params>(), vk::BufferUsageFlags::UNIFORM_BUFFER)?;
        let particles = gpu.private_buffer((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES, storage)?;
        let heights = [heights()?, heights()?];
        let bed = gpu.readback_buffer(2 * ROW)?;
        let scooped = gpu.buffer(size_of::<u32>(), storage)?;
        let peaks = gpu.readback_buffer(PEAK_BYTES)?;
        let tracks = gpu.private_buffer(SLOTS * ROW, storage)?;
        let pool = gpu.descriptor_pool(2 * PASSES as u32)?;
        let loose = Loose::new(gpu)?;
        Ok(Self {
            painter: painter.clone(),
            canvas: None,
            params,
            particles,
            heights,
            scooped,
            taken: 0,
            peaks,
            tracks,
            bed,
            pose: None,
            grains: None,
            alone: None,
            loose,
            pool,
            sets: Default::default(),
            current: 0,
            seeded: false,
        })
    }

    /// `pass` with what it reads, settling from the height buffer `current`.
    fn bound(&self, pass: Pass, current: usize) -> Result<Bound<'_>> {
        let painter = &self.painter;
        let pipeline = painter.pipeline(pass)?;
        let laid = match pass {
            Pass::FadedBehind => self.alone.as_ref().map(|alone| (alone, 0)),
            Pass::Faded => self.alone.as_ref().map(|alone| (alone, 1)),
            _ => None,
        };
        let (pool, made) = match laid {
            Some((alone, half)) => (alone.pool, &alone.sets[half]),
            None => (self.pool, &self.sets[current][pass as usize]),
        };
        let sets = once(made, || {
            let art = match pass {
                Pass::Cat => self.pose.as_ref().map(|pose| &pose.image),
                Pass::FadedBehind | Pass::Faded => laid.map(|(alone, _)| &alone.image),
                _ => painter.art(pass)?,
            };
            let loose = &self.loose;
            let grains = |i: usize| self.grains.as_ref().expect("the pass has grains")[i].buffer;
            painter
                .gpu
                .bind(pool, pipeline, &|b| match (b.group, b.binding) {
                    (0, 0) => Resource::Buffer(self.params.buffer),
                    (0, 1 | 4) => Resource::Buffer(self.particles.buffer),
                    (0, 2) => Resource::Buffer(self.heights[current].buffer),
                    (0, 3 | 5) => Resource::Buffer(self.heights[1 - current].buffer),
                    (0, 6) => Resource::Buffer(self.scooped.buffer),
                    (0, 8) if pass == Pass::CozyBox => Resource::Buffer(loose.cozy_box.buffer),
                    (0, 8) => Resource::Buffer(loose.tree.buffer),
                    (0, 10 | 11) => Resource::Buffer(self.tracks.buffer),
                    (0, 9) => Resource::Buffer(loose.plow.buffer),
                    (0, 12) => Resource::Buffer(grains(0)),
                    (0, 13 | 14) => Resource::Buffer(grains(1)),
                    (0, 15) => Resource::Buffer(match pass {
                        Pass::HesperBehind => loose.visitor[0].buffer,
                        Pass::Hesper => loose.visitor[1].buffer,
                        Pass::FadedBehind => loose.faded[0].buffer,
                        _ => loose.faded[1].buffer,
                    }),
                    (0, 16) => {
                        let before = usize::from(pass == Pass::FirsBefore);
                        Resource::Buffer(loose.firs[before].buffer)
                    }
                    (0, 17) => Resource::Buffer(loose.outfit.buffer),
                    (0, 18) => Resource::Buffer(loose.cat.buffer),
                    (0, 19) => Resource::Buffer(loose.cat_vertices.buffer),
                    (0, 21) => Resource::Buffer(loose.deposits.buffer),
                    (0, 22) if pass == Pass::Chunks => Resource::Buffer(loose.chunks.buffer),
                    (0, 22) => Resource::Buffer(loose.clumps.buffer),
                    (0, 23) => Resource::Buffer(loose.powder.buffer),
                    (0, 24) => Resource::Buffer(loose.accessories.buffer),
                    (1, 0 | 2) => Resource::Image(art.expect("the pass has art").view),
                    (1, 1 | 3) => Resource::Sampler(painter.sampler),
                    other => panic!("nothing to bind at {other:?}"),
                })
        })?;
        Ok((pipeline, sets))
    }

    /// The piles as the last frame left them.
    pub fn piles(&self) -> vk::Buffer {
        self.heights[1 - self.current].buffer
    }

    /// Snow the pointer has taken since the last call.
    pub fn scooped(&mut self) -> u32 {
        let total = bytemuck::pod_read_unaligned::<u32>(self.painter.gpu.read(&self.scooped));
        total.wrapping_sub(std::mem::replace(&mut self.taken, total))
    }

    /// The two rows of snow that the last frame's `Look` asked for.
    pub fn bed(&self) -> [[u32; COLS]; 2] {
        bytemuck::pod_read_unaligned(self.painter.gpu.read(&self.bed))
    }

    /// The cat has other frames under the same numbers.
    pub fn forget_pose(&mut self) {
        if let Some(pose) = &mut self.pose {
            pose.shown = None;
        }
    }

    /// The peaks of the last frame, if any pile was packed then.
    pub fn peaks(&self) -> [u32; SLOTS] {
        bytemuck::pod_read_unaligned(self.painter.gpu.read(&self.peaks))
    }

    /// Like `render`, into memory: premultiplied B, G, R, A.
    pub fn picture(&mut self, size: [u32; 2], frame: Frame<'_>) -> Result<&[u8]> {
        if self.canvas.as_ref().is_none_or(|c| c.target.size != size) {
            let new = Canvas::new(&self.painter, size)?;
            if let Some(old) = self.canvas.replace(new) {
                old.destroy(&self.painter.gpu);
            }
        }
        let canvas = self.canvas.as_ref().expect("made above");
        let (target, read) = (canvas.target, (canvas.image.image, canvas.picture.buffer));
        self.draw(frame, &target, Some(read))?;
        let canvas = self.canvas.as_ref().expect("made above");
        Ok(self.painter.gpu.read(&canvas.picture))
    }

    /// Advances the snow by one step and draws it. The snow lives in points, whatever the target's
    /// size in pixels.
    pub fn render(&mut self, frame: Frame<'_>, target: &Target) -> Result<()> {
        self.draw(frame, target, None)
    }

    /// Writes down what `frame` has besides the snow, and lists what to draw, back to front.
    fn strokes(&self, frame: &Frame<'_>, figure: Option<&Figure>) -> Vec<Stroke> {
        let (gpu, loose, params) = (&self.painter.gpu, &self.loose, frame.params);
        let mut strokes = Vec::new();
        let firs = |stage: Stage, before| {
            let told = star_path::uniforms(&stage, before);
            gpu.write(
                &loose.firs[usize::from(before)],
                0,
                bytemuck::bytes_of(&told),
            );
            let pass = [Pass::FirsBehind, Pass::FirsBefore][usize::from(before)];
            Stroke::new(pass, 0..star_path::instances(&stage, before))
        };
        strokes.extend(frame.stage.map(|stage| firs(stage, false)));
        if let Some(pose) = frame.plow.filter(|pose| plow::shows(pose, PLOW_SCALE)) {
            let parts = plow::sprites(&pose, PLOW_SCALE);
            gpu.write(&loose.plow, 0, bytemuck::cast_slice(&parts));
            strokes.push(Stroke::new(Pass::Plow, 0..parts.len()));
        }
        strokes.push(Stroke::new(Pass::Piles, 0..SLOTS));
        // The loose snow laps over the bed where the blade meets it.
        if plows(params) {
            strokes.push(Stroke::new(Pass::Pushed, 0..1));
        }
        if !frame.tree.is_empty() {
            gpu.write(&loose.tree, 0, bytemuck::cast_slice(frame.tree));
            strokes.push(Stroke::new(Pass::Tree, 0..frame.tree.len()));
        }
        let grasp = frame.cat.and_then(|cat| cat.drawing.ball_layer());
        let grasp = grasp.map(|(ball, _)| ball);
        let cat = frame.cat.map(|Look { drawing, .. }| {
            gpu.write(&loose.cat, 0, bytemuck::bytes_of(&drawing.uniforms));
            let vertices = drawing.vertices();
            gpu.write(&loose.cat_vertices, 0, bytemuck::cast_slice(vertices));
            let layer = |vertex| Stroke {
                vertex,
                ..Stroke::new(Pass::Cat, 0..1)
            };
            // Her near paws cover the ball she hugs.
            let hug = grasp.map(|ball| [Stroke::new(Pass::CatBall, ball..ball + 1), layer(8)]);
            [layer(0), layer(4)]
                .into_iter()
                .chain(hug.into_iter().flatten())
        });
        let mut cat = cat.into_iter().flatten();
        if let Some(cozy_box) = &frame.cozy_box {
            let [behind, before] = [false, true].map(|after_cat| cozy_box.layers(after_cat));
            let split = behind.len();
            let room = size_of_val(behind);
            gpu.write(&loose.cozy_box, 0, bytemuck::cast_slice(behind));
            gpu.write(&loose.cozy_box, room, bytemuck::cast_slice(before));
            strokes.push(Stroke::new(Pass::CozyBox, 0..split));
            if cozy_box.inside {
                strokes.extend(cat.by_ref());
                strokes.push(Stroke::new(Pass::CozyBox, split..split + before.len()));
            }
        }
        // What the user holds or throws comes in front of the rest.
        let held = params.held_balls;
        let hugged = grasp.map_or(0, |ball| 1 << ball);
        let dressed = params.ball_count >= 2 && frame.outfit[0] != 0;
        let balls = |mask| {
            ball_runs(params.ball_count, mask).map(move |run| {
                if dressed {
                    Stroke::new(Pass::Snowmen, run.start * PARTS..run.end * PARTS)
                } else {
                    Stroke::new(Pass::Balls, run)
                }
            })
        };
        if dressed {
            gpu.write(&loose.outfit, 0, bytemuck::bytes_of(&frame.outfit));
        }
        strokes.extend(balls(!(held | hugged)));
        if let Some(chunks) = frame.shatter.chunks {
            gpu.write(&loose.chunks, 0, bytemuck::bytes_of(chunks));
            strokes.push(Stroke::new(Pass::Chunks, 0..chunks.count as usize));
        }
        if let Some(accessories) = frame.shatter.accessories {
            gpu.write(&loose.accessories, 0, bytemuck::bytes_of(accessories));
            let count = accessories.count as usize;
            strokes.push(Stroke::new(Pass::Accessories, 0..count));
        }
        let hesper = |behind: bool| {
            let (figure, half) = (figure?, usize::from(!behind));
            let joints = figure.half(behind)?;
            gpu.write(&loose.visitor[half], 0, bytemuck::bytes_of(joints));
            let Some((layer, scale, opacity)) = figure.fading else {
                let pass = [Pass::HesperBehind, Pass::Hesper][half];
                return Some(Stroke::new(pass, 0..joints.len()));
            };
            let laid = layer.sprites(behind, scale, opacity)?;
            gpu.write(&loose.faded[half], 0, bytemuck::bytes_of(&laid));
            let pass = [Pass::FadedBehind, Pass::Faded][half];
            Some(Stroke::new(pass, 0..1))
        };
        strokes.extend(hesper(true));
        // Nothing that stands on the snow hides the cat. What the user holds or throws can.
        strokes.extend(cat);
        strokes.extend(balls(held & !hugged));
        if let Some(clumps) = frame.shatter.clumps {
            gpu.write(&loose.clumps, 0, bytemuck::bytes_of(clumps));
            strokes.push(Stroke::new(Pass::Clumps, 0..clumps.count as usize));
        }
        if let Some(powder) = frame.shatter.powder {
            gpu.write(&loose.powder, 0, bytemuck::bytes_of(powder));
            strokes.push(Stroke::new(Pass::Powder, 0..powder.count as usize));
        }
        strokes.extend(hesper(false));
        strokes.extend(frame.stage.map(|stage| firs(stage, true)));
        let flying = (params.count + params.debris) as usize;
        strokes.push(Stroke::new(Pass::Flakes, 0..flying));
        strokes
    }

    fn draw(
        &mut self,
        mut frame: Frame<'_>,
        target: &Target,
        read: Option<(vk::Image, vk::Buffer)>,
    ) -> Result<()> {
        // Until her frames are loaded there is nothing to show.
        let picture = frame.cat.and_then(|cat| cat.drawing.preview_frame());
        frame.cat = frame.cat.filter(|_| picture.is_some());
        let mut posed = false;
        if let Some((index, pixels)) = picture {
            let gpu = &self.painter.gpu;
            if self.pose.is_none() {
                self.pose = Some(Pose::new(gpu)?);
            }
            let pose = self.pose.as_mut().expect("made above");
            posed = pose.change(gpu, index, pixels);
        }
        let Frame { params, copies, .. } = frame;
        if plows(params) && self.grains.is_none() {
            let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let room = |bytes| self.painter.gpu.private_buffer(bytes, storage);
            self.grains = Some([room(plow::STATE_BYTES)?, room(plow::DENSITY_BYTES)?]);
        }
        let figure = Figure::new(&frame, target.size[0]);
        let layer = figure.as_ref().and_then(|figure| Some(figure.fading?.0));
        let needed = layer.map(Layer::texture_size);
        let fits = |alone: &mut Alone| needed.is_some_and(|needed| alone.holds(needed));
        if let Some(old) = self.alone.take_if(|alone| !fits(alone)) {
            old.destroy(&self.painter.gpu);
        }
        if let (Some(needed), None) = (needed, &self.alone) {
            self.alone = Some(Alone::new(&self.painter, needed)?);
        }
        let current = 1 - self.current;
        let gpu = &self.painter.gpu;
        gpu.write(&self.params, 0, bytemuck::bytes_of(params));
        let flying = (params.count + params.debris) as usize;
        let bound = |pass| self.bound(pass, current);
        let strokes = self
            .strokes(&frame, figure.as_ref())
            .into_iter()
            .map(|stroke| Ok((bound(stroke.pass)?, stroke)))
            .collect::<Result<Vec<_>>>()?;
        let mut apart = Vec::new();
        if let (Some(layer), Some(figure)) = (layer, &figure) {
            for (pass, behind) in [(Pass::HesperBehind, true), (Pass::Hesper, false)] {
                if let Some(joints) = figure.half(behind) {
                    let stroke = Stroke::new(pass, 0..joints.len());
                    apart.push(((bound(pass)?, stroke), layer.screen(behind)));
                }
            }
        }
        let deposits = frame.shatter.deposits.filter(|d| d.count > 0);
        if let Some(deposits) = deposits {
            gpu.write(&self.loose.deposits, 0, bytemuck::bytes_of(deposits));
        }
        let seeds = (!self.seeded).then(|| bound(Pass::Seed)).transpose()?;
        let moves = (flying > 0).then(|| bound(Pass::Move)).transpose()?;
        let settles = bound(Pass::Settle)?;
        let gathers = params.gather_slot < SLOTS as u32;
        let touches = [
            (Pass::Gather, gathers),
            (Pass::Boots, params.foot_load > 0.0),
            (Pass::Paws, params.has_paw_prints()),
            (Pass::Deposit, deposits.is_some()),
            (Pass::Push, plows(params)),
        ]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(pass, _)| bound(pass))
        .collect::<Result<Vec<_>>>()?;
        gpu.run_between(target.between, |d, c| {
            let settle = || barrier(d, c, Work::ComputeOrCopy, Work::ComputeOrCopy);
            settle();
            if let Some(seeds) = seeds {
                dispatch(d, c, seeds, (MAX_PARTICLES + DEBRIS).max(BED_SIZE));
                settle();
            }
            for &(from, there, here) in copies {
                let packed = params.heap[here / 4][here % 4] > 0.0;
                let row = |r: usize| {
                    vk::BufferCopy::default()
                        .src_offset(((r * SLOTS + there) * ROW) as u64)
                        .dst_offset(((r * SLOTS + here) * ROW) as u64)
                        .size(ROW as u64)
                };
                let rows = [row(0), row(1)];
                let rows = &rows[..1 + usize::from(packed)];
                // SAFETY: `c` is recording; both buffers hold a whole bed and are never the same
                // one, since a pile only comes from another screen.
                unsafe { d.cmd_copy_buffer(c, from, self.heights[current].buffer, rows) };
            }
            if !copies.is_empty() {
                settle();
            }
            if let Some(moves) = moves {
                dispatch(d, c, moves, flying);
                barrier(d, c, Work::Compute, Work::Compute);
            }
            dispatch(d, c, settles, SLOTS * COLS);
            for touch in touches {
                barrier(d, c, Work::Compute, Work::Compute);
                dispatch(d, c, touch, 1);
            }
            barrier(d, c, Work::Compute, Work::CopyOrHost);
            if has_heap(params) {
                let peaks = [vk::BufferCopy::default()
                    .src_offset((PEAKS_OFFSET * size_of::<u32>()) as u64)
                    .size(PEAK_BYTES as u64)];
                let from = self.heights[1 - current].buffer;
                // SAFETY: `c` is recording and both buffers hold the range.
                unsafe { d.cmd_copy_buffer(c, from, self.peaks.buffer, &peaks) };
                barrier(d, c, Work::Copy, Work::Host);
            }
            if let Some(pose) = self.pose.as_ref().filter(|_| posed) {
                upload(d, c, &pose.staging, &pose.image, Pose::SIZE);
            }
            if let Some(alone) = &self.alone {
                let paper = Target {
                    pass: self.painter.layer_pass,
                    framebuffer: alone.framebuffer,
                    size: alone.size,
                    between: None,
                };
                begin(d, c, &paper);
                for (stroke, corner) in &apart {
                    look_at(d, c, *corner, target.size);
                    draw(d, c, stroke);
                }
                // SAFETY: `c` is recording inside the pass begun above.
                unsafe { d.cmd_end_render_pass(c) };
            }
            let solid = frame.plow.map_or(1.0, |pose| pose.opacity);
            paint(d, c, target, &strokes, solid.clamp(0.0, 1.0));
            if let Some(upper) = frame.cat.and_then(|cat| cat.bed) {
                let row = |to: usize, from: usize| {
                    vk::BufferCopy::default()
                        .src_offset((from * ROW) as u64)
                        .dst_offset((to * ROW) as u64)
                        .size(ROW as u64)
                };
                let (from, rows) = (&self.heights[1 - current], [row(0, 0), row(1, upper)]);
                // SAFETY: `c` is recording and both buffers hold the rows.
                unsafe { d.cmd_copy_buffer(c, from.buffer, self.bed.buffer, &rows) };
                barrier(d, c, Work::Copy, Work::Host);
            }
            if let Some((image, picture)) = read {
                read_back(d, c, image, picture, target.size);
            }
        })?;
        self.seeded = true;
        self.current = current;
        Ok(())
    }
}

/// Whether the snowplow's blade moves snow in this step.
fn plows(params: &Params) -> bool {
    params.plow_slot < SLOTS as u32
}

type Bound<'a> = (&'a Pipeline, &'a [vk::DescriptorSet]);

/// Starts drawing on all of a clear `target`.
pub fn begin(d: &ash::Device, c: vk::CommandBuffer, target: &Target) {
    let area = vk::Rect2D::default().extent(extent(target.size));
    let clear = [vk::ClearValue::default()];
    let begin = vk::RenderPassBeginInfo::default()
        .render_pass(target.pass)
        .framebuffer(target.framebuffer)
        .render_area(area)
        .clear_values(&clear);
    // SAFETY: `c` is recording and every handle belongs to this device.
    unsafe {
        d.cmd_begin_render_pass(c, &begin, vk::SubpassContents::INLINE);
        d.cmd_set_scissor(c, 0, &[area]);
        d.cmd_set_blend_constants(c, &[0.0; 4]);
    }
    look_at(d, c, [0, 0], target.size);
}

/// Puts the corner of a screen of `size` pixels at `corner` of what is drawn on.
fn look_at(d: &ash::Device, c: vk::CommandBuffer, corner: [i32; 2], size: [u32; 2]) {
    let ([x, y], [width, height]) = (corner.map(|n| n as f32), size.map(|n| n as f32));
    let viewport = [vk::Viewport::default()
        .x(x)
        .y(y)
        .width(width)
        .height(height)
        .max_depth(1.0)];
    // SAFETY: `c` is recording.
    unsafe { d.cmd_set_viewport(c, 0, &viewport) };
}

fn draw(d: &ash::Device, c: vk::CommandBuffer, ((pipeline, sets), stroke): &(Bound<'_>, Stroke)) {
    let (first, count) = (stroke.instances.start as u32, stroke.instances.len() as u32);
    if count == 0 {
        return;
    }
    let point = pipeline.bind_point;
    // SAFETY: `c` is recording inside a render pass, and every handle belongs to this device.
    unsafe {
        d.cmd_bind_pipeline(c, point, pipeline.pipeline);
        d.cmd_bind_descriptor_sets(c, point, pipeline.layout, 0, sets, &[]);
        d.cmd_draw(c, 4, count, stroke.vertex as u32, first);
    }
}

/// `solid` is how far the snowplow has appeared.
fn paint(
    d: &ash::Device,
    c: vk::CommandBuffer,
    target: &Target,
    strokes: &[(Bound<'_>, Stroke)],
    solid: f32,
) {
    begin(d, c, target);
    // SAFETY: `c` is recording.
    unsafe { d.cmd_set_blend_constants(c, &[0.0, 0.0, 0.0, solid]) };
    for stroke in strokes {
        draw(d, c, stroke);
    }
    // SAFETY: as above, inside the pass begun first.
    unsafe { d.cmd_end_render_pass(c) };
}

/// Replaces the whole of `image` with what `staging` holds.
fn upload(d: &ash::Device, c: vk::CommandBuffer, staging: &Buffer, image: &Image, size: [u32; 2]) {
    use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};
    let turn = |[old, new]: [Layout; 2], from: (Stage, Access), to: (Stage, Access)| {
        let turned = [vk::ImageMemoryBarrier::default()
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(from.1)
            .dst_access_mask(to.1)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image.image)
            .subresource_range(colour_range(1, 0..1))];
        let none = vk::DependencyFlags::empty();
        // SAFETY: `c` is recording and the image belongs to this device.
        unsafe { d.cmd_pipeline_barrier(c, from.0, to.0, none, &[], &[], &turned) };
    };
    let nothing = (Stage::FRAGMENT_SHADER, Access::empty());
    let written = (Stage::TRANSFER, Access::TRANSFER_WRITE);
    let read = (Stage::FRAGMENT_SHADER, Access::SHADER_READ);
    const READY: Layout = Layout::TRANSFER_DST_OPTIMAL;
    turn([Layout::UNDEFINED, READY], nothing, written);
    let copy = [vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(extent(size).into())];
    // SAFETY: as above, and `staging` holds the whole image.
    unsafe { d.cmd_copy_buffer_to_image(c, staging.buffer, image.image, READY, &copy) };
    turn([READY, Layout::SHADER_READ_ONLY_OPTIMAL], written, read);
}

/// Copies a canvas, as its pass left it, to where the CPU reads.
fn read_back(
    d: &ash::Device,
    c: vk::CommandBuffer,
    image: vk::Image,
    picture: vk::Buffer,
    size: [u32; 2],
) {
    let copy = [vk::BufferImageCopy::default()
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .layer_count(1),
        )
        .image_extent(extent(size).into())];
    let ready = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
    // SAFETY: `c` is recording, both handles belong to this device, and the buffer holds the image.
    unsafe { d.cmd_copy_image_to_buffer(c, image, ready, picture, &copy) };
    barrier(d, c, Work::Copy, Work::Host);
}

fn dispatch(
    d: &ash::Device,
    c: vk::CommandBuffer,
    (pipeline, sets): Bound<'_>,
    invocations: usize,
) {
    let point = pipeline.bind_point;
    // SAFETY: `c` is recording; the pipeline and sets belong to this device.
    unsafe {
        d.cmd_bind_pipeline(c, point, pipeline.pipeline);
        d.cmd_bind_descriptor_sets(c, point, pipeline.layout, 0, sets, &[]);
        d.cmd_dispatch(c, invocations.div_ceil(WORKGROUP) as u32, 1, 1);
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let gpu = &self.painter.gpu;
        // SAFETY: `run` waits for the GPU, so nothing is in use.
        unsafe {
            gpu.device.destroy_descriptor_pool(self.pool, None);
        }
        if let Some(canvas) = &self.canvas {
            canvas.destroy(gpu);
        }
        if let Some(alone) = &self.alone {
            alone.destroy(gpu);
        }
        if let Some(pose) = &self.pose {
            gpu.destroy_image(&pose.image);
            gpu.destroy_buffer(&pose.staging);
        }
        let [a, b] = &self.heights;
        for buffer in [
            &self.params,
            &self.particles,
            a,
            b,
            &self.scooped,
            &self.peaks,
            &self.tracks,
            &self.bed,
        ]
        .into_iter()
        .chain(self.grains.iter().flatten())
        .chain(self.loose.all())
        {
            gpu.destroy_buffer(buffer);
        }
    }
}

#[cfg(test)]
pub mod tests;
