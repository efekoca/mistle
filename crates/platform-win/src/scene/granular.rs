//! Granular plowed-snow solver and loose-snow overlay pass.
//!
//! Lazily allocated only while a blade pass is active (`params.plow_slot < SLOTS`). One
//! 256-thread workgroup solves grain contacts and splats a 256×128 density grid, which the
//! render pass reads as an SRV right after stationary snow accumulation.

use std::collections::BTreeSet;

use effects_render::{Params, SLOTS};

use super::plan::{ResourceId, StageBindings, core_resource, stage_bindings};
use crate::shaders::{PLOW_SCRATCH_BYTES, RegisterClass, Stage};

pub const GRAINS: usize = 256;
pub const GRAIN_BYTES: usize = 32;
pub const STATE_HEADER_BYTES: usize = 16;

/// Byte offsets of the scalar/atomic footer fields inside `PlowState` (`granular.wgsl`).
pub const STATE_CUT_OFFSET: usize = GRAINS * GRAIN_BYTES;
pub const STATE_SPILLED_OFFSET: usize = STATE_CUT_OFFSET + size_of::<u32>();
pub const STATE_RESIDUAL_OFFSET: usize = STATE_SPILLED_OFFSET + size_of::<u32>();
pub const STATE_SERIAL_OFFSET: usize = STATE_RESIDUAL_OFFSET + size_of::<u32>();
pub const STATE_BUFFER_BYTES: usize = GRAINS * GRAIN_BYTES + STATE_HEADER_BYTES;

pub const DENSITY_WIDTH: usize = 256;
pub const DENSITY_HEIGHT: usize = 128;
pub const DENSITY_CELLS: usize = DENSITY_WIDTH * DENSITY_HEIGHT;
pub const DENSITY_BUFFER_BYTES: usize = DENSITY_CELLS * size_of::<u32>();

/// One 256-thread workgroup (`[numthreads(256, 1, 1)]` baked into `plow_step`).
pub const DISPATCH_GROUPS: u32 = 1;
/// One 4-vertex triangle strip covering the 256×128 splat grid.
pub const DRAW_VERTICES: u32 = 4;
pub const DRAW_INSTANCES: u32 = 1;
/// Direct3D 11 CS 5.0 per-threadgroup `groupshared` memory limit (32 KiB).
pub const MAX_GROUPSHARED_BYTES: usize = 32_768;

/// Compile-time check that granular buffer sizes and workgroup scratch fit D3D11 SM 5.0 rules.
pub const fn assert_granular_layout() {
    const {
        assert!(STATE_BUFFER_BYTES == 8208);
        assert!(STATE_BUFFER_BYTES % 4 == 0);
        assert!(DENSITY_BUFFER_BYTES == 131_072);
        assert!(DENSITY_BUFFER_BYTES % 4 == 0);
        assert!(PLOW_SCRATCH_BYTES > 0);
        assert!(PLOW_SCRATCH_BYTES <= MAX_GROUPSHARED_BYTES);
    }
}

/// Whether the granular solver and loose-snow draw run on this frame.
pub const fn is_active(params: &Params) -> bool {
    params.plow_slot < SLOTS as u32
}

/// Logical GPU resources bound by the granular compute and graphics entry points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GranularResource {
    Core(ResourceId),
    /// Persistent 256-grain solver state (`@group(0) @binding(12)`).
    State,
    /// Per-frame 256×128 splatted density grid (`@binding(14)` UAV, `@binding(13)` SRV).
    Density,
}

impl GranularResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::State => matches!(class, RegisterClass::Uav),
            Self::Density => matches!(class, RegisterClass::Srv | RegisterClass::Uav),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `plow_step` / `plow_snow_*` to its resource.
pub const fn granular_resource(group: u32, binding: u32) -> Option<GranularResource> {
    match (group, binding) {
        (0, 12) => Some(GranularResource::State),
        (0, 13) | (0, 14) => Some(GranularResource::Density),
        _ => match core_resource(group, binding) {
            Some(core) => Some(GranularResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings and hazard metadata for the granular snow pass.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub plow_step: StageBindings<GranularResource>,
    pub plow_snow_vs: StageBindings<GranularResource>,
    pub plow_snow_fs: StageBindings<GranularResource>,
    pub compute_uav_slots: usize,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
    pub uav_srv_transitions: Vec<GranularResource>,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                granular_resource(g, b).filter(|res| res.supports(class))
            })
        };
        let plow_step = stage("plow_step", Stage::Compute)?;
        let plow_snow_vs = stage("plow_snow_vs", Stage::Vertex)?;
        let plow_snow_fs = stage("plow_snow_fs", Stage::Fragment)?;

        let compute_uavs: BTreeSet<_> = plow_step.uavs.iter().map(|b| b.resource).collect();
        let graphics_srvs: BTreeSet<_> = plow_snow_vs
            .srvs
            .iter()
            .chain(&plow_snow_fs.srvs)
            .map(|b| b.resource)
            .collect();
        let uav_srv_transitions = compute_uavs.intersection(&graphics_srvs).copied().collect();

        Ok(Self {
            compute_uav_slots: plow_step.uav_slots(),
            vs_srv_slots: plow_snow_vs.srv_slots(),
            ps_srv_slots: plow_snow_fs.srv_slots(),
            plow_step,
            plow_snow_vs,
            plow_snow_fs,
            uav_srv_transitions,
        })
    }
}

#[cfg(windows)]
mod sys {
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11ComputeShader, ID3D11Device, ID3D11ShaderResourceView,
        ID3D11UnorderedAccessView,
    };

    use super::{
        BindPlan, DENSITY_BUFFER_BYTES, DISPATCH_GROUPS, DRAW_INSTANCES, DRAW_VERTICES,
        GranularResource, STATE_BUFFER_BYTES, assert_granular_layout,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, RawBuffer, Shared, compile_compute, compile_graphics,
        create_raw_buffer,
    };

    pub(crate) struct Pass {
        plan: BindPlan,
        solve: ID3D11ComputeShader,
        snow: GraphicsPipeline,
        state: RawBuffer,
        density: RawBuffer,
    }

    struct GranularFrame<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
        next: usize,
    }

    impl BindResources<GranularResource> for GranularFrame<'_> {
        fn cbv(&self, resource: GranularResource) -> Option<ID3D11Buffer> {
            match resource {
                GranularResource::Core(core) => self.shared.core_cbv(core),
                GranularResource::State | GranularResource::Density => None,
            }
        }

        fn srv(&self, resource: GranularResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                GranularResource::Core(core) => self.shared.core_srv(core, self.next),
                GranularResource::Density => self.pass.density.srv.clone(),
                GranularResource::State => None,
            }
        }

        fn uav(&self, resource: GranularResource) -> Option<ID3D11UnorderedAccessView> {
            match resource {
                GranularResource::Core(core) => self.shared.core_uav(core, self.next),
                GranularResource::State => Some(self.pass.state.uav.clone()),
                GranularResource::Density => Some(self.pass.density.uav.clone()),
            }
        }
    }

    impl Pass {
        pub(crate) fn new(device: &ID3D11Device) -> Result<Self, String> {
            const { assert_granular_layout() };
            let plan = BindPlan::build()?;
            let solve = compile_compute(device, "plow_step")?;
            let snow = compile_graphics(device, "plow_snow_vs", "plow_snow_fs")?;
            // D3D11 does not guarantee zero-filled default buffers, so match Metal's zeroed memory.
            let state = create_raw_buffer(device, STATE_BUFFER_BYTES, false, true)?;
            let density = create_raw_buffer(device, DENSITY_BUFFER_BYTES, true, true)?;
            Ok(Self {
                plan,
                solve,
                snow,
                state,
                density,
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (
                self.plan.compute_uav_slots,
                self.plan.vs_srv_slots,
                self.plan.ps_srv_slots,
            )
        }

        pub(crate) fn advance(&self, shared: &Shared, next: usize) {
            let frame = GranularFrame {
                shared,
                pass: self,
                next,
            };
            // `groupshared PlowScratch` and `[numthreads(256, 1, 1)]` live in the compiled CS 5.0
            // bytecode; D3D11 allocates threadgroup memory implicitly on Dispatch(1, 1, 1).
            shared.dispatch_compute(&self.solve, &self.plan.plow_step, &frame, DISPATCH_GROUPS);
        }

        pub(crate) fn draw(&self, shared: &Shared, next: usize) {
            let frame = GranularFrame {
                shared,
                pass: self,
                next,
            };
            shared.draw_strips(
                &self.snow,
                &self.plan.plow_snow_vs,
                &self.plan.plow_snow_fs,
                &frame,
                DRAW_VERTICES,
                DRAW_INSTANCES,
            );
        }

        #[cfg(test)]
        pub(crate) fn state_buffer(&self) -> ID3D11Buffer {
            self.state.buffer.clone()
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::DENSITIES;
        use effects_render::Snow;
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
            D3D11_USAGE_STAGING, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext,
        };

        use super::super::{GRAINS, STATE_BUFFER_BYTES};
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_seed_pile_buffer, create_warp_device, readback_bgra,
        };
        use crate::scene::{PileCopy, Scene};

        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Grain {
            pos: [f32; 2],
            vel: [f32; 2],
            radius: f32,
            mass: f32,
            lateral: f32,
            age: f32,
        }

        #[repr(C)]
        struct StateReadback {
            grains: [Grain; GRAINS],
            cut: u32,
            spilled: u32,
            residual: u32,
            serial: u32,
        }

        fn readback_state(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
            source: &ID3D11Buffer,
        ) -> StateReadback {
            const { assert!(size_of::<StateReadback>() == STATE_BUFFER_BYTES) };
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: STATE_BUFFER_BYTES as u32,
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                StructureByteStride: 0,
            };
            let mut staging = None;
            unsafe { device.CreateBuffer(&desc, None, Some(&mut staging)) }
                .expect("create state staging buffer");
            let staging = staging.unwrap();
            unsafe { context.CopyResource(&staging, source) };

            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }
                .expect("map state staging buffer");
            // SAFETY: `staging` is `STATE_BUFFER_BYTES == size_of::<StateReadback>()` bytes.
            let state = unsafe { mapped.pData.cast::<StateReadback>().read_unaligned() };
            unsafe { context.Unmap(&staging, 0) };
            state
        }

        #[test]
        fn warp_granular_pass_cuts_bed_draws_loose_snow_and_stays_premultiplied() {
            const WIDTH: u32 = 256;
            const HEIGHT: u32 = 128;
            const STEPS: usize = 10;

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let seed_buf = create_seed_pile_buffer(&device, 12 * 256);
            let seed_copy = [PileCopy {
                source: &seed_buf,
                src_slot: 0,
                dst_slot: 0,
            }];

            // Baseline: identical 12 pt floor bed with no plow active; granular pass must stay idle.
            let mut baseline = Scene::new(&device, &context).expect("create baseline scene");
            let mut base_snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            base_snow.set_power_scale(0.0);
            for step in 0..STEPS {
                let params = *base_snow.step(&[], &[]);
                let copies = if step == 0 { &seed_copy[..] } else { &[] };
                assert!(baseline.render(&rtv, WIDTH, HEIGHT, &params, copies));
            }
            assert!(
                !baseline.has_granular(),
                "inactive granular pass should not allocate or compile"
            );
            let base_pixels =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(base_pixels.iter().any(|&b| b != 0));

            // Active pass: sweep the blade across x = 80..140 over the same 12 pt floor bed.
            let mut plowed = Scene::new(&device, &context).expect("create plowed scene");
            let mut plow_snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            plow_snow.set_power_scale(0.0);
            for step in 0..STEPS {
                let x = 80.0 + step as f32 * 6.0;
                plow_snow.set_plow(Some([x, x + 6.0]), false);
                let params = *plow_snow.step(&[], &[]);
                let copies = if step == 0 { &seed_copy[..] } else { &[] };
                assert!(plowed.render(&rtv, WIDTH, HEIGHT, &params, copies));
            }
            assert!(plowed.has_granular());

            let plowed_pixels =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            let (translucent, over) = effects_render::premultiplied_check(&plowed_pixels);
            assert!(translucent > 0, "expected translucent plowed snow pixels");
            assert_eq!(over, 0, "found {over} non-premultiplied pixels");
            assert_ne!(
                plowed_pixels, base_pixels,
                "granular pass did not change the rendered image"
            );

            // Loose snow rises above the flat 12 pt bed, and the swept bed behind it is lower.
            let mut raised = 0usize;
            let mut lowered = 0usize;
            for (before, after) in base_pixels
                .chunks_exact(4)
                .zip(plowed_pixels.chunks_exact(4))
            {
                if before[3] == 0 && after[3] > 0 {
                    raised += 1;
                }
                if before[3] > 0 && after[3] < before[3] {
                    lowered += 1;
                }
            }
            assert!(raised > 0, "expected loose snow drawn above resting bed");
            assert!(lowered > 0, "expected blade cut to lower the resting bed");

            // Confirm the compute solver recorded cut mass and live grains in `PlowState`.
            let state_buf = plowed.plow_state().expect("granular state buffer");
            let state = readback_state(&device, &context, &state_buf);
            assert!(state.cut > 0, "expected positive cut volume in PlowState");
            assert!(
                state.grains.iter().any(|g| g.mass > 0.0),
                "expected at least one live grain in PlowState"
            );

            // Verify a following idle frame runs cleanly after SRV unbind.
            plow_snow.set_plow(None, false);
            let idle = *plow_snow.step(&[], &[]);
            assert!(plowed.render(&rtv, WIDTH, HEIGHT, &idle, &[]));
        }
    }
}

#[cfg(windows)]
pub(super) use sys::Pass;

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use effects_core::DENSITIES;
    use effects_render::{DOCK, Snow};

    use super::*;
    use crate::scene::plan::raw_buffer_elements;
    use crate::shaders;

    #[repr(C)]
    struct PlowGrainLayout {
        pos: [f32; 2],
        vel: [f32; 2],
        radius: f32,
        mass: f32,
        lateral: f32,
        age: f32,
    }

    #[repr(C)]
    struct PlowStateLayout {
        grains: [PlowGrainLayout; GRAINS],
        cut: u32,
        spilled: u32,
        residual: u32,
        serial: u32,
    }

    #[test]
    fn granular_buffer_sizes_offsets_and_dispatch_counts_match_wgsl() {
        assert_granular_layout();

        assert_eq!(size_of::<PlowGrainLayout>(), GRAIN_BYTES);
        assert_eq!(offset_of!(PlowGrainLayout, pos), 0);
        assert_eq!(offset_of!(PlowGrainLayout, vel), 8);
        assert_eq!(offset_of!(PlowGrainLayout, radius), 16);
        assert_eq!(offset_of!(PlowGrainLayout, mass), 20);
        assert_eq!(offset_of!(PlowGrainLayout, lateral), 24);
        assert_eq!(offset_of!(PlowGrainLayout, age), 28);

        assert_eq!(size_of::<PlowStateLayout>(), STATE_BUFFER_BYTES);
        assert_eq!(offset_of!(PlowStateLayout, cut), STATE_CUT_OFFSET);
        assert_eq!(offset_of!(PlowStateLayout, spilled), STATE_SPILLED_OFFSET);
        assert_eq!(offset_of!(PlowStateLayout, residual), STATE_RESIDUAL_OFFSET);
        assert_eq!(offset_of!(PlowStateLayout, serial), STATE_SERIAL_OFFSET);
        assert_eq!(STATE_BUFFER_BYTES, 8208);
        assert_eq!(raw_buffer_elements(STATE_BUFFER_BYTES), 2052);

        assert_eq!(DENSITY_CELLS, 32_768);
        assert_eq!(DENSITY_BUFFER_BYTES, 131_072);
        assert_eq!(raw_buffer_elements(DENSITY_BUFFER_BYTES), 32_768);

        assert_eq!(DISPATCH_GROUPS, 1);
        assert_eq!(DRAW_VERTICES, 4);
        assert_eq!(DRAW_INSTANCES, 1);
        assert_eq!(PLOW_SCRATCH_BYTES, 13_328);
        const { assert!(PLOW_SCRATCH_BYTES <= MAX_GROUPSHARED_BYTES) };

        let step = shaders::entry_point("plow_step").expect("plow_step");
        assert!(step.source.contains("[numthreads(256, 1, 1)]"));
        assert!(step.source.contains("groupshared PlowScratch bed;"));
        for offset in [
            STATE_CUT_OFFSET,
            STATE_SPILLED_OFFSET,
            STATE_RESIDUAL_OFFSET,
            STATE_SERIAL_OFFSET,
        ] {
            assert!(
                step.source.contains(&offset.to_string()),
                "expected PlowState byte offset {offset} in plow_step HLSL"
            );
        }
    }

    #[test]
    fn granular_active_condition_matches_plow_slot_bounds() {
        let mut snow = Snow::new(256.0, 128.0, DENSITIES[0].1, 30.0);
        let idle = *snow.step(&[], &[]);
        assert_eq!(idle.plow_slot, SLOTS as u32);
        assert!(!is_active(&idle));

        snow.set_plow(Some([80.0, 86.0]), false);
        let floor = *snow.step(&[], &[]);
        assert_eq!(floor.plow_slot, 0);
        assert!(is_active(&floor));

        let mut probe = idle;
        for slot in 0..SLOTS as u32 {
            probe.plow_slot = slot;
            assert!(is_active(&probe), "slot {slot} should be active");
        }
        probe.plow_slot = DOCK as u32;
        assert!(is_active(&probe));

        for inactive in [SLOTS as u32, SLOTS as u32 + 1, u32::MAX] {
            probe.plow_slot = inactive;
            assert!(!is_active(&probe), "slot {inactive} should be inactive");
        }
    }

    #[test]
    fn granular_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("granular bind plan");
        let stages = [
            ("plow_step", &plan.plow_step),
            ("plow_snow_vs", &plan.plow_snow_vs),
            ("plow_snow_fs", &plan.plow_snow_fs),
        ];

        for (name, stage) in stages {
            let entry = shaders::entry_point(name).expect(name);
            let planned =
                stage.cbvs.len() + stage.srvs.len() + stage.uavs.len() + stage.samplers.len();
            assert_eq!(planned, entry.bindings.len(), "binding count for {name}");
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

        assert_eq!(plan.compute_uav_slots, 4);
        assert_eq!(plan.vs_srv_slots, 0);
        assert_eq!(plan.ps_srv_slots, 2);
        assert_eq!(
            plan.uav_srv_transitions,
            vec![
                GranularResource::Core(ResourceId::HeightsRelaxed),
                GranularResource::Density,
            ]
        );

        assert!(GranularResource::State.supports(RegisterClass::Uav));
        assert!(!GranularResource::State.supports(RegisterClass::Srv));
        assert!(GranularResource::Density.supports(RegisterClass::Uav));
        assert!(GranularResource::Density.supports(RegisterClass::Srv));
        assert!(!GranularResource::Density.supports(RegisterClass::Cbv));
        assert_eq!(granular_resource(0, 12), Some(GranularResource::State));
        assert_eq!(granular_resource(0, 13), Some(GranularResource::Density));
        assert_eq!(granular_resource(0, 14), Some(GranularResource::Density));
        assert_eq!(
            granular_resource(0, 3),
            Some(GranularResource::Core(ResourceId::HeightsRelaxed))
        );
        assert_eq!(granular_resource(0, 99), None);
    }
}
