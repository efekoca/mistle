//! Dressed snowman pass (balls and eight accessories per head in one back-to-front draw).

use std::ops::Range;

use effects_core::SnowmanStyle;
use effects_render::atlas::SNOWMAN_SIZE;

use super::plan::{
    ResourceId, StageBindings, bgra_atlas_bytes, core_resource, max_mip_levels, stage_bindings,
    stage_bindings_with_base_instance,
};
use crate::shaders::{RegisterClass, Stage};

pub const ATLAS_WIDTH: usize = SNOWMAN_SIZE[0];
pub const ATLAS_HEIGHT: usize = SNOWMAN_SIZE[1];
pub const ATLAS_BYTES: usize = bgra_atlas_bytes(ATLAS_WIDTH, ATLAS_HEIGHT);
/// Down to 1/16 size for a starter snowball on a 1x screen, matching Metal.
pub const ATLAS_MIP_LEVELS: u32 = 5;

/// Shaded ball plus buttons (3), scarf, eyes (2), carrot nose and hat.
pub const PARTS_PER_BALL: usize = 9;
pub const DRAW_VERTICES: u32 = 4;
pub const UNIFORM_BUFFER_BYTES: usize = size_of::<Outfit>();

#[cfg(any(windows, test))]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/snowman.deflate"));

/// Mirrors `@group(0) @binding(17) var<uniform> outfit: vec2u` in `shaders/snowman.wgsl`,
/// padded to 16 bytes for Direct3D 11 constant-buffer alignment.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outfit {
    pub heads: u32,
    pub style: u32,
    pub _pad: [u32; 2],
}

/// Compile-time check that `Outfit` and atlas mip count satisfy D3D11 SM 5.0 rules.
pub const fn assert_snowman_layout() {
    const {
        assert!(UNIFORM_BUFFER_BYTES == 16);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(ATLAS_WIDTH == 960 && ATLAS_HEIGHT == 576);
        assert!(ATLAS_MIP_LEVELS >= 1);
        assert!(ATLAS_MIP_LEVELS <= max_mip_levels(ATLAS_WIDTH, ATLAS_HEIGHT));
    }
}

/// Converts a head bitmask and style into the `outfit` constant buffer payload.
pub const fn outfit(heads: u32, style: SnowmanStyle) -> Outfit {
    match style {
        SnowmanStyle::Plain => Outfit {
            heads: 0,
            style: 0,
            _pad: [0; 2],
        },
        SnowmanStyle::TopHat => Outfit {
            heads,
            style: 0,
            _pad: [0; 2],
        },
        SnowmanStyle::Beanie => Outfit {
            heads,
            style: 1,
            _pad: [0; 2],
        },
    }
}

/// Whether dressed snowmen replace the plain `balls` draw on this frame.
pub const fn is_active(ball_count: u32, outfit: Outfit) -> bool {
    ball_count >= 2 && outfit.heads != 0
}

/// Planned instanced triangle-strip draw with an explicit base-instance offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeDraw {
    pub vertices: u32,
    pub instances: u32,
    pub base_instance: u32,
}

/// Computes the vertex, instance and base-instance counts for a dressed-snowman ball range.
pub fn plan_draw(range: Range<usize>) -> Option<RangeDraw> {
    if range.is_empty() {
        return None;
    }
    Some(RangeDraw {
        vertices: DRAW_VERTICES,
        instances: (range.len() * PARTS_PER_BALL) as u32,
        base_instance: (range.start * PARTS_PER_BALL) as u32,
    })
}

/// Computes the vertex, instance and base-instance counts for a plain-ball fallback range.
pub fn plan_ball_draw(range: Range<usize>) -> Option<RangeDraw> {
    if range.is_empty() {
        return None;
    }
    Some(RangeDraw {
        vertices: DRAW_VERTICES,
        instances: range.len() as u32,
        base_instance: range.start as u32,
    })
}

/// Logical GPU resources bound by `snowman_vs` and `snowman_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SnowmanResource {
    Core(ResourceId),
    Outfit,
    Atlas,
    LinearSampler,
}

impl SnowmanResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Outfit => matches!(class, RegisterClass::Cbv),
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `snowman_vs` / `snowman_fs` to its resource.
pub const fn snowman_resource(group: u32, binding: u32) -> Option<SnowmanResource> {
    match (group, binding) {
        (0, 17) => Some(SnowmanResource::Outfit),
        (1, 0) => Some(SnowmanResource::Atlas),
        (1, 1) => Some(SnowmanResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(SnowmanResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the snowman graphics pipeline, including the explicit
/// `DrawBase` constant buffer added to `snowman_vs` because D3D11 `SV_InstanceID` omits
/// `StartInstanceLocation`.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub snowman_vs: StageBindings<SnowmanResource>,
    pub snowman_fs: StageBindings<SnowmanResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let resolve = |g, b, class| snowman_resource(g, b).filter(|res| res.supports(class));
        let snowman_vs = stage_bindings_with_base_instance(
            "snowman_vs",
            Stage::Vertex,
            SnowmanResource::Core(ResourceId::DrawBase),
            resolve,
        )?;
        let snowman_fs = stage_bindings("snowman_fs", Stage::Fragment, resolve)?;
        Ok(Self {
            vs_srv_slots: snowman_vs.srv_slots(),
            ps_srv_slots: snowman_fs.srv_slots(),
            snowman_vs,
            snowman_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use std::ops::Range;

    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11Texture2D,
    };

    use super::{
        ATLAS, ATLAS_HEIGHT, ATLAS_MIP_LEVELS, ATLAS_WIDTH, BindPlan, Outfit, SnowmanResource,
        UNIFORM_BUFFER_BYTES, assert_snowman_layout, plan_draw,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics_with_base_instance,
        create_bgra_atlas, create_dynamic_cbuffer, upload_cbuffer,
    };

    pub(crate) struct Pass {
        plan: BindPlan,
        pipeline: GraphicsPipeline,
        _atlas: ID3D11Texture2D,
        atlas_srv: ID3D11ShaderResourceView,
        uniforms: ID3D11Buffer,
    }

    struct SnowmanFrame<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
        next: usize,
    }

    impl BindResources<SnowmanResource> for SnowmanFrame<'_> {
        fn cbv(&self, resource: SnowmanResource) -> Option<ID3D11Buffer> {
            match resource {
                SnowmanResource::Core(core) => self.shared.core_cbv(core),
                SnowmanResource::Outfit => Some(self.pass.uniforms.clone()),
                SnowmanResource::Atlas | SnowmanResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: SnowmanResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                SnowmanResource::Core(core) => self.shared.core_srv(core, self.next),
                SnowmanResource::Atlas => Some(self.pass.atlas_srv.clone()),
                SnowmanResource::Outfit | SnowmanResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: SnowmanResource) -> Option<ID3D11SamplerState> {
            match resource {
                SnowmanResource::LinearSampler => Some(self.shared.linear_sampler()),
                SnowmanResource::Core(_) | SnowmanResource::Outfit | SnowmanResource::Atlas => None,
            }
        }
    }

    impl Pass {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            const { assert_snowman_layout() };
            let plan = BindPlan::build()?;
            let pipeline = compile_graphics_with_base_instance(device, "snowman_vs", "snowman_fs")?;
            let (atlas, atlas_srv) = create_bgra_atlas(
                device,
                context,
                ATLAS_WIDTH,
                ATLAS_HEIGHT,
                ATLAS,
                ATLAS_MIP_LEVELS,
                "snowman",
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

        pub(crate) fn atlas_srv(&self) -> &ID3D11ShaderResourceView {
            &self.atlas_srv
        }

        pub(crate) fn draw(
            &self,
            shared: &Shared,
            next: usize,
            outfit: Outfit,
            range: Range<usize>,
        ) {
            let Some(draw) = plan_draw(range) else {
                return;
            };
            if !upload_cbuffer(&shared.context, &self.uniforms, &outfit, "Outfit") {
                return;
            }
            let bindings = SnowmanFrame {
                shared,
                pass: self,
                next,
            };
            shared.with_base_instance(draw.base_instance, || {
                shared.draw_strips(
                    &self.pipeline,
                    &self.plan.snowman_vs,
                    &self.plan.snowman_fs,
                    &bindings,
                    draw.vertices,
                    draw.instances,
                );
            });
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::objects::{Desk, Saved};
        use effects_core::{DENSITIES, ObjectLayer, SnowmanStyle};
        use effects_render::Snow;

        use crate::scene::Scene;
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_warp_device, readback_bgra,
        };

        #[test]
        fn warp_snowman_renders_premultiplied_styles_and_nonzero_base_instance() {
            const WIDTH: u32 = 384;
            const HEIGHT: u32 = 216;

            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut desk = Desk::new(
                WIDTH as f64,
                HEIGHT as f64,
                &[
                    Saved {
                        x: 110.0,
                        radii: vec![28.0, 18.0],
                    },
                    Saved {
                        x: 274.0,
                        radii: vec![28.0, 18.0],
                    },
                ],
            );
            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            snow.set_power_scale(0.0);
            snow.set_desktop(&mut desk, ObjectLayer::Behind);
            let params = *snow.step(&[], &[]);
            assert_eq!(params.ball_count, 4);
            let heads = desk.snowman_heads();
            assert_eq!(heads, (1 << 1) | (1 << 3));

            // Plain style uses plain balls and keeps the snowman pass unloaded.
            scene.set_snowmen(heads, SnowmanStyle::Plain);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(!scene.has_snowman());
            let plain = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(plain.iter().any(|&b| b != 0));
            assert_eq!(effects_render::premultiplied_check(&plain).1, 0);

            // TopHat dresses both stacks with premultiplied accessories and changes the image.
            scene.set_snowmen(heads, SnowmanStyle::TopHat);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(scene.has_snowman());
            let tophat =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(tophat, plain, "snowman pass did not change the image");
            let (translucent, over) = effects_render::premultiplied_check(&tophat);
            assert!(translucent > 0, "expected antialiased snowman edges");
            assert_eq!(over, 0, "found {over} non-premultiplied snowman pixels");

            // Beanie switches the hat and scarf artwork.
            scene.set_snowmen(heads, SnowmanStyle::Beanie);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let beanie =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(beanie, plain);
            assert_ne!(beanie, tophat);
            assert_eq!(effects_render::premultiplied_check(&beanie).1, 0);

            // Split draw skipping ball 1 exercises non-zero base_instance = 18 (range 2..4):
            // the right snowman at x = 274 must match `beanie` pixel-for-pixel while the left
            // snowman's head is omitted.
            assert!(scene.render_skipping_ball(&rtv, WIDTH, HEIGHT, &params, &[], Some(1)));
            let split = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&split).1, 0);
            assert_ne!(split, beanie);
            let right_region_diff = (0..HEIGHT as usize).any(|y| {
                (192..WIDTH as usize).any(|x| {
                    let i = (y * WIDTH as usize + x) * 4;
                    split[i..i + 4] != beanie[i..i + 4]
                })
            });
            assert!(
                !right_region_diff,
                "non-zero base_instance altered the second snowman on the right half"
            );

            // Plain fallback also respects non-zero base_instance when splitting ball ranges.
            scene.set_snowmen(heads, SnowmanStyle::Plain);
            assert!(scene.render_skipping_ball(&rtv, WIDTH, HEIGHT, &params, &[], Some(1)));
            let split_plain =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(split_plain, plain);
            let right_plain_diff = (0..HEIGHT as usize).any(|y| {
                (192..WIDTH as usize).any(|x| {
                    let i = (y * WIDTH as usize + x) * 4;
                    split_plain[i..i + 4] != plain[i..i + 4]
                })
            });
            assert!(
                !right_plain_diff,
                "non-zero base_instance altered plain balls on the right half"
            );
        }
    }
}

#[cfg(windows)]
pub(super) use sys::Pass;

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::shaders;

    #[test]
    fn snowman_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_snowman_layout();
        assert_eq!(offset_of!(Outfit, heads), 0);
        assert_eq!(offset_of!(Outfit, style), 4);
        assert_eq!(offset_of!(Outfit, _pad), 8);
        assert_eq!(size_of::<Outfit>(), 16);

        assert_eq!(ATLAS_BYTES, 960 * 576 * 4);
        assert_eq!(ATLAS_MIP_LEVELS, 5);
        assert_eq!(
            effects_render::atlas::decompress(ATLAS, ATLAS_BYTES).len(),
            ATLAS_BYTES
        );

        let vs = shaders::entry_point("snowman_vs").expect("snowman_vs");
        assert!(
            vs.source
                .contains("cbuffer outfit : register(b1) { uint2 outfit; }")
        );
        let fs = shaders::entry_point("snowman_fs").expect("snowman_fs");
        assert!(fs.source.contains("tree_atlas.Sample(tree_linear, in_.uv)"));
    }

    #[test]
    fn snowman_outfit_active_conditions_and_base_instance_ranges_match_metal() {
        assert_eq!(
            outfit(0b1010, SnowmanStyle::Plain),
            Outfit {
                heads: 0,
                style: 0,
                _pad: [0; 2],
            }
        );
        assert_eq!(
            outfit(0b1010, SnowmanStyle::TopHat),
            Outfit {
                heads: 0b1010,
                style: 0,
                _pad: [0; 2],
            }
        );
        assert_eq!(
            outfit(0b1010, SnowmanStyle::Beanie),
            Outfit {
                heads: 0b1010,
                style: 1,
                _pad: [0; 2],
            }
        );

        let dressed = outfit(0b10, SnowmanStyle::TopHat);
        let plain = outfit(0b10, SnowmanStyle::Plain);
        let no_heads = outfit(0, SnowmanStyle::Beanie);

        assert!(!is_active(0, dressed));
        assert!(!is_active(1, dressed));
        assert!(is_active(2, dressed));
        assert!(is_active(24, dressed));
        assert!(!is_active(4, plain));
        assert!(!is_active(4, no_heads));

        assert_eq!(plan_draw(0..0), None);
        assert_eq!(plan_draw(3..3), None);
        assert_eq!(
            plan_draw(0..2),
            Some(RangeDraw {
                vertices: 4,
                instances: 18,
                base_instance: 0,
            })
        );
        assert_eq!(
            plan_draw(2..5),
            Some(RangeDraw {
                vertices: 4,
                instances: 27,
                base_instance: 18,
            })
        );

        assert_eq!(plan_ball_draw(0..0), None);
        assert_eq!(
            plan_ball_draw(0..4),
            Some(RangeDraw {
                vertices: 4,
                instances: 4,
                base_instance: 0,
            })
        );
        assert_eq!(
            plan_ball_draw(2..5),
            Some(RangeDraw {
                vertices: 4,
                instances: 3,
                base_instance: 2,
            })
        );
    }

    #[test]
    fn snowman_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("snowman bind plan");

        let vs = shaders::entry_point("snowman_vs").expect("snowman_vs");
        let vs_planned = plan.snowman_vs.cbvs.len()
            + plan.snowman_vs.srvs.len()
            + plan.snowman_vs.uavs.len()
            + plan.snowman_vs.samplers.len();
        // Includes the injected DrawBase CBV at b2.
        assert_eq!(vs_planned, vs.bindings.len() + 1);
        assert_eq!(plan.snowman_vs.cbvs.len(), 3);
        assert_eq!(plan.snowman_vs.cbvs[0].register, 0);
        assert_eq!(
            plan.snowman_vs.cbvs[0].resource,
            SnowmanResource::Core(ResourceId::Params)
        );
        assert_eq!(plan.snowman_vs.cbvs[1].register, 1);
        assert_eq!(plan.snowman_vs.cbvs[1].resource, SnowmanResource::Outfit);
        assert_eq!(plan.snowman_vs.cbvs[2].register, 2);
        assert_eq!(
            plan.snowman_vs.cbvs[2].resource,
            SnowmanResource::Core(ResourceId::DrawBase)
        );

        let fs = shaders::entry_point("snowman_fs").expect("snowman_fs");
        let fs_planned = plan.snowman_fs.cbvs.len()
            + plan.snowman_fs.srvs.len()
            + plan.snowman_fs.uavs.len()
            + plan.snowman_fs.samplers.len();
        assert_eq!(fs_planned, fs.bindings.len());
        // Both stages read the pile under a ball that is still being gathered.
        let heights = SnowmanResource::Core(ResourceId::HeightsRelaxed);
        for stage in [&plan.snowman_vs, &plan.snowman_fs] {
            assert!(stage.srvs.iter().any(|b| b.resource == heights));
        }
        assert_eq!(plan.vs_srv_slots, 1);
        assert_eq!(plan.ps_srv_slots, 2);

        assert_eq!(
            snowman_resource(0, 0),
            Some(SnowmanResource::Core(ResourceId::Params))
        );
        assert_eq!(snowman_resource(0, 17), Some(SnowmanResource::Outfit));
        assert_eq!(snowman_resource(1, 0), Some(SnowmanResource::Atlas));
        assert_eq!(snowman_resource(1, 1), Some(SnowmanResource::LinearSampler));
        assert_eq!(snowman_resource(0, 16), None);
        assert!(SnowmanResource::Outfit.supports(RegisterClass::Cbv));
        assert!(!SnowmanResource::Outfit.supports(RegisterClass::Srv));
        assert!(SnowmanResource::Atlas.supports(RegisterClass::Srv));
        assert!(SnowmanResource::LinearSampler.supports(RegisterClass::Sampler));
    }
}
