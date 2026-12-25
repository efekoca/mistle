//! The gates and firs at the ends of a lane, as `star-path.wgsl` wants to be told.

use bytemuck::{Pod, Zeroable};
use effects_core::star_path::Stage;

/// Mirrors `PathUniforms`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Uniforms {
    lane: [f32; 4],
    gate: [f32; 4],
    fir: [f32; 4],
}

/// The layer behind what passes through, or the one in `front` of it.
pub fn uniforms(stage: &Stage, front: bool) -> Uniforms {
    let [elapsed, duration] = stage.flight.unwrap_or([-1., 0.]);
    Uniforms {
        lane: [stage.clip[0], stage.clip[1], stage.ground, f32::from(front)],
        gate: [stage.gates[0], stage.gates[1], elapsed, duration],
        fir: [
            stage.firs[0],
            stage.firs[1],
            stage.pressure[0],
            stage.pressure[1],
        ],
    }
}

/// The two ends; only the front sheds snow from its branches, or has the star and its trail.
pub fn instances(stage: &Stage, front: bool) -> usize {
    if !front {
        2
    } else if stage.flight.is_some() {
        2 + 1 + 28 + 24
    } else if stage.firs != [0.; 2] {
        2 + 1 + 2 * 16
    } else {
        2
    }
}
