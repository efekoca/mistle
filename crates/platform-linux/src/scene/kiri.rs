//! The picture the scene uses for Kiri. Only a change of pose or density paints it again.
use std::cell::OnceCell;
use std::rc::Rc;

use ash::vk::{self, ImageUsageFlags as Usage};
use effects_render::cat::model::{
    Frame, Mesh, Pen, Pigment, Posed, SHADE, Sitting, Stroke, TABLE_BYTES, pixels,
};
use effects_render::cat::{Cat, FrameSet};

use super::{FORMAT, Painter, Target, begin_with, upload};
use crate::vulkan::{Buffer, Gpu, Image, Pipeline, Resource, Result, check, extent};

mod passes;
pub(super) use passes::Pens;

const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const ONE: vk::SampleCountFlags = vk::SampleCountFlags::TYPE_1;
const FOUR: vk::SampleCountFlags = vk::SampleCountFlags::TYPE_4;
const SHADOW: [u32; 2] = [SHADE as u32; 2];
const COVER: [u32; 2] = [FrameSet::SIZE[0] as u32, FrameSet::SIZE[1] as u32];
const RESOLVED: Usage = Usage::from_raw(
    Usage::COLOR_ATTACHMENT.as_raw() | Usage::SAMPLED.as_raw() | Usage::TRANSFER_SRC.as_raw(),
);

type Sets = OnceCell<Vec<vk::DescriptorSet>>;

pub(super) struct Portrait {
    drawer: Drawer,
    sitting: Sitting,
    cover: Image,
    staging: Buffer,
    snow: Option<usize>,
    upload: Option<usize>,
    changed: bool,
}

impl Portrait {
    pub(super) fn new(painter: &Painter, mesh: &Mesh) -> Result<Self> {
        let gpu = &painter.gpu;
        let drawer = Drawer::new(painter.pens()?, mesh)?;
        let bytes = FrameSet::SIZE[0] * FrameSet::SIZE[1] * 4;
        Ok(Self {
            drawer,
            sitting: Sitting::new(gpu.software),
            cover: gpu.image(COVER, 1, 1, FORMAT, Usage::SAMPLED | Usage::TRANSFER_DST)?,
            staging: gpu.buffer(bytes, vk::BufferUsageFlags::TRANSFER_SRC)?,
            snow: None,
            upload: None,
            changed: false,
        })
    }

    // A new screen has its own buffers for the quads. Keep the mesh, already released by the cat.
    pub(super) fn rebind(&mut self) -> Result<()> {
        if let Some(canvas) = &mut self.drawer.canvas {
            // SAFETY: the previous scene waited for the GPU before handing the portrait over.
            check("release Kiri's old screen bindings", unsafe {
                canvas
                    .gpu
                    .device
                    .reset_descriptor_pool(canvas.pool, vk::DescriptorPoolResetFlags::empty())
            })?;
            canvas.sets = Default::default();
        }
        Ok(())
    }

    pub(super) fn prepare(&mut self, cat: &Cat, scale: f32) -> Result<bool> {
        self.changed = false;
        self.upload = None;
        let Some((index, pixels)) = cat.visible().and_then(|d| d.preview_frame()) else {
            return Ok(false);
        };
        if let Some((density, posed)) = self.sitting.pose(cat, scale) {
            self.drawer.prepare(density, posed)?;
            self.changed = true;
        }
        if self.snow != Some(index) {
            assert_eq!(self.staging.size, pixels.len());
            self.drawer.gpu.write(&self.staging, 0, pixels);
            self.upload = Some(index);
        }
        Ok(self.sitting.ready())
    }

    pub(super) fn record(&self, d: &ash::Device, c: vk::CommandBuffer) {
        if self.changed {
            self.drawer.record(d, c);
        }
        if self.upload.is_some() {
            upload(d, c, &self.staging, &self.cover, &[copy(COVER, 0, 0)]);
        }
    }

    pub(super) fn submitted(&mut self) {
        self.sitting.submitted();
        if let Some(index) = self.upload.take() {
            self.snow = Some(index);
        }
        self.changed = false;
    }

    pub(super) fn layer(
        &self,
        current: usize,
        vertex: usize,
    ) -> (vk::DescriptorPool, &Sets, &Image) {
        let canvas = self.drawer.canvas.as_ref().expect("prepared portrait");
        let image = match vertex {
            0 => &canvas.picture.image,
            4 => &self.cover,
            8 => &canvas.front.as_ref().expect("a ball in her lap").image,
            _ => unreachable!(),
        };
        (canvas.pool, &canvas.sets[current][vertex / 4], image)
    }
}

impl Drop for Portrait {
    fn drop(&mut self) {
        self.drawer.gpu.destroy_image(&self.cover);
        self.drawer.gpu.destroy_buffer(&self.staging);
    }
}

struct Picture {
    target: Target,
    image: Image,
}

struct Canvas {
    gpu: Rc<Gpu>,
    density: f32,
    /// The samples, if a pixel has more than one.
    colour: Option<Image>,
    depth: Image,
    picture: Picture,
    front: Option<Picture>,
    pool: vk::DescriptorPool,
    sets: [[Sets; 3]; 2],
}

impl Canvas {
    fn new(pens: &Pens, density: f32) -> Result<Self> {
        let gpu = &pens.gpu;
        let size = pixels(density);
        let image = |format, usage| gpu.image_with_samples(size, 1, 1, format, usage, pens.samples);
        let colour = (pens.samples != ONE)
            .then(|| image(FORMAT, Usage::COLOR_ATTACHMENT))
            .transpose()?;
        let depth = image(DEPTH, Usage::DEPTH_STENCIL_ATTACHMENT)?;
        let picture = Self::picture(pens, size, colour.as_ref(), &depth)?;
        Ok(Self {
            gpu: gpu.clone(),
            density,
            colour,
            depth,
            picture,
            front: None,
            pool: gpu.descriptor_pool(6)?,
            sets: Default::default(),
        })
    }

    fn picture(
        pens: &Pens,
        size: [u32; 2],
        colour: Option<&Image>,
        depth: &Image,
    ) -> Result<Picture> {
        let image = pens.gpu.image(size, 1, 1, FORMAT, RESOLVED)?;
        let views = match colour {
            Some(colour) => vec![colour.view, depth.view, image.view],
            None => vec![image.view, depth.view],
        };
        let framebuffer = pens.gpu.framebuffer_with(pens.picture, &views, size)?;
        Ok(Picture {
            target: Target {
                pass: pens.picture,
                framebuffer,
                size,
                between: None,
            },
            image,
        })
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the scene waits for its submission before replacing a picture.
        unsafe {
            self.gpu.device.destroy_descriptor_pool(self.pool, None);
            for picture in std::iter::once(&self.picture).chain(&self.front) {
                self.gpu
                    .device
                    .destroy_framebuffer(picture.target.framebuffer, None);
                self.gpu.destroy_image(&picture.image);
            }
        }
        self.gpu.destroy_image(&self.depth);
        if let Some(colour) = &self.colour {
            self.gpu.destroy_image(colour);
        }
    }
}

fn copy(size: [u32; 2], level: u32, offset: usize) -> vk::BufferImageCopy {
    vk::BufferImageCopy::default()
        .buffer_offset(offset as u64)
        .image_subresource(
            vk::ImageSubresourceLayers::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .mip_level(level)
                .layer_count(1),
        )
        .image_extent(extent(size).into())
}

fn pigment(gpu: &Gpu, pigment: &Pigment) -> Result<Image> {
    let size = pigment.size.map(|n| n as u32);
    let levels = pigment.levels.len() as u32;
    let usage = Usage::SAMPLED | Usage::TRANSFER_DST;
    gpu.image(size, 1, levels, vk::Format::R8G8B8A8_SRGB, usage)
}

/// All three passes use the same skeleton. Only the front of the ball has another frame.
struct Drawer {
    pens: Rc<Pens>,
    gpu: Rc<Gpu>,
    shadow: Picture,
    face: Image,
    sheet: Image,
    indices: Buffer,
    mesh: [Buffer; 3],
    frames: [Buffer; 2],
    motion: [Buffer; 5],
    pool: vk::DescriptorPool,
    sets: [Vec<Vec<vk::DescriptorSet>>; 2],
    canvas: Option<Canvas>,
    strokes: [Vec<(Pen, Stroke)>; 3],
    scissor: Option<vk::Rect2D>,
}

impl Drawer {
    fn new(pens: &Rc<Pens>, mesh: &Mesh) -> Result<Self> {
        let gpu = &pens.gpu;
        let usage = Usage::DEPTH_STENCIL_ATTACHMENT | Usage::SAMPLED;
        let image = gpu.image(SHADOW, 1, 1, DEPTH, usage)?;
        let shadow = Picture {
            target: Target {
                pass: pens.shadow,
                size: SHADOW,
                framebuffer: gpu.framebuffer(pens.shadow, image.view, SHADOW)?,
                between: None,
            },
            image,
        };
        let parts: &[u8] = bytemuck::cast_slice(&mesh.parts);
        let points = bytemuck::cast_slice(&mesh.points);
        let shapes = bytemuck::cast_slice(&mesh.shapes);
        let indices = bytemuck::cast_slice(&mesh.indices);
        let local = |bytes: &[u8], usage| {
            gpu.private_buffer(
                bytes.len().max(4),
                usage | vk::BufferUsageFlags::TRANSFER_DST,
            )
        };
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        let frame = || gpu.buffer(size_of::<Frame>(), vk::BufferUsageFlags::UNIFORM_BUFFER);
        let motion = || gpu.buffer(TABLE_BYTES, storage);
        let mut drawer = Self {
            pens: pens.clone(),
            gpu: gpu.clone(),
            shadow,
            face: pigment(gpu, &mesh.face)?,
            sheet: pigment(gpu, &mesh.sheet)?,
            indices: local(indices, vk::BufferUsageFlags::INDEX_BUFFER)?,
            mesh: [
                local(parts, storage)?,
                local(points, storage)?,
                local(shapes, storage)?,
            ],
            frames: [frame()?, frame()?],
            motion: [motion()?, motion()?, motion()?, motion()?, motion()?],
            pool: gpu.descriptor_pool(2 * Pen::ALL.len() as u32)?,
            sets: Default::default(),
            canvas: None,
            strokes: Default::default(),
            scissor: None,
        };
        let [parts_buffer, points_buffer, shapes_buffer] = &drawer.mesh;
        let [blends, bones, pads, moves, turns] = &drawer.motion;
        for (i, frame) in drawer.frames.iter().enumerate() {
            for pipeline in &pens.pipelines {
                let sets = gpu.bind(drawer.pool, pipeline, &|b| match b.binding {
                    0 => Resource::Buffer(frame.buffer),
                    1 => Resource::Buffer(parts_buffer.buffer),
                    2 => Resource::Buffer(points_buffer.buffer),
                    3 => Resource::Buffer(shapes_buffer.buffer),
                    4 => Resource::Buffer(blends.buffer),
                    5 => Resource::Buffer(bones.buffer),
                    6 => Resource::Image(drawer.sheet.view),
                    7 => Resource::Sampler(pens.sampler),
                    8 => Resource::Image(drawer.shadow.image.view),
                    9 => Resource::Buffer(pads.buffer),
                    10 => Resource::Buffer(moves.buffer),
                    11 => Resource::Buffer(turns.buffer),
                    12 => Resource::Image(drawer.face.view),
                    other => panic!("no Kiri binding {other}"),
                })?;
                drawer.sets[i].push(sets);
            }
        }
        let uploaded = drawer.upload([parts, points, shapes, indices], [&mesh.face, &mesh.sheet]);
        if let Err(error) = uploaded {
            if error == crate::vulkan::STUCK {
                // The pending transfer still owns its destinations.
                std::mem::forget(drawer);
            }
            return Err(error);
        }
        Ok(drawer)
    }

    /// The mesh and both pigments travel together once per coat. A discrete GPU then reads
    /// the vertices from its own memory on every pass.
    fn upload(&self, mesh: [&[u8]; 4], pigments: [&Pigment; 2]) -> Result<()> {
        use vk::{AccessFlags as Access, PipelineStageFlags as Stage};
        let gpu = &self.gpu;
        let bytes = mesh.iter().map(|b| b.len()).sum::<usize>()
            + pigments
                .iter()
                .flat_map(|p| &p.levels)
                .map(Vec::len)
                .sum::<usize>();
        let staging = gpu.buffer(bytes, vk::BufferUsageFlags::TRANSFER_SRC)?;
        let mut offset = 0;
        let mut stage = |bytes: &[u8]| {
            let start = offset;
            gpu.write(&staging, start, bytes);
            offset += bytes.len();
            start
        };
        let copies = mesh.map(|bytes| {
            vk::BufferCopy::default()
                .src_offset(stage(bytes) as u64)
                .size(bytes.len() as u64)
        });
        let regions = pigments.map(|p| {
            p.levels
                .iter()
                .enumerate()
                .map(|(level, pixels)| {
                    let size = p.size.map(|n| (n >> level) as u32);
                    copy(size, level as u32, stage(pixels))
                })
                .collect::<Vec<_>>()
        });
        gpu.run(|d, c| {
            let targets = self.mesh.iter().chain([&self.indices]);
            let ready = [vk::MemoryBarrier::default()
                .src_access_mask(Access::TRANSFER_WRITE)
                .dst_access_mask(Access::INDEX_READ | Access::SHADER_READ)];
            // SAFETY: every region is inside the staging buffer and fits its destination.
            unsafe {
                for (to, copy) in targets.zip(copies) {
                    if copy.size > 0 {
                        d.cmd_copy_buffer(c, staging.buffer, to.buffer, &[copy]);
                    }
                }
                d.cmd_pipeline_barrier(
                    c,
                    Stage::TRANSFER,
                    Stage::VERTEX_INPUT | Stage::VERTEX_SHADER | Stage::FRAGMENT_SHADER,
                    vk::DependencyFlags::empty(),
                    &ready,
                    &[],
                    &[],
                );
            }
            for (image, levels) in [&self.face, &self.sheet].into_iter().zip(&regions) {
                upload(d, c, &staging, image, levels);
            }
        })?;
        gpu.destroy_buffer(&staging);
        Ok(())
    }

    fn prepare(&mut self, density: f32, posed: &Posed) -> Result<()> {
        if self.canvas.as_ref().is_none_or(|c| c.density != density) {
            self.canvas = Some(Canvas::new(&self.pens, density)?);
        }
        let canvas = self.canvas.as_mut().expect("made above");
        let motion = [
            bytemuck::cast_slice(&posed.blends),
            bytemuck::cast_slice(&posed.bones),
            bytemuck::cast_slice(&posed.pads),
            bytemuck::cast_slice(&posed.moves),
            bytemuck::cast_slice(&posed.turns),
        ];
        for (buffer, bytes) in self.motion.iter().zip(motion) {
            self.gpu.write(buffer, 0, bytes);
        }
        for strokes in &mut self.strokes {
            strokes.clear();
        }
        self.strokes[0].extend(
            posed
                .casters()
                .iter()
                .cloned()
                .map(|r| (Pen::Shade, Stroke::Run(r))),
        );
        let frame = posed.view(false).expect("a posed cat");
        self.gpu
            .write(&self.frames[0], 0, bytemuck::bytes_of(frame));
        self.strokes[1].extend(posed.strokes(false));
        self.scissor = None;
        if let Some(front) = posed.view(true) {
            if canvas.front.is_none() {
                let size = pixels(density);
                canvas.front = Some(Canvas::picture(
                    &self.pens,
                    size,
                    canvas.colour.as_ref(),
                    &canvas.depth,
                )?);
            }
            self.gpu
                .write(&self.frames[1], 0, bytemuck::bytes_of(front));
            self.strokes[2].extend(posed.strokes(true));
            let [x, y, right, bottom] = posed.around_ball(density);
            self.scissor = Some(vk::Rect2D {
                offset: vk::Offset2D {
                    x: x as i32,
                    y: y as i32,
                },
                extent: extent([right - x, bottom - y]),
            });
        }
        Ok(())
    }

    fn record(&self, d: &ash::Device, c: vk::CommandBuffer) {
        let canvas = self.canvas.as_ref().expect("prepared portrait");
        let clear = vk::ClearValue {
            depth_stencil: vk::ClearDepthStencilValue {
                depth: 1.0,
                stencil: 0,
            },
        };
        let paint = |picture: &Picture, part: usize| {
            let values = [vk::ClearValue::default(), clear];
            let values = if part == 0 { &values[1..] } else { &values[..] };
            begin_with(d, c, &picture.target, values);
            let sets = &self.sets[usize::from(part == 2)];
            let mut held = None;
            // SAFETY: the matching attachments and bound resources live through this submission.
            unsafe {
                if part == 2
                    && let Some(rect) = self.scissor
                {
                    d.cmd_set_scissor(c, 0, &[rect]);
                }
                d.cmd_bind_index_buffer(c, self.indices.buffer, 0, vk::IndexType::UINT32);
                for (pen, stroke) in &self.strokes[part] {
                    if held != Some(pen) {
                        held = Some(pen);
                        let pipeline = &self.pens.pipelines[*pen as usize];
                        let point = pipeline.bind_point;
                        d.cmd_bind_pipeline(c, point, pipeline.pipeline);
                        d.cmd_bind_descriptor_sets(
                            c,
                            point,
                            pipeline.layout,
                            0,
                            &sets[*pen as usize],
                            &[],
                        );
                    }
                    match stroke {
                        Stroke::Run(run) => {
                            d.cmd_draw_indexed(c, run.len() as u32, 1, run.start, 0, 0)
                        }
                        Stroke::Quads(count) => d.cmd_draw(c, 4, *count, 0, 0),
                    }
                }
                d.cmd_end_render_pass(c);
            }
        };
        paint(&self.shadow, 0);
        paint(&canvas.picture, 1);
        if self.scissor.is_some() {
            paint(canvas.front.as_ref().expect("a ball in her lap"), 2);
        }
    }
}

impl Drop for Drawer {
    fn drop(&mut self) {
        let gpu = &self.gpu;
        // SAFETY: all submissions have finished before the coat changes.
        unsafe {
            gpu.device.destroy_descriptor_pool(self.pool, None);
            gpu.device
                .destroy_framebuffer(self.shadow.target.framebuffer, None);
        }
        for buffer in self
            .frames
            .iter()
            .chain(&self.mesh)
            .chain(&self.motion)
            .chain([&self.indices])
        {
            gpu.destroy_buffer(buffer);
        }
        for image in [&self.face, &self.sheet, &self.shadow.image] {
            gpu.destroy_image(image);
        }
    }
}

#[cfg(test)]
mod tests;
