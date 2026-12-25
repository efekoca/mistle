//! Draws `effects_render`'s snow with Vulkan: what every screen shares, and one screen's
//! simulation with the picture it makes.

use std::rc::Rc;

use ash::vk;
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, Params, SLOTS, WORKGROUP, flake_atlas,
};

use crate::vulkan::{Buffer, Gpu, Image, Pipeline, Resource, Result, Work, barrier, colour_range};

/// Bytes B, G, R, A in memory.
const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// One slot's row of heights or slopes.
const ROW: usize = COLS * size_of::<u32>();
const PASSES: usize = 5;

/// The device and what is made once for all screens.
pub struct Painter {
    pub gpu: Gpu,
    pass: vk::RenderPass,
    /// Seeding, moving and settling, then the piles and the flakes.
    pipelines: [Pipeline; PASSES],
    atlas: Image,
    sampler: vk::Sampler,
}

impl Painter {
    pub fn new() -> Result<Rc<Self>> {
        let gpu = Gpu::new()?;
        let pass = gpu.render_pass(FORMAT)?;
        Ok(Rc::new(Self {
            pipelines: [
                gpu.compute("init")?,
                gpu.compute("update")?,
                gpu.compute("relax")?,
                gpu.graphics("snow_vs", "snow_fs", pass)?,
                gpu.graphics("flake_vs", "flake_fs", pass)?,
            ],
            atlas: crystals(&gpu)?,
            sampler: gpu.linear_sampler()?,
            pass,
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
            self.gpu.device.destroy_render_pass(self.pass, None);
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

fn extent([width, height]: [u32; 2]) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

/// What a screen's snow is drawn into, in its own pixels.
struct Canvas {
    size: [u32; 2],
    target: Image,
    framebuffer: vk::Framebuffer,
    picture: Buffer,
}

impl Canvas {
    fn new(painter: &Painter, size: [u32; 2]) -> Result<Self> {
        let gpu = &painter.gpu;
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        let target = gpu.image(size, 1, 1, FORMAT, usage)?;
        Ok(Self {
            framebuffer: gpu.framebuffer(painter.pass, &target, size)?,
            picture: gpu.readback_buffer(size[0] as usize * size[1] as usize * 4)?,
            size,
            target,
        })
    }

    /// Only once the GPU is done with it.
    fn destroy(&self, gpu: &Gpu) {
        // SAFETY: the caller waited for the GPU.
        unsafe { gpu.device.destroy_framebuffer(self.framebuffer, None) };
        gpu.destroy_image(&self.target);
        gpu.destroy_buffer(&self.picture);
    }
}

/// One screen's snow.
pub struct Scene {
    painter: Rc<Painter>,
    canvas: Canvas,
    params: Buffer,
    particles: Buffer,
    /// Heights before and after settling; they trade places every frame.
    heights: [Buffer; 2],
    scooped: Buffer,
    tracks: Buffer,
    pool: vk::DescriptorPool,
    /// Each pass's sets, for either of `heights` coming first.
    sets: [[Vec<vk::DescriptorSet>; PASSES]; 2],
    /// Which of `heights` the last frame settled from.
    current: usize,
    seeded: bool,
}

impl Scene {
    /// `size` is in pixels; the snow itself lives in points, whatever the screen's scale.
    pub fn new(painter: &Rc<Painter>, size: [u32; 2]) -> Result<Self> {
        let gpu = &painter.gpu;
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let copied =
            storage | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
        let bed = || gpu.private_buffer(BED_SIZE * size_of::<u32>(), copied);
        let params = gpu.buffer(size_of::<Params>(), vk::BufferUsageFlags::UNIFORM_BUFFER)?;
        let particles = gpu.private_buffer((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES, storage)?;
        let heights = [bed()?, bed()?];
        let scooped = gpu.buffer(size_of::<u32>(), storage)?;
        let tracks = gpu.private_buffer(SLOTS * ROW, storage)?;
        let canvas = Canvas::new(painter, size)?;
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
            canvas,
            params,
            particles,
            heights,
            scooped,
            tracks,
            pool,
            sets,
            current: 0,
            seeded: false,
        })
    }

    /// Draws at another size from now on; the snow stays as it is.
    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if self.canvas.size != size {
            let new = Canvas::new(&self.painter, size)?;
            std::mem::replace(&mut self.canvas, new).destroy(&self.painter.gpu);
        }
        Ok(())
    }

    /// The piles as the last frame left them.
    pub fn piles(&self) -> vk::Buffer {
        self.heights[1 - self.current].buffer
    }

    /// Takes over the piles in `copies` (buffer, slot there, slot here), advances the snow by one
    /// step and draws it. Returns the picture as premultiplied B, G, R, A.
    pub fn render(
        &mut self,
        params: &Params,
        copies: &[(vk::Buffer, usize, usize)],
    ) -> Result<&[u8]> {
        let current = 1 - self.current;
        let gpu = &self.painter.gpu;
        gpu.write(&self.params, 0, bytemuck::bytes_of(params));
        let flying = (params.count + params.debris) as usize;
        let [init, update, relax, piles, flakes] =
            std::array::from_fn(|i| (&self.painter.pipelines[i], &self.sets[current][i][..]));
        gpu.run(|d, c| {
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
            self.draw(d, c, [(piles, SLOTS), (flakes, flying)]);
        })?;
        self.seeded = true;
        self.current = current;
        Ok(gpu.read(&self.canvas.picture))
    }

    fn draw(&self, d: &ash::Device, c: vk::CommandBuffer, passes: [(Bound, usize); 2]) {
        let size = self.canvas.size;
        let [width, height] = size.map(|n| n as f32);
        let area = vk::Rect2D::default().extent(extent(size));
        let clear = [vk::ClearValue::default()];
        let begin = vk::RenderPassBeginInfo::default()
            .render_pass(self.painter.pass)
            .framebuffer(self.canvas.framebuffer)
            .render_area(area)
            .clear_values(&clear);
        let viewport = [vk::Viewport::default()
            .width(width)
            .height(height)
            .max_depth(1.0)];
        let copy = [vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(extent(size).into())];
        // SAFETY: `c` is recording and every handle belongs to this device; the render pass
        // leaves the image ready to copy from.
        unsafe {
            d.cmd_begin_render_pass(c, &begin, vk::SubpassContents::INLINE);
            d.cmd_set_viewport(c, 0, &viewport);
            d.cmd_set_scissor(c, 0, &[area]);
            for ((pipeline, sets), instances) in passes {
                if instances > 0 {
                    let point = pipeline.bind_point;
                    d.cmd_bind_pipeline(c, point, pipeline.pipeline);
                    d.cmd_bind_descriptor_sets(c, point, pipeline.layout, 0, sets, &[]);
                    d.cmd_draw(c, 4, instances as u32, 0, 0);
                }
            }
            d.cmd_end_render_pass(c);
            d.cmd_copy_image_to_buffer(
                c,
                self.canvas.target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.canvas.picture.buffer,
                &copy,
            );
        }
        barrier(d, c, Work::Copy, Work::Host);
    }
}

type Bound<'a> = (&'a Pipeline, &'a [vk::DescriptorSet]);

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
        self.canvas.destroy(gpu);
        let [a, b] = &self.heights;
        for buffer in [
            &self.params,
            &self.particles,
            a,
            b,
            &self.scooped,
            &self.tracks,
        ] {
            gpu.destroy_buffer(buffer);
        }
    }
}

#[cfg(test)]
mod tests;
