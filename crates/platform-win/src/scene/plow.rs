//! Articulated snow plow pass (nine rigid parts in one draw, behind simulated snow).

use effects_core::plow::Pose;
use effects_render::atlas::PLOW_SIZE;

use super::plan::{ResourceId, StageBindings, bgra_atlas_bytes, core_resource, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

pub const ATLAS_WIDTH: usize = PLOW_SIZE[0];
pub const ATLAS_HEIGHT: usize = PLOW_SIZE[1];
pub const ATLAS_BYTES: usize = bgra_atlas_bytes(ATLAS_WIDTH, ATLAS_HEIGHT);
pub const ATLAS_MIP_LEVELS: u32 = 1;

pub const PARTS: usize = 9;
/// Windows-only vehicle scale (must match `WIN_PLOW_SCALE` in `build.rs`): reduces the nominal
/// 160×80 pt (164×88 pt swept with beacon) snowplow to ~93×46 pt (~95×51 pt swept), matching
/// Windows 11's 48 pt taskbar at ~1.06× (in line with macOS's ~1.0× Dock ratio).
pub const SCALE: f32 = 0.58;
pub const DRAW_VERTICES: u32 = 4;
pub const DRAW_INSTANCES: u32 = PARTS as u32;
pub const SPRITE_BYTES: usize = size_of::<Sprite>();
pub const UNIFORM_BUFFER_BYTES: usize = PARTS * SPRITE_BYTES;

#[cfg(any(windows, test))]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/plow.deflate"));

/// Mirrors `PlowSprite` in `shaders/plow.wgsl`. All distances, including atlas coordinates, are
/// in points.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sprite {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub tile: [f32; 2],
    pub pivot: [f32; 2],
    pub angle: f32,
    pub glow: f32,
    pub clip: [f32; 2],
}

/// Compile-time check that `PlowSprite` satisfies D3D11 constant-buffer array packing rules.
pub const fn assert_plow_layout() {
    const {
        assert!(SPRITE_BYTES == 48);
        assert!(SPRITE_BYTES % 16 == 0);
        assert!(PARTS == 9);
        assert!(UNIFORM_BUFFER_BYTES == 432);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(ATLAS_WIDTH == 660 && ATLAS_HEIGHT == 309);
    }
}

/// Whether `pose` has positive opacity and intersects its horizontal clip lane.
pub fn is_visible(pose: Pose) -> bool {
    let [left, right] = pose.clip;
    let tip = pose.anchor[0] + 100.0;
    pose.opacity > 0.0 && left < right && tip + 4.0 * SCALE > left && tip - 160.0 * SCALE < right
}

/// Constant blend factor applied uniformly across overlapping vehicle parts.
pub fn blend_opacity(pose: Pose) -> f32 {
    pose.opacity.clamp(0.0, 1.0)
}

/// Builds the nine rigid vehicle parts in back-to-front paint order, scaled by [`SCALE`] about
/// the lowered blade cutting edge `(pose.anchor[0] + 100.0, pose.anchor[1])`.
pub fn sprites(pose: Pose) -> [Sprite; PARTS] {
    let bob = pose.bob.clamp(0.0, 1.5);
    let lift = (-16.0_f32).to_radians() * pose.lift.clamp(0.0, 1.0);
    let tip = pose.anchor[0] + 100.0;
    let part = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4], pivot, angle| Sprite {
        origin: [tip + (x - 100.0) * SCALE, pose.anchor[1] + y * SCALE],
        size: [w, h],
        tile: [u, v],
        pivot,
        angle,
        glow: 0.0,
        clip: pose.clip,
    };
    let rotor = |x| {
        part(
            [x, -34.0],
            [149.0, 62.0, 34.0, 34.0],
            [17.0, 17.0],
            pose.wheel / SCALE,
        )
    };
    let shade = |x| part([x, -34.0], [185.0, 62.0, 34.0, 34.0], [17.0, 17.0], 0.0);
    let (beacon, lamp, glow) = if pose.reduced {
        (183.0, 183.0, 0.0)
    } else {
        (123.0, 153.0, pose.beacon.clamp(0.0, 1.0))
    };
    // Paint order: body, snow, blade, rear rotor/shade, front rotor/shade, beacon, headlight.
    // Only the chassis and its attachments ride the suspension bob.
    [
        part(
            [-60.0, -70.0 - bob],
            [1.0, 1.0, 120.0, 59.0],
            [60.0, 53.0],
            0.0,
        ),
        part(
            [-58.0, -72.0 - bob],
            [1.0, 62.0, 94.0, 17.0],
            [68.0, 4.0],
            0.0,
        ),
        part([50.0, -40.0], [97.0, 62.0, 50.0, 40.0], [7.0, 21.0], lift),
        rotor(-50.0),
        shade(-50.0),
        rotor(16.0),
        shade(16.0),
        Sprite {
            glow,
            ..part(
                [-4.0, -88.0 - bob],
                [beacon, 1.0, 28.0, 28.0],
                [14.0, 14.0],
                0.0,
            )
        },
        part(
            [41.0, -47.0 - bob],
            [lamp, 31.0, 28.0, 26.0],
            [14.0, 13.0],
            0.0,
        ),
    ]
}

/// Logical GPU resources bound by `plow_vs` and `plow_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlowResource {
    Core(ResourceId),
    Sprites,
    Atlas,
    LinearSampler,
}

impl PlowResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Sprites => matches!(class, RegisterClass::Cbv),
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `plow_vs` / `plow_fs` to its resource.
pub const fn plow_resource(group: u32, binding: u32) -> Option<PlowResource> {
    match (group, binding) {
        (0, 9) => Some(PlowResource::Sprites),
        (1, 0) => Some(PlowResource::Atlas),
        (1, 1) => Some(PlowResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(PlowResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the plow graphics pipeline.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub plow_vs: StageBindings<PlowResource>,
    pub plow_fs: StageBindings<PlowResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                plow_resource(g, b).filter(|res| res.supports(class))
            })
        };
        let plow_vs = stage("plow_vs", Stage::Vertex)?;
        let plow_fs = stage("plow_fs", Stage::Fragment)?;
        Ok(Self {
            vs_srv_slots: plow_vs.srv_slots(),
            ps_srv_slots: plow_fs.srv_slots(),
            plow_vs,
            plow_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use effects_core::plow::Pose;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11Texture2D,
    };

    use super::{
        ATLAS, ATLAS_HEIGHT, ATLAS_MIP_LEVELS, ATLAS_WIDTH, BindPlan, DRAW_INSTANCES,
        DRAW_VERTICES, PlowResource, UNIFORM_BUFFER_BYTES, assert_plow_layout, blend_opacity,
        sprites,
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

    struct PlowFrame<'a> {
        shared: &'a Shared,
        pass: &'a Pass,
    }

    impl BindResources<PlowResource> for PlowFrame<'_> {
        fn cbv(&self, resource: PlowResource) -> Option<ID3D11Buffer> {
            match resource {
                PlowResource::Core(core) => self.shared.core_cbv(core),
                PlowResource::Sprites => Some(self.pass.uniforms.clone()),
                PlowResource::Atlas | PlowResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: PlowResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                PlowResource::Atlas => Some(self.pass.atlas_srv.clone()),
                PlowResource::Core(_) | PlowResource::Sprites | PlowResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: PlowResource) -> Option<ID3D11SamplerState> {
            match resource {
                PlowResource::LinearSampler => Some(self.shared.linear_sampler()),
                PlowResource::Core(_) | PlowResource::Sprites | PlowResource::Atlas => None,
            }
        }
    }

    impl Pass {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            const { assert_plow_layout() };
            let plan = BindPlan::build()?;
            let pipeline = compile_graphics(device, "plow_vs", "plow_fs")?;
            let (atlas, atlas_srv) = create_bgra_atlas(
                device,
                context,
                ATLAS_WIDTH,
                ATLAS_HEIGHT,
                ATLAS,
                ATLAS_MIP_LEVELS,
                "plow",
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

        pub(crate) fn draw(&self, shared: &Shared, pose: Pose) {
            let parts = sprites(pose);
            if !upload_cbuffer(&shared.context, &self.uniforms, &parts, "PlowSprite") {
                return;
            }
            let bindings = PlowFrame { shared, pass: self };
            // Scale the source by `opacity` while keeping full `1 - src.a` occlusion so
            // overlapping wheels and body fade as one vehicle.
            shared.with_blend_opacity(blend_opacity(pose), || {
                shared.draw_strips(
                    &self.pipeline,
                    &self.plan.plow_vs,
                    &self.plan.plow_fs,
                    &bindings,
                    DRAW_VERTICES,
                    DRAW_INSTANCES,
                );
            });
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::DENSITIES;
        use effects_core::plow::Pose;
        use effects_render::Snow;

        use crate::scene::Scene;
        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_warp_device, readback_bgra,
        };

        const WIDTH: u32 = 192;
        const HEIGHT: u32 = 112;
        const REST: Pose = Pose {
            anchor: [76.0, 100.0],
            clip: [0.0, WIDTH as f32],
            wheel: 0.0,
            lift: 0.0,
            bob: 0.0,
            beacon: 1.0,
            opacity: 1.0,
            reduced: false,
        };

        #[test]
        fn warp_plow_renders_premultiplied_fades_as_one_vehicle_and_stays_lazy() {
            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            snow.set_power_scale(0.0);
            let params = *snow.step(&[], &[]);

            // Missing, zero-opacity or clipped-out poses stay blank without loading the atlas.
            for skipped in [
                None,
                Some(Pose {
                    opacity: 0.0,
                    ..REST
                }),
                Some(Pose {
                    clip: [180.0, WIDTH as f32],
                    ..REST
                }),
            ] {
                scene.set_plow(skipped);
                assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
                assert!(!scene.has_plow());
            }
            let blank = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(blank.iter().all(|&b| b == 0));

            // Full-opacity plow renders premultiplied BGRA pixels and changes the image.
            scene.set_plow(Some(REST));
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            assert!(scene.has_plow());
            let full = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(full, blank, "plow pass did not change the image");
            let (translucent, over) = effects_render::premultiplied_check(&full);
            assert!(translucent > 0, "expected antialiased plow edges");
            assert_eq!(over, 0, "found {over} non-premultiplied plow pixels");

            // Half-opacity fades the assembled vehicle uniformly via D3D11_BLEND_BLEND_FACTOR.
            scene.set_plow(Some(Pose {
                opacity: 0.5,
                ..REST
            }));
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &params, &[]));
            let half = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&half).1, 0);
            assert_ne!(half, full);
            for (i, (&f, &h)) in full.iter().zip(&half).enumerate() {
                assert!(
                    h.abs_diff(f / 2) <= 2,
                    "byte {i}: full={f}, half={h} (overlapping parts did not fade as one)"
                );
            }

            // Clearing the plow restores a blank frame.
            scene.set_plow(None);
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

    use super::*;
    use crate::shaders;

    const REST: Pose = Pose {
        anchor: [76.0, 100.0],
        clip: [0.0, 192.0],
        wheel: 0.0,
        lift: 0.0,
        bob: 0.0,
        beacon: 1.0,
        opacity: 1.0,
        reduced: false,
    };

    #[test]
    fn plow_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_plow_layout();
        let check_field = |name: &str, offset: usize, size: usize| {
            assert_eq!(offset % 4, 0, "{name} not 4-byte aligned");
            assert_eq!(
                offset / 16,
                (offset + size - 1) / 16,
                "{name} ({size}B at {offset}) crosses a 16-byte HLSL cbuffer register boundary"
            );
        };
        check_field("Sprite::origin", offset_of!(Sprite, origin), 8);
        check_field("Sprite::size", offset_of!(Sprite, size), 8);
        check_field("Sprite::tile", offset_of!(Sprite, tile), 8);
        check_field("Sprite::pivot", offset_of!(Sprite, pivot), 8);
        check_field("Sprite::angle", offset_of!(Sprite, angle), 4);
        check_field("Sprite::glow", offset_of!(Sprite, glow), 4);
        check_field("Sprite::clip", offset_of!(Sprite, clip), 8);
        assert_eq!(offset_of!(Sprite, clip) + 8, SPRITE_BYTES);

        assert_eq!(ATLAS_BYTES, 660 * 309 * 4);
        assert_eq!(
            effects_render::atlas::decompress(ATLAS, ATLAS_BYTES).len(),
            ATLAS_BYTES
        );

        let vs = shaders::entry_point("plow_vs").expect("plow_vs");
        assert!(
            vs.source
                .contains("cbuffer plow_sprites : register(b1) { PlowSprite plow_sprites[9]; }")
        );
    }

    #[test]
    fn plow_sprites_match_rig_paint_order_motion_and_reduced_mode() {
        let scaled = |anchor: [f32; 2], [x, y]: [f32; 2]| {
            [
                (anchor[0] + 100.0) + (x - 100.0) * SCALE,
                anchor[1] + y * SCALE,
            ]
        };

        let zero = sprites(Pose {
            anchor: [0.0, 0.0],
            ..REST
        });
        assert_eq!(zero.len(), PARTS);
        let expected_rig = [
            ([-60.0, -70.0], [120.0, 59.0], [60.0, 53.0], [1.0, 1.0]),
            ([-58.0, -72.0], [94.0, 17.0], [68.0, 4.0], [1.0, 62.0]),
            ([50.0, -40.0], [50.0, 40.0], [7.0, 21.0], [97.0, 62.0]),
            ([-50.0, -34.0], [34.0, 34.0], [17.0, 17.0], [149.0, 62.0]),
            ([-50.0, -34.0], [34.0, 34.0], [17.0, 17.0], [185.0, 62.0]),
            ([16.0, -34.0], [34.0, 34.0], [17.0, 17.0], [149.0, 62.0]),
            ([16.0, -34.0], [34.0, 34.0], [17.0, 17.0], [185.0, 62.0]),
            ([-4.0, -88.0], [28.0, 28.0], [14.0, 14.0], [123.0, 1.0]),
            ([41.0, -47.0], [28.0, 26.0], [14.0, 13.0], [153.0, 31.0]),
        ];
        for (i, (part, (local_origin, size, pivot, tile))) in
            zero.iter().zip(expected_rig).enumerate()
        {
            assert_eq!(
                part.origin,
                scaled([0.0, 0.0], local_origin),
                "part {i} origin"
            );
            assert_eq!(part.size, size, "part {i} size");
            assert_eq!(part.pivot, pivot, "part {i} pivot");
            assert_eq!(part.tile, tile, "part {i} tile");
            assert_eq!(part.clip, REST.clip, "part {i} clip");
        }
        // Lowered blade cutting edge stays locked to `(tip, lane.y)` and tire bottoms stay on `lane.y`.
        assert!((zero[2].origin[0] + zero[2].size[0] * SCALE - 100.0).abs() < 1e-5);
        assert!((zero[2].origin[1] + zero[2].size[1] * SCALE).abs() < 1e-5);
        assert!((zero[3].origin[1] + zero[3].size[1] * SCALE).abs() < 1e-5);
        assert!(
            (zero[3].origin[0] + zero[3].pivot[0] * SCALE - (100.0 - 133.0 * SCALE)).abs() < 1e-5
        );
        assert_eq!(zero[7].glow, 1.0);
        for (i, part) in zero.iter().enumerate() {
            if i != 7 {
                assert_eq!(part.glow, 0.0, "only beacon glows");
            }
        }

        // Bob shifts only body, snow, beacon and headlight (clamped to 0..=1.5).
        // Lift rotates only the blade (clamped to 0..=1 -> 0..-16 deg).
        // Wheel rotates only the two rotors (scaled by 1 / SCALE for smaller tires); shades stay stationary.
        let moving = sprites(Pose {
            anchor: [10.0, 20.0],
            clip: [4.0, 180.0],
            wheel: std::f32::consts::FRAC_PI_2,
            lift: 2.0,
            bob: 3.0,
            beacon: 1.5,
            opacity: 0.7,
            reduced: false,
        });
        assert_eq!(moving[0].origin, scaled([10.0, 20.0], [-60.0, -71.5]));
        assert_eq!(moving[1].origin, scaled([10.0, 20.0], [-58.0, -73.5]));
        assert_eq!(moving[2].origin, scaled([10.0, 20.0], [50.0, -40.0]));
        assert!((moving[2].angle - (-16.0_f32).to_radians()).abs() < 1e-6);
        assert_eq!(moving[3].origin, scaled([10.0, 20.0], [-50.0, -34.0]));
        assert!((moving[3].angle - std::f32::consts::FRAC_PI_2 / SCALE).abs() < 1e-6);
        assert_eq!(moving[4].angle, 0.0);
        assert_eq!(moving[5].origin, scaled([10.0, 20.0], [16.0, -34.0]));
        assert!((moving[5].angle - std::f32::consts::FRAC_PI_2 / SCALE).abs() < 1e-6);
        assert_eq!(moving[6].angle, 0.0);
        assert_eq!(moving[7].origin, scaled([10.0, 20.0], [-4.0, -89.5]));
        assert_eq!(moving[7].glow, 1.0);
        assert_eq!(moving[8].origin, scaled([10.0, 20.0], [41.0, -48.5]));
        assert_eq!(moving[0].clip, [4.0, 180.0]);

        // Reduce Motion switches both lamps to their steady tiles and zeroes beacon glow.
        let steady = sprites(Pose {
            bob: -1.0,
            lift: -1.0,
            beacon: 1.0,
            reduced: true,
            ..REST
        });
        assert_eq!(steady[0].origin, scaled(REST.anchor, [-60.0, -70.0]));
        assert_eq!(steady[2].angle, 0.0);
        assert_eq!(steady[7].tile, [183.0, 1.0]);
        assert_eq!(steady[7].glow, 0.0);
        assert_eq!(steady[8].tile, [183.0, 31.0]);
    }

    #[test]
    fn plow_skip_conditions_and_opacity_clamping_match_metal() {
        assert!(is_visible(REST));
        assert_eq!(blend_opacity(REST), 1.0);
        assert_eq!(
            blend_opacity(Pose {
                opacity: 1.5,
                ..REST
            }),
            1.0
        );
        assert_eq!(
            blend_opacity(Pose {
                opacity: -0.2,
                ..REST
            }),
            0.0
        );

        let tip = REST.anchor[0] + 100.0;
        let right_edge = tip + 4.0 * SCALE;
        let left_edge = tip - 160.0 * SCALE;

        for skipped in [
            Pose {
                opacity: 0.0,
                ..REST
            },
            Pose {
                opacity: -0.5,
                ..REST
            },
            Pose {
                opacity: f32::NAN,
                ..REST
            },
            Pose {
                clip: [100.0, 100.0],
                ..REST
            },
            Pose {
                clip: [120.0, 80.0],
                ..REST
            },
            // Exactly flush outside left (`tip + 4 * SCALE == left`) and right (`tip - 160 * SCALE == right`).
            Pose {
                anchor: [76.0, 100.0],
                clip: [right_edge, 300.0],
                ..REST
            },
            Pose {
                anchor: [76.0, 100.0],
                clip: [0.0, left_edge],
                ..REST
            },
        ] {
            assert!(!is_visible(skipped), "expected skip for {skipped:?}");
        }

        // Just inside either edge is visible.
        assert!(is_visible(Pose {
            anchor: [76.0, 100.0],
            clip: [right_edge - 0.5, 300.0],
            ..REST
        }));
        assert!(is_visible(Pose {
            anchor: [76.0, 100.0],
            clip: [0.0, left_edge + 0.5],
            ..REST
        }));
    }

    #[test]
    fn plow_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("plow bind plan");
        for (name, stage) in [("plow_vs", &plan.plow_vs), ("plow_fs", &plan.plow_fs)] {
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
            plow_resource(0, 0),
            Some(PlowResource::Core(ResourceId::Params))
        );
        assert_eq!(plow_resource(0, 9), Some(PlowResource::Sprites));
        assert_eq!(plow_resource(1, 0), Some(PlowResource::Atlas));
        assert_eq!(plow_resource(1, 1), Some(PlowResource::LinearSampler));
        assert_eq!(plow_resource(0, 8), None);
        assert!(PlowResource::Sprites.supports(RegisterClass::Cbv));
        assert!(!PlowResource::Sprites.supports(RegisterClass::Uav));
        assert!(PlowResource::Atlas.supports(RegisterClass::Srv));
        assert!(PlowResource::LinearSampler.supports(RegisterClass::Sampler));
    }
}
