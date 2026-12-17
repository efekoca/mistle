use super::*;
use effects_core::{CatCoat, Rect, cat::art::ATLAS_SIZE};
use effects_render::cat::Cat;

fn pixels(coat: CatCoat) -> &'static [u8] {
    match coat {
        CatCoat::Ginger => include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.bgra")),
        CatCoat::Grey => include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.bgra")),
        CatCoat::Black => include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.bgra")),
        CatCoat::White => include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.bgra")),
    }
}

pub(super) struct Resident {
    cat: Cat,
    coat: CatCoat,
    atlas: Texture,
    pub(super) reader: Option<Commands>,
}

impl Scene {
    pub(crate) fn has_cat(&self) -> bool {
        self.cat.borrow().is_some()
    }

    pub(crate) fn remove_cat(&self) {
        self.cat.take();
    }

    pub(crate) fn cat_space(&self) -> Option<Rect> {
        self.cat.borrow().as_ref().map(|r| r.cat.space())
    }

    pub(crate) fn update_cat(
        &self,
        coat: CatCoat,
        create: impl FnOnce() -> Cat,
        step: impl FnOnce(&mut Cat),
    ) {
        let [w, h] = ATLAS_SIZE;
        let mut resident = self.cat.borrow_mut();
        let r = resident.get_or_insert_with(|| {
            Box::new(Resident {
                cat: create(),
                coat,
                atlas: atlas_texture(&self.library, w, h, pixels(coat)),
                reader: None,
            })
        });
        // The previous frame may still be sampling this texture. Retry only the
        // latest choice on the next snow frame, without waiting for the GPU.
        if r.coat != coat
            && r.reader.as_ref().is_none_or(|c| {
                matches!(
                    c.status(),
                    MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
                )
            })
        {
            upload_atlas(&r.atlas, w, h, pixels(coat));
            r.coat = coat;
        }
        step(&mut r.cat);
    }

    pub(super) fn draw_cat(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
    ) -> bool {
        let resident = self.cat.borrow();
        let Some(r) = resident.as_ref() else {
            return false;
        };
        let Some(drawing) = r.cat.visible() else {
            return false;
        };
        let pipeline = self
            .cat_pipeline
            .get_or_init(|| render_pipeline(&self.library, "cat_vs", "cat_fs"));
        enc.setRenderPipelineState(pipeline);
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&drawing.uniforms).cast(),
                size_of_val(&drawing.uniforms),
                18,
            );
            enc.setFragmentTexture_atIndex(Some(&r.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                drawing.count(),
            );
        }
        true
    }
}

#[test]
fn each_cat_coat_fits_one_texture() {
    use objc2_metal::{MTLCopyAllDevices, MTLResource};
    let [w, h] = ATLAS_SIZE;
    let coats = [
        CatCoat::Ginger,
        CatCoat::Grey,
        CatCoat::Black,
        CatCoat::White,
    ];
    let devices = MTLCopyAllDevices();
    assert!(devices.count() > 0);
    for device in devices.iter() {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .unwrap();
        for (i, &coat) in coats.iter().enumerate() {
            assert!(coats[..i].iter().all(|&c| pixels(c) != pixels(coat)));
            let texture = atlas_texture(&library, w, h, pixels(coat));
            let bytes = texture.allocatedSize();
            println!(
                "{} {coat:?} {w} × {h}: {} BGRA8 bytes, {bytes} allocated",
                device.name(),
                pixels(coat).len()
            );
            assert!(pixels(coat).len() <= 2_000_000 && bytes <= 2_000_000);
        }
    }
}
