use super::*;
use effects_core::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
use effects_core::rig::puppet::DeformedVertex;
use effects_core::{CatCoat, Rect, cat::art::TEXTURE_SIZE};
use effects_core::{Window, objects::CatTarget, plow::Plow, visit::Visit};
use effects_render::{
    Snow,
    cat::{BedFrame, Cat},
};
use objc2_metal::MTLIndexType;

const RING_SLOTS: usize = 3;

fn compressed(coat: CatCoat) -> &'static [u8] {
    match coat {
        CatCoat::Ginger => include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.deflate")),
        CatCoat::Grey => include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.deflate")),
        CatCoat::Black => include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.deflate")),
        CatCoat::White => include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.deflate")),
    }
}

pub(super) struct Resident {
    cat: Cat,
    coat: CatCoat,
    atlas: Texture,
    vertices: [Buffer; RING_SLOTS],
    indices: [Buffer; RING_SLOTS],
    ring: Cell<usize>,
    pub(super) reader: Option<Commands>,
    bed: Buffer,
    writer: Option<(Commands, BedFrame)>,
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
        let [w, h] = TEXTURE_SIZE;
        let mut resident = self.cat.borrow_mut();
        let r = resident.get_or_insert_with(|| {
            let device = self.library.device();
            let shared = |bytes: usize, label: &str| {
                device
                    .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
                    .expect(label)
            };
            Box::new(Resident {
                cat: create(),
                coat,
                atlas: atlas_texture(&self.library, w, h, compressed(coat)),
                vertices: std::array::from_fn(|_| {
                    shared(
                        CAT_MAX_VERTICES * size_of::<DeformedVertex>(),
                        "cat vertices",
                    )
                }),
                indices: std::array::from_fn(|_| {
                    shared(CAT_MAX_INDICES * size_of::<u16>(), "cat indices")
                }),
                ring: Cell::new(0),
                reader: None,
                bed: shared(size_of::<[[u32; COLS]; 2]>(), "cat snow rows"),
                writer: None,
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
            upload_atlas(&r.atlas, w, h, compressed(coat));
            r.coat = coat;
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
        for (to, from) in [0, effects_render::DOCK].into_iter().enumerate() {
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
        r.writer = Some((commands.clone(), params.into()));
    }

    pub(super) fn draw_cat(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
    ) -> (bool, Option<usize>) {
        let resident = self.cat.borrow();
        let Some(r) = resident.as_ref() else {
            return (false, None);
        };
        let Some(drawing) = r.cat.visible() else {
            return (false, None);
        };
        let vertices = drawing.vertices();
        let indices = drawing.indices();
        // The copies below write into fixed-size GPU buffers.
        if vertices.is_empty()
            || indices.is_empty()
            || vertices.len() > CAT_MAX_VERTICES
            || indices.len() > CAT_MAX_INDICES
        {
            return (false, None);
        }
        let slot = r.ring.get();
        r.ring.set((slot + 1) % RING_SLOTS);
        let vbuf = &r.vertices[slot];
        let ibuf = &r.indices[slot];
        unsafe {
            std::ptr::copy_nonoverlapping(
                vertices.as_ptr(),
                vbuf.contents().cast::<DeformedVertex>().as_ptr(),
                vertices.len(),
            );
            std::ptr::copy_nonoverlapping(
                indices.as_ptr(),
                ibuf.contents().cast::<u16>().as_ptr(),
                indices.len(),
            );
        }
        let pipeline = self
            .cat_pipeline
            .get_or_init(|| render_pipeline(&self.library, "cat_vs", "cat_fs"));
        let layer = drawing.ball_layer();
        enc.setRenderPipelineState(pipeline);
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&drawing.uniforms).cast(),
                size_of_val(&drawing.uniforms),
                18,
            );
            enc.setVertexBuffer_offset_atIndex(Some(vbuf), 0, 19);
            enc.setFragmentTexture_atIndex(Some(&r.atlas), 0);
            let first = layer.map_or(indices.len(), |(_, before)| before);
            if first > 0 {
                enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset(
                    MTLPrimitiveType::Triangle,
                    first,
                    MTLIndexType::UInt16,
                    ibuf,
                    0,
                );
            }
            if let Some((i, before)) = layer {
                enc.setRenderPipelineState(&self.balls);
                enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    1,
                    i,
                );
                let rest = indices.len() - before;
                if rest > 0 {
                    enc.setRenderPipelineState(pipeline);
                    enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset(
                        MTLPrimitiveType::Triangle,
                        rest,
                        MTLIndexType::UInt16,
                        ibuf,
                        before * size_of::<u16>(),
                    );
                }
            }
        }
        (true, layer.map(|(i, _)| i))
    }
}

#[cfg(test)]
fn pixels(coat: CatCoat) -> &'static [u8] {
    match coat {
        CatCoat::Ginger => include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.bgra")),
        CatCoat::Grey => include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.bgra")),
        CatCoat::Black => include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.bgra")),
        CatCoat::White => include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.bgra")),
    }
}

#[cfg(test)]
const COATS: [CatCoat; 4] = [
    CatCoat::Ginger,
    CatCoat::Grey,
    CatCoat::Black,
    CatCoat::White,
];

#[test]
fn embedded_cat_coats_match_packed_pixels() {
    let [w, h] = TEXTURE_SIZE;
    for coat in COATS {
        let decoded = atlas::decompress(compressed(coat), w * h * 4);
        assert!(decoded == pixels(coat), "{coat:?}");
    }
}

#[test]
fn each_cat_coat_fits_one_texture() {
    use objc2_metal::{MTLCopyAllDevices, MTLResource};
    let [w, h] = TEXTURE_SIZE;
    let devices = MTLCopyAllDevices();
    assert!(devices.count() > 0);
    for device in devices.iter() {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .unwrap();
        for (i, &coat) in COATS.iter().enumerate() {
            assert!(COATS[..i].iter().all(|&c| pixels(c) != pixels(coat)));
            let texture = atlas_texture(&library, w, h, compressed(coat));
            let bytes = texture.allocatedSize();
            println!(
                "{} {coat:?} {w} × {h}: {} BGRA8 bytes, {bytes} allocated",
                device.name(),
                pixels(coat).len()
            );
            assert!(pixels(coat).len() <= 3_850_000 && bytes <= 3_850_000);
        }
    }
}
