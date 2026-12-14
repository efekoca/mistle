//! Draws `effects_render`'s snow scene with Metal, from the library built by build.rs.

use std::cell::{Cell, OnceCell, RefCell};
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

mod aurora;
mod granular;
#[cfg(test)]
mod interrupted;
mod plow;
mod tree;
mod visitor;

include!(concat!(env!("OUT_DIR"), "/entry_points.rs"));
static LIBRARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/snow.metallib"));

pub(crate) type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Compute = Retained<ProtocolObject<dyn MTLComputePipelineState>>;
type Render = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

pub(crate) struct Scene {
    library: Retained<ProtocolObject<dyn MTLLibrary>>,
    init: Cell<Option<Compute>>,
    update: Compute,
    relax: Compute,
    accumulation: Render,
    flakes: Render,
    balls: Render,
    plow: Cell<Option<effects_core::plow::Pose>>,
    plow_gpu: OnceCell<plow::Resources>,
    visitor: Cell<Option<visitor::Frame>>,
    visitor_opacity: Cell<f32>,
    visitor_gpu: OnceCell<visitor::Resources>,
    press_boot: OnceCell<Compute>,
    granular: OnceCell<granular::Solver>,
    tree: Cell<Option<tree::Frame>>,
    tree_gpu: OnceCell<tree::Resources>,
    aurora: Render,
    cozy: Render,
    water_detail: Render,
    snow_detail: Render,
    particles: Buffer,
    /// The pile height rolling balls ever picked up, which the GPU adds to, and how much of it was
    /// last read.
    scooped: Buffer,
    scooped_read: Cell<u32>,
    /// Heights before and after the relaxation pass, swapped every frame.
    heights: [Buffer; 2],
    /// A compressed-snow impression and its cover, once per floor and Dock column.
    tracks: Buffer,
    current: Cell<usize>,
    /// A pause can cancel a frame after the CPU has already advanced its window slots.
    pending: Cell<Option<Box<Params>>>,
    last: RefCell<Option<Commands>>,
}

impl Scene {
    pub fn new(device: &ProtocolObject<dyn MTLDevice>) -> Self {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .expect("Metal library");
        let compute = |name: &str| {
            device
                .newComputePipelineStateWithFunction_error(&function(&library, name))
                .expect(name)
        };
        let render = |vertex, fragment| render_pipeline(&library, vertex, fragment);
        let buffer = |len: usize| {
            device
                .newBufferWithLength_options(len, MTLResourceOptions::StorageModePrivate)
                .expect("buffer")
        };
        Self {
            init: Cell::new(Some(compute("init"))),
            update: compute("update"),
            relax: compute("relax"),
            accumulation: render("snow_vs", "snow_fs"),
            flakes: render("flake_vs", "flake_fs"),
            balls: render("ball_vs", "ball_fs"),
            plow: Cell::default(),
            plow_gpu: OnceCell::new(),
            visitor: Cell::default(),
            visitor_opacity: Cell::new(1.),
            visitor_gpu: OnceCell::new(),
            press_boot: OnceCell::new(),
            granular: OnceCell::new(),
            tree: Cell::default(),
            tree_gpu: OnceCell::new(),
            aurora: render("aurora_vs", "aurora_fs"),
            cozy: render("cozy_vs", "cozy_fs"),
            water_detail: render("water_detail_vs", "water_detail_fs"),
            snow_detail: render("snow_detail_vs", "snow_detail_fs"),
            library,
            particles: buffer((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES),
            scooped: device
                .newBufferWithLength_options(4, MTLResourceOptions::StorageModeShared)
                .expect("buffer"),
            scooped_read: Cell::new(0),
            heights: [buffer(HEIGHT_BYTES), buffer(HEIGHT_BYTES)],
            tracks: buffer(2 * COLS * size_of::<u32>()),
            current: Cell::new(0),
            pending: Cell::default(),
            last: RefCell::default(),
        }
    }

    /// Pile height rolling balls picked up since the last call, in the shader's fixed point. A
    /// running total, so a frame still on the GPU is counted at a later call.
    pub fn scooped(&self) -> u32 {
        let total = unsafe { self.scooped.contents().cast::<u32>().read_volatile() };
        total.wrapping_sub(self.scooped_read.replace(total))
    }

    /// The piles as the last frame left them.
    pub fn piles(&self) -> Buffer {
        self.heights[1 - self.current.get()].clone()
    }

    #[cfg(test)]
    pub fn render(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: &Params,
        copies: &[(Buffer, usize, usize)],
    ) {
        assert!(self.render_while(queue, target, params, copies, || true));
    }

    /// Finishes just the simulation of an interrupted step, before advancing the CPU again.
    pub fn resume(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        live: &Params,
        active: impl FnOnce() -> bool,
        retry: impl FnOnce() -> Vec<(Buffer, usize, usize)>,
    ) -> bool {
        if let Some(params) = self.pending.take() {
            let commands = queue.commandBuffer().expect("command buffer");
            let current = 1 - self.current.get();
            let copies = retry();
            // Keep the interrupted window and object work, but respect the settings at wake.
            let mut step = Params {
                count: live.count,
                front_share: live.front_share,
                wind: live.wind,
                drift: live.drift,
                ..*params
            };
            for (_, _, slot) in &copies {
                step.clear_mask &= !(1 << slot);
            }
            let init = self.simulate(&commands, &step, current, &copies);
            if !active() {
                self.init.set(init);
                self.pending.set(Some(params));
                return false;
            }
            commands.commit();
            self.current.set(current);
        }
        true
    }

    /// Copies incoming piles, advances the simulation and draws. The compositor must not
    /// read the surface until the GPU work is scheduled.
    pub fn render_while(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: &Params,
        copies: &[(Buffer, usize, usize)],
        active: impl FnOnce() -> bool,
    ) -> bool {
        if let Some(last) = self.last.borrow_mut().take() {
            let ns = (last.GPUEndTime() - last.GPUStartTime()) * 1e9;
            if ns > 0.0 {
                COUNTERS.gpu_ns.fetch_add(ns as u64, Relaxed);
                COUNTERS.gpu_frames.fetch_add(1, Relaxed);
            }
        }
        let current = 1 - self.current.get();
        let commands = queue.commandBuffer().expect("command buffer");
        let init = self.simulate(&commands, params, current, copies);
        let particles = (params.count + params.debris) as usize;

        let enc = transparent_pass(&commands, target);
        let bytes = NonNull::from(params).cast::<c_void>();
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setVertexBuffer_offset_atIndex(Some(&self.particles), 0, 4);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.heights[1 - current]), 0, 5);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.tracks), 0, 11);
        }
        self.draw_plow(&enc);
        self.draw_visitor(&enc, &self.heights[1 - current], params);
        enc.setRenderPipelineState(&self.accumulation);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                SLOTS,
            )
        };
        // Loose snow laps over the stationary bed where the cutting edge meets it.
        if params.plow_slot < SLOTS as u32 {
            self.granular().draw(&enc);
        }
        self.draw_tree(&enc);
        // A fresh ball is shorter than a full floor pile. The shader still masks windows and the Dock.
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
        if particles > 0 {
            enc.setRenderPipelineState(&self.flakes);
            unsafe {
                enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    particles,
                )
            };
        }
        enc.endEncoding();
        if !active() {
            self.init.set(init);
            let mut step = Box::new(*params);
            // Pausing cancels both events. Keep track_mask so existing marks still age.
            step.plow_slot = SLOTS as u32;
            step.tire_slot = SLOTS as u32;
            step.foot_load = 0.;
            // Another display can reuse a source slot before we resume.
            for (_, _, slot) in copies {
                step.clear_mask |= 1 << slot;
            }
            self.pending.set(Some(step));
            return false;
        }
        commands.commit();
        self.current.set(current);
        commands.waitUntilScheduled();
        if crate::stats::measuring() {
            *self.last.borrow_mut() = Some(commands);
        }
        true
    }

    /// Seed on the first active step, before incoming copies, using the current power
    /// and motion settings. Return the pipeline for retry if this submission is cancelled.
    fn simulate(
        &self,
        commands: &Commands,
        params: &Params,
        current: usize,
        copies: &[(Buffer, usize, usize)],
    ) -> Option<Compute> {
        let init = self.init.take();
        if let Some(pipeline) = &init {
            let enc = commands.computeCommandEncoder().expect("compute encoder");
            self.bind_compute(&enc, params, current);
            dispatch(&enc, pipeline, (MAX_PARTICLES + DEBRIS).max(SLOTS * COLS));
            enc.endEncoding();
        }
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
        if particles > 0 {
            dispatch(&enc, &self.update, particles);
        }
        dispatch(&enc, &self.relax, SLOTS * COLS);
        if params.foot_load > 0. {
            let press = self.press_boot.get_or_init(|| {
                self.library
                    .device()
                    .newComputePipelineStateWithFunction_error(&function(
                        &self.library,
                        "press_boot",
                    ))
                    .expect("boot contact")
            });
            let one = MTLSize {
                width: 1,
                height: 1,
                depth: 1,
            };
            enc.setComputePipelineState(press);
            enc.dispatchThreadgroups_threadsPerThreadgroup(one, one);
        }
        if params.plow_slot < SLOTS as u32 {
            self.granular().advance(&enc);
        }
        enc.endEncoding();
        init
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
            enc.setBuffer_offset_atIndex(Some(&self.tracks), 0, 10);
        }
    }
}

fn function(
    library: &ProtocolObject<dyn MTLLibrary>,
    name: &str,
) -> Retained<ProtocolObject<dyn MTLFunction>> {
    let msl = ENTRY_POINTS
        .iter()
        .find(|(wgsl, _)| *wgsl == name)
        .expect(name)
        .1;
    library
        .newFunctionWithName(&NSString::from_str(msl))
        .expect(name)
}

fn render_pipeline(
    library: &ProtocolObject<dyn MTLLibrary>,
    vertex: &str,
    fragment: &str,
) -> Render {
    render_pipeline_with_source(library, vertex, fragment, MTLBlendFactor::One)
}

fn render_pipeline_with_source(
    library: &ProtocolObject<dyn MTLLibrary>,
    vertex: &str,
    fragment: &str,
    source: MTLBlendFactor,
) -> Render {
    let desc = MTLRenderPipelineDescriptor::new();
    desc.setVertexFunction(Some(&function(library, vertex)));
    desc.setFragmentFunction(Some(&function(library, fragment)));
    let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
    color.setPixelFormat(FORMAT);
    color.setBlendingEnabled(true);
    color.setSourceRGBBlendFactor(source);
    color.setSourceAlphaBlendFactor(source);
    color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    library
        .device()
        .newRenderPipelineStateWithDescriptor_error(&desc)
        .expect(fragment)
}

fn transparent_pass(
    commands: &Commands,
    target: &Texture,
) -> Retained<ProtocolObject<dyn MTLRenderCommandEncoder>> {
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
    commands
        .renderCommandEncoderWithDescriptor(&pass)
        .expect("render encoder")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::Target;
    use effects_core::DENSITIES;
    use effects_render::Snow;
    use objc2_core_foundation::CGSize;
    use objc2_metal::MTLCreateSystemDefaultDevice;

    #[test]
    fn cancelling_the_first_frame_and_its_retry_seeds_the_scene_once() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let second_frame = |interrupt: bool| {
            let target = Target::new(&device, CGSize::new(256., 128.), 1.);
            let scene = Scene::new(&device);
            let mut snow = Snow::new(256., 128., DENSITIES[2].1, 30.);
            if !interrupt {
                snow.set_reduce_motion(true);
                snow.set_power_scale(0.5);
            }
            let first = snow.step(&[], &[]);
            let drawn =
                target.present_if(|tex| scene.render_while(&queue, tex, first, &[], || !interrupt));
            assert_eq!(drawn, !interrupt);
            if interrupt {
                assert!(!scene.resume(&queue, snow.params(), || false, Vec::new));
                snow.set_reduce_motion(true);
                snow.set_power_scale(0.5);
                assert!(scene.resume(&queue, snow.params(), || true, Vec::new));
            }
            let second = snow.step(&[], &[]);
            assert!(target.present(|tex| scene.render(&queue, tex, second, &[])));
            let fence = queue.commandBuffer().unwrap();
            fence.commit();
            fence.waitUntilCompleted();
            target.front_pixels().1
        };
        let uninterrupted = second_frame(false);
        assert!(uninterrupted.iter().any(|&b| b > 0));
        assert!(second_frame(true) == uninterrupted);
    }

    #[test]
    fn a_pause_at_submission_keeps_the_visible_surface_and_defers_one_step() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let target = Target::new(&device, CGSize::new(256.0, 128.0), 1.0);
        let mut snow = Snow::new(256.0, 128.0, DENSITIES[1].1, 30.0);
        let scene = Scene::new(&device);
        let finish = || {
            let end = queue.commandBuffer().unwrap();
            end.commit();
            end.waitUntilCompleted();
        };
        let first = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, first, &[])));
        finish();
        let visible = target.front_pixels();
        assert!(visible.1.iter().any(|&b| b > 0));
        let before = scene.current.get();
        let next = snow.step(&[], &[]);
        assert!(!target.present_if(|texture| scene.render_while(
            &queue,
            texture,
            next,
            &[],
            || false
        )));
        finish();
        assert_eq!(scene.current.get(), before);
        assert!(visible == target.front_pixels());
        assert!(!scene.resume(&queue, snow.params(), || false, Vec::new));
        assert_eq!(scene.current.get(), before);
        assert!(scene.resume(&queue, snow.params(), || true, Vec::new));
        assert!(scene.resume(&queue, snow.params(), || true, Vec::new));
        assert_ne!(scene.current.get(), before);
        let next = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, next, &[])));
        finish();
        assert!(visible != target.front_pixels());
    }
}
