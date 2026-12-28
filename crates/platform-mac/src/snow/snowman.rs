//! A dressed stack and its neighbours share one back-to-front draw.
use super::*;
use effects_core::SnowmanStyle;

const WIDTH: usize = 960;
const HEIGHT: usize = 576;
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/snowman.deflate"));

pub(super) struct Resources {
    pipeline: Render,
    atlas: Texture,
    pub(super) ready: Cell<bool>,
}

impl Scene {
    pub(crate) fn set_snowmen(&self, heads: u32, style: SnowmanStyle) {
        self.snowmen.set(match style {
            SnowmanStyle::Plain => [0, 0],
            SnowmanStyle::TopHat => [heads, 0],
            SnowmanStyle::Beanie => [heads, 1],
        });
    }

    pub(super) fn prepare_snowmen(&self, commands: &Commands, count: u32) -> Option<&Resources> {
        if count < 2 || self.snowmen.get()[0] == 0 {
            return None;
        }
        self.prepare_snowman_atlas(commands)
    }

    pub(super) fn prepare_snowman_atlas(&self, commands: &Commands) -> Option<&Resources> {
        let gpu = self.snowman_gpu.get_or(|| {
            Some(Resources {
                pipeline: render_pipeline(&self.library, "snowman_vs", "snowman_fs")?,
                // Down to 1/16 size for a starter snowball on a 1x screen.
                atlas: atlas_levels(&self.library, WIDTH, HEIGHT, ATLAS, 5)?,
                ready: Cell::new(false),
            })
        })?;
        // A paused frame may never commit. Retry until the first draw is submitted.
        if !gpu.ready.get() {
            let blit = commands.blitCommandEncoder()?;
            blit.generateMipmapsForTexture(&gpu.atlas);
            blit.endEncoding();
        }
        Some(gpu)
    }
}

impl Resources {
    pub(super) fn atlas(&self) -> &Texture {
        &self.atlas
    }
    pub(super) fn draw(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        outfit: [u32; 2],
        range: std::ops::Range<usize>,
    ) {
        enc.setRenderPipelineState(&self.pipeline);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&outfit).cast(),
                size_of_val(&outfit),
                17,
            );
            enc.setFragmentTexture_atIndex(Some(&self.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                range.len() * 9,
                range.start * 9,
            );
        }
    }
}
