//! Star gate and star-fir path pass (back and front batches sandwiching the actor and snow).

use effects_core::star_path::Stage as PathStage;
use effects_render::atlas::STAR_FIR_SIZE;

use super::plan::{ResourceId, StageBindings, bgra_atlas_bytes, core_resource, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

pub const ATLAS_WIDTH: usize = STAR_FIR_SIZE[0];
pub const ATLAS_HEIGHT: usize = STAR_FIR_SIZE[1];
pub const ATLAS_BYTES: usize = bgra_atlas_bytes(ATLAS_WIDTH, ATLAS_HEIGHT);
pub const ATLAS_MIP_LEVELS: u32 = 1;

pub const DRAW_VERTICES: u32 = 4;
/// Two lane ends (entrance and exit).
pub const END_INSTANCES: u32 = 2;
/// Two ends, the flying star crown, 28 trail segments and 24 sparkles.
pub const FLIGHT_INSTANCES: u32 = 2 + 1 + 28 + 24;
/// Two ends, the landed crown and 16 falling bough flakes per side.
pub const FIR_INSTANCES: u32 = 2 + 1 + 2 * 16;

pub const UNIFORM_BUFFER_BYTES: usize = size_of::<PathUniforms>();

#[cfg(any(windows, test))]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/star-fir.deflate"));

/// Mirrors `PathUniforms` in `shaders/star-path.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PathUniforms {
    /// `[clip_left, clip_right, ground, front_layer]`.
    pub lane: [f32; 4],
    /// `[gate_left, gate_right, flight_elapsed, flight_duration]`.
    pub gate: [f32; 4],
    /// `[fir_left, fir_right, pressure_left, pressure_right]`.
    pub fir: [f32; 4],
}

/// Compile-time check that `PathUniforms` satisfies D3D11 constant-buffer layout rules.
pub const fn assert_star_path_layout() {
    const {
        assert!(UNIFORM_BUFFER_BYTES == 48);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(ATLAS_WIDTH == 480 && ATLAS_HEIGHT == 348);
        assert!(END_INSTANCES == 2);
        assert!(FLIGHT_INSTANCES == 55);
        assert!(FIR_INSTANCES == 35);
    }
}

/// Packs `stage` and layer flag `front` into the `PathUniforms` constant buffer payload.
pub fn uniforms(stage: PathStage, front: bool) -> PathUniforms {
    let [elapsed, duration] = stage.flight.unwrap_or([-1.0, 0.0]);
    PathUniforms {
        lane: [stage.clip[0], stage.clip[1], stage.ground, f32::from(front)],
        gate: [stage.gates[0], stage.gates[1], elapsed, duration],
        fir: [
            stage.firs[0],
            stage.firs[1],
            stage.pressure[0],
            stage.pressure[1],
        ],
    }
}

/// Instance count for one star-path layer (`front == false` draws only the two back ends).
pub fn instances(stage: PathStage, front: bool) -> u32 {
    // Two ends. Only the front can shed flakes or carry the star and its trail.
    if !front {
        END_INSTANCES
    } else if stage.flight.is_some() {
        FLIGHT_INSTANCES
    } else if stage.firs != [0.0; 2] {
        FIR_INSTANCES
    } else {
        END_INSTANCES
    }
}

/// Logical GPU resources bound by `path_vs` and `path_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StarPathResource {
    Core(ResourceId),
    Uniforms,
    Atlas,
    LinearSampler,
}

impl StarPathResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Uniforms => matches!(class, RegisterClass::Cbv),
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `path_vs` / `path_fs` to its resource.
pub const fn star_path_resource(group: u32, binding: u32) -> Option<StarPathResource> {
    match (group, binding) {
        (0, 16) => Some(StarPathResource::Uniforms),
        (1, 0) => Some(StarPathResource::Atlas),
        (1, 1) => Some(StarPathResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(StarPathResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the star-path graphics pipeline.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub path_vs: StageBindings<StarPathResource>,
    pub path_fs: StageBindings<StarPathResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                star_path_resource(g, b).filter(|res| res.supports(class))
            })
        };
        let path_vs = stage("path_vs", Stage::Vertex)?;
        let path_fs = stage("path_fs", Stage::Fragment)?;
        Ok(Self {
            vs_srv_slots: path_vs.srv_slots(),
            ps_srv_slots: path_fs.srv_slots(),
            path_vs,
            path_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use effects_core::star_path::Stage as PathStage;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11Texture2D,
    };

    use super::{
        ATLAS, ATLAS_HEIGHT, ATLAS_MIP_LEVELS, ATLAS_WIDTH, BindPlan, DRAW_VERTICES,
        StarPathResource, UNIFORM_BUFFER_BYTES, assert_star_path_layout, instances, uniforms,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics, create_bgra_atlas,
        create_dynamic_cbuffer, upload_cbuffer,
    };

    pub(crate) struct Pass {
        plan: BindPlan,
        pipeline: GraphicsPipeline,
        _atlas: ID3D11Texture2D,
        atlas_srv: ID3D11ShaderResourceView,
        uniforms: ID3D11Buffer,
    }

    struct StarPathFrame<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
    }

    impl BindResources<StarPathResource> for StarPathFrame<'_> {
        fn cbv(&self, resource: StarPathResource) -> Option<ID3D11Buffer> {
            match resource {
                StarPathResource::Core(core) => self.shared.core_cbv(core),
                StarPathResource::Uniforms => Some(self.pass.uniforms.clone()),
                StarPathResource::Atlas | StarPathResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: StarPathResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                StarPathResource::Atlas => Some(self.pass.atlas_srv.clone()),
                StarPathResource::Core(_)
                | StarPathResource::Uniforms
                | StarPathResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: StarPathResource) -> Option<ID3D11SamplerState> {
            match resource {
                StarPathResource::LinearSampler => Some(self.shared.linear_sampler()),
                StarPathResource::Core(_)
                | StarPathResource::Uniforms
                | StarPathResource::Atlas => None,
            }
        }
    }

    impl Pass {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            const { assert_star_path_layout() };
            let plan = BindPlan::build()?;
            let pipeline = compile_graphics(device, "path_vs", "path_fs")?;
            let (atlas, atlas_srv) = create_bgra_atlas(
                device,
                context,
                ATLAS_WIDTH,
                ATLAS_HEIGHT,
                ATLAS,
                ATLAS_MIP_LEVELS,
                "star-fir",
            )?;
            let uniforms = create_dynamic_cbuffer(device, UNIFORM_BUFFER_BYTES)?;
            Ok(Self {
                plan,
                pipeline,
                _atlas: atlas,
                atlas_srv,
                uniforms,
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (0, self.plan.vs_srv_slots, self.plan.ps_srv_slots)
        }

        pub(crate) fn draw(&self, shared: &Shared, stage: PathStage, front: bool) {
            let values = uniforms(stage, front);
            if !upload_cbuffer(&shared.context, &self.uniforms, &values, "PathUniforms") {
                return;
            }
            let bindings = StarPathFrame { shared, pass: self };
            shared.draw_strips(
                &self.pipeline,
                &self.plan.path_vs,
                &self.plan.path_fs,
                &bindings,
                DRAW_VERTICES,
                instances(stage, front),
            );
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::visit::Visit;
        use effects_core::{DENSITIES, Rect};
        use effects_render::Snow;

        use crate::scene::Scene;
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_warp_device, readback_bgra,
        };

        #[test]
        fn warp_star_path_renders_gates_flight_and_fir_premultiplied_and_stays_lazy() {
            const WIDTH: u32 = 400;
            const HEIGHT: u32 = 144;
            let dock = Some(Rect::new(56.0, 115.0, 288.0, 29.0));

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 60.0);
            snow.set_power_scale(0.0);
            snow.set_dock(dock);
            let params = *snow.step(&[], &[]);

            // Idle scene never compiles or allocates the star-path pass.
            scene.transition(&snow, None);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_star_path());
            let blank = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(blank.iter().all(|&b| b == 0));

            // Collect real visit stages for the open gate, mid-flight star, and landed fir.
            let mut visit = Visit::default();
            visit.start([f64::from(WIDTH), f64::from(HEIGHT)], dock, &[]);
            let mut gate_stage = None;
            let mut flight_stage = None;
            let mut fir_stage = None;
            for _ in 0..1200 {
                visit.step(
                    1.0 / 60.0,
                    [f64::from(WIDTH), f64::from(HEIGHT)],
                    dock,
                    false,
                );
                if !visit.running() {
                    break;
                }
                let Some(stage) = visit.stage() else {
                    continue;
                };
                if gate_stage.is_none() && stage.flight.is_none() && stage.gates[0] == 1.0 {
                    gate_stage = Some(stage);
                }
                if flight_stage.is_none()
                    && let Some([elapsed, duration]) = stage.flight
                    && (elapsed - duration * 0.5).abs() < 0.02
                {
                    flight_stage = Some(stage);
                }
                if fir_stage.is_none() && stage.firs[0] >= 0.95 {
                    fir_stage = Some(stage);
                }
            }
            let gate_stage = gate_stage.expect("visit gate stage");
            let flight_stage = flight_stage.expect("visit flight stage");
            let fir_stage = fir_stage.expect("visit fir stage");

            // Render open star gate.
            scene.clear_transition();
            scene.transition(&snow, Some(gate_stage));
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(scene.has_star_path());
            let gate_px =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(gate_px, blank, "star gate did not change the image");
            let (g_translucent, g_over) = effects_render::premultiplied_check(&gate_px);
            assert!(g_translucent > 0);
            assert_eq!(g_over, 0, "found {g_over} non-premultiplied gate pixels");

            // Render flying star + trail + sparkles (55 front instances).
            scene.clear_transition();
            scene.transition(&snow, Some(flight_stage));
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let flight_px =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(flight_px, blank);
            assert_ne!(flight_px, gate_px);
            assert_eq!(effects_render::premultiplied_check(&flight_px).1, 0);

            // Render landed star-fir sampling `star-fir.deflate`.
            scene.clear_transition();
            scene.transition(&snow, Some(fir_stage));
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let fir_px =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(fir_px, blank);
            assert_ne!(fir_px, gate_px);
            assert_eq!(effects_render::premultiplied_check(&fir_px).1, 0);

            // Clearing the transition returns to a blank frame.
            scene.clear_transition();
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let cleared =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(cleared, blank);
        }
    }
}

#[cfg(windows)]
pub(super) use sys::Pass;

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use effects_core::plow::Plow;
    use effects_core::visit::Visit;
    use effects_core::{DENSITIES, Rect};
    use effects_render::Snow;

    use super::*;
    use crate::shaders;

    #[test]
    fn star_path_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_star_path_layout();
        assert_eq!(offset_of!(PathUniforms, lane), 0);
        assert_eq!(offset_of!(PathUniforms, gate), 16);
        assert_eq!(offset_of!(PathUniforms, fir), 32);
        assert_eq!(size_of::<PathUniforms>(), 48);

        assert_eq!(ATLAS_BYTES, 480 * 348 * 4);
        assert_eq!(
            effects_render::atlas::decompress(ATLAS, ATLAS_BYTES).len(),
            ATLAS_BYTES
        );

        let vs = shaders::entry_point("path_vs").expect("path_vs");
        assert!(
            vs.source
                .contains("cbuffer path : register(b1) { PathUniforms path; }")
        );
    }

    #[test]
    fn star_path_uniforms_and_instance_counts_match_metal() {
        let size = [400.0, 144.0];
        let dock = Some(Rect::new(56.0, 115.0, 288.0, 29.0));

        // Visit produces gate-only and flight stages.
        let mut visit = Visit::default();
        visit.start(size, dock, &[]);
        let mut gate_only = None;
        let mut flying = None;
        for _ in 0..1200 {
            visit.step(1.0 / 60.0, size, dock, false);
            if !visit.running() {
                break;
            }
            if let Some(stage) = visit.stage() {
                if gate_only.is_none() && stage.flight.is_none() && stage.firs == [0.0; 2] {
                    gate_only = Some(stage);
                }
                if flying.is_none() && stage.flight.is_some() {
                    flying = Some(stage);
                }
            }
        }
        let gate_only = gate_only.expect("gate-only stage");
        let flying = flying.expect("flight stage");

        assert_eq!(instances(gate_only, false), END_INSTANCES);
        assert_eq!(instances(gate_only, true), END_INSTANCES);
        let back_u = uniforms(gate_only, false);
        let front_u = uniforms(gate_only, true);
        assert_eq!(back_u.lane[3], 0.0);
        assert_eq!(front_u.lane[3], 1.0);
        assert_eq!(
            back_u.lane[0..3],
            [gate_only.clip[0], gate_only.clip[1], gate_only.ground]
        );
        assert_eq!(
            back_u.gate,
            [gate_only.gates[0], gate_only.gates[1], -1.0, 0.0]
        );
        assert_eq!(
            back_u.fir,
            [
                gate_only.firs[0],
                gate_only.firs[1],
                gate_only.pressure[0],
                gate_only.pressure[1],
            ]
        );

        assert_eq!(instances(flying, false), END_INSTANCES);
        assert_eq!(instances(flying, true), FLIGHT_INSTANCES);
        let [elapsed, duration] = flying.flight.unwrap();
        assert_eq!(
            uniforms(flying, true).gate,
            [flying.gates[0], flying.gates[1], elapsed, duration]
        );

        // Plow on a shelf produces fir-only stages (`flight == None`, `firs != [0, 0]`).
        let mut plow = Plow::default();
        plow.start(size, dock);
        let fir_stage = (0..120)
            .find_map(|_| {
                plow.step(1.0 / 60.0, size, dock, false, false)
                    .and_then(|f| f.stage)
                    .filter(|s| s.firs != [0.0; 2])
            })
            .expect("plow fir stage");
        assert!(fir_stage.flight.is_none());
        assert_eq!(instances(fir_stage, false), END_INSTANCES);
        assert_eq!(instances(fir_stage, true), FIR_INSTANCES);

        // `Snow::transition` honours Reduce Motion by clearing the stage.
        let mut snow = Snow::new(400.0, 144.0, DENSITIES[0].1, 60.0);
        snow.set_dock(dock);
        assert_eq!(snow.transition(None, Some(gate_only)), Some(gate_only));
        snow.set_reduce_motion(true);
        assert_eq!(snow.transition(Some(gate_only), Some(gate_only)), None);
    }

    #[test]
    fn star_path_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("star_path bind plan");
        for (name, stage) in [("path_vs", &plan.path_vs), ("path_fs", &plan.path_fs)] {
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

        assert_eq!(plan.vs_srv_slots, 0);
        assert_eq!(plan.ps_srv_slots, 1);
        assert_eq!(
            star_path_resource(0, 0),
            Some(StarPathResource::Core(ResourceId::Params))
        );
        assert_eq!(star_path_resource(0, 16), Some(StarPathResource::Uniforms));
        assert_eq!(star_path_resource(1, 0), Some(StarPathResource::Atlas));
        assert_eq!(
            star_path_resource(1, 1),
            Some(StarPathResource::LinearSampler)
        );
        assert_eq!(star_path_resource(0, 17), None);
        assert!(StarPathResource::Uniforms.supports(RegisterClass::Cbv));
        assert!(!StarPathResource::Uniforms.supports(RegisterClass::Srv));
        assert!(StarPathResource::Atlas.supports(RegisterClass::Srv));
        assert!(StarPathResource::LinearSampler.supports(RegisterClass::Sampler));
    }
}
