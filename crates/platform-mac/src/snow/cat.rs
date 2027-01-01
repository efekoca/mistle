use super::*;
use effects_core::{
    CatCoat, Window,
    objects::CatTarget,
    plow::Plow,
    visit::{CatPlace, Visit},
};
use effects_render::cat::{CAT_MAX_VERTICES, Captures, Load, Loader, Vertex, captures_dir};
use effects_render::{
    Snow,
    cat::{BedFrame, Cat},
};
use objc2_foundation::NSBundle;
use objc2_metal::MTLTexture;
use std::{path::PathBuf, sync::LazyLock};
mod map;
mod model;
mod portrait;
mod texture;

static CAPTURES: LazyLock<Captures> = LazyLock::new(|| {
    let dir = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string())
        .join("Contents/Resources/Cat3D");
    Captures::new(captures_dir(dir), |reason| {
        crate::stats::event(format!("Cat unavailable: {reason}"));
        dispatch2::DispatchQueue::main().exec_async(crate::control::cat_unavailable);
    })
    .mapped(map::map)
});

pub(crate) fn cat_available() -> bool {
    CAPTURES.available()
}

#[cfg(test)]
mod quad;
#[cfg(test)]
pub(super) use {model::tests::Studio, quad::Quad};

const RING_SLOTS: usize = 3;

fn completed(c: &Commands) -> bool {
    matches!(
        c.status(),
        MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
    )
}

fn shared_buffer(device: &ProtocolObject<dyn MTLDevice>, bytes: usize) -> Option<Buffer> {
    device.newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
}

pub(super) struct Resident {
    cat: Cat,
    loader: Loader,
    portrait: portrait::Portrait,
    snow: texture::Textures,
    bed: Buffer,
    writer: Option<(Commands, BedFrame)>,
    snow_frame: u64,
}

impl Resident {
    pub(super) fn submitted(&mut self, commands: &Commands) {
        self.portrait.submitted();
        self.snow.submitted(commands);
    }
}

impl Scene {
    pub(crate) fn has_cat(&self) -> bool {
        self.cat.borrow().is_some()
    }

    pub(crate) fn remove_cat(&self) {
        self.set_cozy_box(None, 1., false, false);
        if self.cat.take().is_some() {
            crate::purr::OUTPUT.stop();
        }
    }

    pub(crate) fn cat_purr(&self) -> Option<effects_core::cat::purr::Sample> {
        self.cat.borrow().as_ref().map(|r| r.cat.purr())
    }

    pub(crate) fn cat_in_box(&self) -> bool {
        let resident = self.cat.borrow();
        resident.as_ref().is_some_and(|r| r.cat.behind_box())
    }

    pub(crate) fn cat_place(&self) -> Option<CatPlace> {
        self.cat.borrow().as_ref().map(|r| r.cat.place())
    }

    pub(crate) fn cat_hit_target(
        &self,
        snow: &Snow,
        windows: &[Window],
        visit: &Visit,
        plow: &Plow,
    ) -> Option<CatTarget> {
        let resident = self.cat.borrow();
        let cat = &resident.as_ref()?.cat;
        if !cat.pointer_near(snow) {
            return None;
        }
        cat.hit_target(snow, windows, visit, plow, self.stage.get())
    }

    #[cfg(test)]
    pub(crate) fn copying_cat_bed(&self) -> bool {
        self.cat
            .borrow()
            .as_ref()
            .is_some_and(|r| r.writer.is_some())
    }

    pub(crate) fn update_cat(
        &self,
        coat: CatCoat,
        create: impl FnOnce() -> Cat,
        step: impl FnOnce(&mut Cat),
    ) {
        let mut resident = self.cat.borrow_mut();
        if resident.is_none() {
            let rows = size_of::<[[u32; COLS]; 2]>();
            let device = self.library.device();
            let Some(bed) = self.cat_bed.ask(|| shared_buffer(&device, rows)) else {
                return;
            };
            let mut cat = create();
            cat.enable_window_perches();
            *resident = Some(Box::new(Resident {
                cat,
                loader: Loader::default(),
                portrait: portrait::Portrait::default(),
                snow: texture::Textures::default(),
                bed,
                writer: None,
                snow_frame: 0,
            }));
        }
        let Some(r) = resident.as_mut() else { return };
        if r.loader.update(&mut r.cat, coat, &CAPTURES) == Load::Installed {
            r.portrait = portrait::Portrait::default();
            r.snow = texture::Textures::default();
        }
        step(&mut r.cat);
    }

    pub(crate) fn with_cat<R>(&self, f: impl FnOnce(Option<&mut Cat>) -> R) -> R {
        let mut resident = self.cat.borrow_mut();
        let Some(r) = resident.as_mut() else {
            return f(None);
        };
        if let Some((writer, frame)) = &r.writer {
            match writer.status() {
                MTLCommandBufferStatus::Completed => {
                    // The only GPU writer has finished. No new blit is queued until submit.
                    r.cat.set_bed(
                        unsafe { r.bed.contents().cast::<[[u32; COLS]; 2]>().as_ref() },
                        *frame,
                    );
                    r.writer = None;
                }
                MTLCommandBufferStatus::Error => r.writer = None,
                _ => {}
            }
        }
        f(Some(&mut r.cat))
    }

    pub(crate) fn sync_cat_window(&self, snow: &Snow) {
        if let Some(r) = self.cat.borrow_mut().as_mut() {
            r.cat.sync_window_surface(snow);
            r.snow_frame = snow.frame();
        }
    }

    pub(crate) fn notify_cat_snowfall_stopped(&self) {
        if let Some(r) = self.cat.borrow_mut().as_mut() {
            r.cat.notify_snowfall_stopped();
        }
    }

    pub(super) fn copy_cat_bed(&self, commands: &Commands, bed: &Buffer, params: &Params) {
        let mut resident = self.cat.borrow_mut();
        let Some(r) = resident.as_mut() else { return };
        if r.writer.is_some() || !r.cat.wants_bed() {
            return;
        }
        let Some(blit) = commands.blitCommandEncoder() else {
            return;
        };
        let row = size_of::<[u32; COLS]>();
        let frame = r.cat.bed_frame(params, r.snow_frame);
        for (to, from) in [0, frame.upper_slot()].into_iter().enumerate() {
            unsafe {
                blit.copyFromBuffer_sourceOffset_toBuffer_destinationOffset_size(
                    bed,
                    from * row,
                    &r.bed,
                    to * row,
                    row,
                );
            }
        }
        blit.endEncoding();
        r.writer = Some((commands.clone(), frame));
    }

    #[cfg(test)]
    pub(crate) fn refuse_ball_in_paws(&mut self) {
        self.cat_ball = Lazy::refused();
    }

    /// Draws her by herself if she has changed. `draw_cat` puts the picture in its place.
    pub(super) fn draw_cat_alone(&self, commands: &Commands, target: &Texture, params: &Params) {
        if let Some(r) = self.cat.borrow_mut().as_mut() {
            let scale = target.width() as f32 / params.screen[0];
            r.portrait.draw(commands, &mut r.cat, scale);
        }
    }

    /// The ball between her paws, which `draw_cat` draws there.
    pub(super) fn cat_grasp(&self) -> Option<usize> {
        let resident = self.cat.borrow();
        let drawing = resident.as_ref()?.cat.visible()?;
        drawing.preview_frame()?;
        drawing.ball_layer().map(|(i, _)| i)
    }

    /// Tells which balls it has drawn between her paws, or `None` if she isn't there.
    pub(super) fn draw_cat(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
    ) -> Option<u32> {
        #[cfg(test)]
        if let Some(quad) = self.cat_quad.borrow().as_ref() {
            self.draw_cat_quad(enc, bed, quad);
            return None;
        }
        let mut resident = self.cat.borrow_mut();
        let r = resident.as_deref_mut()?;
        let drawing = r.cat.visible()?;
        let vertices = drawing.vertices();
        let (index, cover) = drawing.preview_frame()?;
        let uniforms = drawing.uniforms();
        let size = size_of_val(&uniforms);
        let uniforms = NonNull::from(&uniforms).cast();
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setVertexBytes_length_atIndex(uniforms, size, 18);
            enc.setFragmentBytes_length_atIndex(uniforms, size, 18);
        }
        let pipeline = |vertex, fragment| render_pipeline(&self.library, vertex, fragment);
        let cat = self.cat_pipeline.get_or(|| pipeline("cat_vs", "cat_fs"));
        let drawn = r.portrait.pictures();
        let snow = r.snow.texture(&self.library, index, cover);
        let Some(((cat, (picture, front)), snow)) = cat.zip(drawn).zip(snow) else {
            self.miss(|unseen| unseen.cat = true);
            return None;
        };
        // Metal copies the small quads into this command buffer. No
        // geometry owned by an earlier submission can be modified here.
        let ball = drawing.ball_layer().map(|(i, _)| i);
        assert!(matches!(vertices.len(), 8 | CAT_MAX_VERTICES));
        let mut in_paws = 0;
        let mut quad = [Vertex::default(); CAT_MAX_VERTICES];
        quad[..vertices.len()].copy_from_slice(vertices);
        enc.setRenderPipelineState(cat);
        unsafe {
            enc.setVertexBytes_length_atIndex(NonNull::from(&quad).cast(), size_of_val(&quad), 19);
            enc.setFragmentTexture_atIndex(Some(picture), 0);
            enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
            enc.setFragmentTexture_atIndex(Some(snow), 0);
            enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 4, 4);
            if let Some(i) = ball {
                // The ball passes leave this one out, so that the rig's
                // near-side paws can cover it.
                assert_eq!(vertices.len(), CAT_MAX_VERTICES);
                if let Some(held) = self.cat_ball.get_or(|| pipeline("ball_vs", "cat_ball_fs")) {
                    enc.setRenderPipelineState(held);
                    enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                        MTLPrimitiveType::TriangleStrip,
                        0,
                        4,
                        1,
                        i,
                    );
                    enc.setRenderPipelineState(cat);
                    in_paws = 1 << i;
                }
                enc.setFragmentTexture_atIndex(front.map(|t| &**t), 0);
                enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 8, 4);
            }
        }
        Some(in_paws)
    }
}
