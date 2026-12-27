//! The visitor's posed joints in paint order, in front of everything on the desktop.

use super::*;
use effects_core::visit::{BACK, FRONT, HEIGHT as VISITOR_HEIGHT, SCALE};
use effects_core::visitor::{PARTS, Part, Pose};
use effects_render::character::{Joints, Layer, Sprite};
use objc2_metal::{
    MTLResource, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureUsage, MTLViewport,
};

#[cfg(test)]
mod tests;

const WIDTH: usize = 468;
const HEIGHT: usize = 240;
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/visitor.deflate"));
#[cfg(test)]
static PIXELS: &[u8; WIDTH * HEIGHT * 4] =
    include_bytes!(concat!(env!("OUT_DIR"), "/visitor.bgra"));

// [x, y, width, height] in atlas points. The last three replace a tile in place.
const TILES: [[f32; 4]; PARTS + 3] = [
    [87., 49., 31., 16.],  // scarf tail
    [120., 49., 24., 13.], // far arm
    [43., 24., 22., 22.],  // light
    [91., 24., 16., 22.],  // lantern
    [31., 61., 11., 8.],   // hand
    [55., 64., 7., 15.],   // far thigh
    [147., 24., 7., 20.],  // far shin
    [16., 61., 13., 11.],  // far boot
    [64., 64., 7., 15.],   // near thigh
    [146., 49., 7., 20.],  // near shin
    [1., 61., 13., 11.],   // near boot
    [109., 24., 21., 20.], // torso
    [1., 24., 40., 23.],   // cloak
    [132., 24., 13., 20.], // near arm
    [1., 1., 32., 21.],    // head
    [103., 1., 52., 21.],  // hat
    [1., 49., 52., 10.],   // snow
    [44., 61., 5., 5.],    // glint
    [55., 49., 30., 13.],  // scarf
    [35., 1., 32., 21.],   // blink
    [69., 1., 32., 21.],   // happy
    [67., 24., 22., 22.],  // steady light
];

pub(super) struct Resources {
    joints: Render,
    atlas: Texture,
    layer: Render,
    /// What `layer` lays on the screen: a fading visitor by itself.
    alone: RefCell<Option<Texture>>,
    refusals: Refusals,
}

impl Resources {
    fn new(library: &ProtocolObject<dyn MTLLibrary>) -> Option<Self> {
        Some(Self {
            joints: render_pipeline(library, "visitor_vs", "visitor_fs")?,
            atlas: atlas_texture(library, WIDTH, HEIGHT, ATLAS)?,
            layer: render_pipeline(library, "visitor_layer_vs", "visitor_layer_fs")?,
            alone: RefCell::default(),
            refusals: Refusals::default(),
        })
    }

    /// Without memory for it the visitor has to fade part by part.
    fn alone(&self, size: [u32; 2]) -> Option<Texture> {
        let [width, height] = size.map(|v| v as usize);
        let mut alone = self.alone.borrow_mut();
        if !alone
            .as_ref()
            .is_some_and(|t| t.width() >= width && t.height() >= height)
        {
            *alone = Some(self.refusals.ask(|| {
                let desc = unsafe {
                    MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                        FORMAT, width, height, false,
                    )
                };
                desc.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
                desc.setStorageMode(MTLStorageMode::Private);
                self.atlas.device().newTextureWithDescriptor(&desc)
            })?);
        }
        alone.clone()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pose: Pose,
    anchor: [f32; 2],
    clip: [f32; 2],
}

impl Frame {
    fn hidden(&self, p: &Params) -> bool {
        if !self.pose.parts.iter().any(|part| part.opacity > 0.) {
            return true;
        }
        // Swept bounds include the lantern, filtered sole edges and room for
        // a full snow bed. Leave partial coverage to the fragment shader.
        let [x, y] = self.anchor;
        let left = (x - BACK as f32).max(self.clip[0]).max(0.);
        let right = (x + FRONT as f32).min(self.clip[1]).min(p.screen[0]);
        let top = (y - VISITOR_HEIGHT as f32 - 32.).max(0.);
        let bottom = (y + 2.).min(p.screen[1]);
        left >= right || top >= bottom
    }
}

fn pixels_per_point(target: &Texture, params: &Params) -> f32 {
    target.width() as f32 / params.screen[0]
}

impl Scene {
    pub(crate) fn set_visitor(&self, pose: Option<Pose>, anchor: [f32; 2], clip: [f32; 2]) {
        self.visitor
            .set(pose.map(|pose| Frame { pose, anchor, clip }));
        self.visitor_opacity.set(1.);
    }

    pub(crate) fn set_visitor_opacity(&self, opacity: f32) {
        self.visitor_opacity.set(opacity.clamp(0., 1.));
    }

    /// Draws a fading visitor by itself, to be laid on the screen as one picture.
    pub(super) fn draw_visitor_alone(
        &self,
        commands: &Commands,
        target: &Texture,
        params: &Params,
        current: usize,
    ) -> Option<Layer> {
        let opacity = self.visitor_opacity.get();
        let fading = opacity > 0. && opacity < 1.;
        if !fading {
            return None;
        }
        let front = self.visitor_joints(params, false, 1.)?;
        let behind = self.visitor_joints(params, true, 1.);
        let scale = pixels_per_point(target, params);
        let layer = Layer::new(&front, behind.as_ref(), params, scale);
        let gpu = self.visitor_gpu.get_or(|| Resources::new(&self.library))?;
        let enc = transparent_pass(commands, &gpu.alone(layer.texture_size())?)?;
        self.bind_render(&enc, params, current);
        for (joints, is_behind) in [(Some(front), false), (behind, true)] {
            let Some(joints) = joints else { continue };
            let [x, y] = layer.screen(is_behind).map(f64::from);
            enc.setViewport(MTLViewport {
                originX: x,
                originY: y,
                width: target.width() as f64,
                height: target.height() as f64,
                znear: 0.,
                zfar: 1.,
            });
            self.draw_visitor_joints(&enc, &joints);
        }
        enc.endEncoding();
        Some(layer)
    }

    /// What is `behind` comes before the cat.
    pub(super) fn draw_visitor(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        target: &Texture,
        params: &Params,
        alone: Option<Layer>,
        behind: bool,
    ) {
        let opacity = self.visitor_opacity.get();
        let (Some(layer), Some(gpu)) = (alone, self.visitor_gpu.get()) else {
            if let Some(joints) = self.visitor_joints(params, behind, opacity) {
                self.draw_visitor_joints(enc, &joints);
            }
            return;
        };
        let Some(sprites) = layer.sprites(behind, pixels_per_point(target, params), opacity) else {
            return;
        };
        enc.setRenderPipelineState(&gpu.layer);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&sprites).cast(),
                size_of_val(&sprites),
                15,
            );
            enc.setFragmentTexture_atIndex(gpu.alone.borrow().as_deref(), 0);
            enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
    }

    fn visitor_joints(&self, params: &Params, behind: bool, opacity: f32) -> Option<Joints> {
        let mut frame = self.visitor.get()?;
        if behind {
            frame.pose = frame.pose.behind()?;
        }
        if opacity == 0. || frame.hidden(params) {
            return None;
        }
        let Frame { pose, anchor, clip } = frame;
        // Taper only where the moving silhouette can cross a Dock end. Even
        // on a narrow shelf the scarf and lantern stay solid during the stop.
        // A negative feather requests the curved near rim of the gate.
        let feather = if self.stage.get().is_some() {
            -1.
        } else if params.boots[3] == (effects_render::DOCK + 1) as f32 {
            let left = BACK as f32 - (anchor[0] - clip[0]);
            let right = FRONT as f32 - (clip[1] - anchor[0]);
            left.max(right).clamp(0., 16.)
        } else {
            0.
        };
        Some(pose.paint().map(|part| {
            let opacity = part.opacity * opacity;
            let part = Part { opacity, ..part };
            Sprite::new(part, &TILES, anchor, SCALE as f32, clip, feather)
        }))
    }

    fn draw_visitor_joints(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        joints: &Joints,
    ) {
        let Some(gpu) = self.visitor_gpu.get_or(|| Resources::new(&self.library)) else {
            return;
        };
        enc.setRenderPipelineState(&gpu.joints);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(joints).cast(),
                size_of_val(joints),
                15,
            );
            enc.setFragmentTexture_atIndex(Some(&gpu.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                joints.len(),
            );
        }
    }
}
