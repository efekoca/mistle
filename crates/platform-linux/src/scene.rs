//! Draws `effects_render`'s snow with Vulkan: what every screen shares, and one screen's
//! simulation with the picture it makes.

use std::ops::Range;
use std::rc::Rc;

use ash::vk;
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, PEAK_BYTES, PEAKS_OFFSET, Params, SLOTS,
    WORKGROUP, ball_runs, flake_atlas, has_heap,
};

use crate::vulkan::{
    Buffer, Gpu, Image, Pipeline, Resource, Result, Work, barrier, colour_range, extent,
};
use wayland_client::Connection;

/// Bytes B, G, R, A in memory.
pub const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// One slot's row of heights or slopes.
const ROW: usize = COLS * size_of::<u32>();
const PASSES: usize = 6;

/// The device and what is made once for all screens.
pub struct Painter {
    pub gpu: Rc<Gpu>,
    /// Leaves the picture to be read back, or to be shown.
    pass: vk::RenderPass,
    pub screen_pass: vk::RenderPass,
    /// Seeding, moving and settling, then the piles, the snowballs and the flakes.
    pipelines: [Pipeline; PASSES],
    atlas: Image,
    sampler: vk::Sampler,
}

impl Painter {
    /// With a `connection`, pictures can go straight to its surfaces if the GPU can do that.
    pub fn new(connection: Option<&Connection>) -> Result<Rc<Self>> {
        let gpu = Rc::new(Gpu::new(connection)?);
        let pass = gpu.render_pass(FORMAT, vk::ImageLayout::TRANSFER_SRC_OPTIMAL)?;
        let screen_pass = if gpu.presenter.is_some() {
            gpu.render_pass(FORMAT, vk::ImageLayout::PRESENT_SRC_KHR)?
        } else {
            vk::RenderPass::null()
        };
        Ok(Rc::new(Self {
            pipelines: [
                gpu.compute("init")?,
                gpu.compute("update")?,
                gpu.compute("relax")?,
                gpu.graphics("snow_vs", "snow_fs", pass)?,
                gpu.graphics("ball_vs", "ball_fs", pass)?,
                gpu.graphics("flake_vs", "flake_fs", pass)?,
            ],
            atlas: crystals(&gpu)?,
            sampler: gpu.linear_sampler()?,
            pass,
            screen_pass,
            gpu,
        }))
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        for pipeline in &self.pipelines {
            self.gpu.destroy_pipeline(pipeline);
        }
        self.gpu.destroy_image(&self.atlas);
        // SAFETY: `run` waits for the GPU, and every scene is gone by now.
        unsafe {
            self.gpu.device.destroy_sampler(self.sampler, None);
            for pass in [self.pass, self.screen_pass] {
                self.gpu.device.destroy_render_pass(pass, None);
            }
        }
    }
}

/// The flakes' crystals, one layer each, with their own smaller copies so that neighbours never
/// bleed into the smallest flakes.
fn crystals(gpu: &Gpu) -> Result<Image> {
    let pixels = flake_atlas::bake();
    let side = flake_atlas::SIDE as u32;
    let layers = flake_atlas::COUNT as u32;
    let levels = side.ilog2() + 1;
    let usage = vk::ImageUsageFlags::SAMPLED
        | vk::ImageUsageFlags::TRANSFER_DST
        | vk::ImageUsageFlags::TRANSFER_SRC;
    let format = vk::Format::R8G8B8A8_UNORM;
    let atlas = gpu.image([side, side], layers, levels, format, usage)?;
    let staging = gpu.buffer(pixels.len(), vk::BufferUsageFlags::TRANSFER_SRC)?;
    gpu.write(&staging, 0, &pixels);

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
            .image_extent(extent([side, side]).into())];
        // SAFETY: as above, and the staging buffer holds every layer.
        unsafe { d.cmd_copy_buffer_to_image(c, staging.buffer, atlas.image, TO, &copy) };
        let corners = |level: u32| {
            let side = (side >> level) as i32;
            [
                vk::Offset3D::default(),
                vk::Offset3D {
                    x: side,
                    y: side,
                    z: 1,
                },
            ]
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
    pool: vk::DescriptorPool,
    /// Each pass's sets, for either of `heights` coming first.
    sets: [[Vec<vk::DescriptorSet>; PASSES]; 2],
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
        let bed = || gpu.private_buffer(BED_SIZE * size_of::<u32>(), copied);
        let params = gpu.buffer(size_of::<Params>(), vk::BufferUsageFlags::UNIFORM_BUFFER)?;
        let particles = gpu.private_buffer((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES, storage)?;
        let heights = [bed()?, bed()?];
        let scooped = gpu.buffer(size_of::<u32>(), storage)?;
        let peaks = gpu.readback_buffer(PEAK_BYTES)?;
        let tracks = gpu.private_buffer(SLOTS * ROW, storage)?;
        let pool = gpu.descriptor_pool(2 * PASSES as u32)?;
        let bind = |current: usize| -> Result<[Vec<vk::DescriptorSet>; PASSES]> {
            let mut sets = [const { Vec::new() }; PASSES];
            for (sets, pipeline) in sets.iter_mut().zip(&painter.pipelines) {
                *sets = gpu.bind(pool, pipeline, &|b| match (b.group, b.binding) {
                    (0, 0) => Resource::Buffer(params.buffer),
                    (0, 1 | 4) => Resource::Buffer(particles.buffer),
                    (0, 2) => Resource::Buffer(heights[current].buffer),
                    (0, 3 | 5) => Resource::Buffer(heights[1 - current].buffer),
                    (0, 6) => Resource::Buffer(scooped.buffer),
                    (0, 10 | 11) => Resource::Buffer(tracks.buffer),
                    (1, 2) => Resource::Image(painter.atlas.view),
                    (1, 3) => Resource::Sampler(painter.sampler),
                    other => panic!("nothing to bind at {other:?}"),
                })?;
            }
            Ok(sets)
        };
        let sets = [bind(0)?, bind(1)?];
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
            pool,
            sets,
            current: 0,
            seeded: false,
        })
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

    /// The peaks of the last frame, if any pile was packed then.
    pub fn peaks(&self) -> [u32; SLOTS] {
        bytemuck::pod_read_unaligned(self.painter.gpu.read(&self.peaks))
    }

    /// Like `render`, into memory: premultiplied B, G, R, A.
    pub fn picture(
        &mut self,
        size: [u32; 2],
        params: &Params,
        copies: &[(vk::Buffer, usize, usize)],
    ) -> Result<&[u8]> {
        if self.canvas.as_ref().is_none_or(|c| c.target.size != size) {
            let new = Canvas::new(&self.painter, size)?;
            if let Some(old) = self.canvas.replace(new) {
                old.destroy(&self.painter.gpu);
            }
        }
        let canvas = self.canvas.as_ref().expect("made above");
        let (target, read) = (canvas.target, (canvas.image.image, canvas.picture.buffer));
        self.draw(params, copies, &target, Some(read))?;
        let canvas = self.canvas.as_ref().expect("made above");
        Ok(self.painter.gpu.read(&canvas.picture))
    }

    /// Takes over the piles in `copies` (buffer, slot there, slot here), advances the snow by one
    /// step and draws it. The snow lives in points, whatever the target's size in pixels.
    pub fn render(
        &mut self,
        params: &Params,
        copies: &[(vk::Buffer, usize, usize)],
        target: &Target,
    ) -> Result<()> {
        self.draw(params, copies, target, None)
    }

    fn draw(
        &mut self,
        params: &Params,
        copies: &[(vk::Buffer, usize, usize)],
        target: &Target,
        read: Option<(vk::Image, vk::Buffer)>,
    ) -> Result<()> {
        let current = 1 - self.current;
        let gpu = &self.painter.gpu;
        gpu.write(&self.params, 0, bytemuck::bytes_of(params));
        let flying = (params.count + params.debris) as usize;
        let [init, update, relax, piles, balls, flakes] =
            std::array::from_fn(|i| (&self.painter.pipelines[i], &self.sets[current][i][..]));
        // What the user holds or throws comes in front.
        let held = params.held_balls;
        let mut passes = vec![(piles, 0..SLOTS)];
        for mask in [!held, held] {
            passes.extend(ball_runs(params.ball_count, mask).map(|run| (balls, run)));
        }
        passes.push((flakes, 0..flying));
        gpu.run_between(target.between, |d, c| {
            let settle = || barrier(d, c, Work::ComputeOrCopy, Work::ComputeOrCopy);
            settle();
            if !self.seeded {
                dispatch(d, c, init, (MAX_PARTICLES + DEBRIS).max(BED_SIZE));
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
            if flying > 0 {
                dispatch(d, c, update, flying);
                barrier(d, c, Work::Compute, Work::Compute);
            }
            dispatch(d, c, relax, SLOTS * COLS);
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
            paint(d, c, target, &passes);
            if let Some((image, picture)) = read {
                read_back(d, c, image, picture, target.size);
            }
        })?;
        self.seeded = true;
        self.current = current;
        Ok(())
    }
}

type Bound<'a> = (&'a Pipeline, &'a [vk::DescriptorSet]);

fn paint(
    d: &ash::Device,
    c: vk::CommandBuffer,
    target: &Target,
    passes: &[(Bound<'_>, Range<usize>)],
) {
    let [width, height] = target.size.map(|n| n as f32);
    let area = vk::Rect2D::default().extent(extent(target.size));
    let clear = [vk::ClearValue::default()];
    let begin = vk::RenderPassBeginInfo::default()
        .render_pass(target.pass)
        .framebuffer(target.framebuffer)
        .render_area(area)
        .clear_values(&clear);
    let viewport = [vk::Viewport::default()
        .width(width)
        .height(height)
        .max_depth(1.0)];
    // SAFETY: `c` is recording and every handle belongs to this device.
    unsafe {
        d.cmd_begin_render_pass(c, &begin, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(c, 0, &viewport);
        d.cmd_set_scissor(c, 0, &[area]);
        for ((pipeline, sets), instances) in passes {
            if !instances.is_empty() {
                let (first, count) = (instances.start as u32, instances.len() as u32);
                let point = pipeline.bind_point;
                d.cmd_bind_pipeline(c, point, pipeline.pipeline);
                d.cmd_bind_descriptor_sets(c, point, pipeline.layout, 0, sets, &[]);
                d.cmd_draw(c, 4, count, 0, first);
            }
        }
        d.cmd_end_render_pass(c);
    }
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
        let [a, b] = &self.heights;
        for buffer in [
            &self.params,
            &self.particles,
            a,
            b,
            &self.scooped,
            &self.peaks,
            &self.tracks,
        ] {
            gpu.destroy_buffer(buffer);
        }
    }
}

#[cfg(test)]
mod tests;
