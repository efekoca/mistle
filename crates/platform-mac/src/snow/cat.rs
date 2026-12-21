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

mod preview;
pub(crate) use preview::cat_preview_available;

#[cfg(test)]
mod quad;
#[cfg(test)]
pub(super) use quad::Quad;

const RING_SLOTS: usize = 3;
const CAT_QUAD_VERTICES: usize = 12;

fn completed(c: &Commands) -> bool {
    matches!(
        c.status(),
        MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
    )
}

fn compressed(coat: CatCoat) -> &'static [u8] {
    match coat {
        CatCoat::Ginger => include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.deflate")),
        CatCoat::Grey => include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.deflate")),
        CatCoat::Black => include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.deflate")),
        CatCoat::White => include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.deflate")),
    }
}

fn shared_buffer(device: &ProtocolObject<dyn MTLDevice>, bytes: usize, label: &str) -> Buffer {
    device
        .newBufferWithLength_options(bytes, MTLResourceOptions::StorageModeShared)
        .expect(label)
}

struct MeshSlot {
    vertices: Buffer,
    indices: Buffer,
    reader: Option<Commands>,
}

struct Vector {
    coat: CatCoat,
    atlas: Texture,
    slots: [Option<MeshSlot>; RING_SLOTS],
    current: usize,
    readers: Vec<Commands>,
}

impl Vector {
    fn new(library: &ProtocolObject<dyn MTLLibrary>, coat: CatCoat) -> Self {
        let [w, h] = TEXTURE_SIZE;
        Self {
            coat,
            atlas: atlas_texture(library, w, h, compressed(coat)),
            slots: Default::default(),
            current: 0,
            readers: Vec::new(),
        }
    }

    fn sweep(&mut self) {
        self.readers.retain(|c| !completed(c));
        for slot in self.slots.iter_mut().flatten() {
            if slot.reader.as_ref().is_some_and(completed) {
                slot.reader = None;
            }
        }
    }

    fn sync_coat(&mut self, library: &ProtocolObject<dyn MTLLibrary>, coat: CatCoat) {
        if self.coat == coat {
            return;
        }
        let [w, h] = TEXTURE_SIZE;
        if self.readers.is_empty() {
            upload_atlas(&self.atlas, w, h, compressed(coat));
        } else {
            // In-flight command buffers still sample and retain the previous
            // atlas until GPU completion, so bind a fresh texture now.
            self.atlas = atlas_texture(library, w, h, compressed(coat));
            self.readers.clear();
        }
        self.coat = coat;
    }

    fn prepare(
        &mut self,
        library: &ProtocolObject<dyn MTLLibrary>,
        coat: CatCoat,
    ) -> (&Texture, &Buffer, &Buffer) {
        self.sweep();
        self.sync_coat(library, coat);
        self.current = self
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|s| s.reader.is_none()))
            .or_else(|| self.slots.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                // Never overwrite an in-flight mesh buffer. A saturated ring can
                // drop its oldest reference: the command buffer retains it until done.
                let next = (self.current + 1) % RING_SLOTS;
                self.slots[next] = None;
                next
            });
        let slot = self.slots[self.current].get_or_insert_with(|| {
            let device = library.device();
            MeshSlot {
                vertices: shared_buffer(
                    &device,
                    CAT_MAX_VERTICES * size_of::<DeformedVertex>(),
                    "cat vertices",
                ),
                indices: shared_buffer(&device, CAT_MAX_INDICES * size_of::<u16>(), "cat indices"),
                reader: None,
            }
        });
        (&self.atlas, &slot.vertices, &slot.indices)
    }

    fn submitted(&mut self, commands: &Commands) {
        self.readers.push(commands.clone());
        self.slots[self.current].as_mut().unwrap().reader = Some(commands.clone());
    }
}

pub(super) struct Resident {
    cat: Cat,
    coat: CatCoat,
    vector: Option<Vector>,
    preview: preview::Preview,
    bed: Buffer,
    writer: Option<(Commands, BedFrame)>,
}

impl Resident {
    fn release_vector_if_preview(&mut self) {
        if self.cat.drawing.preview_frame().is_some() {
            // In-flight 2D command buffers retain their bound atlas and mesh
            // buffers until GPU completion, so releasing here needs no CPU wait.
            self.vector = None;
        }
    }

    pub(super) fn submitted(&mut self, commands: &Commands) {
        if self.cat.drawing.preview_frame().is_some() {
            self.preview.submitted(commands);
            self.vector = None;
        } else if let Some(vector) = &mut self.vector {
            vector.submitted(commands);
        }
    }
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
        let mut resident = self.cat.borrow_mut();
        let r = resident.get_or_insert_with(|| {
            let device = self.library.device();
            let mut cat = create();
            cat.enable_window_perches();
            Box::new(Resident {
                cat,
                coat,
                vector: None,
                preview: preview::Preview::default(),
                bed: shared_buffer(&device, size_of::<[[u32; COLS]; 2]>(), "cat snow rows"),
                writer: None,
            })
        });
        r.coat = coat;
        r.preview
            .update(&mut r.cat, coat, crate::control::cat_preview_enabled());
        step(&mut r.cat);
        r.release_vector_if_preview();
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
        let out = f(Some(&mut r.cat));
        r.release_vector_if_preview();
        out
    }

    pub(crate) fn sync_cat_window(&self, snow: &Snow) {
        if let Some(r) = self.cat.borrow_mut().as_mut() {
            r.cat.sync_window_surface(snow);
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
        let frame = r.cat.bed_frame(params);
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

    pub(super) fn draw_cat(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
    ) -> (bool, Option<usize>) {
        #[cfg(test)]
        if let Some(quad) = self.cat_quad.borrow().as_ref() {
            self.draw_cat_quad(enc, bed, quad);
            return (false, None);
        }
        let mut resident = self.cat.borrow_mut();
        let Some(r) = resident.as_deref_mut() else {
            return (false, None);
        };
        r.release_vector_if_preview();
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
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&drawing.uniforms).cast(),
                size_of_val(&drawing.uniforms),
                18,
            );
        }
        if let Some((index, pixels)) = drawing.preview_frame() {
            let pipeline = self
                .cat_quad_pipeline
                .get_or_init(|| render_pipeline(&self.library, "cat_quad_vs", "cat_fs"));
            let texture = r.preview.texture(&self.library, index, pixels);
            // Metal copies the small quads into this command buffer. No
            // geometry owned by an earlier submission can be modified here.
            let ball = drawing.ball_layer().map(|(i, _)| i);
            assert!(matches!(vertices.len(), 8 | CAT_QUAD_VERTICES));
            let mut quad = [DeformedVertex::default(); CAT_QUAD_VERTICES];
            quad[..vertices.len()].copy_from_slice(vertices);
            enc.setRenderPipelineState(pipeline);
            unsafe {
                enc.setVertexBytes_length_atIndex(
                    NonNull::from(&quad).cast(),
                    size_of_val(&quad),
                    20,
                );
                enc.setFragmentTexture_atIndex(Some(texture), 0);
                enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
                enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 4, 4);
                if let Some(i) = ball {
                    // The same Desk instance is excluded from the later ball
                    // pass, then covered here by the rig's near-side paws.
                    assert_eq!(vertices.len(), CAT_QUAD_VERTICES);
                    enc.setRenderPipelineState(&self.balls);
                    enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                        MTLPrimitiveType::TriangleStrip,
                        0,
                        4,
                        1,
                        i,
                    );
                    enc.setRenderPipelineState(pipeline);
                    enc.drawPrimitives_vertexStart_vertexCount(
                        MTLPrimitiveType::TriangleStrip,
                        8,
                        4,
                    );
                }
            }
            return (true, ball);
        }
        r.preview.release_textures();
        let pipeline = self
            .cat_pipeline
            .get_or_init(|| render_pipeline(&self.library, "cat_vs", "cat_fs"));
        let vector = r
            .vector
            .get_or_insert_with(|| Vector::new(&self.library, r.coat));
        let (atlas, vbuf, ibuf) = vector.prepare(&self.library, r.coat);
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
        let layer = drawing.ball_layer();
        enc.setRenderPipelineState(pipeline);
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(vbuf), 0, 19);
            enc.setFragmentTexture_atIndex(Some(atlas), 0);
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

#[cfg(test)]
struct SignalOnDrop(
    Retained<ProtocolObject<dyn objc2_metal::MTLSharedEvent>>,
    u64,
);

#[cfg(test)]
impl Drop for SignalOnDrop {
    fn drop(&mut self) {
        use objc2_metal::MTLSharedEvent;
        if self.0.signaledValue() < self.1 {
            self.0.setSignaledValue(self.1);
        }
    }
}

#[cfg(test)]
fn start_delayed_atlas_reader(
    scene: &Scene,
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    gate: &ProtocolObject<dyn objc2_metal::MTLSharedEvent>,
    wait_value: u64,
) -> (Commands, Buffer) {
    use objc2_metal::{MTLEvent, MTLOrigin};
    let [w, h] = TEXTURE_SIZE;
    let bytes = w * h * 4;
    let copy = shared_buffer(&queue.device(), bytes, "cat atlas readback");
    let commands = queue.commandBuffer().unwrap();
    let event: &ProtocolObject<dyn MTLEvent> = ProtocolObject::from_ref(gate);
    commands.encodeWaitForEvent_value(event, wait_value);
    {
        let mut resident = scene.cat.borrow_mut();
        let r = resident.as_mut().unwrap();
        let atlas = &r.vector.as_ref().unwrap().atlas;
        let blit = commands.blitCommandEncoder().unwrap();
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                atlas,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width: w,
                    height: h,
                    depth: 1,
                },
                &copy,
                0,
                w * 4,
                bytes,
            );
        }
        blit.endEncoding();
        commands.commit();
        r.submitted(&commands);
    }
    (commands, copy)
}

#[cfg(test)]
fn buffer_bytes(buf: &Buffer, len: usize) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(buf.contents().cast::<u8>().as_ptr(), len).to_vec() }
}

#[cfg(test)]
fn check_2d_coat_sync(
    scene: &Scene,
    target: &crate::overlay::Target,
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    delayed_queue: &ProtocolObject<dyn MTLCommandQueue>,
    snow: &mut Snow,
    atlas_ptr: *const ProtocolObject<dyn objc2_metal::MTLTexture>,
) {
    use objc2_metal::MTLSharedEvent;

    let wait = || {
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
    };
    let render_frame = |snow: &mut Snow| {
        let params = snow.step(&[], &[]);
        assert!(target.present(|tex| scene.render(queue, tex, params, &[])));
    };

    let (_, idle_black_pixels) = target.front_pixels();

    // Changing coat while idle uploads into the existing atlas without reallocating.
    scene.update_cat(CatCoat::Ginger, || unreachable!(), |_| {});
    render_frame(snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::Ginger);
        assert_eq!(std::ptr::from_ref(&*v.atlas), atlas_ptr);
        assert_eq!(v.slots.iter().flatten().count(), 1);
    }
    let (_, idle_ginger_pixels) = target.front_pixels();
    assert!(idle_ginger_pixels.iter().any(|&b| b != 0));
    assert_ne!(idle_ginger_pixels, idle_black_pixels);
    assert_eq!(
        effects_render::premultiplied_check(&idle_ginger_pixels).1,
        0
    );

    // Changing coat while a controlled delayed 2D reader is still in flight
    // binds a fresh atlas immediately without mutating the old one, blocking,
    // or reallocating on steady-state frames.
    let gate = queue.device().newSharedEvent().unwrap();
    let _signal = SignalOnDrop(gate.clone(), 2);
    let (delayed_ginger, ginger_copy) = start_delayed_atlas_reader(scene, delayed_queue, &gate, 1);
    assert!(!completed(&delayed_ginger));

    scene.update_cat(CatCoat::White, || unreachable!(), |_| {});
    render_frame(snow);
    wait();
    assert!(!completed(&delayed_ginger));
    let white_atlas_ptr = {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::White);
        let ptr = std::ptr::from_ref(&*v.atlas);
        assert_ne!(ptr, atlas_ptr);
        assert_eq!(v.readers.len(), 1);
        assert_eq!(v.slots.iter().flatten().count(), 2);
        ptr
    };
    let (_, immediate_white_pixels) = target.front_pixels();
    assert!(immediate_white_pixels.iter().any(|&b| b != 0));
    assert_ne!(immediate_white_pixels, idle_ginger_pixels);
    assert_ne!(immediate_white_pixels, idle_black_pixels);
    assert_eq!(
        effects_render::premultiplied_check(&immediate_white_pixels).1,
        0
    );

    // Simulate continuous 1-frame GPU lag: start a delayed reader on the White
    // atlas before releasing the Ginger reader so the vector never goes idle.
    let (delayed_white, white_copy) = start_delayed_atlas_reader(scene, delayed_queue, &gate, 2);
    assert!(!completed(&delayed_white));
    gate.setSignaledValue(1);
    delayed_ginger.waitUntilCompleted();
    assert_eq!(delayed_ginger.status(), MTLCommandBufferStatus::Completed);
    assert_eq!(
        buffer_bytes(&ginger_copy, pixels(CatCoat::Ginger).len()),
        pixels(CatCoat::Ginger)
    );
    assert!(!completed(&delayed_white));

    // Steady-state 2D with an active reader reuses the current atlas and mesh ring.
    render_frame(snow);
    wait();
    assert!(!completed(&delayed_white));
    {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::White);
        assert_eq!(std::ptr::from_ref(&*v.atlas), white_atlas_ptr);
        assert_eq!(v.slots.iter().flatten().count(), 2);
    }
    assert_eq!(target.front_pixels().1, immediate_white_pixels);

    // Another coat change while the newer reader is still in flight updates
    // immediately instead of sticking on White, and leaves White's atlas intact.
    scene.update_cat(CatCoat::Black, || unreachable!(), |_| {});
    render_frame(snow);
    wait();
    assert!(!completed(&delayed_white));
    let black_atlas_ptr = {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::Black);
        let ptr = std::ptr::from_ref(&*v.atlas);
        assert_ne!(ptr, white_atlas_ptr);
        assert_eq!(v.slots.iter().flatten().count(), 2);
        ptr
    };
    assert_eq!(target.front_pixels().1, idle_black_pixels);

    gate.setSignaledValue(2);
    delayed_white.waitUntilCompleted();
    assert_eq!(delayed_white.status(), MTLCommandBufferStatus::Completed);
    assert_eq!(
        buffer_bytes(&white_copy, pixels(CatCoat::White).len()),
        pixels(CatCoat::White)
    );

    // Once readers have drained, changing coat reuses the existing atlas in place.
    scene.update_cat(CatCoat::Grey, || unreachable!(), |_| {});
    render_frame(snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::Grey);
        assert_eq!(std::ptr::from_ref(&*v.atlas), black_atlas_ptr);
    }
    let (_, idle_grey_pixels) = target.front_pixels();
    assert!(idle_grey_pixels.iter().any(|&b| b != 0));
    assert_ne!(idle_grey_pixels, idle_black_pixels);
    assert_eq!(effects_render::premultiplied_check(&idle_grey_pixels).1, 0);
}

#[test]
fn changing_2d_coat_with_delayed_reader_updates_immediately() {
    use crate::overlay::Target;
    use effects_core::{DENSITIES, cat::CatTiming};
    use objc2_core_foundation::CGSize;
    use objc2_metal::MTLCreateSystemDefaultDevice;

    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let delayed_queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256., 144.), 1.);
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    snow.step(&[], &[]);

    scene.update_cat(
        CatCoat::Black,
        || Cat::new(17, &snow, CatTiming::default()),
        |cat| {
            cat.step(&snow, None, &Visit::default(), &Plow::default());
        },
    );
    let params = snow.step(&[], &[]);
    assert!(target.present(|tex| scene.render(&queue, tex, params, &[])));
    let fence = queue.commandBuffer().unwrap();
    fence.commit();
    fence.waitUntilCompleted();
    assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
    let atlas_ptr = std::ptr::from_ref(
        &*scene
            .cat
            .borrow()
            .as_ref()
            .unwrap()
            .vector
            .as_ref()
            .unwrap()
            .atlas,
    );
    check_2d_coat_sync(
        &scene,
        &target,
        &queue,
        &delayed_queue,
        &mut snow,
        atlas_ptr,
    );
    assert!(scene.cat_pipeline.get().is_some());
    assert!(scene.cat_quad_pipeline.get().is_none());
}

#[test]
fn vector_resources_stay_unallocated_in_3d_and_return_cleanly_to_2d() {
    use crate::overlay::Target;
    use effects_core::{DENSITIES, cat::CatTiming};
    use effects_render::cat::FrameSet;
    use objc2_core_foundation::CGSize;
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLResource, MTLSharedEvent};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    let assets = std::env::var_os("MISTLE_CAT_CAPTURES").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/cat-3d"),
        PathBuf::from,
    );
    if !preview::valid_folder(&assets) {
        return;
    }
    let load = |name| FrameSet::parse(std::fs::read(assets.join(name)).unwrap()).unwrap();
    let ginger_3d = load("ginger.mcat");
    let black_3d = load("black.mcat");

    let device = MTLCreateSystemDefaultDevice().unwrap();
    let queue = device.newCommandQueue().unwrap();
    let delayed_queue = device.newCommandQueue().unwrap();
    let target = Target::new(&device, CGSize::new(256., 144.), 1.);
    let scene = Scene::new(&device);
    let mut snow = Snow::new(256., 144., DENSITIES[0].1, 30.);
    snow.set_power_scale(0.);
    snow.step(&[], &[]);

    let wait = || {
        let fence = queue.commandBuffer().unwrap();
        fence.commit();
        fence.waitUntilCompleted();
        assert_eq!(fence.status(), MTLCommandBufferStatus::Completed);
    };
    let render_frame = |snow: &mut Snow| {
        let params = snow.step(&[], &[]);
        assert!(target.present(|tex| scene.render(&queue, tex, params, &[])));
    };
    let step_cat = |snow: &Snow| {
        scene.with_cat(|cat| {
            cat.unwrap()
                .step(snow, None, &Visit::default(), &Plow::default());
        });
    };

    // Starting directly with 3D frames never allocates the 2D atlas or mesh buffers.
    scene.update_cat(
        CatCoat::Ginger,
        || Cat::new(17, &snow, CatTiming::default()),
        |cat| {
            cat.set_frames(Some(ginger_3d));
            cat.step(&snow, None, &Visit::default(), &Plow::default());
        },
    );
    render_frame(&mut snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(r.cat.drawing.preview_frame().is_some());
        assert!(r.vector.is_none());
        assert!(r.preview.has_textures());
        assert!(scene.cat_quad_pipeline.get().is_some());
        assert!(scene.cat_pipeline.get().is_none());
    }
    let (_, three_pixels) = target.front_pixels();
    assert!(three_pixels.iter().any(|&b| b != 0));
    assert_eq!(effects_render::premultiplied_check(&three_pixels).1, 0);

    // Changing coat in 3D still avoids 2D allocation, and returning to 2D
    // allocates lazily with the updated coat and releases 3D textures.
    scene.update_cat(CatCoat::Black, || unreachable!(), |_| {});
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    assert!(scene.cat.borrow().as_ref().unwrap().vector.is_none());

    scene.with_cat(|cat| {
        let cat = cat.unwrap();
        cat.set_frames(None);
        cat.step(&snow, None, &Visit::default(), &Plow::default());
    });
    render_frame(&mut snow);
    wait();
    let (atlas_ptr, vbuf_ptr, ibuf_ptr) = {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(!r.preview.has_textures());
        assert!(scene.cat_pipeline.get().is_some());
        let v = r.vector.as_ref().unwrap();
        assert_eq!(v.coat, CatCoat::Black);
        assert!(v.atlas.allocatedSize() > 0);
        assert_eq!(v.slots.iter().flatten().count(), 1);
        let slot = v.slots[v.current].as_ref().unwrap();
        (
            std::ptr::from_ref(&*v.atlas),
            std::ptr::from_ref(&*slot.vertices),
            std::ptr::from_ref(&*slot.indices),
        )
    };
    let (_, two_pixels) = target.front_pixels();
    assert!(two_pixels.iter().any(|&b| b != 0));
    assert_eq!(effects_render::premultiplied_check(&two_pixels).1, 0);

    // Steady-state 2D reuses the atlas and mesh buffers without reallocating.
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let v = resident.as_ref().unwrap().vector.as_ref().unwrap();
        assert_eq!(v.slots.iter().flatten().count(), 1);
        let slot = v.slots[v.current].as_ref().unwrap();
        assert_eq!(std::ptr::from_ref(&*v.atlas), atlas_ptr);
        assert_eq!(std::ptr::from_ref(&*slot.vertices), vbuf_ptr);
        assert_eq!(std::ptr::from_ref(&*slot.indices), ibuf_ptr);
    }
    check_2d_coat_sync(
        &scene,
        &target,
        &queue,
        &delayed_queue,
        &mut snow,
        atlas_ptr,
    );

    // Dropping 2D resources while a controlled delayed 2D command buffer is still
    // in flight keeps the older Metal submission valid without blocking the CPU,
    // and leaves no 2D resources allocated in 3D.
    let gate = device.newSharedEvent().unwrap();
    let _signal = SignalOnDrop(gate.clone(), 1);
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    let (in_flight_2d, grey_copy) = start_delayed_atlas_reader(&scene, &delayed_queue, &gate, 1);
    assert!(!completed(&in_flight_2d));
    scene.with_cat(|cat| {
        let cat = cat.unwrap();
        cat.set_frames(Some(black_3d));
        cat.step(&snow, None, &Visit::default(), &Plow::default());
    });
    render_frame(&mut snow);
    wait();
    assert!(!completed(&in_flight_2d));
    {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(r.cat.drawing.preview_frame().is_some());
        assert!(r.vector.is_none());
        assert!(r.preview.has_textures());
    }
    let (_, black_3d_pixels) = target.front_pixels();
    assert!(black_3d_pixels.iter().any(|&b| b != 0));
    assert_ne!(black_3d_pixels, three_pixels);
    assert_eq!(effects_render::premultiplied_check(&black_3d_pixels).1, 0);

    gate.setSignaledValue(1);
    in_flight_2d.waitUntilCompleted();
    assert_eq!(in_flight_2d.status(), MTLCommandBufferStatus::Completed);
    assert_eq!(
        buffer_bytes(&grey_copy, pixels(CatCoat::Grey).len()),
        pixels(CatCoat::Grey)
    );

    // Async 2D -> 3D loading keeps drawing 2D until 3D arrives, frees 2D on
    // arrival, and opting out returns to 2D with the requested coat.
    scene.with_cat(|cat| {
        let cat = cat.unwrap();
        cat.set_frames(None);
        cat.step(&snow, None, &Visit::default(), &Plow::default());
    });
    {
        let mut resident = scene.cat.borrow_mut();
        let r = resident.as_mut().unwrap();
        r.coat = CatCoat::Grey;
        r.preview
            .update_in(&mut r.cat, CatCoat::Grey, true, Some(&assets));
    }
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(r.cat.drawing.preview_frame().is_none());
        assert_eq!(r.vector.as_ref().unwrap().coat, CatCoat::Grey);
    }
    assert!(target.front_pixels().1.iter().any(|&b| b != 0));

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "3D load timed out");
        let loaded = {
            let mut resident = scene.cat.borrow_mut();
            let r = resident.as_mut().unwrap();
            r.preview
                .update_in(&mut r.cat, CatCoat::Grey, true, Some(&assets));
            r.preview.loaded_coat() == Some(CatCoat::Grey)
        };
        if loaded {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(r.cat.drawing.preview_frame().is_some());
        assert!(r.vector.is_none());
        assert!(r.preview.has_textures());
    }

    {
        let mut resident = scene.cat.borrow_mut();
        let r = resident.as_mut().unwrap();
        r.coat = CatCoat::White;
        r.preview
            .update_in(&mut r.cat, CatCoat::White, false, Some(&assets));
    }
    step_cat(&snow);
    render_frame(&mut snow);
    wait();
    {
        let resident = scene.cat.borrow();
        let r = resident.as_ref().unwrap();
        assert!(r.cat.drawing.preview_frame().is_none());
        assert!(!r.preview.has_textures());
        assert_eq!(r.vector.as_ref().unwrap().coat, CatCoat::White);
    }
}
