//! Direct3D 11 core snow scene implementation.

use std::ffi::{CString, c_void};
use std::ptr;

use effects_core::objects::Unseen;
use effects_render::character::{Joints, Layer};
use effects_render::flake_atlas::{COUNT as FLAKE_SLICES, SIDE as FLAKE_SIDE};
use effects_render::{Params, SLOTS, atlas, ball_runs};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
    D3D11_SRV_DIMENSION_BUFFEREX, D3D11_SRV_DIMENSION_TEXTURE2D,
    D3D11_SRV_DIMENSION_TEXTURE2DARRAY, ID3DBlob, ID3DInclude,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_BLEND, D3D11_BLEND_BLEND_FACTOR,
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX,
    D3D11_BUFFER_DESC, D3D11_BUFFER_UAV, D3D11_BUFFER_UAV_FLAG_RAW, D3D11_BUFFEREX_SRV,
    D3D11_BUFFEREX_SRV_FLAG_RAW, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS,
    D3D11_COMPARISON_NEVER, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE,
    D3D11_DEFAULT_STENCIL_READ_MASK, D3D11_DEFAULT_STENCIL_WRITE_MASK, D3D11_DEPTH_STENCIL_DESC,
    D3D11_DEPTH_STENCILOP_DESC, D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_FLOAT32_MAX, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS,
    D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_SAMPLER_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_STENCIL_OP_KEEP, D3D11_SUBRESOURCE_DATA,
    D3D11_TEX2D_ARRAY_SRV, D3D11_TEX2D_SRV, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC,
    D3D11_UAV_DIMENSION_BUFFER, D3D11_UNORDERED_ACCESS_VIEW_DESC,
    D3D11_UNORDERED_ACCESS_VIEW_DESC_0, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC,
    D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer,
    ID3D11ClassLinkage, ID3D11ComputeShader, ID3D11DepthStencilState, ID3D11DepthStencilView,
    ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11UnorderedAccessView, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R16_UINT,
    DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_WAS_STILL_DRAWING;
use windows::core::PCSTR;

use super::plan::{
    CoreBindPlan, DRAW_BASE_BYTES, DrawBase, HEIGHT_BUFFER_BYTES, LazyPass, MAX_CBV_SLOTS,
    MAX_SAMPLER_SLOTS, MAX_SRV_SLOTS, MAX_UAV_SLOTS, PARAMS_BUFFER_BYTES, PARTICLE_BUFFER_BYTES,
    PEAK_BUFFER_BYTES, PEAK_RING, PeakPoll, PeakRing, PollRead, ResourceId, SCOOP_RING,
    SCOOPED_BUFFER_BYTES, ScoopRing, StageBindings, TRACK_BUFFER_BYTES, active_particles,
    assert_params_layout, bgra_atlas_bytes, bgra_row_pitch, dispatch_groups, init_threads,
    inject_base_instance_hlsl, max_mip_levels, mip_levels, peak_copy_range, pile_copy_range,
    raw_buffer_elements, relax_threads, subresource_index,
};
use super::{
    FLAKE_ATLAS_DEFLATE, aurora, cat, granular, plow, shatter, snowman, star_path, timer, tree,
    visitor,
};
use crate::shaders::{self, Stage};

/// An incoming pile slot copied from another monitor's height buffer before simulation.
#[derive(Clone, Copy)]
pub struct PileCopy<'a> {
    pub source: &'a ID3D11Buffer,
    pub src_slot: usize,
    pub dst_slot: usize,
}

impl PileCopy<'_> {
    /// Packs `(buffer, src_slot, dst_slot)` tuples returned by `effects_render::piles::Ledger`
    /// onto the stack without heap allocation and passes the slice to `f`.
    pub fn with_ledger<R>(
        raw: &[(ID3D11Buffer, usize, usize)],
        f: impl FnOnce(&[PileCopy<'_>]) -> R,
    ) -> R {
        let Some((first, _, _)) = raw.first() else {
            return f(&[]);
        };
        let mut copies = [PileCopy {
            source: first,
            src_slot: 0,
            dst_slot: 0,
        }; SLOTS];
        if raw.len() > copies.len() {
            eprintln!(
                "platform-win: clamping {} incoming pile copies to {SLOTS}",
                raw.len()
            );
        }
        let count = raw.len().min(copies.len());
        for (dst, (source, src_slot, dst_slot)) in copies[..count].iter_mut().zip(raw) {
            *dst = PileCopy {
                source,
                src_slot: *src_slot,
                dst_slot: *dst_slot,
            };
        }
        f(&copies[..count])
    }
}

pub(super) struct GraphicsPipeline {
    pub(super) vs: ID3D11VertexShader,
    pub(super) ps: ID3D11PixelShader,
}

pub(super) struct RawBuffer {
    pub(super) buffer: ID3D11Buffer,
    pub(super) uav: ID3D11UnorderedAccessView,
    pub(super) srv: Option<ID3D11ShaderResourceView>,
}

/// Resolves a pass's logical resource IDs to live D3D11 views for table-driven binding.
pub(super) trait BindResources<R: Copy> {
    fn cbv(&self, _resource: R) -> Option<ID3D11Buffer> {
        None
    }
    fn srv(&self, _resource: R) -> Option<ID3D11ShaderResourceView> {
        None
    }
    fn uav(&self, _resource: R) -> Option<ID3D11UnorderedAccessView> {
        None
    }
    fn sampler(&self, _resource: R) -> Option<ID3D11SamplerState> {
        None
    }
}

/// Core D3D11 device, context, pipeline states and simulation buffers shared across passes.
pub(super) struct Shared {
    pub(super) device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
    blend: ID3D11BlendState,
    factor_blend: ID3D11BlendState,
    rasterizer: ID3D11RasterizerState,
    depth_stencil: ID3D11DepthStencilState,
    params: ID3D11Buffer,
    draw_base: ID3D11Buffer,
    particles: RawBuffer,
    heights: [RawBuffer; 2],
    scooped: RawBuffer,
    tracks: RawBuffer,
    _crystals: ID3D11Texture2D,
    crystals_srv: ID3D11ShaderResourceView,
    crystal_sampler: ID3D11SamplerState,
    compute_uav_unbind_slots: usize,
    compute_srv_unbind_slots: usize,
    vs_srv_unbind_slots: usize,
    ps_srv_unbind_slots: usize,
}

struct CoreFrame<'a> {
    shared: &'a Shared,
    next: usize,
}

impl BindResources<ResourceId> for CoreFrame<'_> {
    fn cbv(&self, resource: ResourceId) -> Option<ID3D11Buffer> {
        self.shared.core_cbv(resource)
    }

    fn srv(&self, resource: ResourceId) -> Option<ID3D11ShaderResourceView> {
        self.shared.core_srv(resource, self.next)
    }

    fn uav(&self, resource: ResourceId) -> Option<ID3D11UnorderedAccessView> {
        self.shared.core_uav(resource, self.next)
    }

    fn sampler(&self, resource: ResourceId) -> Option<ID3D11SamplerState> {
        self.shared.core_sampler(resource)
    }
}

impl Shared {
    pub(super) fn widen_unbind_slots(
        &mut self,
        compute_uavs: usize,
        vs_srvs: usize,
        ps_srvs: usize,
    ) {
        self.compute_uav_unbind_slots = self.compute_uav_unbind_slots.max(compute_uavs);
        self.vs_srv_unbind_slots = self.vs_srv_unbind_slots.max(vs_srvs);
        self.ps_srv_unbind_slots = self.ps_srv_unbind_slots.max(ps_srvs);
    }

    pub(super) fn begin_transparent_pass(
        &self,
        rtv: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
    ) {
        self.begin_pass(rtv);
        self.set_screen([0, 0], [width, height]);
    }

    /// Puts a screen of `width` by `height` pixels at `x`, `y` on the target.
    pub(super) fn set_screen(&self, [x, y]: [i32; 2], [width, height]: [u32; 2]) {
        let viewport = D3D11_VIEWPORT {
            TopLeftX: x as f32,
            TopLeftY: y as f32,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        unsafe { self.context.RSSetViewports(Some(&[viewport])) };
    }

    pub(super) fn begin_pass(&self, rtv: &ID3D11RenderTargetView) {
        let rtvs = [Some(rtv.clone())];
        unsafe {
            self.context
                .ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 0.0]);
            self.context
                .OMSetRenderTargets(Some(&rtvs), None::<&ID3D11DepthStencilView>);
            self.context.OMSetBlendState(&self.blend, None, u32::MAX);
            self.context.OMSetDepthStencilState(&self.depth_stencil, 0);
            self.context.RSSetState(&self.rasterizer);
            self.context.IASetInputLayout(None::<&ID3D11InputLayout>);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        }
    }

    pub(super) fn end_transparent_pass(&self) {
        // Release graphics SRVs and RTV so the next frame's compute UAVs and swap-chain
        // resize operations see no lingering references.
        self.unbind_graphics_srvs();
        unsafe {
            self.context
                .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
        }
    }

    pub(super) fn dispatch_compute<R: Copy>(
        &self,
        shader: &ID3D11ComputeShader,
        stage: &StageBindings<R>,
        resources: &impl BindResources<R>,
        groups: u32,
    ) {
        if groups == 0 {
            return;
        }
        let mut cbvs: [Option<ID3D11Buffer>; MAX_CBV_SLOTS] = [const { None }; MAX_CBV_SLOTS];
        let cbv_count = stage.cbv_slots();
        for b in &stage.cbvs {
            cbvs[b.register as usize] = resources.cbv(b.resource);
        }

        // Write the full compute SRV span so trailing slots from earlier passes are cleared.
        let mut srvs: [Option<ID3D11ShaderResourceView>; MAX_SRV_SLOTS] =
            [const { None }; MAX_SRV_SLOTS];
        let srv_count = self.compute_srv_unbind_slots.max(stage.srv_slots());
        for b in &stage.srvs {
            srvs[b.register as usize] = resources.srv(b.resource);
        }

        // Write the full compute UAV span so trailing slots from earlier passes are cleared.
        let mut uavs: [Option<ID3D11UnorderedAccessView>; MAX_UAV_SLOTS] =
            [const { None }; MAX_UAV_SLOTS];
        let uav_count = self.compute_uav_unbind_slots;
        for b in &stage.uavs {
            uavs[b.register as usize] = resources.uav(b.resource);
        }

        unsafe {
            self.context.CSSetShader(shader, None);
            if cbv_count > 0 {
                self.context
                    .CSSetConstantBuffers(0, Some(&cbvs[..cbv_count]));
            }
            if srv_count > 0 {
                self.context
                    .CSSetShaderResources(0, Some(&srvs[..srv_count]));
            }
            if uav_count > 0 {
                self.context.CSSetUnorderedAccessViews(
                    0,
                    uav_count as u32,
                    Some(uavs.as_ptr()),
                    None,
                );
            }
            self.context.Dispatch(groups, 1, 1);
        }
    }

    fn bind_graphics<R: Copy>(
        &self,
        pipeline: &GraphicsPipeline,
        vs: &StageBindings<R>,
        ps: &StageBindings<R>,
        resources: &impl BindResources<R>,
    ) {
        let mut vs_cbvs: [Option<ID3D11Buffer>; MAX_CBV_SLOTS] = [const { None }; MAX_CBV_SLOTS];
        let vs_cbv_count = vs.cbv_slots();
        for b in &vs.cbvs {
            vs_cbvs[b.register as usize] = resources.cbv(b.resource);
        }

        let mut vs_srvs: [Option<ID3D11ShaderResourceView>; MAX_SRV_SLOTS] =
            [const { None }; MAX_SRV_SLOTS];
        let vs_srv_count = self.vs_srv_unbind_slots;
        for b in &vs.srvs {
            vs_srvs[b.register as usize] = resources.srv(b.resource);
        }

        let mut ps_cbvs: [Option<ID3D11Buffer>; MAX_CBV_SLOTS] = [const { None }; MAX_CBV_SLOTS];
        let ps_cbv_count = ps.cbv_slots();
        for b in &ps.cbvs {
            ps_cbvs[b.register as usize] = resources.cbv(b.resource);
        }

        let mut ps_srvs: [Option<ID3D11ShaderResourceView>; MAX_SRV_SLOTS] =
            [const { None }; MAX_SRV_SLOTS];
        let ps_srv_count = self.ps_srv_unbind_slots;
        for b in &ps.srvs {
            ps_srvs[b.register as usize] = resources.srv(b.resource);
        }

        let mut ps_samplers: [Option<ID3D11SamplerState>; MAX_SAMPLER_SLOTS] =
            [const { None }; MAX_SAMPLER_SLOTS];
        let ps_sampler_count = ps.sampler_slots();
        for b in &ps.samplers {
            ps_samplers[b.register as usize] = resources.sampler(b.resource);
        }

        unsafe {
            self.context.VSSetShader(&pipeline.vs, None);
            self.context.PSSetShader(&pipeline.ps, None);
            if vs_cbv_count > 0 {
                self.context
                    .VSSetConstantBuffers(0, Some(&vs_cbvs[..vs_cbv_count]));
            }
            if vs_srv_count > 0 {
                self.context
                    .VSSetShaderResources(0, Some(&vs_srvs[..vs_srv_count]));
            }
            if ps_cbv_count > 0 {
                self.context
                    .PSSetConstantBuffers(0, Some(&ps_cbvs[..ps_cbv_count]));
            }
            if ps_srv_count > 0 {
                self.context
                    .PSSetShaderResources(0, Some(&ps_srvs[..ps_srv_count]));
            }
            if ps_sampler_count > 0 {
                self.context
                    .PSSetSamplers(0, Some(&ps_samplers[..ps_sampler_count]));
            }
        }
    }

    pub(super) fn draw_strips<R: Copy>(
        &self,
        pipeline: &GraphicsPipeline,
        vs: &StageBindings<R>,
        ps: &StageBindings<R>,
        resources: &impl BindResources<R>,
        vertices: u32,
        instances: u32,
    ) {
        if vertices == 0 || instances == 0 {
            return;
        }
        self.bind_graphics(pipeline, vs, ps, resources);
        unsafe {
            self.context.DrawInstanced(vertices, instances, 0, 0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_indexed_triangles<R: Copy>(
        &self,
        pipeline: &GraphicsPipeline,
        vs: &StageBindings<R>,
        ps: &StageBindings<R>,
        resources: &impl BindResources<R>,
        indices: &ID3D11Buffer,
        index_count: u32,
        start_index: u32,
    ) {
        if index_count == 0 {
            return;
        }
        self.bind_graphics(pipeline, vs, ps, resources);
        // Restore triangle-strip topology immediately so mid-pass ball draws and later passes keep
        // the `begin_transparent_pass` invariant.
        unsafe {
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context
                .IASetIndexBuffer(indices, DXGI_FORMAT_R16_UINT, 0);
            self.context.DrawIndexed(index_count, start_index, 0);
            self.context
                .IASetIndexBuffer(None::<&ID3D11Buffer>, DXGI_FORMAT_UNKNOWN, 0);
            self.context
                .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        }
    }

    pub(super) fn with_blend_opacity(&self, opacity: f32, draw: impl FnOnce()) {
        let factor = [opacity.clamp(0.0, 1.0); 4];
        unsafe {
            self.context
                .OMSetBlendState(&self.factor_blend, Some(&factor), u32::MAX);
        }
        draw();
        unsafe {
            self.context.OMSetBlendState(&self.blend, None, u32::MAX);
        }
    }

    /// Whether there was memory for it.
    pub(super) fn with_base_instance(&self, base_instance: u32, draw: impl FnOnce()) -> bool {
        let base = DrawBase::new(base_instance);
        let ready = upload_cbuffer(&self.context, &self.draw_base, &base, "DrawBase");
        if ready {
            draw();
        }
        ready
    }

    pub(super) fn unbind_compute_uavs(&self) {
        let count = self.compute_uav_unbind_slots;
        if count == 0 {
            return;
        }
        let empty: [Option<ID3D11UnorderedAccessView>; MAX_UAV_SLOTS] =
            [const { None }; MAX_UAV_SLOTS];
        unsafe {
            self.context
                .CSSetUnorderedAccessViews(0, count as u32, Some(empty.as_ptr()), None);
        }
    }

    pub(super) fn unbind_compute_srvs(&self) {
        let count = self.compute_srv_unbind_slots;
        if count == 0 {
            return;
        }
        let empty: [Option<ID3D11ShaderResourceView>; MAX_SRV_SLOTS] =
            [const { None }; MAX_SRV_SLOTS];
        unsafe {
            self.context.CSSetShaderResources(0, Some(&empty[..count]));
        }
    }

    pub(super) fn unbind_compute_stage(&self) {
        self.unbind_compute_uavs();
        self.unbind_compute_srvs();
        unsafe {
            self.context.CSSetShader(None::<&ID3D11ComputeShader>, None);
        }
    }

    fn unbind_graphics_srvs(&self) {
        let empty: [Option<ID3D11ShaderResourceView>; MAX_SRV_SLOTS] =
            [const { None }; MAX_SRV_SLOTS];
        unsafe {
            if self.vs_srv_unbind_slots > 0 {
                self.context
                    .VSSetShaderResources(0, Some(&empty[..self.vs_srv_unbind_slots]));
            }
            if self.ps_srv_unbind_slots > 0 {
                self.context
                    .PSSetShaderResources(0, Some(&empty[..self.ps_srv_unbind_slots]));
            }
        }
    }

    pub(super) fn core_cbv(&self, resource: ResourceId) -> Option<ID3D11Buffer> {
        match resource {
            ResourceId::Params => Some(self.params.clone()),
            ResourceId::DrawBase => Some(self.draw_base.clone()),
            _ => None,
        }
    }

    pub(super) fn core_srv(
        &self,
        resource: ResourceId,
        next: usize,
    ) -> Option<ID3D11ShaderResourceView> {
        match resource {
            ResourceId::Particles => self.particles.srv.clone(),
            ResourceId::HeightsCurrent => self.heights[next].srv.clone(),
            ResourceId::HeightsRelaxed => self.heights[1 - next].srv.clone(),
            ResourceId::Tracks => self.tracks.srv.clone(),
            ResourceId::CrystalAtlas => Some(self.crystals_srv.clone()),
            _ => None,
        }
    }

    pub(super) fn core_uav(
        &self,
        resource: ResourceId,
        next: usize,
    ) -> Option<ID3D11UnorderedAccessView> {
        match resource {
            ResourceId::Particles => Some(self.particles.uav.clone()),
            ResourceId::HeightsCurrent => Some(self.heights[next].uav.clone()),
            ResourceId::HeightsRelaxed => Some(self.heights[1 - next].uav.clone()),
            ResourceId::Scooped => Some(self.scooped.uav.clone()),
            ResourceId::Tracks => Some(self.tracks.uav.clone()),
            _ => None,
        }
    }

    pub(super) fn linear_sampler(&self) -> ID3D11SamplerState {
        self.crystal_sampler.clone()
    }

    fn core_sampler(&self, resource: ResourceId) -> Option<ID3D11SamplerState> {
        match resource {
            ResourceId::CrystalSampler => Some(self.crystal_sampler.clone()),
            _ => None,
        }
    }
}

/// How a frame shows the visitor.
#[derive(Clone, Copy)]
struct VisitorDraw {
    /// It was drawn by itself and is laid on the screen as one picture.
    alone: bool,
    has_behind: bool,
}

/// Core snow simulation and drawing state for one monitor overlay on a shared D3D11 device.
///
/// Optional passes live in their own submodules under `scene/` and attach lazily through
/// `LazyPass` + `Shared`.
pub struct Scene {
    shared: Shared,
    plan: CoreBindPlan,
    init: Option<ID3D11ComputeShader>,
    update: ID3D11ComputeShader,
    relax: ID3D11ComputeShader,
    gather: ID3D11ComputeShader,
    press_boot: ID3D11ComputeShader,
    press_paw: ID3D11ComputeShader,
    snow: GraphicsPipeline,
    balls: GraphicsPipeline,
    flakes: GraphicsPipeline,
    aurora: LazyPass<aurora::Pass>,
    granular: LazyPass<granular::Pass>,
    pub(crate) cat: Option<Box<cat::Resident>>,
    cat_gpu: LazyPass<cat::Pass>,
    stage: Option<effects_core::star_path::Stage>,
    stage_gpu: LazyPass<star_path::Pass>,
    plow: Option<effects_core::plow::Pose>,
    plow_gpu: LazyPass<plow::Pass>,
    visitor: Option<visitor::Frame>,
    visitor_opacity: f32,
    visitor_gpu: LazyPass<visitor::Pass>,
    snowmen: snowman::Outfit,
    snowman_gpu: LazyPass<snowman::Pass>,
    shatter: shatter::FrameData,
    shatter_gpu: LazyPass<shatter::Pass>,
    cozy_box: Option<effects_render::atlas::CozyBox>,
    cozy_box_gpu: LazyPass<tree::SpritePass>,
    tree: Option<tree::Frame>,
    tree_gpu: LazyPass<tree::Pass>,
    unseen: Unseen,
    scoop_staging: [ID3D11Buffer; SCOOP_RING],
    scoop_ring: ScoopRing,
    peak_staging: [ID3D11Buffer; PEAK_RING],
    peak_ring: PeakRing,
    heap_generation: u64,
    timer: LazyPass<timer::GpuTimer>,
    current: usize,
}

impl Scene {
    pub fn new(device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Self, String> {
        const { assert_params_layout() };

        let plan = CoreBindPlan::build()?;
        let init = compile_compute(device, "init")?;
        let update = compile_compute(device, "update")?;
        let relax = compile_compute(device, "relax")?;
        let gather = compile_compute(device, "gather")?;
        let press_boot = compile_compute(device, "press_boot")?;
        let press_paw = compile_compute(device, "press_paw")?;
        let snow = compile_graphics(device, "snow_vs", "snow_fs")?;
        let balls = compile_graphics_with_base_instance(device, "ball_vs", "ball_fs")?;
        let flakes = compile_graphics(device, "flake_vs", "flake_fs")?;

        let blend = create_blend(device, D3D11_BLEND_ONE)?;
        let factor_blend = create_blend(device, D3D11_BLEND_BLEND_FACTOR)?;
        let rasterizer = create_rasterizer(device)?;
        let depth_stencil = create_no_depth(device)?;

        let params = create_dynamic_cbuffer(device, PARAMS_BUFFER_BYTES)?;
        let draw_base = create_dynamic_cbuffer(device, DRAW_BASE_BYTES)?;
        let particles = create_raw_buffer(device, PARTICLE_BUFFER_BYTES, true, false)?;
        let heights = [
            create_raw_buffer(device, HEIGHT_BUFFER_BYTES, true, false)?,
            create_raw_buffer(device, HEIGHT_BUFFER_BYTES, true, false)?,
        ];
        // `init` does not zero `scooped`, so seed it explicitly on creation.
        let scooped = create_raw_buffer(device, SCOOPED_BUFFER_BYTES, false, true)?;
        let tracks = create_raw_buffer(device, TRACK_BUFFER_BYTES, true, false)?;
        let (crystals, crystals_srv) = create_crystal_atlas(device, context)?;
        let crystal_sampler = create_linear_sampler(device)?;

        let scoop_staging = [
            create_staging_buffer(device, SCOOPED_BUFFER_BYTES, "scoop staging")?,
            create_staging_buffer(device, SCOOPED_BUFFER_BYTES, "scoop staging")?,
            create_staging_buffer(device, SCOOPED_BUFFER_BYTES, "scoop staging")?,
            create_staging_buffer(device, SCOOPED_BUFFER_BYTES, "scoop staging")?,
        ];
        let peak_staging = [
            create_staging_buffer(device, PEAK_BUFFER_BYTES, "peak staging")?,
            create_staging_buffer(device, PEAK_BUFFER_BYTES, "peak staging")?,
            create_staging_buffer(device, PEAK_BUFFER_BYTES, "peak staging")?,
            create_staging_buffer(device, PEAK_BUFFER_BYTES, "peak staging")?,
        ];

        let shared = Shared {
            device: device.clone(),
            context: context.clone(),
            blend,
            factor_blend,
            rasterizer,
            depth_stencil,
            params,
            draw_base,
            particles,
            heights,
            scooped,
            tracks,
            _crystals: crystals,
            crystals_srv,
            crystal_sampler,
            compute_uav_unbind_slots: plan.compute_uav_unbind_slots,
            compute_srv_unbind_slots: plan.compute_srv_unbind_slots,
            vs_srv_unbind_slots: plan.vs_srv_unbind_slots,
            ps_srv_unbind_slots: plan.ps_srv_unbind_slots,
        };

        Ok(Self {
            shared,
            plan,
            init: Some(init),
            update,
            relax,
            gather,
            press_boot,
            press_paw,
            snow,
            balls,
            flakes,
            aurora: LazyPass::default(),
            granular: LazyPass::default(),
            cat: None,
            cat_gpu: LazyPass::default(),
            stage: None,
            stage_gpu: LazyPass::default(),
            plow: None,
            plow_gpu: LazyPass::default(),
            visitor: None,
            visitor_opacity: 1.0,
            visitor_gpu: LazyPass::default(),
            snowmen: snowman::Outfit::default(),
            snowman_gpu: LazyPass::default(),
            shatter: shatter::FrameData::default(),
            shatter_gpu: LazyPass::default(),
            cozy_box: None,
            cozy_box_gpu: LazyPass::default(),
            tree: None,
            tree_gpu: LazyPass::default(),
            unseen: Unseen::default(),
            scoop_staging,
            scoop_ring: ScoopRing::new(),
            peak_staging,
            peak_ring: PeakRing::new(),
            heap_generation: 0,
            timer: LazyPass::default(),
            current: 0,
        })
    }

    /// The D3D11 device shared by this scene and pass submodules.
    pub fn device(&self) -> &ID3D11Device {
        &self.shared.device
    }

    /// The D3D11 immediate context used to submit this scene's work.
    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.shared.context
    }

    /// The height buffer as the last rendered frame left it, for cross-monitor pile copies.
    pub fn piles(&self) -> ID3D11Buffer {
        self.shared.heights[1 - self.current].buffer.clone()
    }

    #[cfg(test)]
    pub(super) fn has_aurora(&self) -> bool {
        self.aurora.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_granular(&self) -> bool {
        self.granular.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_tree(&self) -> bool {
        self.tree_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_plow(&self) -> bool {
        self.plow_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_snowman(&self) -> bool {
        self.snowman_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_visitor(&self) -> bool {
        self.visitor_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_star_path(&self) -> bool {
        self.stage_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn has_cat_gpu(&self) -> bool {
        self.cat_gpu.is_ready()
    }

    #[cfg(test)]
    pub(super) fn copying_cat_bed(&self) -> bool {
        self.cat.is_some()
            && self
                .cat_gpu
                .as_ref()
                .is_some_and(cat::Pass::has_pending_bed)
    }

    /// Whether this display's scene currently hosts the resident cat.
    pub fn has_cat(&self) -> bool {
        self.cat.is_some()
    }

    /// Removes the resident cat from this display's scene.
    pub fn remove_cat(&mut self) {
        self.set_cozy_box(None, false, false);
        if self.cat.take().is_some() {
            crate::purr::OUTPUT.stop();
        }
        if let LazyPass::Ready(pass) = &mut self.cat_gpu {
            pass.discard_pending_beds();
            pass.clear_texture();
        }
    }

    pub(crate) fn notify_cat_snowfall_stopped(&mut self) {
        if let Some(resident) = self.cat.as_mut() {
            resident.cat.notify_snowfall_stopped();
        }
    }

    /// Where a visitor finds the resident cat, if present.
    pub fn cat_place(&self) -> Option<effects_core::visit::CatPlace> {
        self.cat.as_deref().map(cat::Resident::place)
    }

    /// Clickable hit target for the resident cat when the pointer is nearby.
    pub fn cat_hit_target(
        &self,
        snow: &effects_render::Snow,
        windows: &[effects_core::Window],
        visit: &effects_core::visit::Visit,
        plow: &effects_core::plow::Plow,
    ) -> Option<effects_core::objects::CatTarget> {
        self.cat
            .as_ref()?
            .hit_target(snow, windows, visit, plow, self.stage)
    }

    #[cfg(test)]
    pub fn update_cat(
        &mut self,
        coat: effects_core::CatCoat,
        create: impl FnOnce() -> effects_render::cat::Cat,
        step: impl FnOnce(&mut effects_render::cat::Cat),
    ) {
        let resident = self
            .cat
            .get_or_insert_with(|| Box::new(cat::Resident::new(coat, create())));
        resident.coat = coat;
        step(&mut resident.cat);
    }

    pub(crate) fn load_cat(
        &mut self,
        coat: effects_core::CatCoat,
        create: impl FnOnce() -> effects_render::cat::Cat,
    ) -> bool {
        use effects_render::cat::Load;
        let r = self
            .cat
            .get_or_insert_with(|| Box::new(cat::Resident::new(coat, create())));
        match r.loader.update(&mut r.cat, coat, &cat::CAPTURES) {
            Load::Unchanged => true,
            Load::Unavailable => false,
            Load::Installed => {
                r.coat = coat;
                if let LazyPass::Ready(pass) = &mut self.cat_gpu {
                    pass.clear_texture();
                }
                true
            }
        }
    }

    pub fn sync_cat_window(&mut self, snow: &effects_render::Snow) {
        if let Some(resident) = &mut self.cat {
            resident.cat.sync_window_surface(snow);
            resident.snow_frame = snow.frame();
        }
    }

    pub fn cat_in_box(&self) -> bool {
        let resident = self.cat.as_ref();
        resident.is_some_and(|resident| resident.cat.behind_box())
    }

    /// Polls any completed snow-bed readback into the resident cat and passes it to `f`.
    pub fn with_cat<R>(&mut self, f: impl FnOnce(Option<&mut effects_render::cat::Cat>) -> R) -> R {
        let Some(resident) = self.cat.as_mut() else {
            return f(None);
        };
        if let LazyPass::Ready(pass) = &mut self.cat_gpu {
            pass.poll_bed(&self.shared.context, &mut resident.cat);
        }
        f(Some(&mut resident.cat))
    }

    #[cfg(test)]
    pub(super) fn has_gpu_timer(&self) -> bool {
        self.timer.is_ready()
    }

    /// Advances or clears the active star-path stage (star gates and star-firs) via `snow`.
    pub fn transition(
        &mut self,
        snow: &effects_render::Snow,
        path: Option<effects_core::star_path::Stage>,
    ) {
        self.stage = snow.transition(self.stage, path);
    }

    /// Immediately clears any active star-path stage.
    pub fn clear_transition(&mut self) {
        self.stage = None;
    }

    /// Sets the snow plow pose for subsequent frames, or `None` when no vehicle is active.
    pub fn set_plow(&mut self, pose: Option<effects_core::plow::Pose>) {
        self.plow = pose;
    }

    /// Sets the lantern visitor's pose, ground anchor and horizontal clip lane, resetting opacity
    /// to `1.0`.
    pub fn set_visitor(
        &mut self,
        pose: Option<effects_core::visitor::Pose>,
        anchor: [f32; 2],
        clip: [f32; 2],
    ) {
        self.visitor = pose.map(|pose| visitor::Frame { pose, anchor, clip });
        self.visitor_opacity = 1.0;
    }

    /// Sets the whole-figure opacity used to fade the visitor into and out of a shelf.
    pub fn set_visitor_opacity(&mut self, opacity: f32) {
        self.visitor_opacity = opacity.clamp(0.0, 1.0);
    }

    /// Sets the snowman head bitmask and outfit style for subsequent frames.
    pub fn set_snowmen(&mut self, heads: u32, style: effects_core::SnowmanStyle) {
        self.snowmen = snowman::outfit(heads, style);
    }

    /// Stages snowman shatter deposits and draws for the next frame; empty when idle.
    pub fn set_shatter(&mut self, frame: effects_render::shatter::ShatterFrame<'_>) {
        if frame.is_empty() {
            if !self.shatter.is_empty() {
                self.shatter = shatter::FrameData::default();
            }
            return;
        }
        self.shatter = shatter::FrameData::from_frame(frame);
    }

    pub fn set_cozy_box(&mut self, base: Option<[f64; 2]>, inside: bool, foreground: bool) {
        if base.is_none() && self.cozy_box.is_some() {
            self.cozy_box_gpu = LazyPass::Empty;
        }
        self.cozy_box = base.map(|at| effects_render::atlas::CozyBox::new(at, inside, foreground));
    }

    /// Sets the decorated desktop tree for subsequent frames. Scale is about the bottom centre in
    /// screen points; `now` is media time in seconds.
    pub fn set_tree(
        &mut self,
        tree: effects_core::tree::Tree,
        gifts: &effects_core::tree::TreeGifts,
        base: Option<[f64; 2]>,
        scale: f64,
        now: f64,
        reduced: bool,
    ) {
        self.tree = tree::frame(tree, gifts, base, scale, now, reduced);
    }

    #[cfg(test)]
    pub(super) fn plow_state(&self) -> Option<ID3D11Buffer> {
        self.granular.as_ref().map(granular::Pass::state_buffer)
    }

    #[cfg(test)]
    pub(super) fn current_slot(&self) -> usize {
        self.current
    }

    /// What the last frame had to leave out.
    pub fn unseen(&self) -> Unseen {
        self.unseen
    }

    pub fn set_heap_generation(&mut self, generation: u64) {
        self.heap_generation = generation;
    }

    /// Non-blocking readback of per-slot peak snow heights, paired with the heap generation of the
    /// submission that produced them.
    pub fn try_peaks(&mut self) -> Option<([u32; SLOTS], u64)> {
        let context = &self.shared.context;
        let staging = &self.peak_staging;
        self.peak_ring.poll(|slot| {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: `staging[slot]` is a `PEAK_BUFFER_BYTES` CPU-readable staging buffer.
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
                    let result = if mapped.pData.is_null() {
                        eprintln!("platform-win: peak staging map returned null");
                        PeakPoll::Error
                    } else {
                        // SAFETY: Successful map provides `PEAK_BUFFER_BYTES` (`[u32; SLOTS]`).
                        let peaks = unsafe { mapped.pData.cast::<[u32; SLOTS]>().read_unaligned() };
                        PeakPoll::Ready(peaks)
                    };
                    unsafe { context.Unmap(&staging[slot], 0) };
                    result
                }
                Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => PeakPoll::Busy,
                Err(err) => {
                    eprintln!("platform-win: peak staging map failed: {err}");
                    PeakPoll::Error
                }
            }
        })
    }

    /// Non-blocking readback of snow scooped since the previous completed poll.
    ///
    /// Returns `None` until all scoop copies, including any missed copy, have retired.
    /// An idle poll returns `Some(0)`.
    pub fn try_scooped(&mut self) -> Option<u32> {
        let context = &self.shared.context;
        let staging = &self.scoop_staging;
        self.scoop_ring.poll(|slot| {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            // SAFETY: `staging[slot]` is a 4-byte CPU-readable staging buffer.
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
                    let result = if mapped.pData.is_null() {
                        eprintln!("platform-win: scoop staging map returned null");
                        PollRead::Error
                    } else {
                        // SAFETY: Successful map provides at least 4 valid bytes of `u32` data.
                        let total = unsafe { mapped.pData.cast::<u32>().read_unaligned() };
                        PollRead::Ready(total)
                    };
                    unsafe { context.Unmap(&staging[slot], 0) };
                    result
                }
                Err(err) if err.code() == DXGI_ERROR_WAS_STILL_DRAWING => PollRead::Busy,
                Err(err) => {
                    eprintln!("platform-win: scoop staging map failed: {err}");
                    PollRead::Error
                }
            }
        })
    }

    /// Draws wallpaper motion (aurora, cozy lights, and optional water/snow details) into `rtv`
    /// using a pixel viewport of `width` × `height`, without touching snow simulation state.
    pub fn draw_motion(
        &mut self,
        rtv: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
        params: [f32; aurora::UNIFORM_FLOATS],
        detail_mix: f32,
    ) -> bool {
        if !aurora::can_draw(width, height) {
            return false;
        }
        let Some(pass) = self
            .aurora
            .get_or_init("aurora", || aurora::Pass::new(&self.shared.device))
        else {
            return false;
        };
        pass.draw(&self.shared, rtv, width, height, params, detail_mix)
    }

    /// Non-blocking poll of any completed GPU frame timer slots, feeding `stats::COUNTERS.gpu_ns`
    /// and `stats::COUNTERS.gpu_frames`. Costs nothing when GPU timing has not been used.
    pub fn poll_gpu_time(&mut self) -> timer::PollSummary {
        let LazyPass::Ready(timer) = &mut self.timer else {
            return timer::PollSummary::default();
        };
        timer.poll_into_counters(&self.shared.context)
    }

    /// Runs only the compute passes and incoming pile copies of an interrupted simulation step,
    /// without issuing a draw pass or touching a render target.
    ///
    /// Mirrors macOS `Scene::resume`: seeds on the first step if needed, copies incoming window
    /// piles into the current height buffer, advances all active compute passes, schedules scoop
    /// readback when required, unbinds every compute UAV and SRV, and advances the ping-pong
    /// height slot so the following [`Self::render`] has no D3D11 resource hazards. Performs no
    /// heap allocations and never blocks on the GPU.
    pub fn resume(&mut self, params: &Params, copies: &[PileCopy<'_>]) -> bool {
        if !upload_cbuffer(&self.shared.context, &self.shared.params, params, "Params") {
            return false;
        }
        let next = 1 - self.current;
        self.simulate(params, copies, next);
        self.current = next;
        true
    }

    /// Advances the simulation and draws the frame into `rtv` using a pixel viewport of
    /// `width` × `height`. Performs no heap allocations and never blocks on the GPU.
    ///
    /// When `stats::measuring()` is active, lazily allocates and wraps the frame in non-blocking
    /// D3D11 timestamp queries feeding `stats::COUNTERS.gpu_ns`/`gpu_frames`. When measurement is
    /// off, no queries are allocated or issued.
    pub fn render(
        &mut self,
        rtv: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
        params: &Params,
        copies: &[PileCopy<'_>],
    ) -> bool {
        self.render_inner(
            rtv,
            width,
            height,
            params,
            copies,
            crate::stats::measuring(),
        )
    }

    /// Like [`Self::render`], explicitly wrapping this frame in non-blocking GPU timestamp queries
    /// regardless of the global measurement flag.
    pub fn render_measured(
        &mut self,
        rtv: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
        params: &Params,
        copies: &[PileCopy<'_>],
    ) -> bool {
        self.render_inner(rtv, width, height, params, copies, true)
    }

    /// Runs the compute-only simulation phase (initial seed, incoming pile copies, compute passes,
    /// UAV/SRV unbind, and non-blocking scoop staging copy) into height slot `next`.
    ///
    /// Returns whether the granular plow solver ran for this step.
    fn simulate(&mut self, params: &Params, copies: &[PileCopy<'_>], next: usize) -> bool {
        let particles = active_particles(params);

        {
            let core = CoreFrame {
                shared: &self.shared,
                next,
            };
            if let Some(init_cs) = self.init.take() {
                self.shared.dispatch_compute(
                    &init_cs,
                    &self.plan.init,
                    &core,
                    dispatch_groups(init_threads()),
                );
                if !copies.is_empty() {
                    self.shared.unbind_compute_uavs();
                    self.shared.unbind_compute_srvs();
                }
            }

            for copy in copies {
                let Some((left, right, dst_offset)) = pile_copy_range(copy.src_slot, copy.dst_slot)
                else {
                    eprintln!(
                        "platform-win: ignoring out-of-range pile copy ({} -> {})",
                        copy.src_slot, copy.dst_slot
                    );
                    continue;
                };
                let slot = copy.dst_slot;
                let packed = params.heap[slot / 4][slot % 4] > 0.;
                for row in 0..=u32::from(packed) {
                    let offset = row * effects_render::HEIGHT_BYTES as u32;
                    let src_box = D3D11_BOX {
                        left: left + offset,
                        top: 0,
                        front: 0,
                        right: right + offset,
                        bottom: 1,
                        back: 1,
                    };
                    // SAFETY: Both height and slope rows have SLOTS entries.
                    unsafe {
                        self.shared.context.CopySubresourceRegion(
                            &self.shared.heights[next].buffer,
                            0,
                            dst_offset + offset,
                            0,
                            0,
                            copy.source,
                            0,
                            Some(&src_box),
                        );
                    }
                }
            }

            if particles > 0 {
                self.shared.dispatch_compute(
                    &self.update,
                    &self.plan.update,
                    &core,
                    dispatch_groups(particles),
                );
            }
            self.shared.dispatch_compute(
                &self.relax,
                &self.plan.relax,
                &core,
                dispatch_groups(relax_threads()),
            );
            if params.gather_slot < SLOTS as u32 {
                self.shared
                    .dispatch_compute(&self.gather, &self.plan.gather, &core, 1);
            }
            if params.foot_load > 0.0 {
                self.shared
                    .dispatch_compute(&self.press_boot, &self.plan.press_boot, &core, 1);
            }
            if params.has_paw_prints() {
                self.shared
                    .dispatch_compute(&self.press_paw, &self.plan.press_paw, &core, 1);
            }
        }

        if let Some(deposits) = self.shatter.deposits.take()
            && deposits.count > 0
            && let Some(pass) = self
                .shatter_gpu
                .get_or_init("shatter", || shatter::Pass::new(&self.shared.device))
        {
            let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
            self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
            pass.deposit(&self.shared, next, &deposits);
        }

        let mut ran_granular = false;
        if granular::is_active(params)
            && let Some(pass) = self
                .granular
                .get_or_init("granular", || granular::Pass::new(&self.shared.device))
        {
            let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
            self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
            pass.advance(&self.shared, next);
            ran_granular = true;
        }

        // Release compute UAVs and SRVs before graphics or a subsequent step binds these buffers.
        self.shared.unbind_compute_stage();

        if self.scoop_ring.should_copy(params)
            && let Some(slot) = self.scoop_ring.acquire_copy_slot()
        {
            // SAFETY: Both buffers are 4-byte buffers on the same device.
            unsafe {
                self.shared
                    .context
                    .CopyResource(&self.scoop_staging[slot], &self.shared.scooped.buffer);
            }
        }

        if PeakRing::should_copy(params)
            && let Some(slot) = self.peak_ring.acquire_copy_slot(self.heap_generation)
        {
            let (left, right) = peak_copy_range();
            let src_box = D3D11_BOX {
                left,
                top: 0,
                front: 0,
                right,
                bottom: 1,
                back: 1,
            };
            // SAFETY: `heights[1 - next]` holds `BED_SIZE` u32s and `peak_staging[slot]` holds
            // `PEAK_BUFFER_BYTES`.
            unsafe {
                self.shared.context.CopySubresourceRegion(
                    &self.peak_staging[slot],
                    0,
                    0,
                    0,
                    0,
                    &self.shared.heights[1 - next].buffer,
                    0,
                    Some(&src_box),
                );
            }
        }

        ran_granular
    }

    fn draw_box(&mut self, next: usize, frame: effects_render::atlas::CozyBox, after_cat: bool) {
        let Some(pass) = self.cozy_box_gpu.get_or_init("cozy box", || {
            tree::SpritePass::cozy_box(&self.shared.device, &self.shared.context)
        }) else {
            self.unseen.cozy_box = true;
            return;
        };
        let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
        self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
        self.unseen.cozy_box |= !pass.draw(&self.shared, next, frame.layers(after_cat));
    }

    fn draw_tree(&mut self, next: usize, frame: tree::Frame) {
        let Some(pass) = self.tree_gpu.get_or_init("tree", || {
            tree::Pass::new(&self.shared.device, &self.shared.context)
        }) else {
            self.unseen.tree = true;
            return;
        };
        let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
        self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
        self.unseen.tree = !pass.draw(&self.shared, next, frame);
    }

    fn draw_cat(&mut self, next: usize, plan: cat::DrawPlan) -> bool {
        let Some(resident) = self.cat.as_mut() else {
            return false;
        };
        let shared = &mut self.shared;
        let Some(pass) = self
            .cat_gpu
            .get_or_init("cat", || cat::Pass::new(&shared.device))
        else {
            return false;
        };
        let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
        shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
        pass.draw(shared, next, resident, plan)
    }

    fn visitor_pass(&mut self) -> Option<(&mut visitor::Pass, &Shared)> {
        let shared = &mut self.shared;
        let pass = self.visitor_gpu.get_or_init("visitor", || {
            visitor::Pass::new(&shared.device, &shared.context)
        })?;
        let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
        shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
        Some((pass, shared))
    }

    /// What is `behind` comes before the cat.
    fn draw_visitor(&mut self, next: usize, visitor: Option<VisitorDraw>, behind: bool) {
        let Some(visitor) = visitor.filter(|visitor| visitor.has_behind || !behind) else {
            return;
        };
        let Some((pass, shared)) = self.visitor_pass() else {
            return;
        };
        if visitor.alone {
            pass.draw_layer(shared, next, behind);
        } else {
            pass.draw(shared, next, behind);
        }
    }

    fn visitor_joints(&self, params: &Params, behind: bool, opacity: f32) -> Option<Joints> {
        let mut frame = self.visitor?;
        if behind {
            frame.pose = frame.pose.behind()?;
        }
        visitor::joints(frame, opacity, self.stage.is_some(), params)
    }

    /// Readies the visitor for a screen of `size` pixels before anything is drawn there. One that
    /// fades is drawn by itself first, to be laid on the screen as one picture.
    fn prepare_visitor(
        &mut self,
        params: &Params,
        next: usize,
        size: [u32; 2],
    ) -> Option<VisitorDraw> {
        let opacity = self.visitor_opacity;
        if opacity > 0.0 && opacity < 1.0 {
            let halves = self.visitor_halves(params, 1.0)?;
            let [front, behind] = halves.each_ref().map(Option::as_ref);
            let scale = size[0] as f32 / params.screen[0];
            let layer = Layer::new(front?, behind, params, scale);
            let sprites = [false, true].map(|behind| layer.sprites(behind, scale, opacity));
            let (pass, shared) = self.visitor_pass()?;
            if pass.draw_alone(shared, next, &halves, layer, size) && pass.upload(shared, &sprites)
            {
                return Some(VisitorDraw {
                    alone: true,
                    has_behind: sprites[1].is_some(),
                });
            }
        }
        let halves = self.visitor_halves(params, opacity)?;
        let (pass, shared) = self.visitor_pass()?;
        pass.upload(shared, &halves).then_some(VisitorDraw {
            alone: false,
            has_behind: halves[1].is_some(),
        })
    }

    /// None while there is no visitor to be seen.
    fn visitor_halves(&self, params: &Params, opacity: f32) -> Option<visitor::Halves> {
        let halves = [false, true].map(|behind| self.visitor_joints(params, behind, opacity));
        halves[0].is_some().then_some(halves)
    }

    /// Draws the balls whose bit is set in `mask`, in snowmen's clothes when `dressed`.
    fn draw_balls(&mut self, params: &Params, next: usize, dressed: bool, mask: u32) {
        for range in ball_runs(params.ball_count, mask) {
            let drawn = if dressed && let Some(pass) = self.snowman_gpu.as_ref() {
                pass.draw(&self.shared, next, self.snowmen, range)
            } else if let Some(draw) = snowman::plan_ball_draw(range) {
                self.shared.with_base_instance(draw.base_instance, || {
                    self.shared.draw_strips(
                        &self.balls,
                        &self.plan.ball_vs,
                        &self.plan.ball_fs,
                        &CoreFrame {
                            shared: &self.shared,
                            next,
                        },
                        draw.vertices,
                        draw.instances,
                    );
                })
            } else {
                continue;
            };
            self.unseen.balls |= !drawn;
        }
    }

    fn copy_cat_bed(&mut self, next: usize, params: &Params) {
        let Some(resident) = self.cat.as_ref() else {
            return;
        };
        if !resident.cat.wants_bed() {
            return;
        }
        let LazyPass::Ready(pass) = &mut self.cat_gpu else {
            return;
        };
        pass.copy_bed(
            &self.shared.context,
            &self.shared.heights[1 - next].buffer,
            resident.cat.bed_frame(params, resident.snow_frame),
        );
    }

    fn render_inner(
        &mut self,
        rtv: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
        params: &Params,
        copies: &[PileCopy<'_>],
        measure_gpu: bool,
    ) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        if !upload_cbuffer(&self.shared.context, &self.shared.params, params, "Params") {
            return false;
        }

        let timer_slot = if measure_gpu {
            self.timer
                .get_or_init("gpu_timer", || timer::GpuTimer::new(&self.shared.device))
                .and_then(|timer| timer.begin(&self.shared.context))
        } else {
            None
        };

        let next = 1 - self.current;
        let particles = active_particles(params);
        let ran_granular = self.simulate(params, copies, next);
        let visitor = self.prepare_visitor(params, next, [width, height]);

        self.shared.begin_transparent_pass(rtv, width, height);
        self.unseen = Unseen::default();

        let stage = self.stage;
        if let Some(path) = stage
            && let Some(pass) = self.stage_gpu.get_or_init("star_path", || {
                star_path::Pass::new(&self.shared.device, &self.shared.context)
            })
        {
            let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
            self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
            pass.draw(&self.shared, path, false);
        }

        if let Some(pose) = self.plow
            && plow::is_visible(pose)
            && let Some(pass) = self.plow_gpu.get_or_init("plow", || {
                plow::Pass::new(&self.shared.device, &self.shared.context)
            })
        {
            let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
            self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
            pass.draw(&self.shared, pose);
        }

        self.shared.draw_strips(
            &self.snow,
            &self.plan.snow_vs,
            &self.plan.snow_fs,
            &CoreFrame {
                shared: &self.shared,
                next,
            },
            4,
            SLOTS as u32,
        );
        // Loose snow laps over the stationary bed where the cutting edge meets it.
        if ran_granular && let Some(pass) = self.granular.as_ref() {
            pass.draw(&self.shared, next);
        }
        if let Some(frame) = self.tree {
            self.draw_tree(next, frame);
        }
        let dressed = snowman::is_active(params.ball_count, self.snowmen)
            && if let Some(pass) = self.snowman_gpu.get_or_init("snowman", || {
                snowman::Pass::new(&self.shared.device, &self.shared.context)
            }) {
                let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
                self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
                true
            } else {
                false
            };
        let cat = self
            .cat
            .as_ref()
            .and_then(|r| cat::plan_drawing(r.cat.visible()?));
        let grasp = cat.and_then(cat::DrawPlan::grasp).map_or(0, |i| 1 << i);
        let inside = self.cozy_box.is_some_and(|frame| frame.inside);
        let mut drew_cat = false;
        if let Some(frame) = self.cozy_box {
            self.draw_box(next, frame, false);
            if inside {
                drew_cat = cat.is_some_and(|plan| self.draw_cat(next, plan));
                self.draw_box(next, frame, true);
            }
        }
        self.draw_balls(params, next, dressed, !(params.held_balls | grasp));
        if self.shatter.has_draws()
            && let Some(pass) = self
                .shatter_gpu
                .get_or_init("shatter", || shatter::Pass::new(&self.shared.device))
        {
            let (uavs, vs_srvs, ps_srvs) = pass.slot_counts();
            self.shared.widen_unbind_slots(uavs, vs_srvs, ps_srvs);
            if let Some(chunks) = &self.shatter.chunks {
                pass.draw_clumps(&self.shared, next, chunks);
            }
            if let Some(accessories) = &self.shatter.accessories
                && let Some(snowman_pass) = self.snowman_gpu.get_or_init("snowman", || {
                    snowman::Pass::new(&self.shared.device, &self.shared.context)
                })
            {
                let (s_uavs, s_vs_srvs, s_ps_srvs) = snowman_pass.slot_counts();
                self.shared.widen_unbind_slots(s_uavs, s_vs_srvs, s_ps_srvs);
                pass.draw_accessories(&self.shared, next, accessories, snowman_pass.atlas_srv());
            }
        }
        self.draw_visitor(next, visitor, true);
        // Nothing that stands on the snow hides the cat. What the user holds or throws can.
        if !inside {
            drew_cat = cat.is_some_and(|plan| self.draw_cat(next, plan));
        }
        self.unseen.cat = cat.is_some() && !drew_cat;
        let in_paws = if drew_cat { grasp } else { 0 };
        self.draw_balls(
            params,
            next,
            dressed,
            (params.held_balls | grasp) & !in_paws,
        );
        if self.shatter.has_draws()
            && let Some(pass) = self.shatter_gpu.as_ref()
        {
            if let Some(clumps) = &self.shatter.clumps {
                pass.draw_clumps(&self.shared, next, clumps);
            }
            if let Some(powder) = &self.shatter.powder {
                pass.draw_powder(&self.shared, next, powder);
            }
        }
        // Hesper walks in front of the cat too, and through the near half of the star gate.
        self.draw_visitor(next, visitor, false);
        if let Some(path) = stage
            && let Some(pass) = self.stage_gpu.as_ref()
        {
            pass.draw(&self.shared, path, true);
        }
        if particles > 0 {
            self.shared.draw_strips(
                &self.flakes,
                &self.plan.flake_vs,
                &self.plan.flake_fs,
                &CoreFrame {
                    shared: &self.shared,
                    next,
                },
                4,
                particles as u32,
            );
        }

        self.shared.end_transparent_pass();
        if drew_cat {
            self.copy_cat_bed(next, params);
        }
        if let Some(slot) = timer_slot
            && let LazyPass::Ready(timer) = &mut self.timer
        {
            timer.end(&self.shared.context, slot);
        }

        self.current = next;
        true
    }
}

pub(super) fn upload_cbuffer<T>(
    context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    value: &T,
    label: &str,
) -> bool {
    const { assert!(!std::mem::needs_drop::<T>()) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: Caller pairs `buffer` with a `D3D11_USAGE_DYNAMIC` cbuffer sized to `size_of::<T>()`.
    if let Err(err) =
        unsafe { context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }
    {
        eprintln!("platform-win: failed to map {label} constant buffer: {err}");
        return false;
    }
    if mapped.pData.is_null() {
        unsafe { context.Unmap(buffer, 0) };
        eprintln!("platform-win: {label} constant buffer map returned null");
        return false;
    }
    // SAFETY: `mapped.pData` is non-null and valid for `size_of::<T>()` bytes.
    unsafe {
        ptr::copy_nonoverlapping(
            (value as *const T).cast::<u8>(),
            mapped.pData.cast::<u8>(),
            size_of::<T>(),
        );
        context.Unmap(buffer, 0);
    }
    true
}

pub(super) fn upload_dynamic_slice<T: Copy>(
    context: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    data: &[T],
    label: &str,
) -> bool {
    let byte_len = std::mem::size_of_val(data);
    if byte_len == 0 {
        return true;
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: Caller pairs `buffer` with a `D3D11_USAGE_DYNAMIC` buffer of at least `byte_len` bytes.
    if let Err(err) =
        unsafe { context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }
    {
        eprintln!("platform-win: failed to map {label} buffer: {err}");
        return false;
    }
    if mapped.pData.is_null() {
        unsafe { context.Unmap(buffer, 0) };
        eprintln!("platform-win: {label} buffer map returned null");
        return false;
    }
    // SAFETY: `mapped.pData` is non-null and valid for `byte_len` bytes.
    unsafe {
        ptr::copy_nonoverlapping(
            data.as_ptr().cast::<u8>(),
            mapped.pData.cast::<u8>(),
            byte_len,
        );
        context.Unmap(buffer, 0);
    }
    true
}

pub(super) fn compile_compute(
    device: &ID3D11Device,
    name: &str,
) -> Result<ID3D11ComputeShader, String> {
    let entry = shaders::entry_point(name).ok_or_else(|| format!("missing shader {name}"))?;
    if entry.stage != Stage::Compute {
        return Err(format!("shader {name} is not a compute shader"));
    }
    let bytecode = shaders::compile(entry)?;
    let mut shader = None;
    unsafe {
        device.CreateComputeShader(&bytecode, None::<&ID3D11ClassLinkage>, Some(&mut shader))
    }
    .map_err(|e| format!("CreateComputeShader({name}): {e}"))?;
    shader.ok_or_else(|| format!("CreateComputeShader({name}) returned null"))
}

pub(super) fn compile_graphics(
    device: &ID3D11Device,
    vs_name: &str,
    ps_name: &str,
) -> Result<GraphicsPipeline, String> {
    let vs_entry =
        shaders::entry_point(vs_name).ok_or_else(|| format!("missing shader {vs_name}"))?;
    let ps_entry =
        shaders::entry_point(ps_name).ok_or_else(|| format!("missing shader {ps_name}"))?;
    if vs_entry.stage != Stage::Vertex || ps_entry.stage != Stage::Fragment {
        return Err(format!("stage mismatch for ({vs_name}, {ps_name})"));
    }
    let vs_bytes = shaders::compile(vs_entry)?;
    let ps_bytes = shaders::compile(ps_entry)?;
    create_graphics_pipeline(device, vs_name, &vs_bytes, ps_name, &ps_bytes)
}

pub(super) fn compile_graphics_with_base_instance(
    device: &ID3D11Device,
    vs_name: &str,
    ps_name: &str,
) -> Result<GraphicsPipeline, String> {
    let vs_entry =
        shaders::entry_point(vs_name).ok_or_else(|| format!("missing shader {vs_name}"))?;
    let ps_entry =
        shaders::entry_point(ps_name).ok_or_else(|| format!("missing shader {ps_name}"))?;
    if vs_entry.stage != Stage::Vertex || ps_entry.stage != Stage::Fragment {
        return Err(format!("stage mismatch for ({vs_name}, {ps_name})"));
    }
    let (_, patched_vs) = inject_base_instance_hlsl(vs_entry)?;
    let vs_bytes = compile_hlsl_vertex(vs_entry.wgsl_name, vs_entry.hlsl_name, &patched_vs)?;
    let ps_bytes = shaders::compile(ps_entry)?;
    create_graphics_pipeline(device, vs_name, &vs_bytes, ps_name, &ps_bytes)
}

fn create_graphics_pipeline(
    device: &ID3D11Device,
    vs_name: &str,
    vs_bytes: &[u8],
    ps_name: &str,
    ps_bytes: &[u8],
) -> Result<GraphicsPipeline, String> {
    let mut vs = None;
    unsafe { device.CreateVertexShader(vs_bytes, None::<&ID3D11ClassLinkage>, Some(&mut vs)) }
        .map_err(|e| format!("CreateVertexShader({vs_name}): {e}"))?;
    let mut ps = None;
    unsafe { device.CreatePixelShader(ps_bytes, None::<&ID3D11ClassLinkage>, Some(&mut ps)) }
        .map_err(|e| format!("CreatePixelShader({ps_name}): {e}"))?;

    Ok(GraphicsPipeline {
        vs: vs.ok_or_else(|| format!("CreateVertexShader({vs_name}) returned null"))?,
        ps: ps.ok_or_else(|| format!("CreatePixelShader({ps_name}) returned null"))?,
    })
}

fn compile_hlsl_vertex(name: &str, entry_point: &str, source: &str) -> Result<Vec<u8>, String> {
    let source_name = CString::new(name).map_err(|e| format!("invalid source name {name}: {e}"))?;
    let ep_name =
        CString::new(entry_point).map_err(|e| format!("invalid entry point {entry_point}: {e}"))?;
    let target =
        CString::new(Stage::Vertex.profile()).map_err(|e| format!("invalid target vs_5_0: {e}"))?;

    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: `source` is valid for its length and all C strings are NUL-terminated.
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::from_raw(source_name.as_ptr().cast()),
            None,
            None::<&ID3DInclude>,
            PCSTR::from_raw(ep_name.as_ptr().cast()),
            PCSTR::from_raw(target.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(err) = result {
        let text = errors
            .as_ref()
            .map(|blob| {
                let bytes = blob_bytes(blob);
                let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
                String::from_utf8_lossy(trimmed).trim().to_owned()
            })
            .unwrap_or_default();
        if text.is_empty() {
            return Err(format!("D3DCompile failed for {name} (vs_5_0): {err}"));
        }
        return Err(format!("D3DCompile failed for {name} (vs_5_0): {text}"));
    }
    let blob = code.ok_or_else(|| format!("D3DCompile returned no bytecode for {name}"))?;
    Ok(blob_bytes(&blob).to_vec())
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: D3DCompile guarantees `GetBufferPointer` is valid for `GetBufferSize` bytes.
    unsafe {
        let len = blob.GetBufferSize();
        if len == 0 {
            return &[];
        }
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), len)
    }
}

pub(super) fn create_dynamic_cbuffer(
    device: &ID3D11Device,
    byte_width: usize,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer(cbuffer {byte_width}B): {e}"))?;
    buffer.ok_or_else(|| "CreateBuffer(cbuffer) returned null".to_owned())
}

pub(super) fn create_raw_buffer(
    device: &ID3D11Device,
    byte_width: usize,
    with_srv: bool,
    initial_zero: bool,
) -> Result<RawBuffer, String> {
    let bind_flags = if with_srv {
        (D3D11_BIND_UNORDERED_ACCESS.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32
    } else {
        D3D11_BIND_UNORDERED_ACCESS.0 as u32
    };
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32,
        StructureByteStride: 0,
    };
    let zero_bytes;
    let init_data;
    let initial_ptr = if initial_zero {
        zero_bytes = vec![0u8; byte_width];
        init_data = D3D11_SUBRESOURCE_DATA {
            pSysMem: zero_bytes.as_ptr().cast::<c_void>(),
            SysMemPitch: 0,
            SysMemSlicePitch: 0,
        };
        Some(&init_data as *const D3D11_SUBRESOURCE_DATA)
    } else {
        None
    };

    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, initial_ptr, Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer(raw {byte_width}B): {e}"))?;
    let buffer = buffer.ok_or_else(|| "CreateBuffer(raw) returned null".to_owned())?;

    let elements = raw_buffer_elements(byte_width);
    let uav_desc = D3D11_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
        Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
            Buffer: D3D11_BUFFER_UAV {
                FirstElement: 0,
                NumElements: elements,
                Flags: D3D11_BUFFER_UAV_FLAG_RAW.0 as u32,
            },
        },
    };
    let mut uav = None;
    unsafe { device.CreateUnorderedAccessView(&buffer, Some(&uav_desc), Some(&mut uav)) }
        .map_err(|e| format!("CreateUnorderedAccessView({byte_width}B): {e}"))?;
    let uav = uav.ok_or_else(|| "CreateUnorderedAccessView returned null".to_owned())?;

    let srv = if with_srv {
        let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D11_SRV_DIMENSION_BUFFEREX,
            Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                BufferEx: D3D11_BUFFEREX_SRV {
                    FirstElement: 0,
                    NumElements: elements,
                    Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0 as u32,
                },
            },
        };
        let mut view = None;
        unsafe { device.CreateShaderResourceView(&buffer, Some(&srv_desc), Some(&mut view)) }
            .map_err(|e| format!("CreateShaderResourceView({byte_width}B): {e}"))?;
        Some(view.ok_or_else(|| "CreateShaderResourceView returned null".to_owned())?)
    } else {
        None
    };

    Ok(RawBuffer { buffer, uav, srv })
}

pub(super) fn create_dynamic_raw_srv_buffer(
    device: &ID3D11Device,
    byte_width: usize,
    label: &str,
) -> Result<(ID3D11Buffer, ID3D11ShaderResourceView), String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer({label} {byte_width}B): {e}"))?;
    let buffer = buffer.ok_or_else(|| format!("CreateBuffer({label}) returned null"))?;

    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D11_SRV_DIMENSION_BUFFEREX,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            BufferEx: D3D11_BUFFEREX_SRV {
                FirstElement: 0,
                NumElements: raw_buffer_elements(byte_width),
                Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0 as u32,
            },
        },
    };
    let mut srv = None;
    unsafe { device.CreateShaderResourceView(&buffer, Some(&srv_desc), Some(&mut srv)) }
        .map_err(|e| format!("CreateShaderResourceView({label}): {e}"))?;
    let srv = srv.ok_or_else(|| format!("CreateShaderResourceView({label}) returned null"))?;
    Ok((buffer, srv))
}

pub(super) fn create_dynamic_index_buffer(
    device: &ID3D11Device,
    byte_width: usize,
    label: &str,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_INDEX_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer({label} {byte_width}B): {e}"))?;
    buffer.ok_or_else(|| format!("CreateBuffer({label}) returned null"))
}

pub(super) fn create_staging_buffer(
    device: &ID3D11Device,
    byte_width: usize,
    label: &str,
) -> Result<ID3D11Buffer, String> {
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut buffer)) }
        .map_err(|e| format!("CreateBuffer({label}): {e}"))?;
    buffer.ok_or_else(|| format!("CreateBuffer({label}) returned null"))
}

pub(super) fn create_bgra_atlas(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    width: usize,
    height: usize,
    compressed: &[u8],
    mip_levels: u32,
    label: &str,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView), String> {
    if mip_levels == 0 || mip_levels > max_mip_levels(width, height) {
        return Err(format!(
            "invalid mip level count {mip_levels} for {label} atlas ({width}x{height})"
        ));
    }
    let byte_len = bgra_atlas_bytes(width, height);
    let row_pitch = bgra_row_pitch(width);
    let pixels = atlas::decompress(compressed, byte_len);

    let generated_mips = mip_levels > 1;
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width as u32,
        Height: height as u32,
        MipLevels: mip_levels,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if generated_mips {
            D3D11_USAGE_DEFAULT
        } else {
            D3D11_USAGE_IMMUTABLE
        },
        BindFlags: if generated_mips {
            (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32
        } else {
            D3D11_BIND_SHADER_RESOURCE.0 as u32
        },
        CPUAccessFlags: 0,
        MiscFlags: if generated_mips {
            D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32
        } else {
            0
        },
    };

    let init_data = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast::<c_void>(),
        SysMemPitch: row_pitch,
        SysMemSlicePitch: byte_len as u32,
    };
    let initial_ptr = if generated_mips {
        None
    } else {
        Some(&init_data as *const D3D11_SUBRESOURCE_DATA)
    };

    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, initial_ptr, Some(&mut texture)) }
        .map_err(|e| format!("CreateTexture2D({label} atlas): {e}"))?;
    let texture = texture.ok_or_else(|| format!("CreateTexture2D({label} atlas) returned null"))?;

    if generated_mips {
        // SAFETY: `pixels` holds one full `width * height * 4` BGRA8 mip-0 image.
        unsafe {
            context.UpdateSubresource(
                &texture,
                0,
                None,
                pixels.as_ptr().cast::<c_void>(),
                row_pitch,
                byte_len as u32,
            );
        }
    }

    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: mip_levels,
            },
        },
    };
    let mut srv = None;
    unsafe { device.CreateShaderResourceView(&texture, Some(&srv_desc), Some(&mut srv)) }
        .map_err(|e| format!("CreateShaderResourceView({label} atlas): {e}"))?;
    let srv =
        srv.ok_or_else(|| format!("CreateShaderResourceView({label} atlas) returned null"))?;

    if generated_mips {
        unsafe { context.GenerateMips(&srv) };
    }
    Ok((texture, srv))
}

/// Something to draw to, then to draw from.
pub(super) fn create_bgra_target(
    device: &ID3D11Device,
    [width, height]: [u32; 2],
    label: &str,
) -> Result<(ID3D11RenderTargetView, ID3D11ShaderResourceView), String> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let (mut texture, mut rtv, mut srv) = (None, None, None);
    let failed = |what: &str| format!("{what}({label} target) failed");
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .map_err(|e| format!("{}: {e}", failed("CreateTexture2D")))?;
    let texture = texture.ok_or_else(|| failed("CreateTexture2D"))?;
    unsafe { device.CreateRenderTargetView(&texture, None, Some(&mut rtv)) }
        .map_err(|e| format!("{}: {e}", failed("CreateRenderTargetView")))?;
    unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut srv)) }
        .map_err(|e| format!("{}: {e}", failed("CreateShaderResourceView")))?;
    Ok((
        rtv.ok_or_else(|| failed("CreateRenderTargetView"))?,
        srv.ok_or_else(|| failed("CreateShaderResourceView"))?,
    ))
}

fn create_crystal_atlas(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView), String> {
    const SLICE_BYTES: usize = FLAKE_SIDE * FLAKE_SIDE * 4;
    let mips = mip_levels(FLAKE_SIDE);

    // `D3D11_RESOURCE_MISC_GENERATE_MIPS` requires both SRV and RTV bind flags.
    let desc = D3D11_TEXTURE2D_DESC {
        Width: FLAKE_SIDE as u32,
        Height: FLAKE_SIDE as u32,
        MipLevels: mips,
        ArraySize: FLAKE_SLICES as u32,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
    };
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .map_err(|e| format!("CreateTexture2D(crystal atlas): {e}"))?;
    let texture =
        texture.ok_or_else(|| "CreateTexture2D(crystal atlas) returned null".to_owned())?;

    let layers = atlas::decompress(FLAKE_ATLAS_DEFLATE, FLAKE_SLICES * SLICE_BYTES);
    let row_pitch = (FLAKE_SIDE * 4) as u32;
    for (slice, pixels) in layers.chunks_exact(SLICE_BYTES).enumerate() {
        let subresource = subresource_index(0, slice as u32, mips);
        // SAFETY: `pixels` holds one full `FLAKE_SIDE * FLAKE_SIDE * 4` RGBA8 base slice.
        unsafe {
            context.UpdateSubresource(
                &texture,
                subresource,
                None,
                pixels.as_ptr().cast::<c_void>(),
                row_pitch,
                SLICE_BYTES as u32,
            );
        }
    }

    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2DARRAY,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2DArray: D3D11_TEX2D_ARRAY_SRV {
                MostDetailedMip: 0,
                MipLevels: mips,
                FirstArraySlice: 0,
                ArraySize: FLAKE_SLICES as u32,
            },
        },
    };
    let mut srv = None;
    unsafe { device.CreateShaderResourceView(&texture, Some(&srv_desc), Some(&mut srv)) }
        .map_err(|e| format!("CreateShaderResourceView(crystal atlas): {e}"))?;
    let srv =
        srv.ok_or_else(|| "CreateShaderResourceView(crystal atlas) returned null".to_owned())?;

    unsafe { context.GenerateMips(&srv) };
    Ok((texture, srv))
}

fn create_linear_sampler(device: &ID3D11Device) -> Result<ID3D11SamplerState, String> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        MipLODBias: 0.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        BorderColor: [0.0; 4],
        MinLOD: 0.0,
        MaxLOD: D3D11_FLOAT32_MAX,
    };
    let mut sampler = None;
    unsafe { device.CreateSamplerState(&desc, Some(&mut sampler)) }
        .map_err(|e| format!("CreateSamplerState: {e}"))?;
    sampler.ok_or_else(|| "CreateSamplerState returned null".to_owned())
}

pub(super) fn create_blend(
    device: &ID3D11Device,
    source: D3D11_BLEND,
) -> Result<ID3D11BlendState, String> {
    let mut desc = D3D11_BLEND_DESC {
        AlphaToCoverageEnable: false.into(),
        IndependentBlendEnable: false.into(),
        RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC::default(); 8],
    };
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: source,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: source,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    let mut state = None;
    unsafe { device.CreateBlendState(&desc, Some(&mut state)) }
        .map_err(|e| format!("CreateBlendState: {e}"))?;
    state.ok_or_else(|| "CreateBlendState returned null".to_owned())
}

pub(super) fn create_rasterizer(device: &ID3D11Device) -> Result<ID3D11RasterizerState, String> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_NONE,
        FrontCounterClockwise: false.into(),
        DepthBias: 0,
        DepthBiasClamp: 0.0,
        SlopeScaledDepthBias: 0.0,
        DepthClipEnable: true.into(),
        ScissorEnable: false.into(),
        MultisampleEnable: false.into(),
        AntialiasedLineEnable: false.into(),
    };
    let mut state = None;
    unsafe { device.CreateRasterizerState(&desc, Some(&mut state)) }
        .map_err(|e| format!("CreateRasterizerState: {e}"))?;
    state.ok_or_else(|| "CreateRasterizerState returned null".to_owned())
}

pub(super) fn create_no_depth(device: &ID3D11Device) -> Result<ID3D11DepthStencilState, String> {
    let keep = D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D11_STENCIL_OP_KEEP,
        StencilPassOp: D3D11_STENCIL_OP_KEEP,
        StencilFunc: D3D11_COMPARISON_ALWAYS,
    };
    let desc = D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: false.into(),
        DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
        DepthFunc: D3D11_COMPARISON_ALWAYS,
        StencilEnable: false.into(),
        StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8,
        StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8,
        FrontFace: keep,
        BackFace: keep,
    };
    let mut state = None;
    unsafe { device.CreateDepthStencilState(&desc, Some(&mut state)) }
        .map_err(|e| format!("CreateDepthStencilState: {e}"))?;
    state.ok_or_else(|| "CreateDepthStencilState returned null".to_owned())
}

#[cfg(test)]
pub(super) mod test_support {
    use std::ffi::c_void;

    use effects_render::COLS;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SUBRESOURCE_DATA,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Buffer, ID3D11Device,
        ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

    pub(crate) use crate::gpu::test_support::create_warp_device;

    pub(crate) fn create_offscreen_target(
        device: &ID3D11Device,
        width: u32,
        height: u32,
    ) -> (ID3D11Texture2D, ID3D11RenderTargetView, ID3D11Texture2D) {
        let rt_desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut target = None;
        unsafe { device.CreateTexture2D(&rt_desc, None, Some(&mut target)) }
            .expect("create offscreen render target");
        let target = target.unwrap();

        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&target, None, Some(&mut rtv)) }
            .expect("create RTV");
        let rtv = rtv.unwrap();

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..rt_desc
        };
        let mut staging = None;
        unsafe { device.CreateTexture2D(&staging_desc, None, Some(&mut staging)) }
            .expect("create staging texture");
        (target, rtv, staging.unwrap())
    }

    pub(crate) fn create_seed_pile_buffer(
        device: &ID3D11Device,
        height_units: u32,
    ) -> ID3D11Buffer {
        let seed_data = [height_units; COLS];
        let seed_desc = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(&seed_data) as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: seed_data.as_ptr().cast::<c_void>(),
            SysMemPitch: 0,
            SysMemSlicePitch: 0,
        };
        let mut seed_buf = None;
        unsafe { device.CreateBuffer(&seed_desc, Some(&init), Some(&mut seed_buf)) }
            .expect("create seed pile buffer");
        seed_buf.unwrap()
    }

    pub(crate) fn readback_bgra(
        context: &ID3D11DeviceContext,
        target: &ID3D11Texture2D,
        staging: &ID3D11Texture2D,
        width: usize,
        height: usize,
    ) -> Vec<u8> {
        unsafe { context.CopyResource(staging, target) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe { context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
            .expect("map staging texture");
        let mut pixels = Vec::with_capacity(width * height * 4);
        let row_bytes = width * 4;
        for row in 0..height {
            let src = unsafe {
                std::slice::from_raw_parts(
                    mapped
                        .pData
                        .cast::<u8>()
                        .add(row * mapped.RowPitch as usize),
                    row_bytes,
                )
            };
            pixels.extend_from_slice(src);
        }
        unsafe { context.Unmap(staging, 0) };
        pixels
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use effects_core::{DENSITIES, FlakeMode, FlakeSize, Rect, Window};
    use effects_render::Snow;

    use super::test_support::{
        create_offscreen_target, create_seed_pile_buffer, create_warp_device, readback_bgra,
    };
    use super::*;

    #[test]
    fn warp_renders_non_empty_premultiplied_snow_frame() {
        const WIDTH: u32 = 256;
        const HEIGHT: u32 = 128;

        let (device, context, _debug) = create_warp_device();
        let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[2].1, 30.0);
        snow.set_flakes(FlakeMode::Rich, FlakeSize::Medium);
        let windows = [Window {
            id: 1,
            frame: Rect::new(32.0, 48.0, 192.0, 64.0),
            seen: 0.0,
        }];

        for _ in 0..12 {
            let params = *snow.step(&windows, &[]);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
        }

        let pixels = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
        assert!(
            pixels.iter().any(|&b| b != 0),
            "WARP rendered an empty image"
        );
        let (translucent, over) = effects_render::premultiplied_check(&pixels);
        assert!(translucent > 0, "expected antialiased translucent pixels");
        assert_eq!(
            over, 0,
            "found {over} non-premultiplied pixels out of {translucent}"
        );
    }

    #[test]
    fn warp_scoop_readback_reports_non_zero_area() {
        const WIDTH: u32 = 256;
        const HEIGHT: u32 = 128;

        let (device, context, _debug) = create_warp_device();
        let (_target, rtv, _staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

        // Seed one floor pile slot with 6 pt of snow (6 * 256 fixed-point units).
        let seed_buf = create_seed_pile_buffer(&device, 6 * 256);

        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        snow.set_objects(std::iter::empty(), Some([40.0, 140.0]));
        let params = *snow.step(&[], &[]);
        let copies = [PileCopy {
            source: &seed_buf,
            src_slot: 0,
            dst_slot: 0,
        }];
        assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &copies));
        unsafe { context.Flush() };

        let mut units = None;
        for _ in 0..500 {
            if let Some(delta) = scene.try_scooped() {
                units = Some(delta);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let units = units.expect("WARP scoop readback did not complete");
        assert!(
            effects_render::scooped_area(units) > 0.0,
            "expected positive scooped area, got {units} units"
        );
        assert_eq!(scene.try_scooped(), Some(0));
    }

    #[test]
    fn warp_peak_readback_tracks_active_heap_and_stays_idle_at_zero() {
        const WIDTH: u32 = 256;
        const HEIGHT: u32 = 128;

        let (device, context, _debug) = create_warp_device();
        let (_target, rtv, _staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        let idle = *snow.step(&[], &[]);
        assert!(scene.render(&rtv, WIDTH, HEIGHT, &idle, &[]));
        unsafe { context.Flush() };
        assert_eq!(scene.try_peaks(), None);

        // Two-row buffer so the packed 2x copy reads valid zeros for the slope row.
        let mut packed_data = vec![0u32; 2 * SLOTS * effects_render::COLS];
        packed_data[..effects_render::COLS].fill(30 * 256);
        let seed_desc = D3D11_BUFFER_DESC {
            ByteWidth: (packed_data.len() * size_of::<u32>()) as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        let init = D3D11_SUBRESOURCE_DATA {
            pSysMem: packed_data.as_ptr().cast::<c_void>(),
            SysMemPitch: 0,
            SysMemSlicePitch: 0,
        };
        let mut seed_buf = None;
        unsafe { device.CreateBuffer(&seed_desc, Some(&init), Some(&mut seed_buf)) }
            .expect("create packed seed buffer");
        let seed_buf = seed_buf.unwrap();

        let mut active = idle;
        active.heap[0][0] = 20.0;
        scene.set_heap_generation(7);
        let copies = [PileCopy {
            source: &seed_buf,
            src_slot: 0,
            dst_slot: 0,
        }];
        assert!(scene.render(&rtv, WIDTH, HEIGHT, &active, &copies));
        unsafe { context.Flush() };

        let mut got = None;
        for _ in 0..500 {
            if let Some(read) = scene.try_peaks() {
                got = Some(read);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (peaks, generation) = got.expect("WARP peak readback did not complete");
        assert_eq!(generation, 7);
        assert_eq!(peaks[0], 30 * 256);
        assert!(peaks[1..].iter().all(|&p| p == 0));
        assert_eq!(scene.try_peaks(), None);
    }

    #[test]
    fn warp_scene_gpu_timer_stays_lazy_when_off_and_records_when_measured() {
        const WIDTH: u32 = 128;
        const HEIGHT: u32 = 64;

        let (device, context, _debug) = create_warp_device();
        let (_target, rtv, _staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
        let params = *snow.step(&[], &[]);
        assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
        assert!(
            !scene.has_gpu_timer(),
            "timer must stay unallocated off-measurement"
        );
        assert_eq!(scene.poll_gpu_time(), timer::PollSummary::default());

        let before = crate::stats::COUNTERS.snapshot();
        for _ in 0..4 {
            let params = *snow.step(&[], &[]);
            assert!(scene.render_measured(&rtv, WIDTH, HEIGHT, &params, &[]));
        }
        assert!(scene.has_gpu_timer());
        unsafe { context.Flush() };

        let mut drained = timer::PollSummary::default();
        for _ in 0..500 {
            let s = scene.poll_gpu_time();
            drained.gpu_ns += s.gpu_ns;
            drained.gpu_frames += s.gpu_frames;
            drained.disjoint += s.disjoint;
            if drained.gpu_frames + drained.disjoint > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            drained.gpu_frames + drained.disjoint > 0,
            "no timing came back"
        );
        assert_eq!(drained.gpu_ns > 0, drained.gpu_frames > 0);
        let after = crate::stats::COUNTERS.snapshot();
        assert!(
            after.gpu_frames >= before.gpu_frames + drained.gpu_frames,
            "expected COUNTERS.gpu_frames to record measured frames"
        );
    }

    #[test]
    fn warp_drops_every_wide_pile_that_falls_in_one_frame() {
        const WIDTH: u32 = 2100;
        const HEIGHT: u32 = 1500;
        const COUNT: u32 = effects_render::DOCK as u32 - 1;

        let (device, context, _debug) = create_warp_device();
        let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");
        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        let top = |id: u32| 100 * id;
        let windows: Vec<Window> = (1..=COUNT)
            .map(|id| Window {
                id,
                frame: Rect::new(20.0, f64::from(top(id)), 2048.0, 80.0),
                seen: 0.0,
            })
            .collect();

        for w in &windows {
            snow.adopt(w.id);
        }
        let first = *snow.step(&windows, &[]);
        let seed = create_seed_pile_buffer(&device, 4 * 256);
        let copies: Vec<_> = snow
            .adopted()
            .iter()
            .map(|&(_, slot)| (seed.clone(), 0usize, slot))
            .collect();
        assert_eq!(copies.len(), COUNT as usize);
        assert!(PileCopy::with_ledger(&copies, |copies| {
            scene.render(&rtv, WIDTH, HEIGHT, &first, copies)
        }));
        snow.set_clean_windows(true);
        for _ in 0..6 {
            let falling = *snow.step(&windows, &[]);
            assert_eq!(falling.debris, COUNT * effects_render::COLS as u32);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &falling, &[]));
        }

        let pixels = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
        for id in 1..=COUNT {
            // Only what is on its way down lies below a window's edge.
            let below = (top(id) + 5) as usize * WIDTH as usize * 4;
            let lit = pixels[below..][..60 * WIDTH as usize * 4]
                .chunks_exact(4)
                .filter(|p| p[3] > 60)
                .count();
            assert!(lit > 500, "window {id} drops {lit} px");
        }
    }

    #[test]
    fn warp_compute_only_resume_seeds_replays_copies_and_scoops_without_drawing() {
        const WIDTH: u32 = 256;
        const HEIGHT: u32 = 160;

        let (device, context, _debug) = create_warp_device();
        let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
        let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

        // Paint a sentinel colour into the render target; compute-only `resume` must leave it
        // untouched.
        let sentinel = [0.25, 0.5, 0.75, 1.0];
        unsafe { context.ClearRenderTargetView(&rtv, &sentinel) };
        let before_sentinel =
            readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);

        // First-step compute-only resume seeds particles/heights and flips the ping-pong slot.
        let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        let seed_buf = create_seed_pile_buffer(&device, 4 * 256);
        let first = *snow.step(&[], &[]);
        let first_copies = [(seed_buf.clone(), 0usize, 0usize)];
        assert_eq!(scene.current_slot(), 0);
        assert!(PileCopy::with_ledger(&first_copies, |copies| {
            scene.resume(&first, copies)
        }));
        assert_eq!(scene.current_slot(), 1);
        assert_eq!(
            readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize),
            before_sentinel,
            "compute-only resume must not touch the render target"
        );

        // Mid-session compute-only resume with an adopted window pile copy and floor scoop,
        // immediately followed by a live `render` in the same tick.
        let windows = [Window {
            id: 7,
            frame: Rect::new(32.0, 52.0, 192.0, 72.0),
            seen: 0.0,
        }];
        snow.adopt(7);
        snow.set_objects(std::iter::empty(), Some([40.0, 140.0]));
        let deferred = *snow.step(&windows, &[]);
        let win_slot = snow.adopted()[0].1;
        let retry_copies = [(seed_buf, 0usize, win_slot)];
        assert!(PileCopy::with_ledger(&retry_copies, |copies| {
            scene.resume(&deferred, copies)
        }));
        assert_eq!(scene.current_slot(), 0);

        snow.set_objects(std::iter::empty(), None);
        let live = *snow.step(&windows, &[]);
        assert!(scene.render(&rtv, WIDTH, HEIGHT, &live, &[]));
        assert_eq!(scene.current_slot(), 1);
        unsafe { context.Flush() };

        let mut scooped = None;
        for _ in 0..500 {
            if let Some(delta) = scene.try_scooped() {
                scooped = Some(delta);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            scooped.expect("WARP scoop readback after resume") > 0,
            "expected resume to preserve scoop readback"
        );
        assert_eq!(scene.try_scooped(), Some(0));

        let pixels = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
        let (_, over) = effects_render::premultiplied_check(&pixels);
        assert_eq!(
            over, 0,
            "found non-premultiplied pixels after resume+render"
        );
        assert!(
            pixels[(50 * WIDTH as usize + 128) * 4 + 3] > 0,
            "missing copied window pile after compute-only resume"
        );
    }
}
