//! Lazy Metal compute and render pipelines for snowman impact shatter.
use super::*;
use effects_render::shatter::{
    ShatterAccessories, ShatterClumps, ShatterDeposits, ShatterFrame, ShatterPowders,
};

#[derive(Default)]
pub(super) struct FrameData {
    pub(super) deposits: Option<ShatterDeposits>,
    pub(super) chunks: Option<ShatterClumps>,
    pub(super) clumps: Option<ShatterClumps>,
    pub(super) powder: Option<ShatterPowders>,
    pub(super) accessories: Option<ShatterAccessories>,
}

impl FrameData {
    pub(super) fn from_frame(frame: ShatterFrame<'_>) -> Self {
        Self {
            deposits: frame.deposits.copied(),
            chunks: frame.chunks.copied(),
            clumps: frame.clumps.copied(),
            powder: frame.powder.copied(),
            accessories: frame.accessories.copied(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.deposits.is_none()
            && self.chunks.is_none()
            && self.clumps.is_none()
            && self.powder.is_none()
            && self.accessories.is_none()
    }
}

pub(super) struct Resources {
    deposit: Compute,
    clumps: Render,
    powder: Render,
    accessories: Render,
}

impl Scene {
    pub(crate) fn set_shatter(&self, frame: ShatterFrame<'_>) {
        if frame.is_empty() {
            let mut slot = self.shatter.borrow_mut();
            if !slot.is_empty() {
                *slot = FrameData::default();
            }
            return;
        }
        *self.shatter.borrow_mut() = FrameData::from_frame(frame);
    }

    pub(super) fn shatter_gpu(&self) -> &Resources {
        self.shatter_gpu.get_or_init(|| Resources {
            deposit: self
                .library
                .device()
                .newComputePipelineStateWithFunction_error(&function(
                    &self.library,
                    "deposit_shatter",
                ))
                .expect("deposit_shatter"),
            clumps: render_pipeline(&self.library, "shatter_clump_vs", "shatter_clump_fs"),
            powder: render_pipeline(&self.library, "shatter_powder_vs", "shatter_powder_fs"),
            accessories: render_pipeline(&self.library, "shatter_acc_vs", "shatter_acc_fs"),
        })
    }
}

impl Resources {
    pub(super) fn deposit(
        &self,
        enc: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        deposits: &ShatterDeposits,
    ) {
        if deposits.count == 0 {
            return;
        }
        let one = MTLSize {
            width: 1,
            height: 1,
            depth: 1,
        };
        enc.setComputePipelineState(&self.deposit);
        unsafe {
            enc.setBytes_length_atIndex(
                NonNull::from(deposits).cast::<c_void>(),
                size_of::<ShatterDeposits>(),
                21,
            );
        }
        enc.dispatchThreadgroups_threadsPerThreadgroup(one, one);
    }

    pub(super) fn draw_clumps(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        clumps: &ShatterClumps,
    ) {
        if clumps.count == 0 {
            return;
        }
        enc.setRenderPipelineState(&self.clumps);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(clumps).cast::<c_void>(),
                size_of::<ShatterClumps>(),
                22,
            );
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                clumps.count as usize,
            );
        }
    }

    pub(super) fn draw_accessories(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        accessories: &ShatterAccessories,
        atlas: &Texture,
    ) {
        if accessories.count == 0 {
            return;
        }
        enc.setRenderPipelineState(&self.accessories);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(accessories).cast::<c_void>(),
                size_of::<ShatterAccessories>(),
                24,
            );
            enc.setFragmentTexture_atIndex(Some(atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                accessories.count as usize,
            );
        }
    }

    pub(super) fn draw_powder(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        powder: &ShatterPowders,
    ) {
        if powder.count == 0 {
            return;
        }
        enc.setRenderPipelineState(&self.powder);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(powder).cast::<c_void>(),
                size_of::<ShatterPowders>(),
                23,
            );
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                powder.count as usize,
            );
        }
    }
}
