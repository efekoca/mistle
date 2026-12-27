//! Two small batches sandwich the actor and its real snow. No idle pipeline or timer.

use super::*;
use effects_core::star_path::Stage;

const WIDTH: usize = 480;
const HEIGHT: usize = 348;
static ATLAS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/star-fir.deflate"));

pub(super) struct Resources {
    pipeline: Render,
    atlas: Texture,
}

impl Scene {
    pub(crate) fn transition(&self, snow: &effects_render::Snow, path: Option<Stage>) {
        self.stage.set(snow.transition(self.stage.get(), path));
    }

    pub(crate) fn clear_transition(&self) {
        self.stage.set(None);
    }

    pub(super) fn draw_star_path(
        &self,
        enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        stage: Stage,
        front: bool,
    ) {
        let Some(gpu) = self.stage_gpu.get_or(|| {
            Some(Resources {
                pipeline: render_pipeline(&self.library, "path_vs", "path_fs")?,
                atlas: atlas_texture(&self.library, WIDTH, HEIGHT, ATLAS)?,
            })
        }) else {
            return;
        };
        let [elapsed, duration] = stage.flight.unwrap_or([-1., 0.]);
        let uniforms = [
            [stage.clip[0], stage.clip[1], stage.ground, f32::from(front)],
            [stage.gates[0], stage.gates[1], elapsed, duration],
            [
                stage.firs[0],
                stage.firs[1],
                stage.pressure[0],
                stage.pressure[1],
            ],
        ];
        // Two ends. Only the front can shed flakes or carry the star and its trail.
        let count = if !front {
            2
        } else if stage.flight.is_some() {
            2 + 1 + 28 + 24
        } else if stage.firs != [0.; 2] {
            2 + 1 + 2 * 16
        } else {
            2
        };
        enc.setRenderPipelineState(&gpu.pipeline);
        unsafe {
            enc.setVertexBytes_length_atIndex(
                NonNull::from(&uniforms).cast(),
                size_of_val(&uniforms),
                16,
            );
            enc.setFragmentTexture_atIndex(Some(&gpu.atlas), 0);
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
            );
        }
    }
}
