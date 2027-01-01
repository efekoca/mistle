//! Draws the cat herself, a new picture for each pose: the key light's shadow, then what it falls on.
use super::*;
use effects_render::cat::model::{Frame, Mesh, Pigment, Posed, SHADE, SIZE};
use objc2_metal::{
    MTLCompareFunction, MTLCullMode, MTLDepthStencilDescriptor, MTLDepthStencilState, MTLGPUFamily,
    MTLIndexType, MTLOrigin, MTLPixelFormat, MTLRegion, MTLScissorRect, MTLStorageMode, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage, MTLWinding,
};
use std::ops::Range;

static LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/kiri.metallib"));
const DEPTH: MTLPixelFormat = MTLPixelFormat::Depth32Float;
const SAMPLES: usize = 4;

type Depth = Retained<ProtocolObject<dyn MTLDepthStencilState>>;
type Encoder = ProtocolObject<dyn MTLRenderCommandEncoder>;

struct Pipelines {
    shade: Render,
    fur: Render,
    face: Render,
    coat: Render,
    pad: Render,
    damp: Render,
    bloom: Render,
    bead: Render,
    /// The ball in the lap is drawn elsewhere. Here it only hides what is behind it, then takes the shade.
    hide: Render,
    lap: Render,
    /// What hides, and what lies on top of it.
    solid: Depth,
    clear: Depth,
}

/// The pictures of one size, with what a pass needs besides them.
struct Canvas {
    density: f32,
    color: Texture,
    depth: Texture,
    picture: Texture,
    front: Option<Texture>,
}

pub(super) struct Drawer {
    pipelines: Pipelines,
    points: Buffer,
    shapes: Buffer,
    parts: Buffer,
    indices: Buffer,
    face: Texture,
    sheet: Texture,
    shade: Texture,
    canvas: Option<Canvas>,
    #[cfg(test)]
    upside_down: bool,
}

fn filled<T: Copy>(device: &ProtocolObject<dyn MTLDevice>, data: &[T]) -> Option<Buffer> {
    unsafe {
        device.newBufferWithBytes_length_options(
            NonNull::from(data).cast(),
            size_of_val(data),
            MTLResourceOptions::StorageModeShared,
        )
    }
}

fn target(
    device: &ProtocolObject<dyn MTLDevice>,
    format: MTLPixelFormat,
    [width, height]: [usize; 2],
    usage: MTLTextureUsage,
    samples: usize,
) -> Option<Texture> {
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format, width, height, false,
        )
    };
    desc.setUsage(usage);
    desc.setStorageMode(MTLStorageMode::Private);
    if samples > 1 {
        desc.setTextureType(objc2_metal::MTLTextureType::Type2DMultisample);
        unsafe { desc.setSampleCount(samples) };
        // The samples never leave the tile.
        if device.supportsFamily(MTLGPUFamily::Apple1) {
            desc.setStorageMode(MTLStorageMode::Memoryless);
        }
    }
    device.newTextureWithDescriptor(&desc)
}

fn pigment(library: &ProtocolObject<dyn MTLLibrary>, pigment: &Pigment) -> Option<Texture> {
    let [width, height] = pigment.size;
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Unorm_sRGB,
            width,
            height,
            true,
        )
    };
    unsafe { desc.setMipmapLevelCount(pigment.levels.len()) };
    let texture = allocate_atlas(library, &desc)?;
    for (level, pixels) in pigment.levels.iter().enumerate() {
        let size = MTLSize {
            width: width >> level,
            height: height >> level,
            depth: 1,
        };
        unsafe {
            texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size,
                },
                level,
                NonNull::from(pixels.as_slice()).cast(),
                size.width * 4,
            );
        }
    }
    Some(texture)
}

impl Pipelines {
    fn new(library: &ProtocolObject<dyn MTLLibrary>) -> Option<Self> {
        let device = library.device();
        let pipeline = |vertex: &str, fragment: Option<&str>, blended: bool, seen: bool| {
            let desc = MTLRenderPipelineDescriptor::new();
            desc.setVertexFunction(Some(&function(library, vertex)));
            desc.setDepthAttachmentPixelFormat(DEPTH);
            if let Some(fragment) = fragment {
                desc.setFragmentFunction(Some(&function(library, fragment)));
                desc.setRasterSampleCount(SAMPLES);
                let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                color.setPixelFormat(FORMAT);
                if !seen {
                    color.setWriteMask(objc2_metal::MTLColorWriteMask::None);
                }
                if blended {
                    color.setBlendingEnabled(true);
                    color.setSourceRGBBlendFactor(MTLBlendFactor::One);
                    color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
                    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
                    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
                }
            }
            device
                .newRenderPipelineStateWithDescriptor_error(&desc)
                .inspect_err(|err| eprintln!("{vertex}: {err}"))
                .ok()
        };
        let depth = |write| {
            let desc = MTLDepthStencilDescriptor::new();
            desc.setDepthCompareFunction(MTLCompareFunction::LessEqual);
            desc.setDepthWriteEnabled(write);
            device.newDepthStencilStateWithDescriptor(&desc)
        };
        Some(Self {
            shade: pipeline("shade_vs", None, false, false)?,
            fur: pipeline("kiri_vs", Some("kiri_fs"), false, true)?,
            face: pipeline("kiri_vs", Some("face_fs"), false, true)?,
            coat: pipeline("kiri_vs", Some("pelt_fs"), false, true)?,
            pad: pipeline("pad_vs", Some("pad_fs"), true, true)?,
            damp: pipeline("damp_vs", Some("damp_fs"), true, true)?,
            bloom: pipeline("bloom_vs", Some("bloom_fs"), true, true)?,
            bead: pipeline("bead_vs", Some("bead_fs"), true, true)?,
            hide: pipeline("kiri_vs", Some("kiri_fs"), false, false)?,
            lap: pipeline("kiri_vs", Some("lap_fs"), true, true)?,
            solid: depth(true)?,
            clear: depth(false)?,
        })
    }
}

/// The pixels of a square around the ball in the lap.
fn around(lap: [f32; 2], density: f32) -> MTLScissorRect {
    const HALF: f32 = 10.;
    let edge = |at: f32, side: usize| (at.clamp(0., SIZE[side]) * density).round() as usize;
    let [left, top] = [0, 1].map(|i| edge(lap[i] - HALF, i));
    let [right, bottom] = [0, 1].map(|i| edge(lap[i] + HALF, i));
    MTLScissorRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

impl Canvas {
    fn new(device: &ProtocolObject<dyn MTLDevice>, density: f32) -> Option<Self> {
        let size = SIZE.map(|n| (n * density).round() as usize);
        let drawn = MTLTextureUsage::RenderTarget;
        Some(Self {
            density,
            color: target(device, FORMAT, size, drawn, SAMPLES)?,
            depth: target(device, DEPTH, size, drawn, SAMPLES)?,
            picture: target(device, FORMAT, size, drawn | MTLTextureUsage::ShaderRead, 1)?,
            front: None,
        })
    }
}

impl Drawer {
    pub(super) fn new(device: &ProtocolObject<dyn MTLDevice>, mesh: &Mesh) -> Option<Self> {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .inspect_err(|err| eprintln!("Metal library: {err}"))
            .ok()?;
        Some(Self {
            pipelines: Pipelines::new(&library)?,
            points: filled(device, &mesh.points)?,
            shapes: filled(device, &mesh.shapes)?,
            parts: filled(device, &mesh.parts)?,
            indices: filled(device, &mesh.indices)?,
            face: pigment(&library, &mesh.face)?,
            sheet: pigment(&library, &mesh.sheet)?,
            shade: target(
                device,
                DEPTH,
                [SHADE; 2],
                MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead,
                1,
            )?,
            canvas: None,
            #[cfg(test)]
            upside_down: false,
        })
    }

    /// Draws one pose, and what of it lies in front of the ball in the lap if there is one.
    pub(super) fn draw(&mut self, commands: &Commands, density: f32, posed: &Posed) -> Option<()> {
        let frame = posed.frame.as_deref()?;
        if self.canvas.as_ref().is_none_or(|c| c.density != density) {
            self.canvas = Some(Canvas::new(&commands.device(), density)?);
        }
        let canvas = self.canvas.as_mut()?;
        if posed.front.is_some() && canvas.front.is_none() {
            canvas.front = Some(Canvas::new(&commands.device(), density)?.picture);
        }
        let canvas = self.canvas.as_ref()?;
        self.throw(commands, frame, posed)?;
        self.paint(commands, canvas, &canvas.picture, frame, posed, false)?;
        if let Some(front) = posed.front.as_deref() {
            self.paint(commands, canvas, canvas.front.as_ref()?, front, posed, true)?;
        }
        Some(())
    }

    /// What was drawn last: all of her, and what of her is before the ball.
    pub(super) fn pictures(&self) -> Option<(&Texture, Option<&Texture>)> {
        let canvas = self.canvas.as_ref()?;
        Some((&canvas.picture, canvas.front.as_ref()))
    }

    fn bind(&self, enc: &Encoder, frame: &Frame, posed: &Posed) {
        fn bytes<T>(enc: &Encoder, data: &[T], slot: usize) {
            if !data.is_empty() {
                unsafe {
                    enc.setVertexBytes_length_atIndex(
                        NonNull::from(data).cast(),
                        size_of_val(data),
                        slot,
                    );
                }
            }
        }
        for (slot, buffer) in [(1, &self.parts), (2, &self.points), (3, &self.shapes)] {
            unsafe { enc.setVertexBuffer_offset_atIndex(Some(buffer), 0, slot) };
        }
        bytes(enc, std::slice::from_ref(frame), 0);
        bytes(enc, &posed.blends, 4);
        bytes(enc, &posed.bones, 5);
        bytes(enc, &posed.pads, 9);
        bytes(enc, &posed.moves, 10);
        bytes(enc, &posed.turns, 11);
        enc.setFrontFacingWinding(MTLWinding::CounterClockwise);
    }

    fn run(&self, enc: &Encoder, run: &Range<u32>) {
        unsafe {
            enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset(
                MTLPrimitiveType::Triangle,
                run.len(),
                MTLIndexType::UInt32,
                &self.indices,
                run.start as usize * size_of::<u32>(),
            );
        }
    }

    fn throw(&self, commands: &Commands, frame: &Frame, posed: &Posed) -> Option<()> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        let depth = pass.depthAttachment();
        depth.setTexture(Some(&self.shade));
        depth.setLoadAction(MTLLoadAction::Clear);
        depth.setClearDepth(1.);
        depth.setStoreAction(MTLStoreAction::Store);
        let enc = commands.renderCommandEncoderWithDescriptor(&pass)?;
        self.bind(&enc, frame, posed);
        enc.setRenderPipelineState(&self.pipelines.shade);
        enc.setDepthStencilState(Some(&self.pipelines.solid));
        // The far sides throw the shadow.
        enc.setCullMode(MTLCullMode::Front);
        for run in &posed.casters {
            self.run(&enc, run);
        }
        enc.endEncoding();
        Some(())
    }

    fn paint(
        &self,
        commands: &Commands,
        canvas: &Canvas,
        picture: &Texture,
        frame: &Frame,
        posed: &Posed,
        front: bool,
    ) -> Option<()> {
        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(&canvas.color));
        color.setResolveTexture(Some(picture));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::MultisampleResolve);
        color.setClearColor(MTLClearColor {
            red: 0.,
            green: 0.,
            blue: 0.,
            alpha: 0.,
        });
        let depth = pass.depthAttachment();
        depth.setTexture(Some(&canvas.depth));
        depth.setLoadAction(MTLLoadAction::Clear);
        depth.setClearDepth(1.);
        depth.setStoreAction(MTLStoreAction::DontCare);
        let enc = commands.renderCommandEncoderWithDescriptor(&pass)?;
        self.bind(&enc, frame, posed);
        #[cfg(test)]
        if self.upside_down {
            enc.setFrontFacingWinding(MTLWinding::Clockwise);
        }
        unsafe {
            enc.setFragmentBytes_length_atIndex(NonNull::from(frame).cast(), size_of::<Frame>(), 0);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.parts), 0, 1);
            enc.setFragmentTexture_atIndex(Some(&self.sheet), 6);
            enc.setFragmentTexture_atIndex(Some(&self.shade), 8);
            enc.setFragmentTexture_atIndex(Some(&self.face), 12);
        }
        let Pipelines {
            fur,
            face,
            coat,
            pad,
            damp,
            bloom,
            bead,
            hide,
            lap,
            solid,
            clear,
            ..
        } = &self.pipelines;
        enc.setDepthStencilState(Some(solid));
        enc.setCullMode(MTLCullMode::Back);
        if front {
            // Around the ball only: elsewhere the edges would lie twice over the same ones.
            enc.setScissorRect(around(posed.lap, canvas.density));
            enc.setRenderPipelineState(hide);
            self.run(&enc, &posed.ball);
        }
        enc.setRenderPipelineState(fur);
        for run in &posed.solid {
            self.run(&enc, run);
        }
        enc.setRenderPipelineState(face);
        self.run(&enc, &posed.face);
        enc.setRenderPipelineState(coat);
        self.run(&enc, &posed.coat);

        enc.setDepthStencilState(Some(clear));
        let quads = |first: usize, count: usize| unsafe {
            enc.setCullMode(MTLCullMode::None);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
                first,
            );
            enc.setCullMode(MTLCullMode::Back);
        };
        if posed.shadows > 0 {
            enc.setRenderPipelineState(pad);
            quads(0, posed.shadows);
        }
        if let Some(run) = &posed.damp {
            enc.setRenderPipelineState(damp);
            enc.setDepthBias_slopeScale_clamp(-1., -1., 0.);
            self.run(&enc, run);
            enc.setDepthBias_slopeScale_clamp(0., 0., 0.);
        }
        if posed.bloom {
            enc.setRenderPipelineState(bloom);
            quads(posed.shadows, 1);
        }
        if let Some(run) = &posed.bead {
            enc.setRenderPipelineState(bead);
            self.run(&enc, run);
        }
        if front {
            enc.setRenderPipelineState(lap);
            enc.setDepthStencilState(Some(solid));
            self.run(&enc, &posed.ball);
        }
        enc.endEncoding();
        Some(())
    }
}

#[cfg(test)]
pub(super) mod tests;
