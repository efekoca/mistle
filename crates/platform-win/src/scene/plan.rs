//! Host-built D3D11 snow scene arithmetic, bind plans and non-blocking readback state.

use std::collections::BTreeSet;
use std::fmt;

use effects_core::retry::{RetryBackoff, now_ns};
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, PEAK_BYTES, PEAKS_OFFSET, Params, SLOTS,
    WORKGROUP, has_heap,
};

use crate::shaders::{self, EntryPoint, PARAMS_WGSL_BYTES, RegisterClass, Stage};

pub const PARTICLE_BUFFER_BYTES: usize = (MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES;
pub const HEIGHT_BUFFER_BYTES: usize = BED_SIZE * size_of::<u32>();
pub const TRACK_BUFFER_BYTES: usize = SLOTS * COLS * size_of::<u32>();
pub const SCOOPED_BUFFER_BYTES: usize = size_of::<u32>();
pub const PEAK_BUFFER_BYTES: usize = PEAK_BYTES;
pub const PILE_SLOT_BYTES: usize = COLS * size_of::<u32>();
pub const PARAMS_BUFFER_BYTES: usize = size_of::<Params>();
pub const DRAW_BASE_BYTES: usize = size_of::<DrawBase>();

/// Explicit base-instance uniform for D3D11 vertex shaders that rely on Metal's `baseInstance`.
///
/// D3D11 `SV_InstanceID` starts at zero regardless of `StartInstanceLocation`, so shaders that
/// draw non-zero instance sub-ranges add `base_instance` in HLSL.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawBase {
    pub base_instance: u32,
    pub _pad: [u32; 3],
}

impl DrawBase {
    pub const fn new(base_instance: u32) -> Self {
        Self {
            base_instance,
            _pad: [0; 3],
        }
    }
}

/// Number of 4-byte staging buffers kept in flight for non-blocking `scooped` readback.
pub const SCOOP_RING: usize = 4;
/// Number of 64-byte staging buffers kept in flight for non-blocking peak-height readback.
pub const PEAK_RING: usize = 4;

/// Stack-array capacities for hot-path D3D11 binding (zero per-frame heap allocation).
pub const MAX_CBV_SLOTS: usize = 4;
pub const MAX_SRV_SLOTS: usize = 8;
pub const MAX_UAV_SLOTS: usize = 8;
pub const MAX_SAMPLER_SLOTS: usize = 4;

/// Compile-time check that `Params` satisfies D3D11 constant-buffer and WGSL layout rules.
pub const fn assert_params_layout() {
    const {
        assert!(PARAMS_BUFFER_BYTES == PARAMS_WGSL_BYTES);
        assert!(PARAMS_BUFFER_BYTES % 16 == 0);
        assert!(PARAMS_BUFFER_BYTES <= 65_536);
        assert!(size_of::<effects_render::Surface>() % 16 == 0);
        assert!(DRAW_BASE_BYTES == 16);
    }
}

/// Number of 32-bit raw (`R32_TYPELESS`) elements in a `ByteAddressBuffer`.
pub const fn raw_buffer_elements(byte_width: usize) -> u32 {
    assert!(byte_width % 4 == 0);
    (byte_width / 4) as u32
}

/// Number of 1D compute workgroups needed to cover `threads` invocations.
pub const fn dispatch_groups(threads: usize) -> u32 {
    threads.div_ceil(WORKGROUP) as u32
}

/// Invocations needed to seed particles, heights, relaxed heights and tracks.
pub const fn init_threads() -> usize {
    let particles = MAX_PARTICLES + DEBRIS;
    if particles > BED_SIZE {
        particles
    } else {
        BED_SIZE
    }
}

/// Invocations needed to relax every accumulation slot and column.
pub const fn relax_threads() -> usize {
    SLOTS * COLS
}

/// Active flake and clump particle count for a frame.
pub const fn active_particles(params: &Params) -> usize {
    params.count as usize + params.debris as usize
}

/// Byte box `(src_left, src_right, dst_offset)` for copying one pile slot between height buffers.
pub const fn pile_copy_range(src_slot: usize, dst_slot: usize) -> Option<(u32, u32, u32)> {
    if src_slot >= SLOTS || dst_slot >= SLOTS {
        return None;
    }
    let src_left = (src_slot * PILE_SLOT_BYTES) as u32;
    let src_right = src_left + PILE_SLOT_BYTES as u32;
    let dst_offset = (dst_slot * PILE_SLOT_BYTES) as u32;
    Some((src_left, src_right, dst_offset))
}

/// Byte box `(src_left, src_right)` for copying per-slot peak heights from a height buffer.
pub const fn peak_copy_range() -> (u32, u32) {
    let left = (PEAKS_OFFSET * size_of::<u32>()) as u32;
    (left, left + PEAK_BUFFER_BYTES as u32)
}

/// Full mip-chain length for a square power-of-two texture (`side >= 1`).
pub const fn mip_levels(side: usize) -> u32 {
    assert!(side > 0 && side.is_power_of_two());
    side.ilog2() + 1
}

/// Full mip-chain length for an arbitrary 2D texture (`width >= 1`, `height >= 1`).
pub const fn max_mip_levels(width: usize, height: usize) -> u32 {
    assert!(width > 0 && height > 0);
    let side = if width > height { width } else { height };
    side.ilog2() + 1
}

/// Byte size of one tightly packed `B8G8R8A8_UNORM` mip-0 sprite atlas.
pub const fn bgra_atlas_bytes(width: usize, height: usize) -> usize {
    assert!(width > 0 && height > 0);
    width * height * 4
}

/// Byte pitch of one tightly packed `B8G8R8A8_UNORM` atlas row.
pub const fn bgra_row_pitch(width: usize) -> u32 {
    assert!(width > 0);
    (width * 4) as u32
}

/// Matches `D3D11CalcSubresource(mip, array_slice, mip_levels)`.
pub const fn subresource_index(mip: u32, array_slice: u32, mip_levels: u32) -> u32 {
    mip + array_slice * mip_levels
}

/// Logical GPU resources owned by the core snow scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceId {
    Params,
    DrawBase,
    Particles,
    /// `heights[next]`: incoming piles and flake landings for the current frame.
    HeightsCurrent,
    /// `heights[1 - next]`: relaxed output read by the draw pass and next frame's compute pass.
    HeightsRelaxed,
    Scooped,
    Tracks,
    CrystalAtlas,
    CrystalSampler,
}

impl ResourceId {
    /// Whether this resource supports being bound in `class`.
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Params | Self::DrawBase => matches!(class, RegisterClass::Cbv),
            Self::Particles | Self::HeightsCurrent | Self::HeightsRelaxed | Self::Tracks => {
                matches!(class, RegisterClass::Srv | RegisterClass::Uav)
            }
            Self::Scooped => matches!(class, RegisterClass::Uav),
            Self::CrystalAtlas => matches!(class, RegisterClass::Srv),
            Self::CrystalSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by core snow shaders to its logical scene resource.
pub const fn core_resource(group: u32, binding: u32) -> Option<ResourceId> {
    match (group, binding) {
        (0, 0) => Some(ResourceId::Params),
        (0, 1) | (0, 4) => Some(ResourceId::Particles),
        (0, 2) => Some(ResourceId::HeightsCurrent),
        (0, 3) | (0, 5) => Some(ResourceId::HeightsRelaxed),
        (0, 6) => Some(ResourceId::Scooped),
        (0, 10) | (0, 11) => Some(ResourceId::Tracks),
        (1, 2) => Some(ResourceId::CrystalAtlas),
        (1, 3) => Some(ResourceId::CrystalSampler),
        _ => None,
    }
}

/// One register assignment derived from the build-time shader reflection table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotBinding<R = ResourceId> {
    pub register: u32,
    pub resource: R,
}

/// Table-driven register bindings for one shader entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageBindings<R = ResourceId> {
    pub cbvs: Vec<SlotBinding<R>>,
    pub srvs: Vec<SlotBinding<R>>,
    pub uavs: Vec<SlotBinding<R>>,
    pub samplers: Vec<SlotBinding<R>>,
}

impl<R> StageBindings<R> {
    pub fn cbv_slots(&self) -> usize {
        slot_count(&self.cbvs)
    }

    pub fn srv_slots(&self) -> usize {
        slot_count(&self.srvs)
    }

    pub fn uav_slots(&self) -> usize {
        slot_count(&self.uavs)
    }

    pub fn sampler_slots(&self) -> usize {
        slot_count(&self.samplers)
    }
}

fn slot_count<R>(bindings: &[SlotBinding<R>]) -> usize {
    bindings
        .iter()
        .map(|b| b.register as usize + 1)
        .max()
        .unwrap_or(0)
}

/// Builds register bindings for `entry` using the generated shader reflection table.
/// Future pass submodules can reuse this helper with their own resource enum.
pub fn build_stage_bindings<R: Copy + Eq + fmt::Debug>(
    entry: &EntryPoint,
    resolve: impl Fn(u32, u32, RegisterClass) -> Option<R>,
) -> Result<StageBindings<R>, String> {
    let mut cbvs: Vec<SlotBinding<R>> = Vec::new();
    let mut srvs: Vec<SlotBinding<R>> = Vec::new();
    let mut uavs: Vec<SlotBinding<R>> = Vec::new();
    let mut samplers: Vec<SlotBinding<R>> = Vec::new();

    for b in entry.bindings {
        let resource = resolve(b.group, b.binding, b.class).ok_or_else(|| {
            format!(
                "unmapped binding ({}, {}) [{:?} {}] in {}",
                b.group, b.binding, b.class, b.register, entry.wgsl_name
            )
        })?;
        let slot = SlotBinding {
            register: b.register,
            resource,
        };
        let target = match b.class {
            RegisterClass::Cbv => &mut cbvs,
            RegisterClass::Srv => &mut srvs,
            RegisterClass::Uav => &mut uavs,
            RegisterClass::Sampler => &mut samplers,
        };
        if target
            .iter()
            .any(|existing| existing.register == b.register)
        {
            return Err(format!(
                "duplicate register {}{} in {}",
                b.class.prefix(),
                b.register,
                entry.wgsl_name
            ));
        }
        target.push(slot);
    }

    // D3D11 forbids binding the same resource to two UAV slots or as both UAV and SRV.
    for (i, a) in uavs.iter().enumerate() {
        if uavs[i + 1..].iter().any(|b| b.resource == a.resource) {
            return Err(format!(
                "resource {:?} bound to multiple UAV slots in {}",
                a.resource, entry.wgsl_name
            ));
        }
        if srvs.iter().any(|s| s.resource == a.resource) {
            return Err(format!(
                "resource {:?} bound as both UAV and SRV in {}",
                a.resource, entry.wgsl_name
            ));
        }
    }

    let bindings = StageBindings {
        cbvs,
        srvs,
        uavs,
        samplers,
    };
    if bindings.cbv_slots() > MAX_CBV_SLOTS
        || bindings.srv_slots() > MAX_SRV_SLOTS
        || bindings.uav_slots() > MAX_UAV_SLOTS
        || bindings.sampler_slots() > MAX_SAMPLER_SLOTS
    {
        return Err(format!(
            "binding slot count exceeds stack capacity in {}",
            entry.wgsl_name
        ));
    }
    Ok(bindings)
}

/// Rewrites a translated SM 5.0 vertex shader so `SV_InstanceID` includes an explicit
/// `base_instance` constant buffer bound at the next free CBV register.
pub fn inject_base_instance_hlsl(entry: &EntryPoint) -> Result<(u32, String), String> {
    if entry.stage != Stage::Vertex {
        return Err(format!(
            "base-instance injection requires a vertex shader, got {:?} for {}",
            entry.stage, entry.wgsl_name
        ));
    }
    let reg = entry
        .bindings
        .iter()
        .filter(|b| b.class == RegisterClass::Cbv)
        .map(|b| b.register + 1)
        .max()
        .unwrap_or(0);
    if reg as usize >= MAX_CBV_SLOTS {
        return Err(format!(
            "base-instance register b{reg} exceeds stack CBV capacity in {}",
            entry.wgsl_name
        ));
    }
    if entry.source.contains("mistle_draw_base") || entry.source.contains("mistle_raw_instance_id")
    {
        return Err(format!(
            "shader {} already declares base-instance helpers",
            entry.wgsl_name
        ));
    }

    let sig_needle = format!(" {}(", entry.hlsl_name);
    let sig_start = entry.source.find(&sig_needle).ok_or_else(|| {
        format!(
            "entry point signature {} not found in {}",
            entry.hlsl_name, entry.wgsl_name
        )
    })?;
    let params_open = sig_start + sig_needle.len();
    let params_rel_close = entry.source[params_open..].find(')').ok_or_else(|| {
        format!(
            "unterminated parameter list in {} ({})",
            entry.hlsl_name, entry.wgsl_name
        )
    })?;
    let params_close = params_open + params_rel_close;
    let params_str = &entry.source[params_open..params_close];

    let semantic = ": SV_InstanceID";
    let sem_rel = params_str.find(semantic).ok_or_else(|| {
        format!(
            "SV_InstanceID parameter not found in {} ({})",
            entry.hlsl_name, entry.wgsl_name
        )
    })?;
    let before_sem = params_str[..sem_rel].trim_end();
    let ident_len = before_sem
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    if ident_len == 0 {
        return Err(format!(
            "missing SV_InstanceID identifier in {}",
            entry.wgsl_name
        ));
    }
    let ident_rel_start = before_sem.len() - ident_len;
    let ident = &before_sem[ident_rel_start..];
    let before_ident = before_sem[..ident_rel_start].trim_end();
    if !before_ident.ends_with("uint") {
        return Err(format!(
            "unexpected SV_InstanceID parameter type before {ident} in {}",
            entry.wgsl_name
        ));
    }

    let body_rel_open = entry.source[params_close..].find('{').ok_or_else(|| {
        format!(
            "missing entry point body in {} ({})",
            entry.hlsl_name, entry.wgsl_name
        )
    })?;
    let body_open = params_close + body_rel_open;

    let ident_abs_start = params_open + ident_rel_start;
    let ident_abs_end = ident_abs_start + ident_len;
    let mut patched = String::with_capacity(entry.source.len() + 192);
    patched.push_str(&format!(
        "cbuffer mistle_draw_base : register(b{reg}) {{ uint4 mistle_draw_base_data; }}\n"
    ));
    patched.push_str(&entry.source[..ident_abs_start]);
    patched.push_str("mistle_raw_instance_id");
    patched.push_str(&entry.source[ident_abs_end..=body_open]);
    patched.push_str(&format!(
        "\n    uint {ident} = mistle_raw_instance_id + mistle_draw_base_data.x;"
    ));
    patched.push_str(&entry.source[body_open + 1..]);
    Ok((reg, patched))
}

/// Builds register bindings for a vertex shader that uses [`inject_base_instance_hlsl`], appending
/// `base_resource` at the injected CBV register.
pub fn stage_bindings_with_base_instance<R: Copy + Eq + fmt::Debug>(
    name: &str,
    expected: Stage,
    base_resource: R,
    resolve: impl Fn(u32, u32, RegisterClass) -> Option<R>,
) -> Result<StageBindings<R>, String> {
    let entry = shaders::entry_point(name).ok_or_else(|| format!("missing shader {name}"))?;
    if entry.stage != expected {
        return Err(format!(
            "shader {name} has stage {:?}, expected {expected:?}",
            entry.stage
        ));
    }
    let mut bindings = build_stage_bindings(entry, resolve)?;
    let (register, _) = inject_base_instance_hlsl(entry)?;
    if bindings.cbvs.iter().any(|b| b.register == register) {
        return Err(format!(
            "duplicate base-instance register b{register} in {name}"
        ));
    }
    bindings.cbvs.push(SlotBinding {
        register,
        resource: base_resource,
    });
    if bindings.cbv_slots() > MAX_CBV_SLOTS {
        return Err(format!(
            "binding slot count exceeds stack capacity in {name}"
        ));
    }
    Ok(bindings)
}

/// Looks up a shader entry point by WGSL name, verifies its stage, and builds its register table.
pub fn stage_bindings<R: Copy + Eq + fmt::Debug>(
    name: &str,
    expected: Stage,
    resolve: impl Fn(u32, u32, RegisterClass) -> Option<R>,
) -> Result<StageBindings<R>, String> {
    let entry = shaders::entry_point(name).ok_or_else(|| format!("missing shader {name}"))?;
    if entry.stage != expected {
        return Err(format!(
            "shader {name} has stage {:?}, expected {expected:?}",
            entry.stage
        ));
    }
    build_stage_bindings(entry, resolve)
}

/// Lazy state for an optional scene pass compiled and allocated on first use.
///
/// What the driver refuses is asked for again later, not every frame: it can compile shaders.
#[derive(Debug, Default)]
pub enum LazyPass<T> {
    #[default]
    Empty,
    Ready(T),
    Failed(RetryBackoff),
}

impl<T> LazyPass<T> {
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    pub const fn as_ref(&self) -> Option<&T> {
        match self {
            Self::Ready(pass) => Some(pass),
            Self::Empty | Self::Failed(_) => None,
        }
    }

    pub fn get_or_init(
        &mut self,
        name: &str,
        init: impl FnOnce() -> Result<T, String>,
    ) -> Option<&mut T> {
        if !self.is_ready() {
            self.try_at(now_ns(), name, init);
        }
        match self {
            Self::Ready(pass) => Some(pass),
            Self::Empty | Self::Failed(_) => None,
        }
    }

    fn try_at(&mut self, now: u64, name: &str, init: impl FnOnce() -> Result<T, String>) {
        let mut retry = match self {
            Self::Failed(retry) => *retry,
            _ => RetryBackoff::REFUSED,
        };
        if !retry.is_due(now) {
            return;
        }
        *self = init().map_or_else(
            |err| {
                eprintln!("platform-win: no {name} for now: {err}");
                retry.record_failure(now);
                Self::Failed(retry)
            },
            Self::Ready,
        );
    }
}

/// Complete bind and unbind plan for the core snow passes, built once from `shaders::ENTRY_POINTS`.
#[derive(Clone, Debug)]
pub struct CoreBindPlan {
    pub init: StageBindings,
    pub update: StageBindings,
    pub relax: StageBindings,
    pub gather: StageBindings,
    pub press_boot: StageBindings,
    pub press_paw: StageBindings,
    pub snow_vs: StageBindings,
    pub snow_fs: StageBindings,
    pub ball_vs: StageBindings,
    pub ball_fs: StageBindings,
    pub flake_vs: StageBindings,
    pub flake_fs: StageBindings,
    /// Compute UAV slots to clear between dispatches and before entering the graphics pass.
    pub compute_uav_unbind_slots: usize,
    /// Compute SRV slots to clear between dispatches and after the compute phase.
    pub compute_srv_unbind_slots: usize,
    /// Vertex SRV slots to clear after graphics before the next frame's compute passes.
    pub vs_srv_unbind_slots: usize,
    /// Pixel SRV slots to clear after graphics before the next frame's compute passes.
    pub ps_srv_unbind_slots: usize,
    /// Resources that transition between compute UAV and graphics SRV across a frame.
    pub uav_srv_transitions: Vec<ResourceId>,
}

impl CoreBindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| -> Result<StageBindings, String> {
            stage_bindings(name, expected, |g, b, class| {
                core_resource(g, b).filter(|res| res.supports(class))
            })
        };

        let init = stage("init", Stage::Compute)?;
        let update = stage("update", Stage::Compute)?;
        let relax = stage("relax", Stage::Compute)?;
        let gather = stage("gather", Stage::Compute)?;
        let press_boot = stage("press_boot", Stage::Compute)?;
        let press_paw = stage("press_paw", Stage::Compute)?;
        let snow_vs = stage("snow_vs", Stage::Vertex)?;
        let snow_fs = stage("snow_fs", Stage::Fragment)?;
        let ball_vs = stage_bindings_with_base_instance(
            "ball_vs",
            Stage::Vertex,
            ResourceId::DrawBase,
            |g, b, class| core_resource(g, b).filter(|res| res.supports(class)),
        )?;
        let ball_fs = stage("ball_fs", Stage::Fragment)?;
        let flake_vs = stage("flake_vs", Stage::Vertex)?;
        let flake_fs = stage("flake_fs", Stage::Fragment)?;

        let compute_passes = [&init, &update, &relax, &gather, &press_boot, &press_paw];
        let vs_passes = [&snow_vs, &ball_vs, &flake_vs];
        let ps_passes = [&snow_fs, &ball_fs, &flake_fs];

        let mut compute_uavs = BTreeSet::new();
        for pass in compute_passes {
            for b in &pass.uavs {
                compute_uavs.insert(b.resource);
            }
        }
        let mut graphics_srvs = BTreeSet::new();
        for pass in vs_passes.into_iter().chain(ps_passes) {
            for b in &pass.srvs {
                graphics_srvs.insert(b.resource);
            }
        }
        // `HeightsCurrent` and `HeightsRelaxed` swap physical buffers every frame, so if either
        // is read as an SRV in graphics both height slots participate in UAV<->SRV transitions.
        let height_srv = graphics_srvs.contains(&ResourceId::HeightsCurrent)
            || graphics_srvs.contains(&ResourceId::HeightsRelaxed);
        let uav_srv_transitions: Vec<ResourceId> = compute_uavs
            .iter()
            .copied()
            .filter(|res| {
                graphics_srvs.contains(res)
                    || (height_srv
                        && matches!(res, ResourceId::HeightsCurrent | ResourceId::HeightsRelaxed))
            })
            .collect();

        let compute_uav_unbind_slots = compute_passes
            .iter()
            .map(|p| p.uav_slots())
            .max()
            .unwrap_or(0);
        let compute_srv_unbind_slots = compute_passes
            .iter()
            .map(|p| p.srv_slots())
            .max()
            .unwrap_or(0);
        let vs_srv_unbind_slots = vs_passes.iter().map(|p| p.srv_slots()).max().unwrap_or(0);
        let ps_srv_unbind_slots = ps_passes.iter().map(|p| p.srv_slots()).max().unwrap_or(0);

        Ok(Self {
            init,
            update,
            relax,
            gather,
            press_boot,
            press_paw,
            snow_vs,
            snow_fs,
            ball_vs,
            ball_fs,
            flake_vs,
            flake_fs,
            compute_uav_unbind_slots,
            compute_srv_unbind_slots,
            vs_srv_unbind_slots,
            ps_srv_unbind_slots,
            uav_srv_transitions,
        })
    }
}

/// Whether this frame's simulation can increment the GPU `scooped` counter.
pub fn needs_scoop_copy(params: &Params) -> bool {
    params.scoop[0] < params.scoop[1]
        || params.dock_scoop[0] < params.dock_scoop[1]
        || (params.gather_slot < SLOTS as u32 && params.return_units == 0)
}

/// Outcome of a non-blocking `Map(..., D3D11_MAP_FLAG_DO_NOT_WAIT)` on a staging slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollRead {
    Ready(u32),
    Busy,
    Error,
}

/// Non-blocking ring state machine for copying and reading back the 4-byte GPU `scooped` counter.
#[derive(Clone, Debug)]
pub struct ScoopRing {
    slots: [Option<u64>; SCOOP_RING],
    next_seq: u64,
    latest_total: u32,
    reported_total: u32,
    missed: bool,
}

impl Default for ScoopRing {
    fn default() -> Self {
        Self::new()
    }
}

impl ScoopRing {
    pub const fn new() -> Self {
        Self {
            slots: [None; SCOOP_RING],
            next_seq: 1,
            latest_total: 0,
            reported_total: 0,
            missed: false,
        }
    }

    /// Whether the current frame should copy `scooped` into a staging slot.
    pub fn should_copy(&self, params: &Params) -> bool {
        needs_scoop_copy(params) || self.missed
    }

    /// Claims a free staging slot for a GPU `CopyResource`, or records a missed copy if all
    /// ring slots are still in flight.
    pub fn acquire_copy_slot(&mut self) -> Option<usize> {
        let Some(slot) = self.slots.iter().position(Option::is_none) else {
            self.missed = true;
            return None;
        };
        self.slots[slot] = Some(self.next_seq);
        self.next_seq += 1;
        self.missed = false;
        Some(slot)
    }

    pub fn has_pending(&self) -> bool {
        self.slots.iter().any(Option::is_some) || self.missed
    }

    fn oldest_pending(&self) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, seq)| seq.map(|s| (i, s)))
            .min_by_key(|&(_, seq)| seq)
            .map(|(i, _)| i)
    }

    /// Polls pending staging slots oldest-first without blocking.
    ///
    /// Gather treats `Some(delta)` as permission to start a pointer cut on the shared counter.
    /// Hold the cumulative delta until every copy has retired, including any missed copy.
    /// Returns `None` while waiting and `Some(0)` when idle.
    pub fn poll(&mut self, mut try_read: impl FnMut(usize) -> PollRead) -> Option<u32> {
        if !self.has_pending() {
            return Some(0);
        }
        let mut lost = false;
        while let Some(slot) = self.oldest_pending() {
            match try_read(slot) {
                PollRead::Ready(total) => {
                    self.latest_total = total;
                    lost = false;
                }
                PollRead::Busy => return None,
                PollRead::Error => lost = true,
            }
            self.slots[slot] = None;
        }
        // Copy again, or the next cut would be credited with the snow of this one.
        self.missed |= lost;
        if self.missed {
            return None;
        }
        let delta = self.latest_total.wrapping_sub(self.reported_total);
        self.reported_total = self.latest_total;
        Some(delta)
    }
}

/// Outcome of a non-blocking `Map(..., D3D11_MAP_FLAG_DO_NOT_WAIT)` on a peak staging slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeakPoll {
    Ready([u32; SLOTS]),
    Busy,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingPeak {
    seq: u64,
    generation: u64,
}

/// Non-blocking ring state machine for copying and reading back per-slot peak snow heights.
#[derive(Clone, Debug)]
pub struct PeakRing {
    slots: [Option<PendingPeak>; PEAK_RING],
    next_seq: u64,
}

impl Default for PeakRing {
    fn default() -> Self {
        Self::new()
    }
}

impl PeakRing {
    pub const fn new() -> Self {
        Self {
            slots: [None; PEAK_RING],
            next_seq: 1,
        }
    }

    pub fn should_copy(params: &Params) -> bool {
        has_heap(params)
    }

    pub fn has_pending(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    /// Claims a free staging slot for a GPU peak copy, or returns `None` if all slots are busy.
    pub fn acquire_copy_slot(&mut self, generation: u64) -> Option<usize> {
        let slot = self.slots.iter().position(Option::is_none)?;
        self.slots[slot] = Some(PendingPeak {
            seq: self.next_seq,
            generation,
        });
        self.next_seq += 1;
        Some(slot)
    }

    fn oldest_pending(&self) -> Option<(usize, PendingPeak)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.map(|pending| (i, pending)))
            .min_by_key(|&(_, pending)| pending.seq)
    }

    /// Polls pending staging slots oldest-first without blocking and returns the newest completed
    /// peak snapshot, if any.
    pub fn poll(
        &mut self,
        mut try_read: impl FnMut(usize) -> PeakPoll,
    ) -> Option<([u32; SLOTS], u64)> {
        let mut latest = None;
        while let Some((slot, pending)) = self.oldest_pending() {
            match try_read(slot) {
                PeakPoll::Ready(peaks) => {
                    self.slots[slot] = None;
                    latest = Some((peaks, pending.generation));
                }
                PeakPoll::Busy => break,
                PeakPoll::Error => {
                    self.slots[slot] = None;
                }
            }
        }
        latest
    }
}

#[cfg(test)]
pub(crate) struct HazardTracker<P: Copy + Eq + Ord> {
    cs_uavs: [Option<P>; MAX_UAV_SLOTS],
    cs_srvs: [Option<P>; MAX_SRV_SLOTS],
    vs_srvs: [Option<P>; MAX_SRV_SLOTS],
    ps_srvs: [Option<P>; MAX_SRV_SLOTS],
}

#[cfg(test)]
impl<P: Copy + Eq + Ord> Default for HazardTracker<P> {
    fn default() -> Self {
        Self {
            cs_uavs: [None; MAX_UAV_SLOTS],
            cs_srvs: [None; MAX_SRV_SLOTS],
            vs_srvs: [None; MAX_SRV_SLOTS],
            ps_srvs: [None; MAX_SRV_SLOTS],
        }
    }
}

#[cfg(test)]
impl<P: Copy + Eq + Ord> HazardTracker<P> {
    pub(crate) fn bind_compute<R: Copy>(
        &mut self,
        stage: &StageBindings<R>,
        uav_slots: usize,
        srv_slots: usize,
        map: impl Fn(R) -> P,
    ) {
        for slot in &mut self.cs_uavs[..uav_slots] {
            *slot = None;
        }
        for slot in &mut self.cs_srvs[..srv_slots] {
            *slot = None;
        }
        for b in &stage.uavs {
            self.cs_uavs[b.register as usize] = Some(map(b.resource));
        }
        for b in &stage.srvs {
            self.cs_srvs[b.register as usize] = Some(map(b.resource));
        }
    }

    pub(crate) fn unbind_compute_uavs(&mut self, count: usize) {
        for slot in &mut self.cs_uavs[..count] {
            *slot = None;
        }
    }

    pub(crate) fn unbind_compute_srvs(&mut self, count: usize) {
        for slot in &mut self.cs_srvs[..count] {
            *slot = None;
        }
    }

    pub(crate) fn is_clean(&self) -> bool {
        self.cs_uavs.iter().all(Option::is_none)
            && self.cs_srvs.iter().all(Option::is_none)
            && self.vs_srvs.iter().all(Option::is_none)
            && self.ps_srvs.iter().all(Option::is_none)
    }

    pub(crate) fn is_bound(&self, res: P) -> bool {
        self.cs_uavs.contains(&Some(res))
            || self.cs_srvs.contains(&Some(res))
            || self.vs_srvs.contains(&Some(res))
            || self.ps_srvs.contains(&Some(res))
    }

    pub(crate) fn bind_graphics<R: Copy>(
        &mut self,
        vs: &StageBindings<R>,
        ps: &StageBindings<R>,
        vs_srv_slots: usize,
        ps_srv_slots: usize,
        map: impl Fn(R) -> P,
    ) {
        for slot in &mut self.vs_srvs[..vs_srv_slots] {
            *slot = None;
        }
        for slot in &mut self.ps_srvs[..ps_srv_slots] {
            *slot = None;
        }
        for b in &vs.srvs {
            self.vs_srvs[b.register as usize] = Some(map(b.resource));
        }
        for b in &ps.srvs {
            self.ps_srvs[b.register as usize] = Some(map(b.resource));
        }
    }

    pub(crate) fn unbind_graphics_srvs(&mut self, vs_count: usize, ps_count: usize) {
        for slot in &mut self.vs_srvs[..vs_count] {
            *slot = None;
        }
        for slot in &mut self.ps_srvs[..ps_count] {
            *slot = None;
        }
    }

    pub(crate) fn conflicts(&self) -> Vec<P> {
        let mut bad = Vec::new();
        let mut seen_uavs = BTreeSet::new();
        for res in self.cs_uavs.into_iter().flatten() {
            if !seen_uavs.insert(res) {
                bad.push(res);
            }
            let in_srv = self.cs_srvs.contains(&Some(res))
                || self.vs_srvs.contains(&Some(res))
                || self.ps_srvs.contains(&Some(res));
            if in_srv {
                bad.push(res);
            }
        }
        bad
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use effects_core::DENSITIES;
    use effects_render::{Snow, Surface};

    use super::*;
    use crate::scene::{aurora, cat, granular, plow, snowman, star_path, tree, visitor};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Physical {
        Params,
        DrawBase,
        Particles,
        Height(usize),
        Scooped,
        Tracks,
        CrystalAtlas,
        CrystalSampler,
        AuroraUniforms,
        CatUniforms,
        CatVertices,
        CatAtlas,
        PlowState,
        PlowDensity,
        StarPathUniforms,
        StarPathAtlas,
        PlowSprites,
        PlowAtlas,
        VisitorSprites,
        VisitorAtlas,
        VisitorLayer,
        TreeSprites,
        TreeAtlas,
        SnowmanOutfit,
        SnowmanAtlas,
    }

    fn physical(res: ResourceId, next: usize) -> Physical {
        match res {
            ResourceId::Params => Physical::Params,
            ResourceId::DrawBase => Physical::DrawBase,
            ResourceId::Particles => Physical::Particles,
            ResourceId::HeightsCurrent => Physical::Height(next),
            ResourceId::HeightsRelaxed => Physical::Height(1 - next),
            ResourceId::Scooped => Physical::Scooped,
            ResourceId::Tracks => Physical::Tracks,
            ResourceId::CrystalAtlas => Physical::CrystalAtlas,
            ResourceId::CrystalSampler => Physical::CrystalSampler,
        }
    }

    fn aurora_physical(res: aurora::AuroraResource) -> Physical {
        match res {
            aurora::AuroraResource::Uniforms => Physical::AuroraUniforms,
        }
    }

    fn cat_physical(res: cat::CatResource, next: usize) -> Physical {
        match res {
            cat::CatResource::Core(core) => physical(core, next),
            cat::CatResource::Uniforms => Physical::CatUniforms,
            cat::CatResource::Vertices => Physical::CatVertices,
            cat::CatResource::Atlas => Physical::CatAtlas,
            cat::CatResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    fn granular_physical(res: granular::GranularResource, next: usize) -> Physical {
        match res {
            granular::GranularResource::Core(core) => physical(core, next),
            granular::GranularResource::State => Physical::PlowState,
            granular::GranularResource::Density => Physical::PlowDensity,
        }
    }

    fn star_path_physical(res: star_path::StarPathResource, next: usize) -> Physical {
        match res {
            star_path::StarPathResource::Core(core) => physical(core, next),
            star_path::StarPathResource::Uniforms => Physical::StarPathUniforms,
            star_path::StarPathResource::Atlas => Physical::StarPathAtlas,
            star_path::StarPathResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    fn plow_physical(res: plow::PlowResource, next: usize) -> Physical {
        match res {
            plow::PlowResource::Core(core) => physical(core, next),
            plow::PlowResource::Sprites => Physical::PlowSprites,
            plow::PlowResource::Atlas => Physical::PlowAtlas,
            plow::PlowResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    fn visitor_physical(res: visitor::VisitorResource, next: usize) -> Physical {
        match res {
            visitor::VisitorResource::Core(core) => physical(core, next),
            visitor::VisitorResource::Sprites => Physical::VisitorSprites,
            visitor::VisitorResource::Atlas => Physical::VisitorAtlas,
            visitor::VisitorResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    fn tree_physical(res: tree::TreeResource, next: usize) -> Physical {
        match res {
            tree::TreeResource::Core(core) => physical(core, next),
            tree::TreeResource::Sprites => Physical::TreeSprites,
            tree::TreeResource::Atlas => Physical::TreeAtlas,
            tree::TreeResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    fn snowman_physical(res: snowman::SnowmanResource, next: usize) -> Physical {
        match res {
            snowman::SnowmanResource::Core(core) => physical(core, next),
            snowman::SnowmanResource::Outfit => Physical::SnowmanOutfit,
            snowman::SnowmanResource::Atlas => Physical::SnowmanAtlas,
            snowman::SnowmanResource::LinearSampler => Physical::CrystalSampler,
        }
    }

    #[test]
    fn buffer_and_dispatch_arithmetic_matches_effects_render() {
        assert_params_layout();
        assert_eq!(PARTICLE_BUFFER_BYTES, 36_384 * 40);
        assert_eq!(HEIGHT_BUFFER_BYTES, (32 * 1024 + SLOTS) * 4);
        assert_eq!(TRACK_BUFFER_BYTES, SLOTS * 1024 * 4);
        assert_eq!(SCOOPED_BUFFER_BYTES, 4);
        assert_eq!(PEAK_BUFFER_BYTES, SLOTS * 4);
        assert_eq!(PILE_SLOT_BYTES, 4096);

        assert_eq!(raw_buffer_elements(PARTICLE_BUFFER_BYTES), 363_840);
        assert_eq!(raw_buffer_elements(HEIGHT_BUFFER_BYTES), 32_784);
        assert_eq!(raw_buffer_elements(TRACK_BUFFER_BYTES), SLOTS as u32 * 1024);
        assert_eq!(raw_buffer_elements(SCOOPED_BUFFER_BYTES), 1);

        assert_eq!(dispatch_groups(0), 0);
        assert_eq!(dispatch_groups(1), 1);
        assert_eq!(dispatch_groups(WORKGROUP), 1);
        assert_eq!(dispatch_groups(WORKGROUP + 1), 2);
        assert_eq!(init_threads(), MAX_PARTICLES + DEBRIS);
        assert_eq!(dispatch_groups(init_threads()), 569);
        assert_eq!(relax_threads(), SLOTS * COLS);
        assert_eq!(dispatch_groups(relax_threads()), 256);

        assert_eq!(peak_copy_range(), (131_072, 131_136));

        assert_eq!(pile_copy_range(0, 0), Some((0, 4096, 0)));
        assert_eq!(
            pile_copy_range(2, SLOTS - 1),
            Some((8192, 12288, ((SLOTS - 1) * 4096) as u32))
        );
        assert_eq!(pile_copy_range(SLOTS, 0), None);
        assert_eq!(pile_copy_range(0, SLOTS), None);

        assert_eq!(mip_levels(1), 1);
        assert_eq!(mip_levels(effects_render::flake_atlas::SIDE), 8);
        assert_eq!(max_mip_levels(1200, 732), 11);
        assert_eq!(max_mip_levels(960, 576), 10);
        assert_eq!(bgra_atlas_bytes(1200, 732), 3_513_600);
        assert_eq!(bgra_row_pitch(1200), 4800);
        assert_eq!(subresource_index(0, 0, 8), 0);
        assert_eq!(subresource_index(0, 3, 8), 24);
        assert_eq!(subresource_index(2, 3, 8), 26);
    }

    #[test]
    fn params_and_surface_match_hlsl_cbuffer_packing_rules() {
        let check_scalar = |name: &str, offset: usize, size: usize| {
            assert_eq!(offset % 4, 0, "{name} not 4-byte aligned at {offset}");
            assert_eq!(
                offset / 16,
                (offset + size - 1) / 16,
                "{name} ({size}B at {offset}) crosses a 16-byte HLSL cbuffer register boundary"
            );
        };
        let check_array = |name: &str, offset: usize, elem_size: usize| {
            assert_eq!(
                offset % 16,
                0,
                "{name} array at {offset} must start on a 16-byte HLSL cbuffer boundary"
            );
            assert_eq!(
                elem_size % 16,
                0,
                "{name} element size {elem_size} must be a multiple of 16 bytes"
            );
        };

        // Surface (48 bytes = 3 x float4 registers).
        assert_eq!(size_of::<Surface>(), 48);
        check_scalar("Surface::x0", offset_of!(Surface, x0), 4);
        check_scalar("Surface::y", offset_of!(Surface, y), 4);
        check_scalar("Surface::width", offset_of!(Surface, width), 4);
        check_scalar("Surface::order", offset_of!(Surface, order), 4);
        check_scalar("Surface::vel", offset_of!(Surface, vel), 8);
        check_scalar("Surface::shed", offset_of!(Surface, shed), 4);
        check_scalar("Surface::debris", offset_of!(Surface, debris), 4);
        check_scalar("Surface::shift", offset_of!(Surface, shift), 4);
        check_scalar("Surface::had", offset_of!(Surface, had), 4);
        // Private `col_w` and `inv_col_w` occupy bytes 40..48 inside register 2.
        assert_eq!(offset_of!(Surface, had) + 4, 40);
        check_scalar("Surface::col_w", 40, 4);
        check_scalar("Surface::inv_col_w", 44, 4);

        assert_eq!(size_of::<Params>(), PARAMS_WGSL_BYTES);
        assert_eq!(size_of::<Params>() % 16, 0);
        check_scalar("screen", offset_of!(Params, screen), 8);
        check_scalar("time", offset_of!(Params, time), 4);
        check_scalar("dt", offset_of!(Params, dt), 4);
        check_scalar("count", offset_of!(Params, count), 4);
        check_scalar("rects", offset_of!(Params, rects), 4);
        check_scalar("seed", offset_of!(Params, seed), 4);
        check_scalar("clear_mask", offset_of!(Params, clear_mask), 4);
        check_scalar("wind", offset_of!(Params, wind), 4);
        check_scalar("deposit", offset_of!(Params, deposit), 4);
        check_scalar("front_share", offset_of!(Params, front_share), 4);
        check_scalar("front_alpha", offset_of!(Params, front_alpha), 4);
        check_scalar("hold_mask", offset_of!(Params, hold_mask), 4);
        check_scalar("fade", offset_of!(Params, fade), 4);
        check_scalar("debris", offset_of!(Params, debris), 4);
        check_scalar("drift", offset_of!(Params, drift), 4);
        check_array("surface", offset_of!(Params, surface), size_of::<Surface>());
        check_array("rect", offset_of!(Params, rect), size_of::<[f32; 4]>());
        check_scalar("fade_rect", offset_of!(Params, fade_rect), 16);
        check_scalar("sweep", offset_of!(Params, sweep), 16);
        check_scalar("sweep_vel", offset_of!(Params, sweep_vel), 8);
        check_scalar("sweep_mask", offset_of!(Params, sweep_mask), 4);
        check_scalar("reach", offset_of!(Params, reach), 4);
        check_scalar("clean_mask", offset_of!(Params, clean_mask), 4);
        check_scalar("ball_count", offset_of!(Params, ball_count), 4);
        check_scalar("scoop", offset_of!(Params, scoop), 8);
        check_scalar("dock_scoop", offset_of!(Params, dock_scoop), 8);
        check_scalar("plow", offset_of!(Params, plow), 8);
        check_scalar("plow_slot", offset_of!(Params, plow_slot), 4);
        check_scalar("plow_flags", offset_of!(Params, plow_flags), 4);
        check_scalar("tire", offset_of!(Params, tire), 8);
        check_scalar("tire_slot", offset_of!(Params, tire_slot), 4);
        check_scalar("track_mask", offset_of!(Params, track_mask), 4);
        check_scalar("foot_x", offset_of!(Params, foot_x), 4);
        check_scalar("foot_load", offset_of!(Params, foot_load), 4);
        check_scalar("boots", offset_of!(Params, boots), 16);
        check_scalar("window_corner", offset_of!(Params, window_corner), 16);
        check_scalar("dock_corner", offset_of!(Params, dock_corner), 16);
        check_scalar("dock_glass", offset_of!(Params, dock_glass), 16);
        check_array("balls", offset_of!(Params, balls), size_of::<[f32; 4]>());
        check_scalar("foreground_balls", offset_of!(Params, foreground_balls), 4);
        check_scalar("stand_flags", offset_of!(Params, stand_flags), 4);
        check_scalar("scoop_radii", offset_of!(Params, scoop_radii), 8);
        check_array(
            "ball_shape",
            offset_of!(Params, ball_shape),
            size_of::<[f32; 4]>(),
        );
        check_array(
            "ball_seams",
            offset_of!(Params, ball_seams),
            size_of::<[f32; 4]>(),
        );
        check_scalar("crystal_mode", offset_of!(Params, crystal_mode), 4);
        check_scalar("crystal_scale", offset_of!(Params, crystal_scale), 4);
        check_scalar("crystal_time", offset_of!(Params, crystal_time), 4);
        check_scalar("crystal_accents", offset_of!(Params, crystal_accents), 4);
        check_scalar("gather_slot", offset_of!(Params, gather_slot), 4);
        check_scalar("gather_limit", offset_of!(Params, gather_limit), 4);
        check_scalar("return_x", offset_of!(Params, return_x), 4);
        check_scalar("return_units", offset_of!(Params, return_units), 4);
        check_scalar("gather_columns", offset_of!(Params, gather_columns), 8);
        check_scalar("scoop_limit", offset_of!(Params, scoop_limit), 4);
        check_scalar("return_radius", offset_of!(Params, return_radius), 4);
        check_scalar("clump", offset_of!(Params, clump), 16);
        check_array(
            "grooves",
            offset_of!(Params, grooves),
            size_of::<[f32; 4]>(),
        );
        check_array(
            "cat_contact",
            offset_of!(Params, cat_contact),
            size_of::<[f32; 4]>(),
        );
        check_array(
            "paw_prints",
            offset_of!(Params, paw_prints),
            size_of::<[f32; 4]>(),
        );
        check_array("heap", offset_of!(Params, heap), size_of::<[f32; 4]>());
        check_scalar("supply", offset_of!(Params, supply), 16);
        check_scalar("veil", offset_of!(Params, veil), 4);
        check_scalar("catching", offset_of!(Params, catching), 4);
        check_scalar("floor_round", offset_of!(Params, floor_round), 4);
        check_scalar("cat_size", offset_of!(Params, cat_size), 4);
        check_scalar("forget_prints", offset_of!(Params, forget_prints), 4);
        assert_eq!(offset_of!(Params, cat_size) + 16, size_of::<Params>());
    }

    #[test]
    fn core_bind_plan_satisfies_every_core_entry_point_binding() {
        let plan = CoreBindPlan::build().expect("core bind plan");
        let stages = [
            ("init", &plan.init),
            ("update", &plan.update),
            ("relax", &plan.relax),
            ("gather", &plan.gather),
            ("press_boot", &plan.press_boot),
            ("press_paw", &plan.press_paw),
            ("snow_vs", &plan.snow_vs),
            ("snow_fs", &plan.snow_fs),
            ("ball_vs", &plan.ball_vs),
            ("ball_fs", &plan.ball_fs),
            ("flake_vs", &plan.flake_vs),
            ("flake_fs", &plan.flake_fs),
        ];

        for (name, stage) in stages {
            let entry = shaders::entry_point(name).expect(name);
            let planned =
                stage.cbvs.len() + stage.srvs.len() + stage.uavs.len() + stage.samplers.len();
            let extra = usize::from(name == "ball_vs");
            assert_eq!(
                planned,
                entry.bindings.len() + extra,
                "binding count mismatch for {name}"
            );
            for b in entry.bindings {
                let list = match b.class {
                    RegisterClass::Cbv => &stage.cbvs,
                    RegisterClass::Srv => &stage.srvs,
                    RegisterClass::Uav => &stage.uavs,
                    RegisterClass::Sampler => &stage.samplers,
                };
                let found = list.iter().find(|s| s.register == b.register);
                assert!(
                    found.is_some(),
                    "missing register {}{} in plan for {name}",
                    b.class.prefix(),
                    b.register
                );
            }
        }

        // Every buffer written in compute and read in graphics must appear in the transition list.
        assert_eq!(
            plan.uav_srv_transitions,
            vec![
                ResourceId::Particles,
                ResourceId::HeightsCurrent,
                ResourceId::HeightsRelaxed,
                ResourceId::Tracks,
            ]
        );
        assert!(plan.compute_uav_unbind_slots >= 5);
        assert_eq!(plan.compute_srv_unbind_slots, 0);
        assert!(plan.vs_srv_unbind_slots >= 1);
        assert!(plan.ps_srv_unbind_slots >= 2);
    }

    #[test]
    fn frame_hazard_simulation_has_no_uav_srv_overlap_across_frames() {
        let plan = CoreBindPlan::build().expect("core bind plan");
        let motion = aurora::BindPlan::build().expect("aurora bind plan");
        let cat_plan = cat::BindPlan::build().expect("cat bind plan");
        let plow = granular::BindPlan::build().expect("granular bind plan");
        let star_path_plan = star_path::BindPlan::build().expect("star_path bind plan");
        let plow_draw = plow::BindPlan::build().expect("plow bind plan");
        let visitor_plan = visitor::BindPlan::build().expect("visitor bind plan");
        let tree_plan = tree::BindPlan::build().expect("tree bind plan");
        let snowman_plan = snowman::BindPlan::build().expect("snowman bind plan");

        let compute_uavs = plan.compute_uav_unbind_slots.max(plow.compute_uav_slots);
        let compute_srvs = plan
            .compute_srv_unbind_slots
            .max(plow.plow_step.srv_slots());
        let vs_srvs = plan
            .vs_srv_unbind_slots
            .max(cat_plan.vs_srv_slots)
            .max(plow.vs_srv_slots)
            .max(star_path_plan.vs_srv_slots)
            .max(plow_draw.vs_srv_slots)
            .max(visitor_plan.vs_srv_slots)
            .max(tree_plan.vs_srv_slots)
            .max(snowman_plan.vs_srv_slots);
        let ps_srvs = plan
            .ps_srv_unbind_slots
            .max(cat_plan.ps_srv_slots)
            .max(plow.ps_srv_slots)
            .max(star_path_plan.ps_srv_slots)
            .max(plow_draw.ps_srv_slots)
            .max(visitor_plan.ps_srv_slots)
            .max(tree_plan.ps_srv_slots)
            .max(snowman_plan.ps_srv_slots);
        assert_eq!(vs_srvs, 2);

        let run_compute = |tracker: &mut HazardTracker<Physical>,
                           next: usize,
                           run_init: bool,
                           has_copies: bool,
                           plow_active: bool| {
            if run_init {
                tracker.bind_compute(&plan.init, compute_uavs, compute_srvs, |r| {
                    physical(r, next)
                });
                assert!(tracker.conflicts().is_empty(), "init conflict");
                if has_copies {
                    tracker.unbind_compute_uavs(compute_uavs);
                    tracker.unbind_compute_srvs(compute_srvs);
                    assert!(
                        tracker.is_clean(),
                        "init with pile copies must leave UAVs/SRVs unbound before CopySubresourceRegion"
                    );
                }
            }
            if has_copies {
                assert!(
                    !tracker.is_bound(Physical::Height(next)),
                    "pile copy target Height({next}) must be unbound before CopySubresourceRegion"
                );
            }
            for pass in [
                &plan.update,
                &plan.relax,
                &plan.gather,
                &plan.press_boot,
                &plan.press_paw,
            ] {
                tracker.bind_compute(pass, compute_uavs, compute_srvs, |r| physical(r, next));
                assert!(tracker.conflicts().is_empty(), "compute conflict");
            }
            if plow_active {
                tracker.bind_compute(&plow.plow_step, compute_uavs, compute_srvs, |r| {
                    granular_physical(r, next)
                });
                assert!(tracker.conflicts().is_empty(), "plow_step conflict");
            }
            tracker.unbind_compute_uavs(compute_uavs);
            tracker.unbind_compute_srvs(compute_srvs);
            assert!(
                !tracker.is_bound(Physical::Scooped),
                "Scooped must be unbound before CopyResource"
            );
        };

        let run_graphics = |tracker: &mut HazardTracker<Physical>,
                            next: usize,
                            frame: usize,
                            plow_active: bool,
                            draw_flakes: bool| {
            // A fading visitor is drawn by itself before everything else.
            assert!(!tracker.is_bound(Physical::VisitorLayer));
            tracker.bind_graphics(
                &visitor_plan.visitor_vs,
                &visitor_plan.visitor_fs,
                vs_srvs,
                ps_srvs,
                |r| visitor_physical(r, next),
            );
            assert!(tracker.conflicts().is_empty(), "lone visitor conflict");
            tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);

            tracker.bind_graphics(
                &star_path_plan.path_vs,
                &star_path_plan.path_fs,
                vs_srvs,
                ps_srvs,
                |r| star_path_physical(r, next),
            );
            assert!(tracker.conflicts().is_empty(), "star_path back conflict");

            if plow_active {
                tracker.bind_graphics(
                    &plow_draw.plow_vs,
                    &plow_draw.plow_fs,
                    vs_srvs,
                    ps_srvs,
                    |r| plow_physical(r, next),
                );
                assert!(tracker.conflicts().is_empty(), "plow conflict");
            }

            tracker.bind_graphics(
                &visitor_plan.visitor_vs,
                &visitor_plan.visitor_fs,
                vs_srvs,
                ps_srvs,
                |r| visitor_physical(r, next),
            );
            assert!(tracker.conflicts().is_empty(), "visitor conflict");
            tracker.bind_graphics(
                &visitor_plan.layer_vs,
                &visitor_plan.layer_fs,
                vs_srvs,
                ps_srvs,
                |r| match r {
                    visitor::VisitorResource::Atlas => Physical::VisitorLayer,
                    other => visitor_physical(other, next),
                },
            );
            assert!(tracker.is_bound(Physical::VisitorLayer));
            assert!(tracker.conflicts().is_empty(), "visitor layer conflict");

            tracker.bind_graphics(&plan.snow_vs, &plan.snow_fs, vs_srvs, ps_srvs, |r| {
                physical(r, next)
            });
            assert!(tracker.conflicts().is_empty(), "snow conflict");

            if plow_active {
                tracker.bind_graphics(
                    &plow.plow_snow_vs,
                    &plow.plow_snow_fs,
                    vs_srvs,
                    ps_srvs,
                    |r| granular_physical(r, next),
                );
                assert!(tracker.conflicts().is_empty(), "plow_snow conflict");
            }

            tracker.bind_graphics(
                &star_path_plan.path_vs,
                &star_path_plan.path_fs,
                vs_srvs,
                ps_srvs,
                |r| star_path_physical(r, next),
            );
            assert!(tracker.conflicts().is_empty(), "star_path front conflict");

            tracker.bind_graphics(
                &tree_plan.tree_vs,
                &tree_plan.tree_fs,
                vs_srvs,
                ps_srvs,
                |r| tree_physical(r, next),
            );
            assert!(tracker.conflicts().is_empty(), "tree conflict");

            if frame % 2 == 0 {
                tracker.bind_graphics(
                    &snowman_plan.snowman_vs,
                    &snowman_plan.snowman_fs,
                    vs_srvs,
                    ps_srvs,
                    |r| snowman_physical(r, next),
                );
                assert!(tracker.conflicts().is_empty(), "snowman conflict");
            } else {
                tracker.bind_graphics(&plan.ball_vs, &plan.ball_fs, vs_srvs, ps_srvs, |r| {
                    physical(r, next)
                });
                assert!(tracker.conflicts().is_empty(), "ball conflict");
            }

            tracker.bind_graphics(&cat_plan.cat_vs, &cat_plan.cat_fs, vs_srvs, ps_srvs, |r| {
                cat_physical(r, next)
            });
            assert!(tracker.conflicts().is_empty(), "cat back conflict");
            if frame % 2 == 0 {
                // Exercise held snowball sandwiched between cat back and front slices.
                tracker.bind_graphics(
                    &cat_plan.ball_vs,
                    &cat_plan.ball_fs,
                    vs_srvs,
                    ps_srvs,
                    |r| cat_physical(r, next),
                );
                assert!(tracker.conflicts().is_empty(), "cat held-ball conflict");
                tracker.bind_graphics(&cat_plan.cat_vs, &cat_plan.cat_fs, vs_srvs, ps_srvs, |r| {
                    cat_physical(r, next)
                });
                assert!(tracker.conflicts().is_empty(), "cat front conflict");
            }

            if draw_flakes {
                tracker.bind_graphics(&plan.flake_vs, &plan.flake_fs, vs_srvs, ps_srvs, |r| {
                    physical(r, next)
                });
                assert!(tracker.conflicts().is_empty(), "flake conflict");
            }
            tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
            assert!(
                !tracker.is_bound(Physical::Height(1 - next)),
                "HeightsRelaxed must be unbound before cat bed CopySubresourceRegion"
            );
        };

        let mut tracker = HazardTracker::<Physical>::default();
        let mut current = 0usize;

        // First-step compute-only resume (seeds `init` + incoming pile copies with no draw pass)
        // immediately followed by a live render in the same tick.
        let resume_next = 1 - current;
        run_compute(&mut tracker, resume_next, true, true, false);
        assert!(tracker.is_clean(), "first-step resume left views bound");
        current = resume_next;

        let render_next = 1 - current;
        assert_eq!(
            render_next,
            1 - resume_next,
            "live render must read the height buffer relaxed by resume"
        );
        run_compute(&mut tracker, render_next, false, true, true);
        run_graphics(&mut tracker, render_next, 0, true, true);
        assert!(tracker.is_clean(), "render after resume left views bound");
        current = render_next;

        // Exercise 4 full frames covering: active plow with balls/flakes, active plow ending on
        // `plow_snow` (no balls or flakes), idle plow, interleaved wallpaper motion, and a
        // mid-session compute-only resume-then-render sequence (plus back-to-back resumes).
        for (frame, (plow_active, draw_flakes, resume_before)) in [
            (true, true, false),
            (true, false, true),
            (false, true, true),
            (true, false, false),
        ]
        .into_iter()
        .enumerate()
        {
            if resume_before {
                let next = 1 - current;
                run_compute(&mut tracker, next, false, true, plow_active);
                assert!(tracker.is_clean(), "mid-session resume left views bound");
                current = next;
                if frame == 2 {
                    // Simulate a second pause right after resume before the next live render.
                    let second = 1 - current;
                    run_compute(&mut tracker, second, false, false, false);
                    assert!(tracker.is_clean(), "back-to-back resume left views bound");
                    current = second;
                }
            }

            let next = 1 - current;
            run_compute(&mut tracker, next, false, false, plow_active);
            run_graphics(&mut tracker, next, frame, plow_active, draw_flakes);
            assert!(tracker.is_clean(), "snow render left views bound");

            // Wallpaper motion runs into its own surface interleaved between snow frames.
            for (vs, ps) in [
                (&motion.air_vs, &motion.air_fs),
                (&motion.aurora_vs, &motion.aurora_fs),
                (&motion.cozy_vs, &motion.cozy_fs),
                (&motion.water_detail_vs, &motion.water_detail_fs),
                (&motion.snow_detail_vs, &motion.snow_detail_fs),
                (&motion.skein_vs, &motion.skein_fs),
            ] {
                tracker.bind_graphics(vs, ps, vs_srvs, ps_srvs, aurora_physical);
                assert!(tracker.conflicts().is_empty(), "aurora conflict");
            }
            tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
            assert!(tracker.is_clean(), "aurora draw left views bound");
            current = next;
        }

        // Negative check 1: failing to clear trailing compute UAV slot u4 between `relax`
        // (u4 = Tracks) and `plow_step` (u1 = Tracks) causes UAV/UAV aliasing on Tracks.
        let next = 1 - current;
        tracker.bind_compute(&plan.relax, compute_uavs, compute_srvs, |r| {
            physical(r, next)
        });
        tracker.bind_compute(&plow.plow_step, plow.compute_uav_slots, compute_srvs, |r| {
            granular_physical(r, next)
        });
        assert!(tracker.conflicts().contains(&Physical::Tracks));

        // Re-bind `plow_step` with the full unbind span so only real compute->graphics
        // hazards are tested next.
        tracker.bind_compute(&plow.plow_step, compute_uavs, compute_srvs, |r| {
            granular_physical(r, next)
        });
        assert!(tracker.conflicts().is_empty());

        // Negative check 2: skipping compute->graphics UAV unbind (or omitting unbind at the end
        // of compute-only `resume`) leaves `HeightsRelaxed`, `Tracks`, and `PlowDensity` bound,
        // conflicting with graphics and with the next step's pile copy target `Height(1 - next)`.
        assert!(tracker.is_bound(Physical::Height(1 - next)));
        tracker.bind_graphics(&plan.snow_vs, &plan.snow_fs, vs_srvs, ps_srvs, |r| {
            physical(r, next)
        });
        let snow_conflicts = tracker.conflicts();
        assert!(snow_conflicts.contains(&Physical::Height(1 - next)));
        assert!(snow_conflicts.contains(&Physical::Tracks));

        tracker.bind_graphics(
            &plow.plow_snow_vs,
            &plow.plow_snow_fs,
            vs_srvs,
            ps_srvs,
            |r| granular_physical(r, next),
        );
        let plow_conflicts = tracker.conflicts();
        assert!(plow_conflicts.contains(&Physical::Height(1 - next)));
        assert!(plow_conflicts.contains(&Physical::PlowDensity));

        // Negative check 3: skipping graphics->compute SRV unbind after `plow_snow` conflicts on
        // the next frame's `relax` (Height) and `plow_step` (PlowDensity).
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(compute_srvs);
        let after = 1 - next;
        tracker.bind_compute(&plan.relax, compute_uavs, compute_srvs, |r| {
            physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::Height(after)));
        tracker.bind_compute(&plow.plow_step, compute_uavs, compute_srvs, |r| {
            granular_physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::PlowDensity));
        tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(compute_srvs);

        // Negative check 4: skipping graphics->compute SRV unbind after `flake_vs` conflicts on
        // `Particles` on the next frame's `update`, and skipping it after `visitor_vs` conflicts
        // on `Height` (VS t0 = HeightsRelaxed) on the next frame's `relax`.
        tracker.bind_graphics(&plan.flake_vs, &plan.flake_fs, vs_srvs, ps_srvs, |r| {
            physical(r, next)
        });
        tracker.bind_compute(&plan.update, compute_uavs, compute_srvs, |r| {
            physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::Particles));
        tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(compute_srvs);

        tracker.bind_graphics(
            &visitor_plan.visitor_vs,
            &visitor_plan.visitor_fs,
            vs_srvs,
            ps_srvs,
            |r| visitor_physical(r, next),
        );
        tracker.bind_compute(&plan.relax, compute_uavs, compute_srvs, |r| {
            physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::Height(after)));
        tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(compute_srvs);
        assert!(tracker.is_clean());

        // Skipping graphics->compute SRV unbind after `cat_vs` leaves both `Height` (VS t0) and
        // `CatVertices` (VS t1) bound, conflicting with the next frame's `relax`.
        tracker.bind_graphics(&cat_plan.cat_vs, &cat_plan.cat_fs, vs_srvs, ps_srvs, |r| {
            cat_physical(r, next)
        });
        assert!(tracker.is_bound(Physical::CatVertices));
        tracker.bind_compute(&plan.relax, compute_uavs, compute_srvs, |r| {
            physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::Height(after)));
        tracker.unbind_graphics_srvs(vs_srvs, ps_srvs);
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(compute_srvs);
        assert!(tracker.is_clean());

        // Negative check 5: a lingering compute SRV conflicts with a subsequent compute UAV on the
        // same physical resource until `unbind_compute_srvs` clears it.
        let fake_cs_srv = StageBindings {
            cbvs: Vec::new(),
            srvs: vec![SlotBinding {
                register: 0,
                resource: ResourceId::HeightsCurrent,
            }],
            uavs: Vec::new(),
            samplers: Vec::new(),
        };
        tracker.bind_compute(&fake_cs_srv, compute_uavs, 1, |r| physical(r, after));
        tracker.bind_compute(&plan.relax, compute_uavs, compute_srvs, |r| {
            physical(r, after)
        });
        assert!(tracker.conflicts().contains(&Physical::Height(after)));
        tracker.unbind_compute_uavs(compute_uavs);
        tracker.unbind_compute_srvs(1);
        assert!(tracker.is_clean());
    }

    #[test]
    fn base_instance_hlsl_injection_works_for_balls_and_snowmen() {
        assert_eq!(size_of::<DrawBase>(), 16);
        assert_eq!(offset_of!(DrawBase, base_instance), 0);
        assert_eq!(DrawBase::new(18).base_instance, 18);

        for (name, expected_reg) in [("ball_vs", 1u32), ("snowman_vs", 2u32)] {
            let ep = shaders::entry_point(name).expect(name);
            let (reg, patched) = inject_base_instance_hlsl(ep).expect(name);
            assert_eq!(reg, expected_reg, "unexpected CBV register for {name}");
            assert!(patched.starts_with(&format!(
                "cbuffer mistle_draw_base : register(b{expected_reg}) {{ uint4 mistle_draw_base_data; }}\n"
            )));
            assert!(patched.contains("uint mistle_raw_instance_id : SV_InstanceID"));
            assert!(
                patched.contains("uint i = mistle_raw_instance_id + mistle_draw_base_data.x;"),
                "missing offset addition in {name}"
            );
            assert!(!patched.contains(", space"));
        }

        // Non-vertex shaders and vertex shaders without SV_InstanceID are rejected cleanly.
        assert!(inject_base_instance_hlsl(shaders::entry_point("ball_fs").unwrap()).is_err());
        assert!(inject_base_instance_hlsl(shaders::entry_point("cat_vs").unwrap()).is_err());
    }

    #[test]
    fn lazy_pass_initializes_once_and_asks_again_later_after_a_failure() {
        let mut ok_pass = LazyPass::default();
        assert!(!ok_pass.is_ready());
        assert!(ok_pass.as_ref().is_none());
        let mut calls = 0;
        let value = ok_pass.get_or_init("ok", || {
            calls += 1;
            Ok(42u32)
        });
        assert_eq!(value, Some(&mut 42));
        assert!(ok_pass.is_ready());
        assert_eq!(ok_pass.as_ref(), Some(&42));
        assert_eq!(
            ok_pass.get_or_init("ok", || {
                calls += 1;
                Ok(99)
            }),
            Some(&mut 42)
        );
        assert_eq!(calls, 1);

        let mut failed_pass: LazyPass<u32> = LazyPass::default();
        let mut attempts = 0;
        assert_eq!(
            failed_pass.get_or_init("broken", || {
                attempts += 1;
                Err("boom".to_owned())
            }),
            None
        );
        assert!(!failed_pass.is_ready());
        assert!(failed_pass.as_ref().is_none());
        assert_eq!(
            failed_pass.get_or_init("broken", || {
                attempts += 1;
                Ok(1)
            }),
            None
        );
        assert_eq!(attempts, 1);
        let LazyPass::Failed(retry) = &failed_pass else {
            panic!("the refusal was forgotten");
        };
        failed_pass.try_at(retry.next_retry_ns().unwrap(), "broken", || Ok(1));
        assert_eq!(failed_pass.as_ref(), Some(&1));
    }

    #[test]
    fn scoop_ring_waits_for_the_latest_writer() {
        let mut ring = ScoopRing::new();
        let first = ring.acquire_copy_slot().unwrap();
        let second = ring.acquire_copy_slot().unwrap();
        let partial = ring.poll(|slot| {
            if slot == first {
                PollRead::Ready(100)
            } else {
                PollRead::Busy
            }
        });
        assert_eq!(partial, None);
        assert!(ring.has_pending());
        let complete = ring.poll(|slot| {
            assert_eq!(slot, second);
            PollRead::Ready(140)
        });
        assert_eq!(complete, Some(140));
        assert_eq!(ring.poll(|_| unreachable!()), Some(0));
    }

    #[test]
    fn scoop_ring_preserves_wrapping_delta_across_busy_and_failed_reads() {
        let mut ring = ScoopRing::new();
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Ready(u32::MAX)), Some(u32::MAX));
        let first = ring.acquire_copy_slot().unwrap();
        ring.acquire_copy_slot().unwrap();
        let partial = ring.poll(|slot| {
            if slot == first {
                PollRead::Ready(2)
            } else {
                PollRead::Busy
            }
        });
        assert_eq!(partial, None);
        // The newest copy is lost, so the total is not known until the next one.
        assert_eq!(ring.poll(|_| PollRead::Error), None);
        assert!(ring.has_pending());
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Ready(5)), Some(6));
        assert!(!ring.has_pending());
    }

    #[test]
    fn a_failed_read_never_moves_its_snow_to_the_next_cut() {
        let idle = *Snow::new(256.0, 128.0, DENSITIES[0].1, 30.0).step(&[], &[]);
        let mut ring = ScoopRing::new();
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Error), None);
        assert!(ring.should_copy(&idle));
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Ready(101)), Some(101));
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Ready(122)), Some(21));
    }

    #[test]
    fn scoop_ring_waits_for_a_missed_copy_even_after_draining_all_slots() {
        let mut ring = ScoopRing::new();
        for _ in 0..SCOOP_RING {
            ring.acquire_copy_slot().unwrap();
        }
        assert_eq!(ring.acquire_copy_slot(), None);
        assert_eq!(ring.poll(|_| PollRead::Ready(100)), None);
        assert_eq!(ring.poll(|_| unreachable!()), None);
        ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Ready(140)), Some(140));
    }

    #[test]
    fn scoop_ring_handles_in_flight_reads_wraparound_saturation_and_errors() {
        let mut snow = Snow::new(256.0, 128.0, DENSITIES[0].1, 30.0);
        let idle = *snow.step(&[], &[]);
        assert!(!needs_scoop_copy(&idle));
        assert_eq!(active_particles(&idle), idle.count as usize);

        let mut floor_scoop = idle;
        floor_scoop.scoop = [10.0, 20.0];
        assert!(needs_scoop_copy(&floor_scoop));

        let mut dock_scoop = idle;
        dock_scoop.dock_scoop = [1.0, 5.0];
        assert!(needs_scoop_copy(&dock_scoop));

        let mut gather = idle;
        gather.gather_slot = 0;
        gather.return_units = 0;
        assert!(needs_scoop_copy(&gather));
        gather.return_units = 10;
        assert!(!needs_scoop_copy(&gather));

        let mut ring = ScoopRing::new();
        assert_eq!(ring.poll(|_| unreachable!("idle should not map")), Some(0));

        // Single in-flight readback: Busy -> None, then Ready -> delta, then idle -> Some(0).
        let s0 = ring.acquire_copy_slot().unwrap();
        assert_eq!(ring.poll(|_| PollRead::Busy), None);
        assert_eq!(
            ring.poll(|s| {
                assert_eq!(s, s0);
                PollRead::Ready(17)
            }),
            Some(17)
        );
        assert_eq!(ring.poll(|_| unreachable!()), Some(0));

        // FIFO ordering and 32-bit wrapping counter across multiple queued copies.
        let a = ring.acquire_copy_slot().unwrap();
        let b = ring.acquire_copy_slot().unwrap();
        assert_ne!(a, b);
        let mut observed = Vec::new();
        let got = ring.poll(|slot| {
            observed.push(slot);
            if slot == a {
                PollRead::Ready(u32::MAX - 5)
            } else {
                PollRead::Ready(0)
            }
        });
        assert_eq!(observed, vec![a, b]);
        assert_eq!(got, Some(0u32.wrapping_sub(17)));

        // Ring saturation remembers the missed scoop until a slot frees up.
        for _ in 0..SCOOP_RING {
            assert!(ring.acquire_copy_slot().is_some());
        }
        assert!(ring.acquire_copy_slot().is_none());
        assert!(ring.should_copy(&idle));
        // Free one slot via error; the ring stays healthy and does not wedge.
        let mut once = false;
        assert_eq!(
            ring.poll(|_| {
                if !once {
                    once = true;
                    PollRead::Error
                } else {
                    PollRead::Busy
                }
            }),
            None
        );
        assert!(ring.acquire_copy_slot().is_some());
        assert!(!ring.should_copy(&idle));
    }

    #[test]
    fn peak_ring_copies_only_while_heap_is_active_and_polls_without_blocking() {
        let mut snow = Snow::new(256.0, 128.0, DENSITIES[0].1, 30.0);
        let idle = *snow.step(&[], &[]);
        assert!(!PeakRing::should_copy(&idle));

        let mut active = idle;
        active.heap[3][3] = 12.0;
        assert!(PeakRing::should_copy(&active));

        let mut ring = PeakRing::new();
        assert!(!ring.has_pending());
        assert_eq!(ring.poll(|_| unreachable!("idle should not map")), None);

        let a = ring.acquire_copy_slot(4).unwrap();
        let b = ring.acquire_copy_slot(5).unwrap();
        assert_ne!(a, b);
        assert!(ring.has_pending());
        assert_eq!(ring.poll(|_| PeakPoll::Busy), None);

        // Draining multiple ready slots in FIFO order returns the newest generation.
        let mut p1 = [0u32; SLOTS];
        p1[0] = 9000;
        let mut p2 = [0u32; SLOTS];
        p2[0] = 0;
        let mut visited = Vec::new();
        let latest = ring.poll(|slot| {
            visited.push(slot);
            if slot == a {
                PeakPoll::Ready(p1)
            } else {
                PeakPoll::Ready(p2)
            }
        });
        assert_eq!(visited, vec![a, b]);
        assert_eq!(latest, Some((p2, 5)));
        assert!(!ring.has_pending());

        // Saturation skips cleanly without blocking, and errors free the slot.
        for g in 0..PEAK_RING as u64 {
            assert!(ring.acquire_copy_slot(g).is_some());
        }
        assert!(ring.acquire_copy_slot(99).is_none());
        let mut freed = false;
        assert_eq!(
            ring.poll(|_| {
                if !freed {
                    freed = true;
                    PeakPoll::Error
                } else {
                    PeakPoll::Busy
                }
            }),
            None
        );
        assert!(ring.acquire_copy_slot(100).is_some());
    }
}
