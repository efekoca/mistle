//! Draws `effects_render`'s snow scene with Metal, from the library built by build.rs.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::Ordering::Relaxed;

use dispatch2::DispatchData;
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, PEAK_BYTES, PEAKS_OFFSET, Params, SLOTS,
    WORKGROUP, atlas, ball_runs, has_heap,
};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer,
    MTLCommandBufferStatus, MTLCommandEncoder, MTLCommandQueue, MTLComputeCommandEncoder,
    MTLComputePipelineState, MTLDevice, MTLFunction, MTLLibrary, MTLLoadAction, MTLPrimitiveType,
    MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLRenderPipelineDescriptor,
    MTLRenderPipelineState, MTLResourceOptions, MTLSize, MTLStoreAction,
};

use crate::lazy::{Lazy, Refusals};
use crate::overlay::{FORMAT, Texture};
use crate::stats::COUNTERS;

mod aurora;
mod cat;
pub(crate) use cat::cat_available;
#[cfg(test)]
mod crystals;
mod granular;
#[cfg(test)]
mod interrupted;
mod plow;
mod shatter;
mod snowman;
mod star_path;
mod tree;
mod visitor;
#[cfg(test)]
mod window_snow;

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
    crystals: Texture,
    balls: Render,
    stage: Cell<Option<effects_core::star_path::Stage>>,
    stage_gpu: Lazy<star_path::Resources>,
    plow: Cell<Option<effects_core::plow::Pose>>,
    plow_gpu: Lazy<plow::Resources>,
    cat: RefCell<Option<Box<cat::Resident>>>,
    #[cfg(test)]
    cat_quad: RefCell<Option<cat::Quad>>,
    cat_pipeline: Lazy<Render>,
    cat_ball: Lazy<Render>,
    cat_bed: Refusals,
    visitor: Cell<Option<visitor::Frame>>,
    visitor_opacity: Cell<f32>,
    visitor_gpu: Lazy<visitor::Resources>,
    press_boot: Lazy<Compute>,
    press_paw: Lazy<Compute>,
    gather: Lazy<Compute>,
    granular: Lazy<granular::Solver>,
    snowmen: Cell<[u32; 2]>,
    snowman_gpu: Lazy<snowman::Resources>,
    shatter: RefCell<shatter::FrameData>,
    shatter_gpu: Lazy<shatter::Resources>,
    pending_shatter_deposits: Cell<Option<Box<effects_render::shatter::ShatterDeposits>>>,
    cozy_box: Cell<Option<atlas::CozyBox>>,
    cozy_box_gpu: RefCell<Lazy<tree::BoxResources>>,
    tree: Cell<Option<tree::Frame>>,
    tree_gifts: Cell<effects_core::tree::TreeGifts>,
    tree_gpu: Lazy<tree::Resources>,
    unseen: Cell<effects_core::objects::Unseen>,
    aurora: Render,
    cozy: Render,
    water_detail: Render,
    snow_detail: Render,
    air: Render,
    skein: Render,
    particles: Buffer,
    /// The pile height rolling balls ever picked up, which the GPU adds to, and how much of it was
    /// last read.
    scooped: Buffer,
    scooped_read: Cell<u32>,
    scoop_writer: Cell<Option<Commands>>,
    /// Per-slot peak column heights copied back while any `params.heap` entry is active.
    peaks: Buffer,
    peak_writer: Cell<Option<(Commands, u64)>>,
    heap_generation: Cell<u64>,
    /// Heights before and after the relaxation pass, swapped every frame.
    heights: [Buffer; 2],
    /// A compressed-snow impression and its cover, once per column across every surface slot.
    tracks: Buffer,
    current: Cell<usize>,
    #[cfg(test)]
    pub submissions: Cell<usize>,
    /// A pause can cancel a frame after the CPU has already advanced its window slots.
    pending: Cell<Option<(Box<Params>, u64)>>,
    last: RefCell<Option<Commands>>,
}

impl Scene {
    #[cfg(test)]
    pub fn new(device: &ProtocolObject<dyn MTLDevice>) -> Self {
        Self::try_new(device).expect("Metal resources")
    }

    /// None while Metal refuses one of the resources.
    pub fn try_new(device: &ProtocolObject<dyn MTLDevice>) -> Option<Self> {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .inspect_err(|err| eprintln!("Metal library: {err}"))
            .ok()?;
        let compute = |name| compute_pipeline(&library, name);
        let render = |vertex, fragment| render_pipeline(&library, vertex, fragment);
        let private =
            |len| device.newBufferWithLength_options(len, MTLResourceOptions::StorageModePrivate);
        let shared =
            |len| device.newBufferWithLength_options(len, MTLResourceOptions::StorageModeShared);
        let bed = || private(BED_SIZE * size_of::<u32>());
        Some(Self {
            init: Cell::new(Some(compute("init")?)),
            update: compute("update")?,
            relax: compute("relax")?,
            accumulation: render("snow_vs", "snow_fs")?,
            flakes: render("flake_vs", "flake_fs")?,
            crystals: crystal_atlas(&library)?,
            balls: render("ball_vs", "ball_fs")?,
            stage: Cell::default(),
            stage_gpu: Lazy::default(),
            plow: Cell::default(),
            plow_gpu: Lazy::default(),
            cat: RefCell::default(),
            #[cfg(test)]
            cat_quad: RefCell::default(),
            cat_pipeline: Lazy::default(),
            cat_ball: Lazy::default(),
            cat_bed: Refusals::default(),
            visitor: Cell::default(),
            visitor_opacity: Cell::new(1.),
            visitor_gpu: Lazy::default(),
            press_boot: Lazy::default(),
            press_paw: Lazy::default(),
            gather: Lazy::default(),
            granular: Lazy::default(),
            snowmen: Cell::default(),
            snowman_gpu: Lazy::default(),
            shatter: RefCell::default(),
            shatter_gpu: Lazy::default(),
            pending_shatter_deposits: Cell::default(),
            cozy_box: Cell::default(),
            cozy_box_gpu: RefCell::default(),
            tree: Cell::default(),
            tree_gifts: Cell::default(),
            tree_gpu: Lazy::default(),
            unseen: Cell::default(),
            aurora: render("aurora_vs", "aurora_fs")?,
            cozy: render("cozy_vs", "cozy_fs")?,
            water_detail: render("water_detail_vs", "water_detail_fs")?,
            snow_detail: render("snow_detail_vs", "snow_detail_fs")?,
            air: render("air_vs", "air_fs")?,
            skein: render("skein_vs", "skein_fs")?,
            particles: private((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES)?,
            scooped: shared(4)?,
            scooped_read: Cell::new(0),
            scoop_writer: Cell::default(),
            peaks: shared(PEAK_BYTES)?,
            peak_writer: Cell::default(),
            heap_generation: Cell::new(0),
            heights: [bed()?, bed()?],
            tracks: private(SLOTS * COLS * size_of::<u32>())?,
            current: Cell::new(0),
            #[cfg(test)]
            submissions: Cell::default(),
            pending: Cell::default(),
            last: RefCell::default(),
            library,
        })
    }

    #[cfg(test)]
    pub fn scooped(&self) -> u32 {
        self.try_scooped().unwrap_or_default()
    }

    /// A running total, so a frame still on the GPU is counted at a later call.
    pub fn try_scooped(&self) -> Option<u32> {
        let Some(writer) = self.scoop_writer.take() else {
            return Some(0);
        };
        match writer.status() {
            // What earlier frames counted must not wait for the next cut.
            MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error => {}
            _ => {
                self.scoop_writer.set(Some(writer));
                return None;
            }
        }
        // Only the render thread submits work. The last submission that could
        // write this counter has ended, so the four-byte read is safe.
        let total = unsafe { self.scooped.contents().cast::<u32>().read() };
        Some(total.wrapping_sub(self.scooped_read.replace(total)))
    }

    /// What the last frame had to leave out.
    pub fn unseen(&self) -> effects_core::objects::Unseen {
        self.unseen.get()
    }

    fn miss(&self, note: impl FnOnce(&mut effects_core::objects::Unseen)) {
        let mut unseen = self.unseen.get();
        note(&mut unseen);
        self.unseen.set(unseen);
    }

    pub fn set_heap_generation(&self, generation: u64) {
        self.heap_generation.set(generation);
    }

    /// Non-blocking readback of per-slot peak heights, paired with the heap generation of the
    /// submission that produced them.
    pub fn try_peaks(&self) -> Option<([u32; SLOTS], u64)> {
        let (writer, generation) = self.peak_writer.take()?;
        match writer.status() {
            MTLCommandBufferStatus::Completed => {}
            MTLCommandBufferStatus::Error => return None,
            _ => {
                self.peak_writer.set(Some((writer, generation)));
                return None;
            }
        }
        // Only the render thread submits work, and the sole GPU writer to `self.peaks` finished.
        let peaks = unsafe { self.peaks.contents().cast::<[u32; SLOTS]>().read() };
        Some((peaks, generation))
    }

    fn copy_peaks(&self, commands: &Commands, bed: &Buffer, params: &Params, generation: u64) {
        if !has_heap(params) {
            return;
        }
        if let Some(writer) = self.peak_writer.take() {
            self.peak_writer.set(Some(writer));
            return;
        }
        let Some(blit) = commands.blitCommandEncoder() else {
            return;
        };
        unsafe {
            blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                bed,
                PEAKS_OFFSET * size_of::<u32>(),
                &self.peaks,
                0,
                PEAK_BYTES,
            );
        }
        blit.endEncoding();
        self.peak_writer.set(Some((commands.clone(), generation)));
    }

    fn commit(&self, commands: &Commands, current: usize, params: &Params) {
        commands.commit();
        self.current.set(current);
        #[cfg(test)]
        self.submissions.set(self.submissions.get() + 1);
        // Following idle frames would starve readback while the GPU trails the CPU.
        if params.scoop[0] < params.scoop[1]
            || params.dock_scoop[0] < params.dock_scoop[1]
            || (params.gather_slot < SLOTS as u32 && params.return_units == 0)
        {
            self.scoop_writer.set(Some(commands.clone()));
        }
    }

    #[cfg(test)]
    /// Draw the resident against transparency on the live bed, without the snow over its paws.
    pub(crate) fn test_cat_layer(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: &Params,
    ) {
        let commands = queue.commandBuffer().unwrap();
        let enc = transparent_pass(&commands, target).unwrap();
        let bytes = NonNull::from(params).cast::<c_void>();
        let bare = self
            .library
            .device()
            .newBufferWithLength_options(
                BED_SIZE * size_of::<u32>(),
                MTLResourceOptions::StorageModeShared,
            )
            .unwrap();
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBuffer_offset_atIndex(Some(&bare), 0, 5);
            enc.setFragmentBuffer_offset_atIndex(Some(&bare), 0, 11);
        }
        assert!(self.draw_cat(&enc, &self.piles()).is_some());
        enc.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
        assert_eq!(commands.status(), MTLCommandBufferStatus::Completed);
    }

    #[cfg(test)]
    pub fn test_heights(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
    ) -> [[u32; COLS]; SLOTS] {
        type Piles = [[u32; COLS]; SLOTS];
        let shared = queue
            .device()
            .newBufferWithLength_options(size_of::<Piles>(), MTLResourceOptions::StorageModeShared)
            .unwrap();
        let done = queue.commandBuffer().unwrap();
        let blit = done.blitCommandEncoder().unwrap();
        unsafe {
            blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                &self.piles(),
                0,
                &shared,
                0,
                size_of::<Piles>(),
            );
        }
        blit.endEncoding();
        done.commit();
        done.waitUntilCompleted();
        assert_eq!(done.status(), MTLCommandBufferStatus::Completed);
        // The completed blit filled the entire shared buffer with 32-bit heights.
        unsafe { shared.contents().cast::<Piles>().read() }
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
    /// `wake` gives the settings by now and the copies to make for it.
    pub fn resume(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        active: impl FnOnce() -> bool,
        wake: impl FnOnce() -> (Params, Vec<(Buffer, usize, usize)>),
    ) -> bool {
        if let Some((params, generation)) = self.pending.take() {
            let current = 1 - self.current.get();
            let (live, copies) = wake();
            // Keep the interrupted window and object work, but respect the settings at wake.
            let mut step = Params {
                count: live.count,
                supply: live.supply,
                front_share: live.front_share,
                wind: live.wind,
                drift: live.drift,
                veil: live.veil,
                heap: live.heap,
                ..*params
            };
            for (_, _, slot) in &copies {
                step.clear_mask &= !(1 << slot);
            }
            let init = self.init.take();
            let pending_deposits = self.pending_shatter_deposits.take();
            if let Some(commands) = self.simulate(
                queue.commandBuffer(),
                init.as_ref(),
                &step,
                current,
                &copies,
                pending_deposits.as_deref(),
            ) && active()
            {
                self.copy_peaks(&commands, &self.heights[1 - current], &step, generation);
                self.commit(&commands, current, &step);
            } else {
                self.init.set(init);
                self.pending_shatter_deposits.set(pending_deposits);
                self.pending.set(Some((params, generation)));
                return false;
            }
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
        self.submit(queue.commandBuffer(), target, params, copies, active)
    }

    fn submit(
        &self,
        commands: Option<Commands>,
        target: &Texture,
        params: &Params,
        copies: &[(Buffer, usize, usize)],
        active: impl FnOnce() -> bool,
    ) -> bool {
        let current = 1 - self.current.get();
        let init = self.init.take();
        let shatter = self.shatter.borrow();
        let Some(commands) = self.simulate(
            commands,
            init.as_ref(),
            params,
            current,
            copies,
            shatter.deposits.as_ref(),
        ) else {
            return self.defer(init, params, copies, shatter.deposits.as_ref());
        };
        let particles = (params.count + params.debris) as usize;
        let snowmen = self.prepare_snowmen(&commands, params.ball_count);
        let acc_atlas = if shatter.accessories.is_some() {
            snowmen.or_else(|| self.prepare_snowman_atlas(&commands))
        } else {
            None
        };

        let visitor = self.draw_visitor_alone(&commands, target, params, current);
        self.draw_cat_alone(&commands, target, params);
        let Some(enc) = transparent_pass(&commands, target) else {
            return self.defer(init, params, copies, shatter.deposits.as_ref());
        };
        self.bind_render(&enc, params, current);
        self.unseen.take();
        let stage = self.stage.get();
        if let Some(path) = stage {
            self.draw_star_path(&enc, path, false);
        }
        self.draw_plow(&enc);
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
        if params.plow_slot < SLOTS as u32
            && let Some(solver) = self.granular()
        {
            solver.draw(&enc);
        }
        self.draw_tree(&enc);
        let cozy_box = self.cozy_box.get();
        let inside = cozy_box.is_some_and(|frame| frame.inside);
        let mut drew_cat = None;
        if let Some(frame) = cozy_box {
            self.draw_box(&enc, frame, false);
            if inside {
                drew_cat = self.draw_cat(&enc, &self.heights[1 - current]);
                self.draw_box(&enc, frame, true);
            }
        }
        // Draw above the pile so a fresh ball is visible even in deep snow.
        let draw_balls = |mask: u32| {
            for range in ball_runs(params.ball_count, mask) {
                if let Some(gpu) = snowmen {
                    gpu.draw(&enc, self.snowmen.get(), range);
                } else {
                    enc.setRenderPipelineState(&self.balls);
                    unsafe {
                        enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                            MTLPrimitiveType::TriangleStrip,
                            0,
                            4,
                            range.len(),
                            range.start,
                        )
                    };
                }
            }
        };
        let grasp = self.cat_grasp().map_or(0, |i| 1 << i);
        draw_balls(!(params.held_balls | grasp));
        let shards = (!shatter.is_empty()).then(|| self.shatter_gpu()).flatten();
        if let (Some(gpu), Some(chunks)) = (shards, &shatter.chunks) {
            gpu.draw_clumps(&enc, chunks);
        }
        if let (Some(gpu), Some(accessories)) = (shards, &shatter.accessories)
            && let Some(snowman_gpu) = acc_atlas
        {
            gpu.draw_accessories(&enc, accessories, snowman_gpu.atlas());
        }
        self.draw_visitor(&enc, target, params, visitor, true);
        // Nothing that stands on the snow hides the cat. What the user holds or throws can.
        if !inside {
            drew_cat = self.draw_cat(&enc, &self.heights[1 - current]);
        }
        draw_balls((params.held_balls | grasp) & !drew_cat.unwrap_or(0));
        if let (Some(gpu), Some(clumps)) = (shards, &shatter.clumps) {
            gpu.draw_clumps(&enc, clumps);
        }
        if let (Some(gpu), Some(powder)) = (shards, &shatter.powder) {
            gpu.draw_powder(&enc, powder);
        }
        // Hesper walks in front of the cat too, and through the near half of the star gate.
        self.draw_visitor(&enc, target, params, visitor, false);
        if let Some(path) = stage {
            self.draw_star_path(&enc, path, true);
        }
        if particles > 0 {
            enc.setRenderPipelineState(&self.flakes);
            unsafe {
                enc.setFragmentTexture_atIndex(Some(&self.crystals), 2);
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
            return self.defer(init, params, copies, shatter.deposits.as_ref());
        }
        if drew_cat.is_some() {
            self.copy_cat_bed(&commands, &self.heights[1 - current], params);
        }
        self.copy_peaks(
            &commands,
            &self.heights[1 - current],
            params,
            self.heap_generation.get(),
        );
        self.commit(&commands, current, params);
        if drew_cat.is_some() {
            self.cat.borrow_mut().as_mut().unwrap().submitted(&commands);
        }
        if let Some(gpu) = snowmen.or(acc_atlas) {
            gpu.ready.set(true);
        }
        commands.waitUntilScheduled();
        if crate::stats::measuring() {
            *self.last.borrow_mut() = Some(commands);
        }
        true
    }

    fn defer(
        &self,
        init: Option<Compute>,
        params: &Params,
        copies: &[(Buffer, usize, usize)],
        shatter_deposits: Option<&effects_render::shatter::ShatterDeposits>,
    ) -> bool {
        self.init.set(init);
        self.pending_shatter_deposits
            .set(shatter_deposits.copied().map(Box::new));
        let mut step = Box::new(*params);
        // Don't replay a cancelled event. Keep track_mask so existing marks still age.
        step.plow_slot = SLOTS as u32;
        step.tire_slot = SLOTS as u32;
        step.foot_load = 0.;
        step.paw_prints = [[0.; 4]; 4];
        // Another display can reuse a source slot before we resume.
        for (_, _, slot) in copies {
            step.clear_mask |= 1 << slot;
        }
        self.pending.set(Some((step, self.heap_generation.get())));
        false
    }

    /// Seed on the first active step, before incoming copies, using the current power
    /// and motion settings.
    fn simulate(
        &self,
        commands: Option<Commands>,
        init: Option<&Compute>,
        params: &Params,
        current: usize,
        copies: &[(Buffer, usize, usize)],
        shatter_deposits: Option<&effects_render::shatter::ShatterDeposits>,
    ) -> Option<Commands> {
        let commands = commands?;
        if let Some(pipeline) = init {
            let blit = commands.blitCommandEncoder()?;
            blit.generateMipmapsForTexture(&self.crystals);
            blit.endEncoding();
            let enc = commands.computeCommandEncoder()?;
            self.bind_compute(&enc, params, current);
            dispatch(&enc, pipeline, (MAX_PARTICLES + DEBRIS).max(BED_SIZE));
            enc.endEncoding();
        }
        if !copies.is_empty() {
            // One queue runs every screen's work in order, so the other screen's last frame is
            // done with its buffer before this copy reads it.
            let blit = commands.blitCommandEncoder()?;
            let slot = COLS * 4;
            for (from, there, here) in copies {
                let packed = params.heap[here / 4][here % 4] > 0.;
                for row in 0..=usize::from(packed) {
                    unsafe {
                        blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                            from,
                            (row * SLOTS + there) * slot,
                            &self.heights[current],
                            (row * SLOTS + here) * slot,
                            slot,
                        )
                    };
                }
            }
            blit.endEncoding();
        }
        let enc = commands.computeCommandEncoder()?;
        self.bind_compute(&enc, params, current);
        let particles = (params.count + params.debris) as usize;
        if particles > 0 {
            dispatch(&enc, &self.update, particles);
        }
        dispatch(&enc, &self.relax, SLOTS * COLS);
        let contact = |pipeline: &Lazy<Compute>, name| {
            let Some(pipeline) = pipeline.get_or(|| compute_pipeline(&self.library, name)) else {
                return;
            };
            let one = MTLSize {
                width: 1,
                height: 1,
                depth: 1,
            };
            enc.setComputePipelineState(pipeline);
            enc.dispatchThreadgroups_threadsPerThreadgroup(one, one);
        };
        if params.gather_slot < SLOTS as u32 {
            contact(&self.gather, "gather");
        }
        if params.foot_load > 0. {
            contact(&self.press_boot, "press_boot");
        }
        if params.has_paw_prints() {
            contact(&self.press_paw, "press_paw");
        }
        if let Some(deposits) = shatter_deposits
            && deposits.count > 0
            && let Some(gpu) = self.shatter_gpu()
        {
            gpu.deposit(&enc, deposits);
        }
        if params.plow_slot < SLOTS as u32
            && let Some(solver) = self.granular()
        {
            solver.advance(&enc);
        }
        enc.endEncoding();
        Some(commands)
    }

    fn bind_render(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        params: &Params,
        current: usize,
    ) {
        let bytes = NonNull::from(params).cast::<c_void>();
        let bed = &self.heights[1 - current];
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setVertexBuffer_offset_atIndex(Some(&self.particles), 0, 4);
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setFragmentBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.tracks), 0, 11);
        }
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

fn atlas_texture(
    library: &ProtocolObject<dyn MTLLibrary>,
    width: usize,
    height: usize,
    compressed: &[u8],
) -> Option<Texture> {
    atlas_levels(library, width, height, compressed, 1)
}

fn atlas_levels(
    library: &ProtocolObject<dyn MTLLibrary>,
    width: usize,
    height: usize,
    compressed: &[u8],
    levels: usize,
) -> Option<Texture> {
    use objc2_metal::MTLTextureDescriptor;
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            FORMAT, width, height, false,
        )
    };
    unsafe { desc.setMipmapLevelCount(levels) };
    let atlas = allocate_atlas(library, &desc)?;
    upload_atlas(&atlas, width, height, compressed);
    Some(atlas)
}

fn upload_atlas(atlas: &Texture, width: usize, height: usize, compressed: &[u8]) {
    use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture};
    let pixels = atlas::decompress(compressed, width * height * 4);
    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width,
            height,
            depth: 1,
        },
    };
    unsafe {
        atlas.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
            region,
            0,
            NonNull::from(pixels.as_slice()).cast(),
            width * 4,
        );
    }
}

fn allocate_atlas(
    library: &ProtocolObject<dyn MTLLibrary>,
    desc: &objc2_metal::MTLTextureDescriptor,
) -> Option<Texture> {
    use objc2_metal::{MTLGPUFamily, MTLStorageMode, MTLTextureUsage};
    let device = library.device();
    desc.setUsage(MTLTextureUsage::ShaderRead);
    desc.setStorageMode(if device.supportsFamily(MTLGPUFamily::Apple1) {
        MTLStorageMode::Shared
    } else {
        MTLStorageMode::Managed
    });
    device.newTextureWithDescriptor(desc)
}

fn crystal_atlas(library: &ProtocolObject<dyn MTLLibrary>) -> Option<Texture> {
    use effects_render::flake_atlas::{COUNT, SIDE};
    use objc2_metal::{
        MTLOrigin, MTLPixelFormat, MTLRegion, MTLTexture, MTLTextureDescriptor, MTLTextureType,
    };

    const SLICE: usize = SIDE * SIDE * 4;
    static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/flakes.deflate"));
    // Independent mip chains keep neighbouring crystals out of the smallest flakes.
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Unorm,
            SIDE,
            SIDE,
            true,
        )
    };
    desc.setTextureType(MTLTextureType::Type2DArray);
    unsafe { desc.setArrayLength(COUNT) };
    let atlas = allocate_atlas(library, &desc)?;
    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: SIDE,
            height: SIDE,
            depth: 1,
        },
    };
    let layers = atlas::decompress(ATLAS, COUNT * SLICE);
    for (slice, pixels) in layers.chunks_exact(SLICE).enumerate() {
        unsafe {
            atlas.replaceRegion_mipmapLevel_slice_withBytes_bytesPerRow_bytesPerImage(
                region,
                0,
                slice,
                NonNull::from(pixels).cast(),
                SIDE * 4,
                SLICE,
            );
        }
    }
    Some(atlas)
}

fn compute_pipeline(library: &ProtocolObject<dyn MTLLibrary>, name: &str) -> Option<Compute> {
    library
        .device()
        .newComputePipelineStateWithFunction_error(&function(library, name))
        .inspect_err(|err| eprintln!("{name}: {err}"))
        .ok()
}

fn render_pipeline(
    library: &ProtocolObject<dyn MTLLibrary>,
    vertex: &str,
    fragment: &str,
) -> Option<Render> {
    render_pipeline_with_source(library, vertex, fragment, MTLBlendFactor::One)
}

fn render_pipeline_with_source(
    library: &ProtocolObject<dyn MTLLibrary>,
    vertex: &str,
    fragment: &str,
    source: MTLBlendFactor,
) -> Option<Render> {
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
        .inspect_err(|err| eprintln!("{fragment}: {err}"))
        .ok()
}

fn transparent_pass(
    commands: &Commands,
    target: &Texture,
) -> Option<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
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
    commands.renderCommandEncoderWithDescriptor(&pass)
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
    fn a_missing_command_buffer_defers_the_first_step_without_presenting_or_losing_the_seed() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let target = Target::new(&device, CGSize::new(256., 128.), 1.);
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 30.);
        let first = snow.step(&[], &[]);
        assert!(!target.present_if(|tex| scene.submit(None, tex, first, &[], || true)));
        assert_eq!(scene.current.get(), 0);
        assert!(!scene.resume(&queue, || false, || (*first, Vec::new())));
        assert!(scene.resume(&queue, || true, || (*first, Vec::new())));
        assert_eq!(scene.current.get(), 1);
        let next = snow.step(&[], &[]);
        assert!(target.present(|tex| scene.render(&queue, tex, next, &[])));
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert!(target.front_pixels().1.iter().any(|&byte| byte != 0));
    }

    #[test]
    fn scoop_readback_requires_a_completed_writer() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let scene = Scene::new(&device);
        // Simulate a visible counter change before any completion was observed.
        unsafe { scene.scooped.contents().cast::<u32>().write(17) };
        assert_eq!(scene.scooped(), 0);
        let commands = queue.commandBuffer().unwrap();
        scene.scoop_writer.set(Some(commands.clone()));
        assert_eq!(scene.scooped(), 0);
        commands.commit();
        commands.waitUntilCompleted();
        assert_eq!(scene.scooped(), 17);
        assert_eq!(scene.scooped(), 0);
    }

    #[test]
    fn only_submitted_scoops_need_readback_and_totals_can_wrap() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 30.);
        let mut step = *snow.step(&[], &[]);
        scene.commit(&queue.commandBuffer().unwrap(), 1, &step);
        assert!(scene.scoop_writer.take().is_none());
        scene.scooped_read.set(u32::MAX - 5);
        step.dock_scoop = [1., 10.];
        let commands = queue.commandBuffer().unwrap();
        scene.commit(&commands, 0, &step);
        commands.waitUntilCompleted();
        assert_eq!(scene.scooped(), 6);
        assert_eq!(scene.scooped(), 0);
    }

    #[test]
    fn idle_frames_leave_the_last_scoop_writer_in_place() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 30.);
        let idle = *snow.step(&[], &[]);
        let mut cut = idle;
        cut.gather_slot = 0;
        let writer = queue.commandBuffer().unwrap();
        scene.commit(&writer, 1, &cut);
        scene.commit(&queue.commandBuffer().unwrap(), 0, &idle);
        let pending = scene.scoop_writer.take().unwrap();
        assert!(std::ptr::eq(&*pending, &*writer));
    }

    #[test]
    fn peak_readback_skips_when_heap_is_zero_and_reads_after_completion() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let target = Target::new(&device, CGSize::new(256., 128.), 1.);
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 30.);
        snow.set_power_scale(0.);

        // Idle frame with heap == 0 must not queue a peak readback.
        let idle = *snow.step(&[], &[]);
        assert!(target.present(|tex| scene.render(&queue, tex, &idle, &[])));
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert!(scene.try_peaks().is_none());

        // Active heap queues one readback tagged with the submitted heap generation.
        let mut active = idle;
        active.heap[0][0] = 20.0;
        let mut slope_bed = vec![0u32; 2 * SLOTS * COLS];
        slope_bed[..COLS].fill(30 * 256);
        let packed_seed = unsafe {
            device
                .newBufferWithBytes_length_options(
                    NonNull::from(slope_bed.as_slice()).cast(),
                    size_of_val(slope_bed.as_slice()),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        scene.set_heap_generation(7);
        assert!(target.present(|tex| scene.render(&queue, tex, &active, &[(packed_seed, 0, 0)])));
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        let (peaks, generation) = scene.try_peaks().expect("completed peak readback");
        assert_eq!(generation, 7);
        assert_eq!(peaks[0], 30 * 256);
        assert!(peaks[1..].iter().all(|&p| p == 0));
        assert!(scene.try_peaks().is_none());
    }

    #[test]
    fn a_held_window_keeps_its_packed_slopes() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let target = Target::new(&device, CGSize::new(256., 128.), 1.);
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 30.);
        snow.set_power_scale(0.);
        let window = effects_core::Window {
            id: 7,
            frame: effects_core::Rect::new(24., 32., 208., 80.),
            seen: 0.,
        };
        snow.adopt(7);
        let mut step = *snow.step(&[window], &[]);
        let slot = snow.adopted()[0].1;
        step.heap[slot / 4][slot % 4] = 20.;
        step.hold_mask = 1 << slot;
        let mut bed = vec![0u32; (SLOTS + 1) * COLS];
        bed[..104].fill(14 * 256);
        bed[64] = 15 * 256;
        for edge in [64, 65] {
            bed[SLOTS * COLS + edge] = 256;
        }
        let seed = unsafe {
            device
                .newBufferWithBytes_length_options(
                    NonNull::from(bed.as_slice()).cast(),
                    size_of_val(bed.as_slice()),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        assert!(target.present(|tex| scene.render(&queue, tex, &step, &[(seed, 0, slot)])));
        step.hold_mask = 0;
        assert!(target.present(|tex| scene.render(&queue, tex, &step, &[])));
        assert_eq!(scene.test_heights(&queue)[slot][64], 15 * 256);
    }

    #[test]
    fn clumps_land_at_the_draped_snow_line() {
        let device = MTLCreateSystemDefaultDevice().unwrap();
        let queue = device.newCommandQueue().unwrap();
        let target = Target::new(&device, CGSize::new(256., 128.), 1.);
        let scene = Scene::new(&device);
        let mut snow = Snow::new(256., 128., DENSITIES[0].1, 60.);
        snow.set_window_corner_radius(16.);
        snow.set_power_scale(0.);
        let windows = [effects_core::Window {
            id: 7,
            frame: effects_core::Rect::new(24., 32., 208., 80.),
            seen: 0.,
        }];
        snow.adopt(7);
        let mut step = *snow.step(&windows, &[]);
        let slot = snow.adopted()[0].1;
        step.hold_mask |= 1 << slot;
        let shared = |data: &[u32]| unsafe {
            device
                .newBufferWithBytes_length_options(
                    NonNull::from(data).cast(),
                    size_of_val(data),
                    MTLResourceOptions::StorageModeShared,
                )
                .unwrap()
        };
        let bed = shared(&[6 * 256u32; COLS]);
        assert!(target.present(|tex| scene.render(&queue, tex, &step, &[(bed, 0, slot)])));

        // At 8 pt inset the 6 pt pile tapers to 1.24 pt, on an arc 2.14 pt
        // below the flat edge. Each clump falls 2 pt in this step.
        let clump = |x: f32, y: f32| [x, y, 0., 90., 0.45, 1., 0., 0., 0., 0.];
        let probes = [
            clump(32., 25.),   // crosses only the old, flat snow line
            clump(224., 31.5), // crosses the tapered surface, short of the bare arc
            clump(26., 25.),   // too steep to catch snow
            clump(128., 25.),  // flat centre
            // Clears the floor and the offscreen margin in one frame.
            [12., 126., 0., 900., 0.45, 1., 0., 0., 0., 0.],
        ];
        let bytes = size_of_val(&probes);
        assert_eq!(bytes, probes.len() * PARTICLE_BYTES);
        let buffer = shared(probes.map(|p| p.map(f32::to_bits)).as_flattened());
        let transfer = |read: bool| {
            let commands = queue.commandBuffer().unwrap();
            let blit = commands.blitCommandEncoder().unwrap();
            let offset = MAX_PARTICLES * PARTICLE_BYTES;
            let (src, from, dst, to) = if read {
                (&scene.particles, offset, &buffer, 0)
            } else {
                (&buffer, 0, &scene.particles, offset)
            };
            unsafe {
                blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                    src, from, dst, to, bytes,
                )
            };
            blit.endEncoding();
            commands.commit();
            commands.waitUntilCompleted();
        };
        transfer(false);
        step.debris = probes.len() as u32;
        assert!(target.present(|tex| scene.render(&queue, tex, &step, &[])));
        transfer(true);
        // fly sets size to zero on contact.
        let result = unsafe { buffer.contents().cast::<[[f32; 10]; 5]>().read() };
        assert_eq!(result.map(|p| p[5]), [1., 0., 1., 0., 0.]);
        assert_eq!(scene.test_heights(&queue)[0].iter().sum::<u32>(), 400);
    }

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
                assert!(!scene.resume(&queue, || false, || (*snow.params(), Vec::new())));
                snow.set_reduce_motion(true);
                snow.set_power_scale(0.5);
                assert!(scene.resume(&queue, || true, || (*snow.params(), Vec::new())));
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
        assert!(!scene.resume(&queue, || false, || (*snow.params(), Vec::new())));
        assert_eq!(scene.current.get(), before);
        assert!(scene.resume(&queue, || true, || (*snow.params(), Vec::new())));
        assert!(scene.resume(&queue, || true, || (*snow.params(), Vec::new())));
        assert_ne!(scene.current.get(), before);
        let next = snow.step(&[], &[]);
        assert!(target.present(|texture| scene.render(&queue, texture, next, &[])));
        finish();
        assert!(visible != target.front_pixels());
    }
}
