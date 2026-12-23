//! Wallpaper motion pass (open air, aurora curtains, cozy lights, water/snow details, and geese).
//!
//! Draws into its own render target with no snow simulation state.

use super::plan::{StageBindings, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

/// Number of `f32` lanes in `Aurora` (`aurora.wgsl`).
pub use effects_core::wallpaper::motion::UNIFORM_FLOATS;
/// Byte size of the `Aurora` constant buffer (`64` bytes = `4 x float4` HLSL registers).
pub const UNIFORM_BUFFER_BYTES: usize = UNIFORM_FLOATS * size_of::<f32>();

/// Field offsets in `Aurora` (`aurora.wgsl`), verified against HLSL 16-byte cbuffer packing.
pub const CROP_OFFSET: usize = 0;
pub const SIZE_OFFSET: usize = 16;
pub const BEACON_OFFSET: usize = 24;
pub const STRENGTH_OFFSET: usize = 28;
pub const MOTION_OFFSET: usize = 32;
pub const AIR_OFFSET: usize = 48;

pub const CURTAIN_SEGMENTS: u32 = 64;
pub const CURTAIN_VERTICES: u32 = 2 * (CURTAIN_SEGMENTS + 1);
pub const QUAD_VERTICES: u32 = 4;

pub const AIR_STRIPS: u32 = 126;
pub const AURORA_STRIPS: u32 = 6;
pub const COZY_STRIPS: u32 = 16;
pub const BRIDGE_ULTRAWIDE_STRIPS: u32 = 18;
pub const WATER_DETAIL_STRIPS: u32 = 16;
pub const SNOW_DETAIL_STRIPS: u32 = 48;

pub const ULTRAWIDE_WIDTH: f32 = 5120.0;

pub const SCENE_FJORD: f32 = 0.0;
pub const SCENE_ALPINE: f32 = 1.0;
pub const SCENE_PINE: f32 = 2.0;
pub const SCENE_BRIDGE: f32 = 3.0;

/// Compile-time check that `[f32; 16]` matches D3D11 constant-buffer alignment and `Aurora`.
pub const fn assert_aurora_layout() {
    const {
        assert!(UNIFORM_BUFFER_BYTES == size_of::<[f32; 16]>());
        assert!(UNIFORM_BUFFER_BYTES == 64);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
    }
}

/// Whether `draw_motion` has a non-empty pixel viewport to draw into.
pub const fn can_draw(width: u32, height: u32) -> bool {
    width > 0 && height > 0
}

/// Whether the secondary water/snow detail draw runs for this frame.
pub const fn has_detail(params: &[f32; UNIFORM_FLOATS], detail_mix: f32) -> bool {
    detail_mix > 0.0 && params[7] > 0.0
}

/// Which graphics pipeline a motion draw uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionPipeline {
    Air,
    Aurora,
    Cozy,
    WaterDetail,
    SnowDetail,
}

/// One triangle-strip draw issued by `draw_motion`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionDraw {
    pub pipeline: MotionPipeline,
    pub vertices: u32,
    pub instances: u32,
    /// Uniform values to upload before this draw (`None` reuses the frame's own upload).
    pub uniforms: Option<[f32; UNIFORM_FLOATS]>,
}

/// Complete draw plan for one wallpaper-motion frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotionPlan {
    /// Mist, clouds, glints, chimneys and stars: drawn at every hour.
    pub air: MotionDraw,
    /// The lights of the scene. The Fjord has none by day.
    pub primary: Option<MotionDraw>,
    pub detail: Option<MotionDraw>,
}

/// Computes the exact pipelines, strip counts and uniform uploads for one `draw_motion` call.
///
/// Mirrors `crates/platform-mac/src/snow/aurora.rs`:
/// - `params[4]` is full artwork width (`5120.0` for ultrawide),
/// - `params[7]` is the strength of the lamps (`0.0` from dawn to dusk),
/// - `params[10]` is scene code (`0` Fjord, `1` Alpine, `2` Pine, `3` Bridge).
pub fn plan_motion(params: [f32; UNIFORM_FLOATS], detail_mix: f32) -> MotionPlan {
    let scene = params[10];
    let strength = params[7];

    let strips = |pipeline, vertices, instances| MotionDraw {
        pipeline,
        vertices,
        instances,
        uniforms: None,
    };
    let air = strips(MotionPipeline::Air, QUAD_VERTICES, AIR_STRIPS);
    let primary = if scene == SCENE_FJORD {
        // Strips: 0 lantern flash, 1..4 aurora curtains + reflection, 5 water shimmer.
        (strength > 0.0).then(|| strips(MotionPipeline::Aurora, CURTAIN_VERTICES, AURORA_STRIPS))
    } else {
        // Lantern Bridge has two extra lights in the ultrawide drawing.
        let wide = scene == SCENE_BRIDGE && params[4] == ULTRAWIDE_WIDTH;
        let count = if wide {
            BRIDGE_ULTRAWIDE_STRIPS
        } else {
            COZY_STRIPS
        };
        Some(strips(MotionPipeline::Cozy, QUAD_VERTICES, count))
    };

    let detail = if has_detail(&params, detail_mix) {
        let (detail_pipeline, detail_instances) = if scene == SCENE_FJORD || scene == SCENE_PINE {
            (MotionPipeline::WaterDetail, WATER_DETAIL_STRIPS)
        } else {
            (MotionPipeline::SnowDetail, SNOW_DETAIL_STRIPS)
        };
        // Only the short crossfade needs a second uniform upload.
        let uniforms = if detail_mix < 1.0 {
            let mut scaled = params;
            scaled[7] *= detail_mix;
            Some(scaled)
        } else {
            None
        };
        Some(MotionDraw {
            pipeline: detail_pipeline,
            vertices: QUAD_VERTICES,
            instances: detail_instances,
            uniforms,
        })
    } else {
        None
    };

    MotionPlan {
        air,
        primary,
        detail,
    }
}

/// Logical GPU resources used by wallpaper-motion shaders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AuroraResource {
    Uniforms,
}

impl AuroraResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Uniforms => matches!(class, RegisterClass::Cbv),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by wallpaper-motion shaders to its logical resource.
pub const fn aurora_resource(group: u32, binding: u32) -> Option<AuroraResource> {
    match (group, binding) {
        (0, 7) => Some(AuroraResource::Uniforms),
        _ => None,
    }
}

/// Table-driven register bindings for all six wallpaper-motion graphics pipelines.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub air_vs: StageBindings<AuroraResource>,
    pub air_fs: StageBindings<AuroraResource>,
    pub aurora_vs: StageBindings<AuroraResource>,
    pub aurora_fs: StageBindings<AuroraResource>,
    pub cozy_vs: StageBindings<AuroraResource>,
    pub cozy_fs: StageBindings<AuroraResource>,
    pub water_detail_vs: StageBindings<AuroraResource>,
    pub water_detail_fs: StageBindings<AuroraResource>,
    pub snow_detail_vs: StageBindings<AuroraResource>,
    pub snow_detail_fs: StageBindings<AuroraResource>,
    pub skein_vs: StageBindings<AuroraResource>,
    pub skein_fs: StageBindings<AuroraResource>,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                aurora_resource(g, b).filter(|res| res.supports(class))
            })
        };
        Ok(Self {
            air_vs: stage("air_vs", Stage::Vertex)?,
            air_fs: stage("air_fs", Stage::Fragment)?,
            aurora_vs: stage("aurora_vs", Stage::Vertex)?,
            aurora_fs: stage("aurora_fs", Stage::Fragment)?,
            cozy_vs: stage("cozy_vs", Stage::Vertex)?,
            cozy_fs: stage("cozy_fs", Stage::Fragment)?,
            water_detail_vs: stage("water_detail_vs", Stage::Vertex)?,
            water_detail_fs: stage("water_detail_fs", Stage::Fragment)?,
            snow_detail_vs: stage("snow_detail_vs", Stage::Vertex)?,
            snow_detail_fs: stage("snow_detail_fs", Stage::Fragment)?,
            skein_vs: stage("skein_vs", Stage::Vertex)?,
            skein_fs: stage("skein_fs", Stage::Fragment)?,
        })
    }
}

#[cfg(windows)]
mod sys {
    use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_BLEND_ONE, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer, ID3D11DepthStencilState,
        ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext, ID3D11InputLayout,
        ID3D11RasterizerState, ID3D11RenderTargetView,
    };

    use effects_core::wallpaper::skein;

    use super::{
        AuroraResource, BindPlan, MotionDraw, MotionPipeline, QUAD_VERTICES, UNIFORM_BUFFER_BYTES,
        UNIFORM_FLOATS, assert_aurora_layout, can_draw, plan_motion,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics, create_blend,
        create_dynamic_cbuffer, create_no_depth, create_rasterizer, upload_cbuffer,
    };
    use crate::scene::plan::{MAX_CBV_SLOTS, StageBindings};

    pub(crate) struct Pass {
        plan: BindPlan,
        air: GraphicsPipeline,
        aurora: GraphicsPipeline,
        cozy: GraphicsPipeline,
        water_detail: GraphicsPipeline,
        snow_detail: GraphicsPipeline,
        skein: GraphicsPipeline,
        uniforms: ID3D11Buffer,
    }

    impl BindResources<AuroraResource> for Pass {
        fn cbv(&self, resource: AuroraResource) -> Option<ID3D11Buffer> {
            match resource {
                AuroraResource::Uniforms => Some(self.uniforms.clone()),
            }
        }
    }

    impl Pass {
        pub(crate) fn new(device: &ID3D11Device) -> Result<Self, String> {
            const { assert_aurora_layout() };
            let plan = BindPlan::build()?;
            let air = compile_graphics(device, "air_vs", "air_fs")?;
            let aurora = compile_graphics(device, "aurora_vs", "aurora_fs")?;
            let cozy = compile_graphics(device, "cozy_vs", "cozy_fs")?;
            let water_detail = compile_graphics(device, "water_detail_vs", "water_detail_fs")?;
            let snow_detail = compile_graphics(device, "snow_detail_vs", "snow_detail_fs")?;
            let skein = compile_graphics(device, "skein_vs", "skein_fs")?;
            let uniforms = create_dynamic_cbuffer(device, UNIFORM_BUFFER_BYTES)?;
            Ok(Self {
                plan,
                air,
                aurora,
                cozy,
                water_detail,
                snow_detail,
                skein,
                uniforms,
            })
        }

        pub(crate) fn draw(
            &self,
            shared: &Shared,
            rtv: &ID3D11RenderTargetView,
            width: u32,
            height: u32,
            params: [f32; UNIFORM_FLOATS],
            detail_mix: f32,
        ) -> bool {
            self.draw_with(
                &shared.context,
                params,
                detail_mix,
                || shared.begin_transparent_pass(rtv, width, height),
                |pipeline, vs, ps, vertices, instances| {
                    shared.draw_strips(pipeline, vs, ps, self, vertices, instances);
                },
                || shared.end_transparent_pass(),
            )
        }

        fn draw_with(
            &self,
            context: &ID3D11DeviceContext,
            params: [f32; UNIFORM_FLOATS],
            detail_mix: f32,
            begin: impl FnOnce(),
            mut draw_strips: impl FnMut(
                &GraphicsPipeline,
                &StageBindings<AuroraResource>,
                &StageBindings<AuroraResource>,
                u32,
                u32,
            ),
            end: impl FnOnce(),
        ) -> bool {
            let motion = plan_motion(params, detail_mix);
            if !upload_cbuffer(context, &self.uniforms, &params, "Aurora") {
                return false;
            }

            begin();
            self.issue_draw(motion.air, &mut draw_strips);
            if let Some(primary) = motion.primary {
                self.issue_draw(primary, &mut draw_strips);
            }

            if let Some(detail) = motion.detail {
                if let Some(ref values) = detail.uniforms
                    && !upload_cbuffer(context, &self.uniforms, values, "Aurora detail")
                {
                    end();
                    return false;
                }
                self.issue_draw(detail, &mut draw_strips);
            }

            end();
            true
        }

        fn issue_draw(
            &self,
            draw: MotionDraw,
            draw_strips: &mut impl FnMut(
                &GraphicsPipeline,
                &StageBindings<AuroraResource>,
                &StageBindings<AuroraResource>,
                u32,
                u32,
            ),
        ) {
            let (pipeline, vs, ps) = match draw.pipeline {
                MotionPipeline::Air => (&self.air, &self.plan.air_vs, &self.plan.air_fs),
                MotionPipeline::Aurora => {
                    (&self.aurora, &self.plan.aurora_vs, &self.plan.aurora_fs)
                }
                MotionPipeline::Cozy => (&self.cozy, &self.plan.cozy_vs, &self.plan.cozy_fs),
                MotionPipeline::WaterDetail => (
                    &self.water_detail,
                    &self.plan.water_detail_vs,
                    &self.plan.water_detail_fs,
                ),
                MotionPipeline::SnowDetail => (
                    &self.snow_detail,
                    &self.plan.snow_detail_vs,
                    &self.plan.snow_detail_fs,
                ),
            };
            draw_strips(pipeline, vs, ps, draw.vertices, draw.instances);
        }
    }

    /// Standalone Direct3D 11 wallpaper-motion renderer without snow compute buffers or atlases.
    pub(crate) struct MotionRenderer {
        context: ID3D11DeviceContext,
        blend: ID3D11BlendState,
        rasterizer: ID3D11RasterizerState,
        depth_stencil: ID3D11DepthStencilState,
        pass: Pass,
    }

    impl MotionRenderer {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            let blend = create_blend(device, D3D11_BLEND_ONE)?;
            let rasterizer = create_rasterizer(device)?;
            let depth_stencil = create_no_depth(device)?;
            let pass = Pass::new(device)?;
            Ok(Self {
                context: context.clone(),
                blend,
                rasterizer,
                depth_stencil,
                pass,
            })
        }

        pub(crate) fn draw(
            &self,
            rtv: &ID3D11RenderTargetView,
            width: u32,
            height: u32,
            params: [f32; UNIFORM_FLOATS],
            detail_mix: f32,
        ) -> bool {
            if !can_draw(width, height) {
                return false;
            }
            self.pass.draw_with(
                &self.context,
                params,
                detail_mix,
                || self.begin_transparent_pass(rtv, width, height),
                |pipeline, vs, ps, vertices, instances| {
                    self.draw_strips(pipeline, vs, ps, vertices, instances);
                },
                || self.end_transparent_pass(),
            )
        }

        /// The geese, on a strip of sky at the full resolution of the screen.
        pub(crate) fn draw_skein(
            &self,
            rtv: &ID3D11RenderTargetView,
            width: u32,
            height: u32,
            params: [f32; skein::UNIFORM_FLOATS],
        ) -> bool {
            const { assert!(size_of::<[f32; skein::UNIFORM_FLOATS]>() == UNIFORM_BUFFER_BYTES) };
            let Pass {
                plan,
                skein,
                uniforms,
                ..
            } = &self.pass;
            if !can_draw(width, height)
                || !upload_cbuffer(&self.context, uniforms, &params, "Skein")
            {
                return false;
            }
            self.begin_transparent_pass(rtv, width, height);
            let birds = params[15] as u32;
            self.draw_strips(skein, &plan.skein_vs, &plan.skein_fs, QUAD_VERTICES, birds);
            self.end_transparent_pass();
            true
        }

        fn begin_transparent_pass(&self, rtv: &ID3D11RenderTargetView, width: u32, height: u32) {
            let viewport = D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: width as f32,
                Height: height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            };
            let rtvs = [Some(rtv.clone())];
            unsafe {
                self.context
                    .ClearRenderTargetView(rtv, &[0.0, 0.0, 0.0, 0.0]);
                self.context
                    .OMSetRenderTargets(Some(&rtvs), None::<&ID3D11DepthStencilView>);
                self.context.OMSetBlendState(&self.blend, None, u32::MAX);
                self.context.OMSetDepthStencilState(&self.depth_stencil, 0);
                self.context.RSSetState(&self.rasterizer);
                self.context.RSSetViewports(Some(&[viewport]));
                self.context.IASetInputLayout(None::<&ID3D11InputLayout>);
                self.context
                    .IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            }
        }

        fn draw_strips(
            &self,
            pipeline: &GraphicsPipeline,
            vs: &StageBindings<AuroraResource>,
            ps: &StageBindings<AuroraResource>,
            vertices: u32,
            instances: u32,
        ) {
            if vertices == 0 || instances == 0 {
                return;
            }
            let mut vs_cbvs: [Option<ID3D11Buffer>; MAX_CBV_SLOTS] =
                [const { None }; MAX_CBV_SLOTS];
            let vs_cbv_count = vs.cbv_slots();
            for b in &vs.cbvs {
                vs_cbvs[b.register as usize] = self.pass.cbv(b.resource);
            }

            let mut ps_cbvs: [Option<ID3D11Buffer>; MAX_CBV_SLOTS] =
                [const { None }; MAX_CBV_SLOTS];
            let ps_cbv_count = ps.cbv_slots();
            for b in &ps.cbvs {
                ps_cbvs[b.register as usize] = self.pass.cbv(b.resource);
            }

            unsafe {
                self.context.VSSetShader(&pipeline.vs, None);
                self.context.PSSetShader(&pipeline.ps, None);
                if vs_cbv_count > 0 {
                    self.context
                        .VSSetConstantBuffers(0, Some(&vs_cbvs[..vs_cbv_count]));
                }
                if ps_cbv_count > 0 {
                    self.context
                        .PSSetConstantBuffers(0, Some(&ps_cbvs[..ps_cbv_count]));
                }
                self.context.DrawInstanced(vertices, instances, 0, 0);
            }
        }

        fn end_transparent_pass(&self) {
            unsafe {
                self.context
                    .OMSetRenderTargets(None, None::<&ID3D11DepthStencilView>);
            }
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use super::super::{SCENE_ALPINE, SCENE_FJORD};
        use crate::scene::Scene;
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_warp_device, readback_bgra,
        };

        #[test]
        fn warp_aurora_and_motion_details_render_premultiplied_and_change_image() {
            const WIDTH: u32 = 384;
            const HEIGHT: u32 = 216;

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let fjord = [
                0.0,
                0.0,
                3840.0,
                2160.0,
                3840.0,
                2160.0,
                1.0,
                1.0,
                1.0,
                2.0,
                SCENE_FJORD,
                0.5,
                0.0,
                1.0,
                0.4,
                1.0,
            ];

            // Zero-sized viewport skips cleanly without lazily compiling motion shaders.
            assert!(!scene.draw_motion(&rtv, 0, HEIGHT, fjord, 1.0));
            assert!(!scene.has_aurora());

            // Aurora Fjord primary curtains + lighthouse without water details.
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, fjord, 0.0));
            assert!(scene.has_aurora());
            let base = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(
                base.iter().any(|&b| b != 0),
                "aurora rendered an empty image"
            );
            let (translucent, over) = effects_render::premultiplied_check(&base);
            assert!(translucent > 0, "expected translucent aurora pixels");
            assert_eq!(over, 0, "non-premultiplied aurora pixels: {over}");

            // Water details on Aurora Fjord add visible premultiplied light, and crossfade differs.
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, fjord, 1.0));
            let with_water =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            let (w_translucent, w_over) = effects_render::premultiplied_check(&with_water);
            assert!(w_translucent > 0);
            assert_eq!(w_over, 0, "non-premultiplied water-detail pixels: {w_over}");
            assert_ne!(
                with_water, base,
                "water detail pass did not change the image"
            );

            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, fjord, 0.5));
            let half_water =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&half_water).1, 0);
            assert_ne!(half_water, base);
            assert_ne!(half_water, with_water);

            // By day the lamps and the details rest, but the sky and the water still move.
            let mut day = fjord;
            day[7] = 0.0;
            day[12] = 1.0;
            day[13] = 0.0;
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, day, 0.0));
            let day_base =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(day_base.iter().any(|&b| b != 0));
            assert_eq!(effects_render::premultiplied_check(&day_base).1, 0);
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, day, 1.0));
            let day_detail =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(day_base, day_detail);
            day[15] = 0.0;
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, day, 1.0));
            let unborn =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(
                unborn.iter().all(|&b| b == 0),
                "light before the scene woke"
            );

            // Alpine Village cozy lights + snow details.
            let mut alpine = fjord;
            alpine[10] = SCENE_ALPINE;
            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, alpine, 0.0));
            let cozy = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(cozy.iter().any(|&b| b != 0), "cozy rendered an empty image");
            assert_eq!(effects_render::premultiplied_check(&cozy).1, 0);

            assert!(scene.draw_motion(&rtv, WIDTH, HEIGHT, alpine, 1.0));
            let with_snow_detail =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&with_snow_detail).1, 0);
            assert_ne!(
                with_snow_detail, cozy,
                "snow detail pass did not change the image"
            );

            // Wallpaper motion has no snow simulation state.
            assert_eq!(scene.current_slot(), 0);
        }
    }
}

#[cfg(windows)]
pub(crate) use sys::MotionRenderer;
#[cfg(windows)]
pub(super) use sys::Pass;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders;

    fn sample_params(scene: f32, width: f32, strength: f32) -> [f32; UNIFORM_FLOATS] {
        [
            0.0, 0.0, width, 2160.0, width, 2160.0, 1.25, strength, 1.0, 4.0, scene, 0.5, 0.3, 0.4,
            0.2, 1.0,
        ]
    }

    #[test]
    fn aurora_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_aurora_layout();
        let check_field = |name: &str, offset: usize, size: usize| {
            assert_eq!(offset % 4, 0, "{name} not 4-byte aligned");
            assert_eq!(
                offset / 16,
                (offset + size - 1) / 16,
                "{name} ({size}B at {offset}) crosses a 16-byte HLSL cbuffer register boundary"
            );
        };
        check_field("Aurora::crop", CROP_OFFSET, 16);
        check_field("Aurora::size", SIZE_OFFSET, 8);
        check_field("Aurora::beacon", BEACON_OFFSET, 4);
        check_field("Aurora::strength", STRENGTH_OFFSET, 4);
        check_field("Aurora::motion", MOTION_OFFSET, 16);
        check_field("Aurora::air", AIR_OFFSET, 16);
        assert_eq!(AIR_OFFSET + 16, UNIFORM_BUFFER_BYTES);

        let ep = shaders::entry_point("aurora_vs").expect("aurora_vs");
        assert!(ep.source.contains("cbuffer aurora : register(b0)"));
    }

    #[test]
    fn aurora_motion_plan_matches_metal_draw_counts_and_skip_conditions() {
        assert!(!can_draw(0, 0));
        assert!(!can_draw(0, 720));
        assert!(!can_draw(1280, 0));
        assert!(can_draw(1280, 720));

        // Fjord by day: no strips of its own, details skipped even when detail_mix = 1.
        let day = sample_params(SCENE_FJORD, 3840.0, 0.0);
        assert!(!has_detail(&day, 1.0));
        let day_plan = plan_motion(day, 1.0);
        assert_eq!(day_plan.air.pipeline, MotionPipeline::Air);
        assert_eq!(day_plan.air.vertices, 4);
        assert_eq!(day_plan.air.instances, 126);
        assert_eq!(day_plan.primary, None);
        assert_eq!(day_plan.detail, None);

        // Fjord at night: 6 strips (lantern, 4 aurora, water shimmer), details skipped for non-positive or NaN detail_mix.
        let fjord = sample_params(SCENE_FJORD, 3840.0, 0.75);
        for mix in [0.0, -0.25, f32::NAN] {
            assert!(!has_detail(&fjord, mix));
            let plan = plan_motion(fjord, mix);
            assert_eq!(plan.air, day_plan.air);
            let primary = plan.primary.expect("aurora");
            assert_eq!(primary.pipeline, MotionPipeline::Aurora);
            assert_eq!(primary.vertices, 130);
            assert_eq!(primary.instances, 6);
            assert_eq!(plan.detail, None);
        }

        // Crossfade scales only params[7] (strength) and requests a second upload.
        let fade_plan = plan_motion(fjord, 0.5);
        let detail = fade_plan.detail.expect("expected water detail");
        assert_eq!(detail.pipeline, MotionPipeline::WaterDetail);
        assert_eq!(detail.vertices, 4);
        assert_eq!(detail.instances, 16);
        let mut expected_scaled = fjord;
        expected_scaled[7] *= 0.5;
        assert_eq!(detail.uniforms, Some(expected_scaled));

        // Full detail_mix >= 1.0 reuses the primary uniform buffer without a second upload.
        for mix in [1.0, 1.5] {
            let full = plan_motion(fjord, mix).detail.expect("water detail");
            assert_eq!(full.pipeline, MotionPipeline::WaterDetail);
            assert_eq!(full.instances, 16);
            assert_eq!(full.uniforms, None);
        }

        // Alpine Village: 16 cozy quads + 48 snow-detail quads (same on ultrawide).
        for width in [3840.0, ULTRAWIDE_WIDTH] {
            let alpine = sample_params(SCENE_ALPINE, width, 1.0);
            let plan = plan_motion(alpine, 1.0);
            let primary = plan.primary.expect("village lights");
            assert_eq!(primary.pipeline, MotionPipeline::Cozy);
            assert_eq!(primary.vertices, 4);
            assert_eq!(primary.instances, 16);
            let detail = plan.detail.expect("snow detail");
            assert_eq!(detail.pipeline, MotionPipeline::SnowDetail);
            assert_eq!(detail.vertices, 4);
            assert_eq!(detail.instances, 48);
        }

        // Pine Lake: 16 cozy quads + 16 water-detail quads.
        let pine = sample_params(SCENE_PINE, 3840.0, 1.0);
        let pine_plan = plan_motion(pine, 1.0);
        let pine_lights = pine_plan.primary.expect("cabin lights");
        assert_eq!(pine_lights.pipeline, MotionPipeline::Cozy);
        assert_eq!(pine_lights.instances, 16);
        let pine_detail = pine_plan.detail.expect("water detail");
        assert_eq!(pine_detail.pipeline, MotionPipeline::WaterDetail);
        assert_eq!(pine_detail.instances, 16);

        // Lantern Bridge: 16 quads on 3840 wide, 18 quads on 5120 ultrawide + 48 snow-detail quads.
        let bridge_std = plan_motion(sample_params(SCENE_BRIDGE, 3840.0, 1.0), 1.0);
        let bridge_lights = bridge_std.primary.expect("bridge lights");
        assert_eq!(bridge_lights.pipeline, MotionPipeline::Cozy);
        assert_eq!(bridge_lights.instances, 16);
        assert_eq!(
            bridge_std.detail.expect("snow detail").pipeline,
            MotionPipeline::SnowDetail
        );

        let bridge_wide = plan_motion(sample_params(SCENE_BRIDGE, ULTRAWIDE_WIDTH, 1.0), 1.0);
        let wide_lights = bridge_wide.primary.expect("bridge lights");
        assert_eq!(wide_lights.pipeline, MotionPipeline::Cozy);
        assert_eq!(wide_lights.instances, 18);
        let bridge_detail = bridge_wide.detail.expect("snow detail");
        assert_eq!(bridge_detail.pipeline, MotionPipeline::SnowDetail);
        assert_eq!(bridge_detail.instances, 48);

        // By day the cozy scenes keep their primary draw for the chimneys and skip the details.
        for scene in [SCENE_ALPINE, SCENE_PINE, SCENE_BRIDGE] {
            let plan = plan_motion(sample_params(scene, ULTRAWIDE_WIDTH, 0.0), 1.0);
            assert_eq!(
                plan.primary.expect("chimneys").pipeline,
                MotionPipeline::Cozy
            );
            assert_eq!(plan.detail, None);
        }
    }

    #[test]
    fn aurora_bind_plan_satisfies_every_motion_entry_point_binding() {
        let plan = BindPlan::build().expect("aurora bind plan");
        let stages = [
            ("air_vs", &plan.air_vs),
            ("air_fs", &plan.air_fs),
            ("aurora_vs", &plan.aurora_vs),
            ("aurora_fs", &plan.aurora_fs),
            ("cozy_vs", &plan.cozy_vs),
            ("cozy_fs", &plan.cozy_fs),
            ("water_detail_vs", &plan.water_detail_vs),
            ("water_detail_fs", &plan.water_detail_fs),
            ("snow_detail_vs", &plan.snow_detail_vs),
            ("snow_detail_fs", &plan.snow_detail_fs),
            ("skein_vs", &plan.skein_vs),
            ("skein_fs", &plan.skein_fs),
        ];

        for (name, stage) in stages {
            let entry = shaders::entry_point(name).expect(name);
            let planned =
                stage.cbvs.len() + stage.srvs.len() + stage.uavs.len() + stage.samplers.len();
            assert_eq!(planned, entry.bindings.len(), "binding count for {name}");
            assert_eq!(stage.cbvs.len(), 1, "expected single CBV in {name}");
            assert_eq!(stage.cbvs[0].register, 0);
            assert_eq!(stage.cbvs[0].resource, AuroraResource::Uniforms);
            assert!(stage.srvs.is_empty(), "unexpected SRV in {name}");
            assert!(stage.uavs.is_empty(), "unexpected UAV in {name}");
            assert!(stage.samplers.is_empty(), "unexpected sampler in {name}");
        }

        assert_eq!(aurora_resource(0, 7), Some(AuroraResource::Uniforms));
        assert_eq!(aurora_resource(0, 0), None);
        assert!(AuroraResource::Uniforms.supports(RegisterClass::Cbv));
        assert!(!AuroraResource::Uniforms.supports(RegisterClass::Srv));
        assert!(!AuroraResource::Uniforms.supports(RegisterClass::Uav));
        assert!(!AuroraResource::Uniforms.supports(RegisterClass::Sampler));
    }
}
