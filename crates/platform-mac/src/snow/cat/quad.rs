use super::*;
use objc2_metal::MTLIndexType;

/// Mirrors WGSL `struct Cat` in `shaders/visitor.wgsl` for test-only quad proof rendering.
#[repr(C)]
#[derive(Clone, Copy)]
struct QuadUniforms {
    anchor: [f32; 2],
    slot: u32,
    from_slot: u32,
    land_t: f32,
    from_dock_x0: f32,
    from_dock_width: f32,
    dusting: f32,
    paws: [f32; 4],
    weights: [f32; 4],
}

const _: () = {
    assert!(size_of::<QuadUniforms>() == size_of::<effects_render::cat::Uniforms>());
    assert!(size_of::<QuadUniforms>() == 64);
};

pub(in crate::snow) struct Quad {
    texture: Texture,
    width: usize,
    height: usize,
    vertices: Buffer,
    indices: Buffer,
    uniforms: QuadUniforms,
}

impl Scene {
    /// Uploads one premultiplied Display P3 BGRA8 frame to draw as a single quad through
    /// the live Metal `cat_vs`/`cat_fs` pipeline (with GPU `cat_lift` and `object_visibility`).
    pub(crate) fn set_cat_quad_frame(
        &self,
        size_px: [usize; 2],
        bgra: &[u8],
        size_pt: [f32; 2],
        origin_px: [f32; 2],
        anchor: [f32; 2],
        support: [[f32; 4]; 2],
    ) {
        use objc2_metal::{MTLOrigin, MTLRegion, MTLTexture, MTLTextureDescriptor};

        let [width, height] = size_px;
        assert_eq!(bgra.len(), width * height * 4);
        assert!(width > 0 && height > 0);
        let origin_pt = [
            origin_px[0] / width as f32 * size_pt[0],
            origin_px[1] / height as f32 * size_pt[1],
        ];
        let left = -origin_pt[0];
        let right = size_pt[0] - origin_pt[0];
        let top = -origin_pt[1];
        let bottom = size_pt[1] - origin_pt[1];
        // `tree_sample` scales `in.atlas` by 3 to obtain texel coordinates.
        let atlas_w = width as f32 / 3.0;
        let atlas_h = height as f32 / 3.0;
        let verts = [
            Vertex {
                world: [left, top],
                atlas: [0.0, 0.0],
                opacity: 1.0,
                feather: 0.0,
            },
            Vertex {
                world: [right, top],
                atlas: [atlas_w, 0.0],
                opacity: 1.0,
                feather: 0.0,
            },
            Vertex {
                world: [left, bottom],
                atlas: [0.0, atlas_h],
                opacity: 1.0,
                feather: 0.0,
            },
            Vertex {
                world: [right, bottom],
                atlas: [atlas_w, atlas_h],
                opacity: 1.0,
                feather: 0.0,
            },
        ];
        let uniforms = QuadUniforms {
            anchor,
            slot: 0,
            from_slot: 0,
            land_t: 1.0,
            from_dock_x0: 0.0,
            from_dock_width: 0.0,
            dusting: 0.0,
            paws: support[0],
            weights: support[1],
        };

        let mut slot_ref = self.cat_quad.borrow_mut();
        let needs_alloc = slot_ref
            .as_ref()
            .is_none_or(|q| q.width != width || q.height != height);
        if needs_alloc {
            let device = self.library.device();
            let desc = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    FORMAT, width, height, false,
                )
            };
            let texture = allocate_atlas(&self.library, &desc).expect("cat quad texture");
            let vertices = device
                .newBufferWithLength_options(
                    CAT_MAX_VERTICES * size_of::<Vertex>(),
                    MTLResourceOptions::StorageModeShared,
                )
                .expect("cat quad vertices");
            let indices = device
                .newBufferWithLength_options(
                    6 * size_of::<u16>(),
                    MTLResourceOptions::StorageModeShared,
                )
                .expect("cat quad indices");
            let idx: [u16; 6] = [0, 1, 2, 2, 1, 3];
            unsafe {
                std::ptr::copy_nonoverlapping(
                    idx.as_ptr(),
                    indices.contents().cast::<u16>().as_ptr(),
                    idx.len(),
                );
            }
            *slot_ref = Some(Quad {
                texture,
                width,
                height,
                vertices,
                indices,
                uniforms,
            });
        }
        let quad = slot_ref.as_mut().unwrap();
        quad.uniforms = uniforms;
        unsafe {
            std::ptr::copy_nonoverlapping(
                verts.as_ptr(),
                quad.vertices.contents().cast::<Vertex>().as_ptr(),
                verts.len(),
            );
            quad.texture
                .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    MTLRegion {
                        origin: MTLOrigin { x: 0, y: 0, z: 0 },
                        size: MTLSize {
                            width,
                            height,
                            depth: 1,
                        },
                    },
                    0,
                    NonNull::from(bgra).cast(),
                    width * 4,
                );
        }
    }

    pub(crate) fn remove_cat_quad(&self) {
        self.cat_quad.take();
    }

    pub(super) fn draw_cat_quad(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        bed: &Buffer,
        quad: &Quad,
    ) {
        let pipeline = self
            .cat_pipeline
            .get_or(|| render_pipeline(&self.library, "cat_vs", "cat_fs"))
            .expect("cat pipeline");
        enc.setRenderPipelineState(pipeline);
        unsafe {
            enc.setVertexBuffer_offset_atIndex(Some(bed), 0, 5);
            let uniforms = NonNull::from(&quad.uniforms).cast();
            let size = size_of_val(&quad.uniforms);
            enc.setVertexBytes_length_atIndex(uniforms, size, 18);
            enc.setFragmentBytes_length_atIndex(uniforms, size, 18);
            enc.setVertexBuffer_offset_atIndex(Some(&quad.vertices), 0, 19);
            enc.setFragmentTexture_atIndex(Some(&quad.texture), 0);
            enc.drawIndexedPrimitives_indexCount_indexType_indexBuffer_indexBufferOffset(
                MTLPrimitiveType::Triangle,
                6,
                MTLIndexType::UInt16,
                &quad.indices,
                0,
            );
        }
    }
}
