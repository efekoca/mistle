//! Only allocated during a blade pass. One workgroup solves contacts in the
//! moving snow, then the render encoder reads the same private buffer.
use super::*;

const GRAINS: usize = 256;
const STATE_BYTES: usize = GRAINS * 32 + 16;

pub(super) struct Solver {
    state: Buffer,
    density: Buffer,
    solve: Compute,
    snow: Render,
}

impl Scene {
    pub(super) fn granular(&self) -> Option<&Solver> {
        self.granular.get_or(|| {
            let device = self.library.device();
            let buffer = |len| {
                device.newBufferWithLength_options(len, MTLResourceOptions::StorageModePrivate)
            };
            Some(Solver {
                state: buffer(STATE_BYTES)?,
                density: buffer(256 * 128 * size_of::<u32>())?,
                solve: compute_pipeline(&self.library, "plow_step")?,
                snow: render_pipeline(&self.library, "plow_snow_vs", "plow_snow_fs")?,
            })
        })
    }

    #[cfg(test)]
    pub(crate) fn plow_state(&self) -> Buffer {
        self.granular().unwrap().state.clone()
    }
}

impl Solver {
    pub(super) fn advance(&self, enc: &ProtocolObject<dyn MTLComputeCommandEncoder>) {
        enc.setComputePipelineState(&self.solve);
        unsafe {
            enc.setBuffer_offset_atIndex(Some(&self.state), 0, 12);
            enc.setBuffer_offset_atIndex(Some(&self.density), 0, 14);
            enc.setThreadgroupMemoryLength_atIndex(PLOW_SCRATCH_BYTES, 0);
        }
        let size = |width| MTLSize {
            width,
            height: 1,
            depth: 1,
        };
        enc.dispatchThreadgroups_threadsPerThreadgroup(size(1), size(GRAINS));
    }

    pub(super) fn draw(&self, enc: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
        enc.setRenderPipelineState(&self.snow);
        unsafe {
            enc.setFragmentBuffer_offset_atIndex(Some(&self.density), 0, 13);
            enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::TriangleStrip, 0, 4);
        }
    }
}
