//! Draws `effects_render`'s snow scene with Metal, from the library built by build.rs.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::Ordering::Relaxed;

use dispatch2::DispatchData;
use effects_render::{
    COLS, DEBRIS, HEIGHT_BYTES, MAX_PARTICLES, PARTICLE_BYTES, Params, SLOTS, WORKGROUP,
};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder, MTLComputePipelineState,
    MTLDevice, MTLFunction, MTLLibrary, MTLLoadAction, MTLPrimitiveType, MTLRenderCommandEncoder,
    MTLRenderPassDescriptor, MTLRenderPipelineDescriptor, MTLRenderPipelineState,
    MTLResourceOptions, MTLSize, MTLStoreAction,
};

use crate::overlay::{FORMAT, Texture};
use crate::stats::COUNTERS;

include!(concat!(env!("OUT_DIR"), "/entry_points.rs"));
static LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/snow.metallib"));

pub(crate) type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Compute = Retained<ProtocolObject<dyn MTLComputePipelineState>>;
type Render = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

pub(crate) struct Scene {
    update: Compute,
    relax: Compute,
    accumulation: Render,
    flakes: Render,
    balls: Render,
    particles: Buffer,
    /// The pile height rolling balls ever picked up, which the GPU adds to, and how much of it was
    /// last read.
    scooped: Buffer,
    scooped_read: Cell<u32>,
    /// Heights before and after the relaxation pass, swapped every frame.
    heights: [Buffer; 2],
    current: RefCell<usize>,
    last: RefCell<Option<Commands>>,
}

impl Scene {
    pub fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        params: &Params,
    ) -> Self {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .expect("Metal library");
        let function = |name: &str| -> Retained<ProtocolObject<dyn MTLFunction>> {
            let msl = ENTRY_POINTS
                .iter()
                .find(|(wgsl, _)| *wgsl == name)
                .expect(name)
                .1;
            library
                .newFunctionWithName(&NSString::from_str(msl))
                .expect(name)
        };
        let compute = |name: &str| {
            device
                .newComputePipelineStateWithFunction_error(&function(name))
                .expect(name)
        };
        let render = |vertex: &str, fragment: &str| {
            let desc = MTLRenderPipelineDescriptor::new();
            desc.setVertexFunction(Some(&function(vertex)));
            desc.setFragmentFunction(Some(&function(fragment)));
            let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
            color.setPixelFormat(FORMAT);
            color.setBlendingEnabled(true);
            color.setSourceRGBBlendFactor(MTLBlendFactor::One);
            color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
            color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            device
                .newRenderPipelineStateWithDescriptor_error(&desc)
                .expect(fragment)
        };
        let buffer = |len: usize| {
            device
                .newBufferWithLength_options(len, MTLResourceOptions::StorageModePrivate)
                .expect("buffer")
        };
        let scene = Self {
            update: compute("update"),
            relax: compute("relax"),
            accumulation: render("snow_vs", "snow_fs"),
            flakes: render("flake_vs", "flake_fs"),
            balls: render("ball_vs", "ball_fs"),
            particles: buffer((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES),
            scooped: device
                .newBufferWithLength_options(4, MTLResourceOptions::StorageModeShared)
                .expect("buffer"),
            scooped_read: Cell::new(0),
            heights: [buffer(HEIGHT_BYTES), buffer(HEIGHT_BYTES)],
            current: RefCell::new(0),
            last: RefCell::default(),
        };
        let commands = queue.commandBuffer().expect("command buffer");
        let enc = commands.computeCommandEncoder().expect("compute encoder");
        scene.bind_compute(&enc, params, 0);
        dispatch(
            &enc,
            &compute("init"),
            (MAX_PARTICLES + DEBRIS).max(SLOTS * COLS),
        );
        enc.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
        scene
    }

    /// Pile height rolling balls picked up since the last call, in the shader's fixed point. A
    /// running total, so a frame still on the GPU is counted at a later call.
    pub fn scooped(&self) -> u32 {
        let total = unsafe { self.scooped.contents().cast::<u32>().read_volatile() };
        total.wrapping_sub(self.scooped_read.replace(total))
    }

    /// The piles as the last frame left them.
    pub fn piles(&self) -> Buffer {
        self.heights[1 - *self.current.borrow()].clone()
    }

    /// Steps the simulation on the GPU and draws it into `target`, first copying in `copies`:
    /// piles from other screens, as buffer, slot there and slot here. Returns once the work is
    /// scheduled: the compositor must not read the surface before that.
    pub fn render(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: &Params,
        copies: &[(Buffer, usize, usize)],
    ) {
        if let Some(last) = self.last.borrow_mut().take() {
            let ns = (last.GPUEndTime() - last.GPUStartTime()) * 1e9;
            if ns > 0.0 {
                COUNTERS.gpu_ns.fetch_add(ns as u64, Relaxed);
                COUNTERS.gpu_frames.fetch_add(1, Relaxed);
            }
        }
        let current = {
            let mut c = self.current.borrow_mut();
            *c = 1 - *c;
            *c
        };
        let commands = queue.commandBuffer().expect("command buffer");
        if !copies.is_empty() {
            // One queue runs every screen's work in order, so the other screen's last frame is
            // done with its buffer before this copy reads it.
            let blit = commands.blitCommandEncoder().expect("blit encoder");
            let slot = COLS * 4;
            for (from, there, here) in copies {
                unsafe {
                    blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                        from,
                        there * slot,
                        &self.heights[current],
                        here * slot,
                        slot,
                    )
                };
            }
            blit.endEncoding();
        }
        let enc = commands.computeCommandEncoder().expect("compute encoder");
        self.bind_compute(&enc, params, current);
        let particles = (params.count + params.debris) as usize;
        dispatch(&enc, &self.update, particles);
        dispatch(&enc, &self.relax, SLOTS * COLS);
        enc.endEncoding();

        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(target));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        color.setClearColor(MTLClearColor {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 0.0,
        });
        let enc = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .expect("render encoder");
        let bytes = NonNull::from(params).cast::<c_void>();
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setVertexBuffer_offset_atIndex(Some(&self.particles), 0, 4);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.heights[1 - current]), 0, 5);
        }
        if params.ball_count > 0 {
            enc.setRenderPipelineState(&self.balls);
            unsafe {
                enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    params.ball_count as usize,
                )
            };
        }
        enc.setRenderPipelineState(&self.accumulation);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                SLOTS,
            )
        };
        enc.setRenderPipelineState(&self.flakes);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                particles,
            )
        };
        enc.endEncoding();
        commands.commit();
        commands.waitUntilScheduled();
        *self.last.borrow_mut() = Some(commands);
    }

    fn bind_compute(
        &self,
        enc: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        params: &Params,
        current: usize,
    ) {
        unsafe {
            enc.setBytes_length_atIndex(
                NonNull::from(params).cast::<c_void>(),
                size_of::<Params>(),
                0,
            );
            enc.setBuffer_offset_atIndex(Some(&self.particles), 0, 1);
            enc.setBuffer_offset_atIndex(Some(&self.heights[current]), 0, 2);
            enc.setBuffer_offset_atIndex(Some(&self.heights[1 - current]), 0, 3);
            enc.setBuffer_offset_atIndex(Some(&self.scooped), 0, 6);
        }
    }
}

fn dispatch(
    enc: &ProtocolObject<dyn MTLComputeCommandEncoder>,
    pipeline: &ProtocolObject<dyn MTLComputePipelineState>,
    threads: usize,
) {
    enc.setComputePipelineState(pipeline);
    let size = |width| MTLSize {
        width,
        height: 1,
        depth: 1,
    };
    enc.dispatchThreadgroups_threadsPerThreadgroup(
        size(threads.div_ceil(WORKGROUP)),
        size(WORKGROUP),
    );
}
