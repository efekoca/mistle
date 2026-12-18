//! Generic 30 Hz paw-rigidity gate across every cat clip, both facings, and both motion modes.
//!
//! For every non-collapsed paw mesh (`fore-near-paw`, `fore-far-paw`, `hind-near-paw`,
//! `hind-far-paw`), fits the best orientation-preserving 2D similarity transform (rotation +
//! translation + uniform scale) from the paw's rest vertices to its deformed world vertices and
//! checks the maximum per-vertex residual in points.

use super::super::puppet::{BOUND_MESHES, CAT_MAX_INDICES, CAT_MAX_VERTICES};
use super::super::{Facing, Pose, TILES, sample};
use super::frame;
use crate::cat::{CatTiming, Stage, State};
use crate::rig::puppet::MeshBuffer;

/// Strict residual cap (pt) for clips whose paws deform rigidly (including `Stretch`,
/// `Shake`, `SitToStand`, `StandToSit`, `Walk`, `Stand`, `Sit`, and the lying family).
const RIGID_PAW_TOL_PT: f32 = 0.15;

struct PawTemplate {
    label: &'static str,
    rest_verts: Vec<[f32; 2]>,
    rest_uvs: Vec<[f32; 2]>,
}

/// Fits an orientation-preserving 2D similarity transform (`s * R * p + t`, `s >= 0`) from
/// `rest` to `deformed` and returns `(max_vertex_error_pt, uniform_scale)`.
fn similarity_fit_error(rest: &[[f32; 2]], deformed: &[[f32; 2]]) -> (f32, f32) {
    let n = rest.len();
    debug_assert_eq!(n, deformed.len());
    if n < 3 {
        return (0.0, 0.0);
    }
    let nf = n as f64;
    let mut rc = [0.0f64; 2];
    let mut dc = [0.0f64; 2];
    for (r, d) in rest.iter().zip(deformed) {
        rc[0] += f64::from(r[0]);
        rc[1] += f64::from(r[1]);
        dc[0] += f64::from(d[0]);
        dc[1] += f64::from(d[1]);
    }
    rc[0] /= nf;
    rc[1] /= nf;
    dc[0] /= nf;
    dc[1] /= nf;

    let mut denom = 0.0f64;
    let mut a = 0.0f64;
    let mut b = 0.0f64;
    for (r, d) in rest.iter().zip(deformed) {
        let rx = f64::from(r[0]) - rc[0];
        let ry = f64::from(r[1]) - rc[1];
        let dx = f64::from(d[0]) - dc[0];
        let dy = f64::from(d[1]) - dc[1];
        denom += rx * rx + ry * ry;
        a += rx * dx + ry * dy;
        b += rx * dy - ry * dx;
    }
    if denom < 1e-9 {
        return (0.0, 0.0);
    }
    let mag = a.hypot(b);
    let scale = mag / denom;
    let (ca, sa) = if mag > 1e-12 {
        (a / mag, b / mag)
    } else {
        (1.0, 0.0)
    };
    let mut max_err = 0.0f64;
    for (r, d) in rest.iter().zip(deformed) {
        let rx = f64::from(r[0]) - rc[0];
        let ry = f64::from(r[1]) - rc[1];
        let fx = dc[0] + scale * (ca * rx - sa * ry);
        let fy = dc[1] + scale * (sa * rx + ca * ry);
        let err = (f64::from(d[0]) - fx).hypot(f64::from(d[1]) - fy);
        max_err = max_err.max(err);
    }
    (max_err as f32, scale as f32)
}

fn load_paw_templates() -> [PawTemplate; 2] {
    let build = |mesh_id: &'static str, label: &'static str| -> PawTemplate {
        let bound = BOUND_MESHES
            .iter()
            .find(|m| m.id == mesh_id)
            .unwrap_or_else(|| panic!("missing paw mesh {mesh_id}"));
        let [u, v, _, _] = TILES[bound.mesh.tile];
        let rest_verts: Vec<[f32; 2]> = bound.mesh.vertices.to_vec();
        let rest_uvs: Vec<[f32; 2]> = rest_verts.iter().map(|p| [u + p[0], v + p[1]]).collect();
        PawTemplate {
            label,
            rest_verts,
            rest_uvs,
        }
    };
    [
        build("puppet:fore-near-paw", "near-paw"),
        build("puppet:fore-far-paw", "far-paw"),
    ]
}

/// Finds every emitted paw mesh instance in `buf` by exact rest-UV signature (independent of
/// body paint order).
fn find_paw_instances(
    pose: &Pose,
    templates: &[PawTemplate; 2],
    buf: &mut MeshBuffer,
) -> Vec<(usize, Vec<[f32; 2]>)> {
    pose.deform_with_tiles(None, TILES, buf);
    let mut found = Vec::new();
    let n_verts = buf.vertices.len();
    let mut i = 0usize;
    while i < n_verts {
        let mut matched = None;
        for (ti, tpl) in templates.iter().enumerate() {
            let m = tpl.rest_uvs.len();
            if i + m > n_verts {
                continue;
            }
            let first = buf.vertices[i].atlas;
            if (first[0] - tpl.rest_uvs[0][0]).abs() > 1e-3
                || (first[1] - tpl.rest_uvs[0][1]).abs() > 1e-3
            {
                continue;
            }
            let all_match = tpl.rest_uvs.iter().enumerate().all(|(k, uv)| {
                let a = buf.vertices[i + k].atlas;
                (a[0] - uv[0]).abs() <= 1e-3 && (a[1] - uv[1]).abs() <= 1e-3
            });
            if all_match {
                let world = buf.vertices[i..i + m].iter().map(|v| v.world).collect();
                found.push((ti, world));
                matched = Some(m);
                break;
            }
        }
        i += matched.unwrap_or(1);
    }
    found
}

/// Returns the per-clip similarity-fit ceiling (pt).
///
/// All rigid-paw clips—including `Stretch`, `Shake`, `SitToStand`, and `StandToSit`—must stay
/// within `RIGID_PAW_TOL_PT` (`0.15 pt`). Eight pre-existing clips owned by other mesh tracks
/// (`front`, `crouch`, `bat`, `carry`) intentionally apply non-rigid paw warps and are locked at
/// tight no-regression ceilings so no further distortion can slip in.
fn paw_ceiling_pt(state: State, seated_turn: bool) -> f32 {
    match state {
        State::Turn if seated_turn => 0.26,
        State::SitFront => 0.26,
        State::Crouch | State::Pounce | State::Hug => 1.45,
        State::Bat => 1.45,
        State::Carried | State::Dangle => 2.06,
        _ => RIGID_PAW_TOL_PT,
    }
}

#[test]
fn all_clips_keep_rigid_paw_shapes_at_30_hz() {
    let timing = CatTiming::default();
    let templates = load_paw_templates();
    let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);

    // Sanity check: canonical Stand emits all 4 paw meshes (2 near + 2 far).
    let rest_pose = sample(&frame(State::Stand, Facing::Right, false), 0.0).unwrap();
    let rest_found = find_paw_instances(&rest_pose, &templates, &mut buf);
    assert_eq!(rest_found.len(), 4, "expected 4 paw instances in Stand");

    let cases: &[(State, bool)] = &[
        (State::Stand, false),
        (State::Walk, false),
        (State::Start, false),
        (State::Stop, false),
        (State::Turn, false),
        (State::Turn, true),
        (State::Sit, false),
        (State::SitFront, false),
        (State::SitToStand, false),
        (State::StandToSit, false),
        (State::Loaf, false),
        (State::LieDown, false),
        (State::Sleep, false),
        (State::WakeUp, false),
        (State::Yawn, false),
        (State::Stretch, false),
        (State::Shake, false),
        (State::Petted, false),
        (State::Crouch, false),
        (State::Pounce, false),
        (State::Bat, false),
        (State::Hug, false),
        (State::Carried, false),
        (State::Dangle, false),
        (State::Land, false),
        (State::Startled, false),
    ];

    for &(state, seated_turn) in cases {
        let clip = timing.clip(state);
        let limit = paw_ceiling_pt(state, seated_turn);
        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let idx = usize::from(reduced);
                let clip_dur = if clip.duration[idx] > 0 {
                    clip.duration[idx] as f32
                } else {
                    600.0
                };
                let mut stages: Vec<(Stage, f32)> = vec![(Stage::Clip, clip_dur)];
                if clip.exit[idx] > 0 {
                    stages.push((Stage::Exit, clip.exit[idx] as f32));
                }
                if matches!(state, State::SitFront | State::Loaf | State::Dangle) {
                    stages.push((Stage::Hold, 600.0));
                }

                let mut worst_err = 0.0f32;
                let mut worst_info = String::new();
                for (stage, dur) in stages {
                    let steps = (dur / (1000.0 / 30.0)).ceil() as usize;
                    for i in 0..=steps {
                        let ms = (i as f32 * (1000.0 / 30.0)).min(dur);
                        let mut f = frame(state, facing, reduced);
                        f.stage = stage;
                        f.local_ms = f64::from(ms);
                        f.seated_turn = seated_turn;
                        f.travel = f64::from(ms) * 0.0333;
                        let Some(pose) = sample(&f, 0.0) else {
                            continue;
                        };
                        for (occ, (ti, verts)) in find_paw_instances(&pose, &templates, &mut buf)
                            .into_iter()
                            .enumerate()
                        {
                            let tpl = &templates[ti];
                            let (err, scale) = similarity_fit_error(&tpl.rest_verts, &verts);
                            if scale < 0.05 {
                                continue;
                            }
                            if err > worst_err {
                                worst_err = err;
                                worst_info = format!(
                                    "{state:?}(seated={seated_turn}) {facing:?} reduced={reduced} {stage:?} f={i} ms={ms:.1} {}#{occ} err={err:.4}pt scale={scale:.2}",
                                    tpl.label
                                );
                            }
                        }
                    }
                }
                assert!(
                    worst_err <= limit,
                    "paw rigidity exceeded limit ({limit:.2} pt): {worst_info}"
                );
            }
        }
    }
}
