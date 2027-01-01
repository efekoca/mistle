//! Resident cat pass, in front of everything that stands on the snow.
//!
//! The portrait, her cover of snow and the paws before a held ball are separate quads.
//! Snow rows are read back on demand for hit testing and play.

use std::path::{Path, PathBuf};

use effects_core::objects::{BALLS, CatTarget};
use effects_core::plow::Plow;
use effects_core::star_path::Stage as PathStage;
use effects_core::visit::{CatPlace, Visit};
use effects_core::{CatCoat, Window};
use effects_render::cat::{BedFrame, Cat, Drawing, Uniforms};
use effects_render::cat::{CAT_MAX_VERTICES, Captures, Vertex};
use effects_render::{COLS, Snow};

use super::plan::{
    PILE_SLOT_BYTES, ResourceId, StageBindings, core_resource, stage_bindings,
    stage_bindings_with_base_instance,
};
use crate::shaders::{RegisterClass, Stage};

#[cfg(windows)]
mod map;
#[cfg(windows)]
mod model;
#[cfg(test)]
mod perches;
#[cfg(windows)]
mod texture;

fn capture_dir(exe_dir: &Path, is_dir: impl Fn(&Path) -> bool) -> PathBuf {
    let packaged = exe_dir.join("Cat3D");
    if !is_dir(&packaged)
        && let Some(root) = exe_dir
            .ancestors()
            .find(|p| p.ends_with("target"))
            .and_then(Path::parent)
    {
        return root.join("assets/art/cat-3d");
    }
    packaged
}

fn capture_source() -> PathBuf {
    std::env::var_os("MISTLE_CAT_CAPTURES")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            Some(capture_dir(
                std::env::current_exe().ok()?.parent()?,
                Path::is_dir,
            ))
        })
        .unwrap_or_default()
}

pub(super) static CAPTURES: std::sync::LazyLock<Captures> = std::sync::LazyLock::new(|| {
    let captures = Captures::new(capture_source(), |reason| {
        crate::stats::event(format!("Cat unavailable: {reason}"))
    });
    #[cfg(windows)]
    let captures = captures.mapped(map::map);
    captures
});

pub(crate) fn available() -> bool {
    CAPTURES.available()
}

#[cfg(test)]
fn ginger() -> Option<effects_render::cat::FrameSet> {
    use effects_render::cat::testing;
    let thread = std::thread::current();
    testing::require_captures(thread.name().unwrap_or("a test"), false)
        .then(|| testing::load_coat(CatCoat::Ginger))
}

pub const VERTEX_BYTES: usize = size_of::<Vertex>();
pub const UNIFORM_BUFFER_BYTES: usize = size_of::<Uniforms>();
pub const VERTEX_BUFFER_BYTES: usize = CAT_MAX_VERTICES * VERTEX_BYTES;

pub const BED_ROWS: usize = 2;
pub const BED_ROW_BYTES: usize = COLS * size_of::<u32>();
pub const BED_BUFFER_BYTES: usize = size_of::<[[u32; COLS]; BED_ROWS]>();
/// Number of 8 KiB staging buffers kept in flight for non-blocking snow-bed readback.
pub const BED_RING: usize = 4;

pub const fn assert_cat_layout() {
    const {
        assert!(UNIFORM_BUFFER_BYTES == 64);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(!std::mem::needs_drop::<Uniforms>());
        assert!(VERTEX_BYTES == 24);
        assert!(VERTEX_BYTES % 4 == 0);
        assert!(VERTEX_BUFFER_BYTES % 4 == 0);
        assert!(BED_ROW_BYTES == PILE_SLOT_BYTES);
        assert!(BED_BUFFER_BYTES == BED_ROWS * BED_ROW_BYTES);
    }
}

/// Host-side resident cat and selected coat owned by a monitor's scene.
pub struct Resident {
    pub cat: Cat,
    pub coat: CatCoat,
    #[cfg(windows)]
    pub(super) loader: effects_render::cat::Loader,
    #[cfg(windows)]
    pub(super) snow_frame: u64,
}

#[cfg(any(windows, test))]
pub(crate) struct KeptResident {
    pub key: std::sync::Arc<str>,
    pub width: f64,
    pub resident: Box<Resident>,
}

#[cfg(any(windows, test))]
impl KeptResident {
    pub fn take_for(kept: &mut Option<Self>, key: &str, width: f64) -> Option<Box<Resident>> {
        let mut kept = kept.take_if(|k| k.key.as_ref() == key)?;
        kept.resident.cat.rebind_display(kept.width, width);
        // The old device owned the mesh. Reinstall the coat without resetting her motion.
        #[cfg(windows)]
        if kept.resident.cat.drawing.mesh().is_none() {
            kept.resident.loader = effects_render::cat::Loader::default();
        }
        Some(kept.resident)
    }
}

impl Resident {
    pub fn new(coat: CatCoat, mut cat: Cat) -> Self {
        cat.enable_window_perches();
        Self {
            cat,
            coat,
            #[cfg(windows)]
            loader: effects_render::cat::Loader::default(),
            #[cfg(windows)]
            snow_frame: 0,
        }
    }

    pub fn place(&self) -> CatPlace {
        self.cat.place()
    }

    /// Clickable hit target when the pointer is near the resident, matching macOS `Scene`.
    pub fn hit_target(
        &self,
        snow: &Snow,
        windows: &[Window],
        visit: &Visit,
        plow: &Plow,
        stage: Option<PathStage>,
    ) -> Option<CatTarget> {
        if !self.cat.pointer_near(snow) {
            return None;
        }
        self.cat.hit_target(snow, windows, visit, plow, stage)
    }
}

/// The body and snow, then the ball and the paws that cover it when she holds one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawPlan {
    pub vertex_count: usize,
    pub held_ball: Option<usize>,
}

fn plan_draw(vertices: usize, layer: Option<(usize, usize)>) -> Option<DrawPlan> {
    let held_ball = layer
        .filter(|&(i, split)| i < BALLS && split == 12)
        .map(|(i, _)| i);
    let vertex_count = if held_ball.is_some() {
        CAT_MAX_VERTICES
    } else {
        8
    };
    (vertex_count..=CAT_MAX_VERTICES)
        .contains(&vertices)
        .then_some(DrawPlan {
            vertex_count,
            held_ball,
        })
}

pub fn plan_drawing(drawing: &Drawing) -> Option<DrawPlan> {
    drawing.preview_frame()?;
    plan_draw(drawing.vertices().len(), drawing.ball_layer())
}

/// Byte boxes for the floor and the supporting window or taskbar.
pub fn bed_copy_boxes(frame: BedFrame) -> [(u32, u32, u32); BED_ROWS] {
    let row = BED_ROW_BYTES as u32;
    let upper_left = (frame.upper_slot() * BED_ROW_BYTES) as u32;
    [(0, row, 0), (upper_left, upper_left + row, row)]
}

/// Outcome of a non-blocking `Map(..., D3D11_MAP_FLAG_DO_NOT_WAIT)` on a snow-bed staging slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BedPoll {
    Ready,
    Busy,
    Error,
}

#[derive(Clone, Copy)]
struct PendingBed {
    seq: u64,
    frame: BedFrame,
    discard: bool,
}

/// Non-blocking ring state machine for reading back the two snow-bed rows.
#[derive(Clone)]
pub struct BedRing {
    slots: [Option<PendingBed>; BED_RING],
    next_seq: u64,
}

impl Default for BedRing {
    fn default() -> Self {
        Self::new()
    }
}

impl BedRing {
    pub const fn new() -> Self {
        Self {
            slots: [None; BED_RING],
            next_seq: 1,
        }
    }

    /// Whether a non-discarded bed copy for the current resident is still in flight.
    pub fn has_pending(&self) -> bool {
        self.slots.iter().any(|s| s.is_some_and(|p| !p.discard))
    }

    /// Total number of staging slots currently occupied on the GPU (including discarded slots).
    pub fn in_flight(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Marks every in-flight slot stale so a newly created cat never receives an earlier resident's
    /// snow rows while keeping those staging buffers reserved until the GPU finishes writing them.
    pub fn discard_all(&mut self) {
        for pending in self.slots.iter_mut().flatten() {
            pending.discard = true;
        }
    }

    /// Claims a free staging slot for a GPU `CopySubresourceRegion`, or returns `None` when every
    /// ring slot is still in flight (skipping without stalling).
    pub fn acquire_copy_slot(&mut self, frame: BedFrame) -> Option<usize> {
        let slot = self.slots.iter().position(Option::is_none)?;
        self.slots[slot] = Some(PendingBed {
            seq: self.next_seq,
            frame,
            discard: false,
        });
        self.next_seq += 1;
        Some(slot)
    }

    fn oldest_pending(&self) -> Option<(usize, PendingBed)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.map(|pending| (i, pending)))
            .min_by_key(|&(_, pending)| pending.seq)
    }

    /// Polls pending staging slots oldest-first without blocking, stopping at the first busy slot.
    ///
    /// `try_read(slot, frame, deliver)` maps `slot` with `DO_NOT_WAIT`; when `deliver` is `true`
    /// and the map succeeds, it applies the completed snow rows for `frame` before unmapping.
    /// Returns the number of delivered (non-discarded) bed snapshots.
    pub fn poll(&mut self, mut try_read: impl FnMut(usize, BedFrame, bool) -> BedPoll) -> usize {
        let mut delivered = 0;
        while let Some((slot, pending)) = self.oldest_pending() {
            let deliver = !pending.discard;
            match try_read(slot, pending.frame, deliver) {
                BedPoll::Ready => {
                    self.slots[slot] = None;
                    if deliver {
                        delivered += 1;
                    }
                }
                BedPoll::Busy => break,
                BedPoll::Error => {
                    self.slots[slot] = None;
                }
            }
        }
        delivered
    }
}

/// Logical GPU resources bound by `cat_vs` and `cat_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CatResource {
    Core(ResourceId),
    /// Per-frame cat uniform block (`@group(0) @binding(18)`).
    Uniforms,
    /// Per-frame quad vertex buffer (`@group(0) @binding(19)`).
    Vertices,
    /// Picture or snow (`@group(1) @binding(0)`).
    Atlas,
    LinearSampler,
}

impl CatResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Uniforms => matches!(class, RegisterClass::Cbv),
            Self::Vertices | Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `cat_vs` / `cat_fs` to its resource.
pub const fn cat_resource(group: u32, binding: u32) -> Option<CatResource> {
    match (group, binding) {
        (0, 18) => Some(CatResource::Uniforms),
        (0, 19) => Some(CatResource::Vertices),
        (1, 0) => Some(CatResource::Atlas),
        (1, 1) => Some(CatResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(CatResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the cat and the ball in her paws.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub cat_vs: StageBindings<CatResource>,
    pub cat_fs: StageBindings<CatResource>,
    pub ball_vs: StageBindings<CatResource>,
    pub ball_fs: StageBindings<CatResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let resolve = |g, b, class| cat_resource(g, b).filter(|res| res.supports(class));
        let cat_vs = stage_bindings("cat_vs", Stage::Vertex, resolve)?;
        let cat_fs = stage_bindings("cat_fs", Stage::Fragment, resolve)?;
        let ball_vs = stage_bindings_with_base_instance(
            "ball_vs",
            Stage::Vertex,
            CatResource::Core(ResourceId::DrawBase),
            resolve,
        )?;
        let ball_fs = stage_bindings("cat_ball_fs", Stage::Fragment, resolve)?;
        Ok(Self {
            vs_srv_slots: cat_vs.srv_slots().max(ball_vs.srv_slots()),
            ps_srv_slots: cat_fs.srv_slots().max(ball_fs.srv_slots()),
            cat_vs,
            cat_fs,
            ball_vs,
            ball_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use std::ptr;

    use effects_render::COLS;
    use effects_render::cat::{BedFrame, Cat, model::Sitting};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_INDEX_BUFFER, D3D11_BOX, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
        D3D11_MAPPED_SUBRESOURCE, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
        ID3D11SamplerState, ID3D11ShaderResourceView,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16_UINT, DXGI_FORMAT_UNKNOWN};
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;

    use super::{
        BED_BUFFER_BYTES, BED_RING, BED_ROWS, BedPoll, BedRing, BindPlan, CatResource, DrawPlan,
        UNIFORM_BUFFER_BYTES, VERTEX_BUFFER_BYTES, assert_cat_layout, bed_copy_boxes,
        model::{Drawer, immutable},
        texture::Covers,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics,
        compile_graphics_with_base_instance, create_dynamic_cbuffer, create_dynamic_raw_srv_buffer,
        create_staging_buffer, upload_cbuffer, upload_dynamic_slice,
    };
    use crate::scene::plan::LazyPass;

    pub(crate) struct Pass {
        plan: BindPlan,
        pipeline: GraphicsPipeline,
        ball: GraphicsPipeline,
        uniforms: ID3D11Buffer,
        vertices: ID3D11Buffer,
        vertices_srv: ID3D11ShaderResourceView,
        quads: ID3D11Buffer,
        drawer: LazyPass<Box<Drawer>>,
        software: bool,
        sitting: Sitting,
        covers: Covers,
        bed_staging: [ID3D11Buffer; BED_RING],
        bed_ring: BedRing,
        bed_scratch: Box<[[u32; COLS]; BED_ROWS]>,
    }

    struct CatFrame<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
        atlas_srv: &'a ID3D11ShaderResourceView,
        next: usize,
    }

    impl BindResources<CatResource> for CatFrame<'_> {
        fn cbv(&self, resource: CatResource) -> Option<ID3D11Buffer> {
            match resource {
                CatResource::Core(core) => self.shared.core_cbv(core),
                CatResource::Uniforms => Some(self.pass.uniforms.clone()),
                CatResource::Vertices | CatResource::Atlas | CatResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: CatResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                CatResource::Core(core) => self.shared.core_srv(core, self.next),
                CatResource::Vertices => Some(self.pass.vertices_srv.clone()),
                CatResource::Atlas => Some(self.atlas_srv.clone()),
                CatResource::Uniforms | CatResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: CatResource) -> Option<ID3D11SamplerState> {
            match resource {
                CatResource::LinearSampler => Some(self.shared.linear_sampler()),
                CatResource::Core(_)
                | CatResource::Uniforms
                | CatResource::Vertices
                | CatResource::Atlas => None,
            }
        }
    }

    impl Pass {
        pub(crate) fn new(device: &ID3D11Device) -> Result<Self, String> {
            const { assert_cat_layout() };
            let plan = BindPlan::build()?;
            let pipeline = compile_graphics(device, "cat_vs", "cat_fs")?;
            let ball = compile_graphics_with_base_instance(device, "ball_vs", "cat_ball_fs")?;
            let uniforms = create_dynamic_cbuffer(device, UNIFORM_BUFFER_BYTES)?;
            let (vertices, vertices_srv) =
                create_dynamic_raw_srv_buffer(device, VERTEX_BUFFER_BYTES, "cat vertices")?;
            // SV_VertexID starts at zero for each non-indexed strip, even with a start offset.
            let ids: [u16; super::CAT_MAX_VERTICES] = std::array::from_fn(|i| i as u16);
            let software = crate::gpu::is_software(device);
            let quads = immutable(device, &ids, D3D11_BIND_INDEX_BUFFER)?;
            let bed_staging = [
                create_staging_buffer(device, BED_BUFFER_BYTES, "cat bed")?,
                create_staging_buffer(device, BED_BUFFER_BYTES, "cat bed")?,
                create_staging_buffer(device, BED_BUFFER_BYTES, "cat bed")?,
                create_staging_buffer(device, BED_BUFFER_BYTES, "cat bed")?,
            ];
            Ok(Self {
                plan,
                pipeline,
                ball,
                uniforms,
                vertices,
                vertices_srv,
                quads,
                drawer: LazyPass::Empty,
                software,
                sitting: Sitting::new(software),
                covers: Covers::default(),
                bed_staging,
                bed_ring: BedRing::new(),
                bed_scratch: Box::new([[0u32; COLS]; BED_ROWS]),
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (0, self.plan.vs_srv_slots, self.plan.ps_srv_slots)
        }

        #[cfg(test)]
        pub(crate) fn has_pending_bed(&self) -> bool {
            self.bed_ring.has_pending()
        }

        pub(crate) fn discard_pending_beds(&mut self) {
            self.bed_ring.discard_all();
        }

        pub(crate) fn clear_portrait(&mut self) {
            self.drawer = LazyPass::Empty;
            self.sitting.forget();
            self.covers = Covers::default();
        }

        pub(crate) fn prepare(&mut self, shared: &mut Shared, cat: &mut Cat, scale: f32) {
            if !self.drawer.is_ready() {
                let Some(mesh) = cat.drawing.mesh() else {
                    return;
                };
                if self
                    .drawer
                    .get_or_init("cat model", || {
                        Drawer::new(shared, mesh, self.software).map(Box::new)
                    })
                    .is_none()
                {
                    return;
                }
                cat.release_mesh();
            }
            let LazyPass::Ready(drawer) = &mut self.drawer else {
                return;
            };
            if let Some((density, posed)) = self.sitting.pose(cat, scale) {
                if let Err(error) = drawer.draw(shared, density, posed) {
                    eprintln!("platform-win: cat portrait: {error}");
                    self.sitting.refused();
                    return;
                }
                self.sitting.submitted();
            } else if self.covers.current().is_some() {
                return;
            }
            if let Some((index, cover)) = cat.drawing.preview_frame() {
                self.covers.select(shared, index, cover);
            }
        }

        pub(crate) fn draw(&self, shared: &Shared, next: usize, cat: &Cat, plan: DrawPlan) -> bool {
            if !self.sitting.ready() {
                return false;
            }
            let Some((picture, front)) = self.drawer.as_ref().and_then(|d| d.pictures()) else {
                return false;
            };
            let Some(snow) = self.covers.current() else {
                return false;
            };
            let drawing = &cat.drawing;
            if !upload_cbuffer(&shared.context, &self.uniforms, &drawing.uniforms(), "Cat") {
                return false;
            }
            if !upload_dynamic_slice(
                &shared.context,
                &self.vertices,
                &drawing.vertices()[..plan.vertex_count],
                "CatVertices",
            ) {
                return false;
            }
            let bindings = CatFrame {
                shared,
                pass: self,
                atlas_srv: &picture.view,
                next,
            };
            let quad = |atlas_srv, first| {
                shared.bind_graphics(
                    &self.pipeline,
                    &self.plan.cat_vs,
                    &self.plan.cat_fs,
                    &CatFrame {
                        atlas_srv,
                        ..bindings
                    },
                );
                unsafe { shared.context.DrawIndexed(4, first, 0) };
            };
            unsafe {
                shared
                    .context
                    .IASetIndexBuffer(&self.quads, DXGI_FORMAT_R16_UINT, 0)
            };
            quad(&picture.view, 0);
            quad(snow, 4);
            if let Some(ball) = plan.held_ball {
                shared.with_base_instance(ball as u32, || {
                    shared.draw_strips(
                        &self.ball,
                        &self.plan.ball_vs,
                        &self.plan.ball_fs,
                        &bindings,
                        4,
                        1,
                    );
                });
                if let Some(front) = front {
                    quad(&front.view, 8);
                }
            }
            unsafe {
                shared
                    .context
                    .IASetIndexBuffer(None::<&ID3D11Buffer>, DXGI_FORMAT_UNKNOWN, 0)
            };
            true
        }

        pub(crate) fn copy_bed(
            &mut self,
            context: &ID3D11DeviceContext,
            heights_relaxed: &ID3D11Buffer,
            frame: BedFrame,
        ) {
            let Some(slot) = self.bed_ring.acquire_copy_slot(frame) else {
                return;
            };
            let dst = &self.bed_staging[slot];
            for (left, right, dst_offset) in bed_copy_boxes(frame) {
                let src_box = D3D11_BOX {
                    left,
                    top: 0,
                    front: 0,
                    right,
                    bottom: 1,
                    back: 1,
                };
                // SAFETY: `heights_relaxed` holds `SLOTS` rows and `dst` holds `BED_ROWS` rows.
                unsafe {
                    context.CopySubresourceRegion(
                        dst,
                        0,
                        dst_offset,
                        0,
                        0,
                        heights_relaxed,
                        0,
                        Some(&src_box),
                    );
                }
            }
        }

        pub(crate) fn poll_bed(&mut self, context: &ID3D11DeviceContext, cat: &mut Cat) {
            let staging = &self.bed_staging;
            let scratch = &mut *self.bed_scratch;
            self.bed_ring.poll(|slot, frame, deliver| {
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                // SAFETY: `staging[slot]` is a `BED_BUFFER_BYTES` CPU-readable staging buffer.
                let res = unsafe {
                    context.Map(
                        &staging[slot],
                        0,
                        D3D11_MAP_READ,
                        D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                        Some(&mut mapped),
                    )
                };
                match res {
                    Ok(()) => {
                        if deliver && !mapped.pData.is_null() {
                            // SAFETY: Mapped staging buffer and `scratch` are both
                            // `BED_BUFFER_BYTES` bytes wide.
                            unsafe {
                                ptr::copy_nonoverlapping(
                                    mapped.pData.cast::<u8>(),
                                    scratch.as_mut_ptr().cast::<u8>(),
                                    BED_BUFFER_BYTES,
                                );
                                context.Unmap(&staging[slot], 0);
                            }
                            cat.set_bed(scratch, frame);
                        } else {
                            unsafe { context.Unmap(&staging[slot], 0) };
                            if deliver {
                                eprintln!("platform-win: cat bed staging map returned null");
                                return BedPoll::Error;
                            }
                        }
                        BedPoll::Ready
                    }
                    Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => BedPoll::Busy,
                    Err(err) => {
                        eprintln!("platform-win: cat bed staging map failed: {err}");
                        BedPoll::Error
                    }
                }
            });
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use std::time::Duration;

        use effects_core::cat::{CatTiming, IdleSample, State};
        use effects_core::objects::Desk;
        use effects_core::plow::Plow;
        use effects_core::visit::Visit;
        use effects_core::{CatCoat, DENSITIES, ObjectLayer};
        use effects_render::Snow;
        use effects_render::cat::model::{Pen, Posed};
        use effects_render::cat::{Cat, Play, testing};

        use super::{Drawer, Shared};
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_seed_pile_buffer, create_warp_device, readback_bgra,
        };
        use crate::scene::{PileCopy, Scene};

        const WIDTH: u32 = 192;
        const HEIGHT: u32 = 144;
        const IDLE: Option<IdleSample> = Some(IdleSample {
            idle_ms: 30_000,
            stale: false,
        });

        #[test]
        fn she_looks_the_same_on_every_system() {
            testing::require_cat_frames!();
            let (device, context, _debug) = create_warp_device();
            let mut scene = Scene::new(&device, &context).unwrap();
            let shared = scene.cat_studio();
            for (system, software) in [("windows", false), ("windows-software", true)] {
                look_alike(system, shared, software);
            }
        }

        fn look_alike(system: &str, shared: &mut Shared, software: bool) {
            let mut posed = Posed::new(software);
            let mut unused = Pen::ALL.to_vec();
            let mut studio: Option<(CatCoat, effects_render::cat::FrameSet, Drawer)> = None;
            for likeness in testing::likenesses() {
                let coat = likeness.coat;
                if studio.as_ref().is_some_and(|s| s.0 != coat) {
                    studio = None;
                }
                let (_, frames, drawer) = studio.get_or_insert_with(|| {
                    let frames = testing::load_coat(coat);
                    let drawer = Drawer::new(shared, frames.mesh().unwrap(), software).unwrap();
                    (coat, frames, drawer)
                });
                frames.still(likeness.pose, likeness.density, &mut posed);
                drawer.draw(shared, likeness.density, &posed).unwrap();
                let (picture, front) = drawer.pictures().unwrap();
                let shown = if likeness.before_ball {
                    front.unwrap()
                } else {
                    picture
                };
                let (bytes, size) = shown.read(shared);
                likeness.check(system, &bytes, size, true, software);
                for (pen, _) in posed.strokes(likeness.before_ball) {
                    unused.retain(|&p| p != pen);
                }
            }
            assert_eq!(unused, [Pen::Shade]);
        }

        #[test]
        fn warp_only_redraws_a_still_pose_when_its_density_changes() {
            use effects_render::cat::model::pixels;
            let (device, context, _debug) = create_warp_device();
            let mut scene = Scene::new(&device, &context).unwrap();
            let shared = scene.cat_studio();
            let mut pass = super::Pass::new(&device).unwrap();
            let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
            let mut desk = Desk::new(576., 324., &[]);
            desk.set_cozy_box(true);
            let mut cat = Cat::new(17, &snow, CatTiming::desktop());
            cat.set_frames(Some(testing::fixture_frames()));
            for size in [0.8, 2.] {
                cat.set_size(size);
                snow.step_objects_with_cat(
                    &mut desk,
                    ObjectLayer::Moving,
                    &[],
                    0.,
                    Some(0),
                    Some(Play {
                        cat: &mut cat,
                        idle: IDLE,
                        visit: &Visit::default(),
                        plow: &Plow::default(),
                    }),
                );
                assert_eq!(cat.place().size, size);
                assert_eq!(desk.cat_size(), size);
                assert_eq!(snow.params().cat_size, size as f32);
                for scale in [1., 1.25, 1.5, 2.] {
                    pass.prepare(shared, &mut cat, scale);
                    let picture = pass.drawer.as_ref().unwrap().pictures().unwrap().0;
                    let (bytes, dimensions) = picture.read(shared);
                    assert_eq!(
                        dimensions,
                        pixels(2. * scale * size as f32).map(|n| n as usize)
                    );
                    assert_eq!(&bytes[..4], &[0; 4]);
                    // A redundant draw would erase the mark, even if it produced identical pixels.
                    picture.mark(shared);
                    pass.prepare(shared, &mut cat, scale);
                    let picture = pass.drawer.as_ref().unwrap().pictures().unwrap().0;
                    assert_eq!(&picture.read(shared).0[..4], &[255; 4]);
                }
            }
        }

        #[test]
        fn warp_replacing_the_device_keeps_her_coat_pose_and_place() {
            use crate::scene::cat::KeptResident;
            testing::require_cat_frames!();
            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.);
            snow.set_power_scale(0.);
            let params = *snow.step(&[], &[]);
            let coat = CatCoat::Black;
            let new = || Cat::sized(17, &snow, CatTiming::desktop(), 1.25);
            let load = |scene: &mut Scene| {
                for _ in 0..1000 {
                    assert!(scene.load_cat(coat, new));
                    if scene.cat.as_ref().unwrap().cat.drawing.mesh().is_some() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                panic!("the coat was never installed");
            };
            let step = |cat: &mut Cat| {
                cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
            };
            let (device, context, _debug) = create_warp_device();
            let mut first = Scene::new(&device, &context).unwrap();
            load(&mut first);
            let mut control = new();
            control.set_frames(Some(testing::load_coat(coat)));
            for _ in 0..24 {
                step(&mut first.cat.as_mut().unwrap().cat);
                step(&mut control);
            }
            let (_, rtv, _) = create_offscreen_target(&device, WIDTH, HEIGHT);
            assert!(first.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let resident = first.cat.take().unwrap();
            assert!(resident.cat.drawing.mesh().is_none());
            let width = f64::from(WIDTH);
            let mut kept = Some(KeptResident {
                key: "screen".into(),
                width,
                resident,
            });
            drop(first);

            let (device, context, _debug) = create_warp_device();
            let mut restored = Scene::new(&device, &context).unwrap();
            restored.cat = KeptResident::take_for(&mut kept, "screen", width);
            load(&mut restored);
            step(&mut control);
            let resident = restored.cat.as_mut().unwrap();
            step(&mut resident.cat);
            assert_eq!(resident.coat, coat);
            assert_eq!(resident.cat.size(), 1.25);
            assert_eq!(resident.cat.state(), control.state());
            assert_eq!(resident.cat.drawing.uniforms(), control.drawing.uniforms());
            let pose = |cat: &Cat| cat.drawing.preview_frame().unwrap().0;
            assert_eq!(pose(&resident.cat), pose(&control));

            let mut uninterrupted = Scene::new(&device, &context).unwrap();
            uninterrupted.update_cat(coat, || control, |_| {});
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let render = |scene: &mut Scene| {
                assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize)
            };
            let picture = render(&mut restored);
            assert!(picture.iter().any(|&c| c > 0));
            assert!(picture == render(&mut uninterrupted));
        }

        #[test]
        fn warp_real_coats_and_snow_mask_are_drawn_in_order() {
            use effects_core::cat::{Frame, Stage};
            testing::require_cat_frames!();
            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).unwrap();
            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.);
            snow.set_power_scale(0.);
            let params = *snow.step(&[], &[]);
            let render = |scene: &mut Scene| {
                assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
                let pixels =
                    readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
                let (edges, over) = effects_render::premultiplied_check(&pixels);
                assert!(edges > 0 && over == 0);
                pixels
            };
            let mut previous = None;
            for coat in [
                CatCoat::Ginger,
                CatCoat::Black,
                CatCoat::Grey,
                CatCoat::White,
            ] {
                let frames = testing::load_coat(coat);
                scene.update_cat(
                    coat,
                    || Cat::new(17, &snow, CatTiming::default()),
                    |cat| {
                        cat.set_frames(Some(frames));
                        cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
                    },
                );
                let pixels = render(&mut scene);
                if let Some(before) = previous {
                    assert!(pixels != before, "stale picture from the previous coat");
                } else {
                    let warmth: i32 = pixels
                        .chunks_exact(4)
                        .map(|p| i32::from(p[2]) - i32::from(p[0]))
                        .sum();
                    assert!(warmth > 0, "ginger BGRA channels are reversed");
                }
                scene.with_cat(|resident| {
                    let cat = resident.unwrap();
                    let frame = Frame {
                        events: &[],
                        stage: Stage::ClearSnow,
                        local_ms: 0.,
                        ..cat.step(&snow, IDLE, &Visit::default(), &Plow::default())
                    };
                    cat.drawing.update(&frame, HEIGHT as f32);
                });
                let snowy = render(&mut scene);
                assert!(snowy != pixels, "snow mask missing");
                assert!(render(&mut scene) == snowy);
                previous = Some(pixels);
            }
        }

        #[test]
        fn warp_cat_renders_premultiplied_coats_stays_lazy_and_reads_back_snow_bed() {
            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            snow.set_power_scale(0.0);
            let params = *snow.step(&[], &[]);
            let visit = Visit::default();
            let plow = Plow::default();

            let Some(frames) = super::super::ginger() else {
                return;
            };
            // Absent cat and unstepped cat (zero vertices) submit no GPU work and stay lazy.
            assert!(!scene.has_cat());
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_cat_gpu());

            scene.update_cat(
                CatCoat::Ginger,
                || Cat::new(17, &snow, CatTiming::default()),
                |_| {},
            );
            assert!(scene.has_cat());
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_cat_gpu());
            let blank = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(blank.iter().all(|&b| b == 0));

            scene.update_cat(
                CatCoat::Ginger,
                || unreachable!(),
                |cat| {
                    cat.set_frames(Some(frames));
                    let frame = cat.step(&snow, IDLE, &visit, &plow);
                    assert_eq!(frame.state, State::Sit);
                },
            );
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(scene.has_cat_gpu());
            let ginger =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(ginger, blank, "cat pass did not change the image");
            let (translucent, over) = effects_render::premultiplied_check(&ginger);
            assert!(translucent > 100, "expected antialiased cat edges");
            assert_eq!(over, 0, "found {over} non-premultiplied cat pixels");

            scene.remove_cat();
            assert!(!scene.has_cat());
            assert!(scene.cat_place().is_none());
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let cleared =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(cleared, blank);

            // Re-adding the cat stays lazy until rendered, triggers non-blocking snow-bed readback,
            // and hit targets against the seeded 12 pt bed.
            scene.update_cat(
                CatCoat::Ginger,
                || Cat::new(17, &snow, CatTiming::default()),
                |cat| {
                    cat.set_frames(super::super::ginger());
                    cat.step(&snow, IDLE, &visit, &plow);
                },
            );
            let mut desk = Desk::new(f64::from(WIDTH), f64::from(HEIGHT), &[]);
            let space = scene.cat_place().expect("the cat's place").space;
            snow.set_pointer(0.1, [space.x + space.width * 0.5, space.y + 30.0]);
            let scooped = scene.try_scooped();
            scene.with_cat(|resident| {
                let cat = resident.expect("resident cat");
                snow.step_objects_with_cat(
                    &mut desk,
                    ObjectLayer::Behind,
                    &[],
                    0.1,
                    scooped,
                    Some(Play {
                        cat,
                        idle: IDLE,
                        visit: &visit,
                        plow: &plow,
                    }),
                );
            });
            let snowy_params = *snow.step(&[], &[]);
            scene.sync_cat_window(&snow);
            let seed_buf = create_seed_pile_buffer(&device, 12 * 256);
            let seed_copy = [PileCopy {
                source: &seed_buf,
                src_slot: 0,
                dst_slot: 0,
            }];
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &snowy_params, &seed_copy));
            assert!(scene.copying_cat_bed());
            let snowy = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&snowy).1, 0);
            unsafe { context.Flush() };

            for _ in 0..500 {
                scene.with_cat(|_| {});
                if !scene.copying_cat_bed() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                !scene.copying_cat_bed(),
                "WARP cat bed readback did not complete"
            );
            assert!(scene.cat_hit_target(&snow, &[], &visit, &plow).is_some());
        }
    }
}

#[cfg(windows)]
pub(super) use sys::Pass;

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use effects_core::cat::{CatTiming, IdleSample, State};
    use effects_core::{DENSITIES, Rect};
    use effects_render::DOCK;

    use super::*;
    use crate::scene::plan::{SlotBinding, raw_buffer_elements};
    use crate::shaders;

    const IDLE: Option<IdleSample> = Some(IdleSample {
        idle_ms: 30_000,
        stale: false,
    });

    fn base_snow(dock: Option<Rect>) -> Snow {
        let mut snow = Snow::new(256.0, 144.0, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        snow.set_dock(dock);
        let _ = snow.step(&[], &[]);
        snow
    }

    #[test]
    fn cargo_runs_find_source_captures_and_packaged_captures_win() {
        for dir in [
            "repo/target/debug",
            "repo/target/x86_64-pc-windows-msvc/release",
        ] {
            let dir = Path::new(dir);
            assert_eq!(
                capture_dir(dir, |_| false),
                Path::new("repo/assets/art/cat-3d")
            );
            assert_eq!(capture_dir(dir, |_| true), dir.join("Cat3D"));
        }
        assert_eq!(
            capture_dir(Path::new("app"), |_| false),
            Path::new("app/Cat3D")
        );
    }

    #[test]
    fn cat_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_cat_layout();

        // Vertex must match `cat_vertices.Load*(v*24+...)` in `cat_vs.hlsl`.
        assert_eq!(VERTEX_BYTES, 24);
        assert_eq!(offset_of!(Vertex, world), 0);
        assert_eq!(offset_of!(Vertex, atlas), 8);
        assert_eq!(offset_of!(Vertex, opacity), 16);
        assert_eq!(offset_of!(Vertex, feather), 20);
        assert_eq!(
            raw_buffer_elements(VERTEX_BUFFER_BYTES),
            (CAT_MAX_VERTICES * 6) as u32
        );
        assert_eq!(BED_ROW_BYTES, 4096);
        assert_eq!(BED_BUFFER_BYTES, 8192);
        assert_eq!(
            bed_copy_boxes((&base_snow(None)).into()),
            [
                (0, 4096, 0),
                ((DOCK * 4096) as u32, ((DOCK + 1) * 4096) as u32, 4096),
            ]
        );

        // Verify `Uniforms` (64 bytes = 4 x float4 HLSL cbuffer registers) lane-by-lane.
        assert_eq!(size_of::<Uniforms>(), 64);
        assert_eq!(align_of::<Uniforms>(), 4);
        assert_eq!(offset_of!(Uniforms, anchor), 0);

        let default_u = Uniforms::default();
        // SAFETY: `Uniforms` is `#[repr(C)]` of 16 contiguous 32-bit float/uint fields (64 bytes).
        let def_f32: [f32; 16] = unsafe { std::mem::transmute(default_u) };
        let def_u32: [u32; 16] = def_f32.map(f32::to_bits);
        assert_eq!(&def_f32[0..2], &[0.0, 0.0]); // anchor @ 0..8 (reg 0)
        assert_eq!(def_u32[2], 0); // slot @ 8..12 (reg 0)
        assert_eq!(def_u32[3], 0); // from_slot @ 12..16 (reg 0)
        assert_eq!(def_f32[4], 1.0); // land_t @ 16..20 (reg 1)
        assert_eq!(&def_f32[5..8], &[0.0, 0.0, 0.0]); // from_dock_{x0,width}, dusting @ 20..32 (reg 1)
        assert_eq!(&def_f32[8..12], &[0.0; 4]); // paws @ 32..48 (reg 2)
        assert_eq!(&def_f32[12..16], &[0.0; 4]); // weights @ 48..64 (reg 3)

        if let Some(frames) = ginger() {
            let snow = base_snow(Some(Rect::new(32.0, 96.0, 192.0, 48.0)));
            let mut cat = Cat::new(17, &snow, CatTiming::desktop());
            cat.set_frames(Some(frames));
            cat.step(&snow, IDLE, &Visit::default(), &Plow::default());
            let posed: [f32; 16] = unsafe { std::mem::transmute(cat.drawing.uniforms()) };
            assert_eq!(&posed[..2], &cat.drawing.uniforms().anchor);
            assert_eq!(posed[2].to_bits(), DOCK as u32);
            assert_eq!(posed[3].to_bits(), DOCK as u32);
            assert_eq!(posed[4], 1.);
            assert!((posed[12..].iter().sum::<f32>() - 1.).abs() < 1e-4);
        }

        // Verify Naga's translated SM 5.0 HLSL matches our register and byte-stride expectations.
        let vs = shaders::entry_point("cat_vs").expect("cat_vs");
        assert!(
            vs.source
                .contains("ByteAddressBuffer heights_ro : register(t0);")
        );
        assert!(
            vs.source
                .contains("cbuffer cat : register(b1) { Cat cat; }")
        );
        assert!(
            vs.source
                .contains("ByteAddressBuffer cat_vertices : register(t1);")
        );
        for load in [
            "cat_vertices.Load2(v*24+0)",
            "cat_vertices.Load2(v*24+8)",
            "cat_vertices.Load(v*24+16)",
            "cat_vertices.Load(v*24+20)",
        ] {
            assert!(
                vs.source.contains(load),
                "missing vertex pull `{load}` in cat_vs HLSL"
            );
        }

        let fs = shaders::entry_point("cat_fs").expect("cat_fs");
        assert!(
            fs.source
                .contains("Texture2D<float4> tree_atlas : register(t2);")
        );
        assert!(
            fs.source
                .contains("SamplerState tree_linear : register(s0);")
        );
        assert!(
            fs.source
                .contains("tree_atlas.SampleLevel(tree_linear, uv, 0.0)")
        );
        assert!(fs.source.contains("in_.opacity <= 0.0"));
    }

    #[test]
    fn cat_visibility_skip_conditions_and_draw_plan_match_metal() {
        assert!(plan_draw(0, None).is_none());
        assert!(plan_draw(CAT_MAX_VERTICES + 1, None).is_none());
        assert!(plan_draw(8, Some((2, 12))).is_none());
        let full = plan_draw(12, Some((2, 12))).unwrap();
        assert_eq!(full.vertex_count, CAT_MAX_VERTICES);
        assert_eq!(full.held_ball, Some(2));
        for bad in [(BALLS, 12), (1, 19)] {
            let plan = plan_draw(12, Some(bad)).unwrap();
            assert_eq!(plan.held_ball, None);
            assert_eq!(plan.vertex_count, 8);
        }

        // Real Resident lifecycle: unstepped cat is skipped; stepped cat produces valid mesh;
        // pointer-near guard gates hit_target.
        let mut snow = base_snow(None);
        let visit = Visit::default();
        let plow = Plow::default();
        let mut resident =
            Resident::new(CatCoat::Ginger, Cat::new(17, &snow, CatTiming::default()));
        assert!(resident.cat.visible().is_none());
        assert!(
            resident
                .hit_target(&snow, &[], &visit, &plow, None)
                .is_none()
        );

        resident.cat.step(&snow, IDLE, &visit, &plow);
        assert!(resident.cat.visible().is_none());
        let Some(frames) = ginger() else {
            return;
        };
        resident.cat.set_frames(Some(frames));
        let frame = resident.cat.step(&snow, IDLE, &visit, &plow);
        assert_eq!(frame.state, State::Sit);
        let drawing = resident.cat.visible().expect("visible sitting cat");
        let drawn = plan_drawing(drawing).expect("valid sitting draw plan");
        assert_eq!(drawn.vertex_count, 8);
        assert_eq!(drawn.held_ball, None);
        assert_eq!(drawing.vertices().len(), drawn.vertex_count);

        // Pointer absent -> hit_target returns None; pointer near cat -> returns Some.
        assert!(
            resident
                .hit_target(&snow, &[], &visit, &plow, None)
                .is_none()
        );
        let space = resident.place().space;
        snow.set_pointer(0.1, [space.x + space.width * 0.5, space.y + 30.0]);
        assert!(
            resident
                .hit_target(&snow, &[], &visit, &plow, None)
                .is_some()
        );
    }

    #[test]
    fn cat_bed_ring_handles_in_flight_polls_discard_saturation_and_errors() {
        let snow = base_snow(None);
        let frame = BedFrame::from(&snow);
        let mut ring = BedRing::new();
        assert!(!ring.has_pending());
        assert_eq!(ring.in_flight(), 0);
        assert_eq!(ring.poll(|_, _, _| unreachable!()), 0);

        // Fill every ring slot; further acquires skip without stalling.
        let mut acquired = Vec::new();
        for _ in 0..BED_RING {
            acquired.push(ring.acquire_copy_slot(frame).expect("free bed slot"));
        }
        assert_eq!(acquired, vec![0, 1, 2, 3]);
        assert!(ring.has_pending());
        assert_eq!(ring.in_flight(), BED_RING);
        assert_eq!(ring.acquire_copy_slot(frame), None);

        // Oldest slot busy stops polling immediately.
        let mut visited = Vec::new();
        assert_eq!(
            ring.poll(|slot, _, deliver| {
                visited.push((slot, deliver));
                BedPoll::Busy
            }),
            0
        );
        assert_eq!(visited, vec![(0, true)]);
        assert_eq!(ring.in_flight(), BED_RING);

        // Slot 0 ready, slot 1 errored, slot 2 ready, slot 3 still busy.
        visited.clear();
        let delivered = ring.poll(|slot, _, deliver| {
            visited.push((slot, deliver));
            match slot {
                0 | 2 => BedPoll::Ready,
                1 => BedPoll::Error,
                3 => BedPoll::Busy,
                _ => unreachable!(),
            }
        });
        assert_eq!(delivered, 2);
        assert_eq!(visited, vec![(0, true), (1, true), (2, true), (3, true)]);
        assert_eq!(ring.in_flight(), 1);
        assert!(ring.has_pending());

        // Reusing slot 0 gets a newer sequence number than slot 3.
        assert_eq!(ring.acquire_copy_slot(frame), Some(0));
        assert_eq!(ring.in_flight(), 2);

        // Discarding (e.g. on `remove_cat`) hides pending state and drops completed rows without
        // delivering them, while keeping slots reserved until GPU completion.
        ring.discard_all();
        assert!(!ring.has_pending());
        assert_eq!(ring.in_flight(), 2);

        visited.clear();
        let delivered_after_discard = ring.poll(|slot, _, deliver| {
            visited.push((slot, deliver));
            BedPoll::Ready
        });
        assert_eq!(delivered_after_discard, 0);
        assert_eq!(visited, vec![(3, false), (0, false)]);
        assert_eq!(ring.in_flight(), 0);
        assert!(!ring.has_pending());
    }

    #[test]
    fn cat_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("cat bind plan");
        for (name, stage) in [
            ("cat_vs", &plan.cat_vs),
            ("cat_fs", &plan.cat_fs),
            ("ball_vs", &plan.ball_vs),
            ("cat_ball_fs", &plan.ball_fs),
        ] {
            let entry = shaders::entry_point(name).expect(name);
            let planned =
                stage.cbvs.len() + stage.srvs.len() + stage.uavs.len() + stage.samplers.len();
            // `ball_vs` also gets its base instance in an injected buffer.
            let extra = usize::from(name == "ball_vs");
            assert_eq!(
                planned,
                entry.bindings.len() + extra,
                "binding count for {name}"
            );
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

        // `cat_vs` reads both `heights_ro` (t0) and `cat_vertices` (t1) as VS SRVs.
        assert_eq!(plan.vs_srv_slots, 2);
        assert_eq!(plan.ps_srv_slots, 3);
        assert_eq!(plan.cat_vs.cbvs.len(), 2);
        assert_eq!(plan.cat_vs.cbvs[0].register, 0);
        assert_eq!(
            plan.cat_vs.cbvs[0].resource,
            CatResource::Core(ResourceId::Params)
        );
        assert_eq!(plan.cat_vs.cbvs[1].register, 1);
        assert_eq!(plan.cat_vs.cbvs[1].resource, CatResource::Uniforms);
        assert_eq!(plan.cat_vs.srvs.len(), 2);
        assert_eq!(plan.cat_vs.srvs[0].register, 0);
        assert_eq!(
            plan.cat_vs.srvs[0].resource,
            CatResource::Core(ResourceId::HeightsRelaxed)
        );
        assert_eq!(plan.cat_vs.srvs[1].register, 1);
        assert_eq!(plan.cat_vs.srvs[1].resource, CatResource::Vertices);

        // The snow in front of her: its height and tracks. Her vertices already chose the piles.
        let resources = |stage: &StageBindings<CatResource>| {
            let of = |list: &[SlotBinding<CatResource>]| -> Vec<_> {
                list.iter().map(|b| b.resource).collect()
            };
            (of(&stage.cbvs), of(&stage.srvs))
        };
        let core = CatResource::Core;
        let snow = [core(ResourceId::HeightsRelaxed), core(ResourceId::Tracks)];
        let constants = vec![core(ResourceId::Params), CatResource::Uniforms];
        assert_eq!(
            resources(&plan.cat_fs),
            (
                constants.clone(),
                [&snow[..], &[CatResource::Atlas]].concat()
            )
        );
        assert_eq!(resources(&plan.ball_fs), (constants, snow.to_vec()));
        assert_eq!(plan.cat_fs.samplers.len(), 1);
        assert_eq!(plan.cat_fs.samplers[0].resource, CatResource::LinearSampler);

        assert_eq!(
            cat_resource(0, 0),
            Some(CatResource::Core(ResourceId::Params))
        );
        assert_eq!(
            cat_resource(0, 5),
            Some(CatResource::Core(ResourceId::HeightsRelaxed))
        );
        assert_eq!(cat_resource(0, 18), Some(CatResource::Uniforms));
        assert_eq!(cat_resource(0, 19), Some(CatResource::Vertices));
        assert_eq!(cat_resource(1, 0), Some(CatResource::Atlas));
        assert_eq!(cat_resource(1, 1), Some(CatResource::LinearSampler));
        assert_eq!(cat_resource(0, 99), None);

        assert!(CatResource::Uniforms.supports(RegisterClass::Cbv));
        assert!(!CatResource::Uniforms.supports(RegisterClass::Srv));
        assert!(CatResource::Vertices.supports(RegisterClass::Srv));
        assert!(!CatResource::Vertices.supports(RegisterClass::Uav));
        assert!(CatResource::Atlas.supports(RegisterClass::Srv));
        assert!(!CatResource::Atlas.supports(RegisterClass::Cbv));
        assert!(CatResource::LinearSampler.supports(RegisterClass::Sampler));
        assert!(!CatResource::LinearSampler.supports(RegisterClass::Srv));
    }
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use crate::scene::cat::plan_drawing;
    use effects_core::{
        DENSITIES, ObjectLayer,
        cat::{CatTiming, State},
        objects::Desk,
        plow::Plow,
        visit::Visit,
    };
    use effects_render::cat::{FrameSet, testing};
    use effects_render::{Snow, cat::Play};

    #[test]
    fn real_coats_have_distinct_pigments_and_support_the_same_draw_plan() {
        testing::require_cat_frames!();
        let snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
        let mut cat = Cat::new(17, &snow, CatTiming::desktop());
        let mut pigments = Vec::new();
        assert_eq!(FrameSet::SIZE, [224, 144]);
        for coat in [
            CatCoat::Ginger,
            CatCoat::Grey,
            CatCoat::Black,
            CatCoat::White,
        ] {
            cat.set_frames(Some(testing::load_coat(coat)));
            cat.step(&snow, None, &Visit::default(), &Plow::default());
            let drawing = cat.visible().unwrap();
            let sheet = &drawing.mesh().unwrap().sheet.levels[0];
            assert!(!pigments.contains(sheet));
            pigments.push(sheet.clone());
            let (_, mask) = drawing.preview_frame().unwrap();
            assert_eq!(mask.len(), 224 * 144 * 4);
            assert!(mask.chunks_exact(4).any(|p| p[3] > 0));
            assert!(drawing.vertices()[4..8].iter().all(|v| v.feather == 1.));
            let plan = plan_drawing(drawing).unwrap();
            assert_eq!((plan.vertex_count, plan.held_ball), (8, None));
        }
        cat.set_frames(None);
        assert!(cat.visible().is_none());
    }

    #[test]
    fn real_catch_uses_desktop_timing_and_sandwiches_one_ball_between_the_quads() {
        let Some(frames) = ginger() else { return };
        let mut snow = Snow::new(576., 324., DENSITIES[0].1, 30.);
        let timing = CatTiming {
            pounce_percent: 100,
            ..CatTiming::default()
        };
        let mut cat = Cat::new(17, &snow, timing);
        cat.set_frames(Some(frames));
        let mut desk = Desk::new(576., 324., &[]);
        let mut held = 0;
        let mut posed = effects_render::cat::model::Posed::default();
        for tick in 0..360 {
            if tick == 1 {
                let x = f64::from(cat.drawing.uniforms().anchor[0]) + 66.;
                desk.add(x);
                assert!(desk.grab([x, 316.], 0.));
                desk.drag([x + 10.5, 308.1], 0.1);
                desk.drag([x, 306.], 0.17);
                desk.release(0.17);
            }
            snow.step_objects_with_cat(
                &mut desk,
                ObjectLayer::Moving,
                &[],
                f64::from(tick) / 30.,
                Some(0),
                Some(Play {
                    cat: &mut cat,
                    idle: None,
                    visit: &Visit::default(),
                    plow: &Plow::default(),
                }),
            );
            let drawing = cat.visible().unwrap();
            let plan = plan_drawing(drawing).unwrap();
            assert_eq!(plan.held_ball, desk.grasp_index());
            if plan.held_ball.is_some() {
                held += 1;
                assert_eq!(cat.state(), State::Hug);
                assert_eq!(drawing.preview_frame().unwrap().1.len(), 224 * 144 * 4);
                assert_eq!(plan.vertex_count, 12);
                drawing.pose(2., &mut posed).unwrap();
                assert!(posed.view(true).is_some());
                assert_eq!(snow.params().ball_count, 1);
                assert_eq!(snow.params().held_balls, 0);
                cat.set_size(1.5);
                assert_eq!((cat.size(), desk.cat_size()), (1., 1.));
            } else if held > 0 {
                assert_eq!(plan.vertex_count, 8);
                if cat.size() == 1.5 {
                    break;
                }
            }
        }
        assert_eq!((cat.size(), desk.cat_size()), (1.5, 1.5));
        let release_ms = CatTiming::desktop()
            .clip(State::Hug)
            .markers
            .last()
            .unwrap()
            .0[0];
        assert!(
            (held as f64 * 1000. / 30. - release_ms as f64).abs() < 34.,
            "held for {held} ticks"
        );
    }
}
