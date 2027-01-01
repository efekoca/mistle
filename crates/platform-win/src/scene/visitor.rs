//! Articulated lantern visitor (Hesper) pass, in front of everything on the desktop.

use effects_core::visit::{BACK, FRONT, HEIGHT as VISITOR_HEIGHT, SCALE};
use effects_core::visitor::{PARTS, Part, Pose};
use effects_render::atlas::VISITOR_SIZE;
use effects_render::character::{Joints, Sprite};
use effects_render::{DOCK, Params};

use super::plan::{ResourceId, StageBindings, bgra_atlas_bytes, core_resource, stage_bindings};
use crate::shaders::{RegisterClass, Stage};

pub const ATLAS_WIDTH: usize = VISITOR_SIZE[0];
pub const ATLAS_HEIGHT: usize = VISITOR_SIZE[1];
pub const ATLAS_BYTES: usize = bgra_atlas_bytes(ATLAS_WIDTH, ATLAS_HEIGHT);
pub const ATLAS_MIP_LEVELS: u32 = 1;

pub const DRAW_VERTICES: u32 = 4;
pub const DRAW_INSTANCES: u32 = PARTS as u32;
pub const SPRITE_BYTES: usize = size_of::<Sprite>();
pub const UNIFORM_BUFFER_BYTES: usize = PARTS * SPRITE_BYTES;

#[cfg(any(windows, test))]
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/visitor.deflate"));

// [x, y, width, height] in atlas points. The last three replace a tile in place.
pub const TILES: [[f32; 4]; PARTS + 3] = [
    [87.0, 49.0, 31.0, 16.0],  // scarf tail
    [120.0, 49.0, 24.0, 13.0], // far arm
    [43.0, 24.0, 22.0, 22.0],  // light
    [91.0, 24.0, 16.0, 22.0],  // lantern
    [31.0, 61.0, 11.0, 8.0],   // hand
    [55.0, 64.0, 7.0, 15.0],   // far thigh
    [147.0, 24.0, 7.0, 20.0],  // far shin
    [16.0, 61.0, 13.0, 11.0],  // far boot
    [64.0, 64.0, 7.0, 15.0],   // near thigh
    [146.0, 49.0, 7.0, 20.0],  // near shin
    [1.0, 61.0, 13.0, 11.0],   // near boot
    [109.0, 24.0, 21.0, 20.0], // torso
    [1.0, 24.0, 40.0, 23.0],   // cloak
    [132.0, 24.0, 13.0, 20.0], // near arm
    [1.0, 1.0, 32.0, 21.0],    // head
    [103.0, 1.0, 52.0, 21.0],  // hat
    [1.0, 49.0, 52.0, 10.0],   // snow
    [44.0, 61.0, 5.0, 5.0],    // glint
    [55.0, 49.0, 30.0, 13.0],  // scarf
    [35.0, 1.0, 32.0, 21.0],   // blink
    [69.0, 1.0, 32.0, 21.0],   // happy
    [67.0, 24.0, 22.0, 22.0],  // steady light
];

/// Compile-time check that `VisitorSprite` satisfies D3D11 constant-buffer array packing rules.
pub const fn assert_visitor_layout() {
    const {
        assert!(PARTS == 19);
        assert!(SPRITE_BYTES == 48);
        assert!(SPRITE_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES == 912);
        assert!(UNIFORM_BUFFER_BYTES % 16 == 0);
        assert!(UNIFORM_BUFFER_BYTES <= 65_536);
        assert!(ATLAS_WIDTH == 468 && ATLAS_HEIGHT == 240);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub pose: Pose,
    pub anchor: [f32; 2],
    pub clip: [f32; 2],
}

impl Frame {
    /// Whether the visitor's swept bounds are clipped away or off screen.
    pub fn hidden(&self, params: &Params) -> bool {
        // Swept bounds include the lantern, filtered sole edges and room for
        // a full snow bed. Leave partial coverage to the fragment shader.
        let [x, y] = self.anchor;
        let left = (x - BACK as f32).max(self.clip[0]).max(0.0);
        let right = (x + FRONT as f32).min(self.clip[1]).min(params.screen[0]);
        let top = (y - VISITOR_HEIGHT as f32 - 32.0).max(0.0);
        let bottom = (y + 2.0).min(params.screen[1]);
        !(left < right && top < bottom)
    }
}

/// Whether the visitor pass should submit GPU work on this frame.
pub fn is_visible(frame: &Frame, opacity: f32, params: &Params) -> bool {
    opacity > 0.0 && !frame.hidden(params) && frame.pose.parts.iter().any(|part| part.opacity > 0.0)
}

/// Edge-taper distance for the visitor fragment shader (`-1.0` requests the curved star-gate cut).
pub fn feather(has_stage: bool, params: &Params, anchor: [f32; 2], clip: [f32; 2]) -> f32 {
    // Taper only where the moving silhouette can cross a shelf end. Even
    // on a narrow shelf the scarf and lantern stay solid during the stop.
    // A negative feather requests the curved near rim of the gate.
    if has_stage {
        -1.0
    } else if params.boots[3] == (DOCK + 1) as f32 {
        let left = BACK as f32 - (anchor[0] - clip[0]);
        let right = FRONT as f32 - (clip[1] - anchor[0]);
        left.max(right).clamp(0.0, 16.0)
    } else {
        0.0
    }
}

/// Builds the 19 posed visitor joint sprites in back-to-front paint order, if any of them shows.
pub fn joints(frame: Frame, opacity: f32, has_stage: bool, params: &Params) -> Option<Joints> {
    if !is_visible(&frame, opacity, params) {
        return None;
    }
    let edge = feather(has_stage, params, frame.anchor, frame.clip);
    Some(frame.pose.paint().map(|part| {
        let opacity = part.opacity * opacity;
        let part = Part { opacity, ..part };
        Sprite::new(part, &TILES, frame.anchor, SCALE as f32, frame.clip, edge)
    }))
}

/// Logical GPU resources bound by `visitor_vs` and `visitor_fs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VisitorResource {
    Core(ResourceId),
    Sprites,
    Atlas,
    LinearSampler,
}

impl VisitorResource {
    pub const fn supports(self, class: RegisterClass) -> bool {
        match self {
            Self::Core(core) => core.supports(class),
            Self::Sprites => matches!(class, RegisterClass::Cbv),
            Self::Atlas => matches!(class, RegisterClass::Srv),
            Self::LinearSampler => matches!(class, RegisterClass::Sampler),
        }
    }
}

/// Maps a WGSL `(group, binding)` pair used by `visitor_vs` / `visitor_fs` to its resource.
pub const fn visitor_resource(group: u32, binding: u32) -> Option<VisitorResource> {
    match (group, binding) {
        (0, 15) => Some(VisitorResource::Sprites),
        (1, 0) => Some(VisitorResource::Atlas),
        (1, 1) => Some(VisitorResource::LinearSampler),
        _ => match core_resource(group, binding) {
            Some(core) => Some(VisitorResource::Core(core)),
            None => None,
        },
    }
}

/// Table-driven register bindings for the visitor graphics pipeline.
#[derive(Clone, Debug)]
pub struct BindPlan {
    pub visitor_vs: StageBindings<VisitorResource>,
    pub visitor_fs: StageBindings<VisitorResource>,
    pub layer_vs: StageBindings<VisitorResource>,
    pub layer_fs: StageBindings<VisitorResource>,
    pub vs_srv_slots: usize,
    pub ps_srv_slots: usize,
}

impl BindPlan {
    pub fn build() -> Result<Self, String> {
        let stage = |name: &str, expected: Stage| {
            stage_bindings(name, expected, |g, b, class| {
                visitor_resource(g, b).filter(|res| res.supports(class))
            })
        };
        let visitor_vs = stage("visitor_vs", Stage::Vertex)?;
        let visitor_fs = stage("visitor_fs", Stage::Fragment)?;
        let layer_vs = stage("visitor_layer_vs", Stage::Vertex)?;
        let layer_fs = stage("visitor_layer_fs", Stage::Fragment)?;
        Ok(Self {
            vs_srv_slots: visitor_vs.srv_slots().max(layer_vs.srv_slots()),
            ps_srv_slots: visitor_fs.srv_slots().max(layer_fs.srv_slots()),
            visitor_vs,
            visitor_fs,
            layer_vs,
            layer_fs,
        })
    }
}

#[cfg(windows)]
mod sys {
    use effects_render::character::Layer;
    use windows::Win32::Graphics::Direct3D11::{
        ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView,
        ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    };

    use super::{
        ATLAS, ATLAS_HEIGHT, ATLAS_MIP_LEVELS, ATLAS_WIDTH, BindPlan, DRAW_INSTANCES,
        DRAW_VERTICES, Joints, UNIFORM_BUFFER_BYTES, VisitorResource, assert_visitor_layout,
    };
    use crate::scene::gpu::{
        BindResources, GraphicsPipeline, Shared, compile_graphics, create_bgra_atlas,
        create_bgra_target, create_dynamic_cbuffer, upload_cbuffer,
    };
    use crate::scene::plan::LazyPass;

    /// The front of the visitor and what is behind the cat.
    pub(crate) type Halves = [Option<Joints>; 2];

    pub(crate) struct Pass {
        plan: BindPlan,
        joints: GraphicsPipeline,
        layer: GraphicsPipeline,
        _atlas: ID3D11Texture2D,
        atlas_srv: ID3D11ShaderResourceView,
        uniforms: [ID3D11Buffer; 2],
        /// What `layer` lays on the screen: a fading visitor by itself.
        alone: LazyPass<Alone>,
    }

    struct Alone {
        size: [u32; 2],
        rtv: ID3D11RenderTargetView,
        srv: ID3D11ShaderResourceView,
    }

    struct VisitorFrame<'a> {
        shared: &'a Shared,
        uniforms: &'a ID3D11Buffer,
        atlas: &'a ID3D11ShaderResourceView,
        next: usize,
    }

    impl BindResources<VisitorResource> for VisitorFrame<'_> {
        fn cbv(&self, resource: VisitorResource) -> Option<ID3D11Buffer> {
            match resource {
                VisitorResource::Core(core) => self.shared.core_cbv(core),
                VisitorResource::Sprites => Some(self.uniforms.clone()),
                VisitorResource::Atlas | VisitorResource::LinearSampler => None,
            }
        }

        fn srv(&self, resource: VisitorResource) -> Option<ID3D11ShaderResourceView> {
            match resource {
                VisitorResource::Core(core) => self.shared.core_srv(core, self.next),
                VisitorResource::Atlas => Some(self.atlas.clone()),
                VisitorResource::Sprites | VisitorResource::LinearSampler => None,
            }
        }

        fn sampler(&self, resource: VisitorResource) -> Option<ID3D11SamplerState> {
            match resource {
                VisitorResource::LinearSampler => Some(self.shared.linear_sampler()),
                VisitorResource::Core(_) | VisitorResource::Sprites | VisitorResource::Atlas => {
                    None
                }
            }
        }
    }

    impl Pass {
        pub(crate) fn new(
            device: &ID3D11Device,
            context: &ID3D11DeviceContext,
        ) -> Result<Self, String> {
            const { assert_visitor_layout() };
            let plan = BindPlan::build()?;
            let joints = compile_graphics(device, "visitor_vs", "visitor_fs")?;
            let layer = compile_graphics(device, "visitor_layer_vs", "visitor_layer_fs")?;
            let (atlas, atlas_srv) = create_bgra_atlas(
                device,
                context,
                ATLAS_WIDTH,
                ATLAS_HEIGHT,
                ATLAS,
                ATLAS_MIP_LEVELS,
                "visitor",
            )?;
            let uniforms = || create_dynamic_cbuffer(device, UNIFORM_BUFFER_BYTES);
            Ok(Self {
                plan,
                joints,
                layer,
                _atlas: atlas,
                atlas_srv,
                uniforms: [uniforms()?, uniforms()?],
                alone: LazyPass::default(),
            })
        }

        pub(crate) fn slot_counts(&self) -> (usize, usize, usize) {
            (0, self.plan.vs_srv_slots, self.plan.ps_srv_slots)
        }

        /// Hands over what `draw` or `draw_layer` need for both halves. Without memory for one of
        /// them neither is to be drawn: an arm would stand there without its visitor.
        pub(crate) fn upload(&self, shared: &Shared, halves: &Halves) -> bool {
            let context = &shared.context;
            halves.iter().zip(&self.uniforms).all(|(half, buffer)| {
                (half.as_ref())
                    .is_none_or(|half| upload_cbuffer(context, buffer, half, "VisitorSprite"))
            })
        }

        pub(crate) fn draw(&self, shared: &Shared, next: usize, behind: bool) {
            let bindings = VisitorFrame {
                shared,
                uniforms: &self.uniforms[usize::from(behind)],
                atlas: &self.atlas_srv,
                next,
            };
            shared.draw_strips(
                &self.joints,
                &self.plan.visitor_vs,
                &self.plan.visitor_fs,
                &bindings,
                DRAW_VERTICES,
                DRAW_INSTANCES,
            );
        }

        /// Draws both halves of a fading visitor by themselves, for `draw_layer` to lay on a screen
        /// of `size` pixels. False without memory for it: the visitor then has to fade part by part.
        pub(crate) fn draw_alone(
            &mut self,
            shared: &Shared,
            next: usize,
            halves: &Halves,
            layer: Layer,
            size: [u32; 2],
        ) -> bool {
            let needed = layer.texture_size();
            let fits = |alone: &Alone| (0..2).all(|i| alone.size[i] >= needed[i]);
            if self.alone.as_ref().is_some_and(|alone| !fits(alone)) {
                self.alone = LazyPass::Empty;
            }
            let make = || {
                let (rtv, srv) = create_bgra_target(&shared.device, needed, "visitor")?;
                let size = needed;
                Ok(Alone { size, rtv, srv })
            };
            let target = (self.alone.get_or_init("visitor's layer", make)).map(|a| a.rtv.clone());
            let Some(target) = target.filter(|_| self.upload(shared, halves)) else {
                return false;
            };
            shared.begin_pass(&target);
            for behind in [false, true] {
                if halves[usize::from(behind)].is_some() {
                    shared.set_screen(layer.screen(behind), size);
                    self.draw(shared, next, behind);
                }
            }
            shared.end_transparent_pass();
            true
        }

        pub(crate) fn draw_layer(&self, shared: &Shared, next: usize, behind: bool) {
            let Some(alone) = self.alone.as_ref() else {
                return;
            };
            let bindings = VisitorFrame {
                shared,
                uniforms: &self.uniforms[usize::from(behind)],
                atlas: &alone.srv,
                next,
            };
            shared.draw_strips(
                &self.layer,
                &self.plan.layer_vs,
                &self.plan.layer_fs,
                &bindings,
                DRAW_VERTICES,
                1,
            );
        }
    }

    #[cfg(test)]
    mod warp_tests {
        use effects_core::DENSITIES;
        use effects_core::tree::{Tree, TreeGifts};
        use effects_core::visit::{Frame as VisitFrame, SCALE};
        use effects_core::visitor::{Motion, Petting, sample};
        use effects_render::Snow;

        use crate::scene::gpu::test_support::{
            create_offscreen_target, create_seed_pile_buffer, create_warp_device, readback_bgra,
        };
        use crate::scene::{PileCopy, Scene};

        const WIDTH: u32 = 160;
        const HEIGHT: u32 = 128;
        const ANCHOR: [f32; 2] = [80.0, 128.0];
        const CLIP: [f32; 2] = [0.0, WIDTH as f32];

        fn top_solid_row(pixels: &[u8], width: usize) -> Option<usize> {
            pixels
                .chunks_exact(4 * width)
                .position(|row| row.chunks_exact(4).any(|p| p[3] > 180))
        }

        #[test]
        fn warp_visitor_renders_premultiplied_fades_uniformly_and_rises_on_snow() {
            let (device, context, _debug) = create_warp_device();
            let (target, rtv, staging) = create_offscreen_target(&device, WIDTH, HEIGHT);
            let mut scene = Scene::new(&device, &context).expect("create D3D11 scene");

            let mut snow = Snow::new(WIDTH as f32, HEIGHT as f32, DENSITIES[0].1, 30.0);
            snow.set_power_scale(0.0);
            let base_params = *snow.step(&[], &[]);

            let stand = sample(
                Motion::Stand {
                    seconds: 0.0,
                    blink: false,
                },
                false,
            );

            // Skipped frames (None, clipped out, zero opacity) stay blank without loading atlas.
            scene.set_visitor(None, ANCHOR, CLIP);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            scene.set_visitor(Some(stand), ANCHOR, [0.0, 16.0]);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            scene.set_visitor(Some(stand), ANCHOR, CLIP);
            scene.set_visitor_opacity(0.0);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            assert!(!scene.has_visitor());
            let blank = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert!(blank.iter().all(|&b| b == 0));

            // Full-opacity standing visitor renders premultiplied pixels and changes the image.
            scene.set_visitor(Some(stand), ANCHOR, CLIP);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            assert!(scene.has_visitor());
            let full = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(full, blank, "visitor pass did not change the image");
            let (translucent, over) = effects_render::premultiplied_check(&full);
            assert!(translucent > 0, "expected antialiased visitor edges");
            assert_eq!(over, 0, "found {over} non-premultiplied visitor pixels");
            let bare_top = top_solid_row(&full, WIDTH as usize).expect("standing visitor top");

            // Half-opacity fades the entire articulated figure uniformly, with the sleeve that
            // reaches around a cat.
            let pet = sample(
                Motion::Pet(Petting {
                    approach: 2.1,
                    stroke: 0.0,
                    crown: [63.0, -30.0],
                    size: 1.,
                    ground: 0.0,
                    breath: 0.0,
                }),
                false,
            );
            assert!(pet.behind().is_some());
            let mut half = Vec::new();
            for pose in [pet, stand] {
                let mut draw = |opacity| {
                    scene.set_visitor(Some(pose), ANCHOR, CLIP);
                    scene.set_visitor_opacity(opacity);
                    assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
                    readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize)
                };
                let full = draw(1.0);
                half = draw(0.5);
                assert_eq!(effects_render::premultiplied_check(&half).1, 0);
                for (i, (&f, &h)) in full.iter().zip(&half).enumerate() {
                    assert!(
                        h.abs_diff(f / 2) <= 2,
                        "byte {i}: full={f}, half={h} (joints did not fade as one figure)"
                    );
                }
            }

            // What stands behind shows through as far as the visitor has faded.
            let tree = Tree {
                enabled: true,
                ..Tree::default()
            };
            let place = Some(ANCHOR.map(f64::from));
            scene.set_tree(tree, &TreeGifts::default(), place, 0.6, 0.0, true);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            let both = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            scene.set_visitor(None, ANCHOR, CLIP);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            let behind =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(behind, blank);
            for (i, (&b, &v)) in behind.iter().zip(&half).enumerate() {
                let clear = 255 - u16::from(half[i / 4 * 4 + 3]);
                let expected = u16::from(v) + (u16::from(b) * clear + 127) / 255;
                assert!(
                    u16::from(both[i]).abs_diff(expected) <= 3,
                    "byte {i}: {v} over {b} gave {}",
                    both[i]
                );
            }
            scene.set_tree(Tree::default(), &TreeGifts::default(), None, 1.0, 0.0, true);

            // Lifting the lantern updates the posed sprites.
            let lift = sample(Motion::Lift { seconds: 0.395 }, false);
            scene.set_visitor(Some(lift), ANCHOR, CLIP);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &base_params, &[]));
            let lifted =
                readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_ne!(lifted, full);
            assert_eq!(effects_render::premultiplied_check(&lifted).1, 0);

            // Seeding a 10 pt floor bed with planted boots lifts Hesper via `visitor_vs` reading
            // `heights_ro` as a vertex SRV.
            let half_step = (7.5 * SCALE) as f32;
            let visit_frame = VisitFrame {
                pose: stand,
                anchor: ANCHOR,
                clip: CLIP,
                on_dock: false,
                support: [ANCHOR[0] - half_step, ANCHOR[0] + half_step, 0.5],
                footprint: None,
            };
            snow.set_visit(Some(&visit_frame));
            let snowy_params = *snow.step(&[], &[]);
            let seed_buf = create_seed_pile_buffer(&device, 10 * 256);
            let seed_copy = [PileCopy {
                source: &seed_buf,
                src_slot: 0,
                dst_slot: 0,
            }];
            scene.set_visitor(Some(stand), ANCHOR, CLIP);
            assert!(scene.render(&rtv, WIDTH, HEIGHT, &snowy_params, &seed_copy));
            let snowy = readback_bgra(&context, &target, &staging, WIDTH as usize, HEIGHT as usize);
            assert_eq!(effects_render::premultiplied_check(&snowy).1, 0);
            let snowy_top = top_solid_row(&snowy, WIDTH as usize).expect("snowy visitor top");
            assert!(
                snowy_top + 6 <= bare_top,
                "expected boots to rise on 10 pt bed: bare_top={bare_top}, snowy_top={snowy_top}"
            );
        }
    }
}

#[cfg(windows)]
pub(super) use sys::{Halves, Pass};

#[cfg(test)]
mod tests {
    use effects_core::DENSITIES;
    use effects_core::visitor::{Motion, Part, sample};
    use effects_render::Snow;

    use super::*;
    use crate::shaders;

    const ANCHOR: [f32; 2] = [64.0, 80.0];
    const CLIP: [f32; 2] = [0.0, 128.0];

    fn stand_pose() -> Pose {
        sample(
            Motion::Stand {
                seconds: 0.0,
                blink: false,
            },
            false,
        )
    }

    fn base_params() -> Params {
        let mut snow = Snow::new(128.0, 96.0, DENSITIES[0].1, 30.0);
        snow.set_power_scale(0.0);
        *snow.step(&[], &[])
    }

    #[test]
    fn visitor_layout_and_hlsl_cbuffer_packing_match_wgsl() {
        assert_visitor_layout();

        // Verify `effects_render::character::Sprite` field offsets against HLSL `VisitorSprite`
        // (three float4 registers: [origin, size], [tile, rotation], [clip, opacity, feather]).
        let sentinel = Sprite::new(
            Part {
                tile: 0,
                origin: [1.0, 2.0],
                rotation: [0.6, 0.8],
                opacity: 0.75,
            },
            &[[11.0, 12.0, 13.0, 14.0]],
            [100.0, 200.0],
            2.0,
            [30.0, 90.0],
            -1.0,
        );
        // SAFETY: `Sprite` is `#[repr(C)]` of 12 contiguous `f32` fields (48 bytes).
        let lanes: [f32; 12] = unsafe { std::mem::transmute(sentinel) };
        assert_eq!(&lanes[0..2], &[102.0, 204.0]); // origin @ 0..8
        assert_eq!(&lanes[2..4], &[13.0, 14.0]); // size @ 8..16
        assert_eq!(&lanes[4..6], &[11.0, 12.0]); // tile @ 16..24
        assert_eq!(&lanes[6..8], &[0.6, 0.8]); // rotation @ 24..32
        assert_eq!(&lanes[8..10], &[30.0, 90.0]); // clip @ 32..40
        assert_eq!(lanes[10], 0.75); // opacity @ 40..44
        assert_eq!(lanes[11], -1.0); // feather @ 44..48

        assert_eq!(ATLAS_BYTES, 468 * 240 * 4);
        assert_eq!(
            effects_render::atlas::decompress(ATLAS, ATLAS_BYTES).len(),
            ATLAS_BYTES
        );

        let vs = shaders::entry_point("visitor_vs").expect("visitor_vs");
        assert!(
            vs.source
                .contains("ByteAddressBuffer heights_ro : register(t0);")
        );
        assert!(vs.source.contains(
            "cbuffer visitor_sprites : register(b1) { VisitorSprite visitor_sprites[19]; }"
        ));
    }

    #[test]
    fn visitor_tiles_skip_conditions_and_feather_match_metal() {
        let atlas_w_pt = (ATLAS_WIDTH / 3) as f32;
        let atlas_h_pt = (ATLAS_HEIGHT / 3) as f32;
        for (i, [u, v, w, h]) in TILES.into_iter().enumerate() {
            assert!(
                u >= 1.0 && v >= 1.0 && u + w < atlas_w_pt && v + h < atlas_h_pt,
                "tile {i} ({u},{v},{w},{h}) violates 1 pt gutter inside {atlas_w_pt}x{atlas_h_pt}"
            );
        }

        let mut params = base_params();
        let frame = Frame {
            pose: stand_pose(),
            anchor: ANCHOR,
            clip: CLIP,
        };
        assert!(is_visible(&frame, 1.0, &params));
        assert!(!is_visible(&frame, 0.0, &params));
        assert!(!is_visible(&frame, -0.1, &params));
        assert!(!is_visible(&frame, f32::NAN, &params));

        // Clipped out horizontally (empty, left of visitor, right of visitor).
        for clip in [[80.0, 80.0], [0.0, 20.0], [110.0, 128.0]] {
            let clipped = Frame { clip, ..frame };
            assert!(!is_visible(&clipped, 1.0, &params), "clip {clip:?}");
        }

        // Above the screen.
        let above = Frame {
            anchor: [64.0, -4.0],
            ..frame
        };
        assert!(!is_visible(&above, 1.0, &params));

        // All parts invisible.
        let mut invisible = stand_pose();
        for part in &mut invisible.parts {
            part.opacity = 0.0;
        }
        assert!(!is_visible(
            &Frame {
                pose: invisible,
                ..frame
            },
            1.0,
            &params
        ));

        // Feather: star stage requests curved gate cut (-1), Dock edge tapers 0..=16, floor = 0.
        assert_eq!(feather(true, &params, ANCHOR, CLIP), -1.0);
        assert_eq!(feather(false, &params, ANCHOR, CLIP), 0.0);

        params.boots = [40.0, 50.0, 0.5, (DOCK + 1) as f32];
        // Middle of wide shelf: both margins exceed BACK/FRONT -> 0.
        assert_eq!(feather(false, &params, [64.0, 80.0], [8.0, 120.0]), 0.0);
        // Near left Dock edge: BACK - (anchor.x - clip.left) clamped to 0..=16.
        let near_left = feather(false, &params, [36.0, 80.0], [8.0, 120.0]);
        assert!((near_left - (BACK as f32 - 28.0)).abs() < 1e-4);
        assert!(near_left > 0.0 && near_left < 16.0);
        // Very close to right Dock edge: saturates at 16.
        assert_eq!(feather(false, &params, [110.0, 80.0], [8.0, 120.0]), 16.0);
        // Active star stage overrides Dock feather with -1.
        assert_eq!(feather(true, &params, [110.0, 80.0], [8.0, 120.0]), -1.0);

        assert!(joints(frame, 0.5, true, &params).is_some());
        assert!(joints(frame, 0.0, true, &params).is_none());
    }

    #[test]
    fn visitor_bind_plan_satisfies_every_entry_point_binding() {
        let plan = BindPlan::build().expect("visitor bind plan");
        for (name, stage) in [
            ("visitor_vs", &plan.visitor_vs),
            ("visitor_fs", &plan.visitor_fs),
            ("visitor_layer_vs", &plan.layer_vs),
            ("visitor_layer_fs", &plan.layer_fs),
        ] {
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

        // `visitor_vs` reads the relaxed snow bed as a VS SRV at t0.
        assert_eq!(plan.vs_srv_slots, 1);
        assert_eq!(plan.visitor_vs.srvs.len(), 1);
        assert_eq!(plan.visitor_vs.srvs[0].register, 0);
        assert_eq!(
            plan.visitor_vs.srvs[0].resource,
            VisitorResource::Core(ResourceId::HeightsRelaxed)
        );
        // `visitor_fs` hides the boots behind the same bed, prints included.
        assert_eq!(plan.ps_srv_slots, 3);
        for resource in [
            VisitorResource::Core(ResourceId::HeightsRelaxed),
            VisitorResource::Core(ResourceId::Tracks),
            VisitorResource::Atlas,
        ] {
            assert!(
                plan.visitor_fs.srvs.iter().any(|s| s.resource == resource),
                "{resource:?}"
            );
        }
        assert_eq!(visitor_resource(0, 15), Some(VisitorResource::Sprites));
        assert_eq!(
            visitor_resource(0, 5),
            Some(VisitorResource::Core(ResourceId::HeightsRelaxed))
        );
        assert_eq!(visitor_resource(1, 0), Some(VisitorResource::Atlas));
        assert_eq!(visitor_resource(1, 1), Some(VisitorResource::LinearSampler));
        assert_eq!(visitor_resource(0, 99), None);
        assert!(VisitorResource::Sprites.supports(RegisterClass::Cbv));
        assert!(!VisitorResource::Sprites.supports(RegisterClass::Srv));
        assert!(VisitorResource::Atlas.supports(RegisterClass::Srv));
        assert!(VisitorResource::LinearSampler.supports(RegisterClass::Sampler));
    }
}
