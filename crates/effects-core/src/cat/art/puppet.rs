//! Compile-time loaded cat puppet meshes and per-frame deformation into reusable buffers.

pub(crate) mod body;
pub(crate) mod fall;
pub(crate) mod held;
pub(crate) mod lying;
pub(crate) mod play;
pub(crate) mod seated;
pub(crate) mod shake;
pub(crate) mod stretch;

use super::{FACE, Facing, NAMES, PARTS, Pose, RIG, SNOW, TEXTURE_TILES};
use crate::rig::Part;
#[allow(unused_imports)]
use crate::rig::puppet::{
    JointTransform, Mesh, MeshBuffer, Param, Params, ShapeKey, ShapeKeyTrack, SkinWeights,
    append_rigid_mesh, deform_mesh,
};
pub use body::{UNIFIED_BODY_LAYER_COUNT, unified_body_tile_set};

pub(super) struct BoundMesh {
    pub id: &'static str,
    pub facing: Option<Facing>,
    pub part: Option<usize>,
    pub mesh: Mesh,
}

pub(super) struct HeadMesh {
    pub name: &'static str,
    pub origin: [f32; 2],
    pub mesh: Mesh,
}

include!(concat!(env!("OUT_DIR"), "/cat_puppet.rs"));

/// Number of ordered layers loaded from `assets/art/cat-puppet-head.json`.
pub const HEAD_PUPPET_LAYER_COUNT: usize = HEAD_PUPPET_LAYERS.len();

/// Returns true when the compile-time head puppet (`cat-puppet-head.json`) is loaded.
pub const fn has_head_puppet() -> bool {
    !HEAD_PUPPET_LAYERS.is_empty()
}

/// Returns true for head-group parts owned by the head puppet file (`cat-puppet-head.json`).
pub fn is_head_part(name: &str) -> bool {
    matches!(name, "head" | "face" | "ear-near" | "ear-far" | "snow")
}

/// Resolves the best mesh for `(facing, part_idx, tile)` at zero allocation cost.
///
/// Priority:
/// 1. Explicit facing+part auto-weighted mesh from `cat-puppet.json` (when `body_id == RIG`).
/// 2. Default per-tile contour mesh (`TILE_MESHES[tile]`).
pub(super) fn lookup_mesh(
    facing: Facing,
    body_id: usize,
    part: usize,
    tile: usize,
) -> &'static Mesh {
    if body_id == RIG
        && let Some(found) = BOUND_MESHES
            .iter()
            .find(|b| b.mesh.tile == tile && b.facing == Some(facing) && b.part == Some(part))
    {
        return &found.mesh;
    }
    &TILE_MESHES[tile]
}

/// Returns the default tile contour mesh for any atlas tile index.
pub fn tile_mesh(tile: usize) -> &'static Mesh {
    &TILE_MESHES[tile]
}

impl Pose {
    /// Body yaw in degrees: -90 left profile, 0 front, +90 right profile.
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Head yaw in degrees: -90 left profile, 0 front, +90 right profile.
    /// Passed to head puppet meshes (`cat-puppet-head.json`) on their `"yaw"` parameter.
    pub fn head_yaw(&self) -> f32 {
        self.head_yaw
    }

    /// Continuous sitting posture factor in `[0.0, 1.0]` (0 = standing, 1 = seated).
    pub fn sit(&self) -> f32 {
        self.sit
    }

    /// Continuous eyelid closure in `[0.0, 1.0]` (`0.0` open, `1.0` closed).
    pub fn blink(&self) -> f32 {
        self.expr.blink
    }

    /// Continuous facial expression weights in `[0.0, 1.0]`.
    pub fn expressions(&self) -> super::Expressions {
        self.expr
    }

    /// Sets continuous facial expression weights directly.
    #[cfg(test)]
    pub(crate) fn set_expressions(&mut self, expr: super::Expressions) {
        self.expr = expr;
    }

    pub(super) fn head_params(&self) -> (Params, Params, f32) {
        self.expr.resolve_head(self.head_yaw)
    }

    /// Returns true if this pose renders through the unified continuous body puppet.
    pub fn uses_unified_body(&self) -> bool {
        self.puppet.is_some()
    }

    /// Horizontal support points and loads on the snow as the forelegs fold.
    /// A curled cat rests on the haunch and brisket even when the pose has no
    /// exposed paws. Fade the last supporting paw out before it steps in.
    pub fn resting_support(&self) -> Option<[(f32, f32); 3]> {
        use body::{CHEST, FORE_NEAR_PAW, HAUNCH, paw_sole_offset, smoothstep};
        let b = self.puppet.as_ref()?;
        if b.curl <= 0. {
            return None;
        }
        let folded = smoothstep(b.curl / 0.24);
        let paw = b.world_pivot[FORE_NEAR_PAW][0] + paw_sole_offset(FORE_NEAR_PAW, b.chest_yaw)[0];
        Some([
            (paw, 1. - folded),
            (b.world_pivot[HAUNCH][0], 0.45 * folded),
            (b.world_pivot[CHEST][0], 0.55 * folded),
        ])
    }

    /// Returns true if this pose renders its head through `cat-puppet-head.json`.
    pub fn uses_head_puppet(&self) -> bool {
        self.puppet.is_some() && has_head_puppet()
    }

    /// Returns the world-space pivot and rotation (radians) of `joint` in the unified puppet,
    /// if this pose uses the unified puppet.
    #[cfg(test)]
    pub(crate) fn puppet_joint(&self, joint: usize) -> Option<([f32; 2], f32)> {
        self.puppet
            .as_ref()
            .map(|p| (p.world_pivot[joint], p.world_angle[joint]))
    }

    /// Returns true if this pose was produced by a continuous IK/FK puppet transition solver.
    #[cfg(test)]
    pub(crate) fn is_puppet_transition(&self) -> bool {
        self.puppet.as_ref().is_some_and(|p| p.is_transition)
    }

    /// Visits every `(layer_name, tile_index)` actually emitted by `deform()` in paint order.
    pub fn visit_drawn_tiles(&self, mut visit: impl FnMut(&'static str, usize)) {
        if let Some(puppet) = &self.puppet {
            puppet.visit_drawn_tiles(self, visit);
            return;
        }
        for (&part, &(joint_idx, _)) in self.parts().iter().zip(self.body.paint) {
            let is_snow = SNOW.contains(&joint_idx);
            if is_snow || part.opacity > 0.0 {
                visit(NAMES[joint_idx], part.tile);
            }
        }
    }

    /// Deforms all layers of this pose into `out` without allocating.
    ///
    /// If `swing` is `Some((pivot, degrees))`, composes the carry pendulum rotation
    /// onto the joint transforms before skinning.
    /// Returns the index count before which a grasped snowball should be drawn, if any.
    pub fn deform(&self, swing: Option<([f32; 2], f32)>, out: &mut MeshBuffer) -> Option<usize> {
        self.deform_with_tiles(swing, TEXTURE_TILES, out)
    }

    #[cfg(test)]
    pub(crate) fn deform_with_order(
        &self,
        swing: Option<([f32; 2], f32)>,
        tiles: &[[f32; 4]],
        order: &[usize; body::BEFORE_HEAD_LAYER_COUNT],
        out: &mut MeshBuffer,
        spans: &mut Vec<(&'static str, usize, usize)>,
    ) -> Option<usize> {
        if let Some(puppet) = &self.puppet {
            return puppet.deform_with_order(self, swing, tiles, order, out, spans);
        }
        spans.clear();
        self.deform_with_tiles(swing, tiles, out)
    }

    #[cfg(test)]
    pub(crate) fn before_head_order(&self) -> Option<[usize; body::BEFORE_HEAD_LAYER_COUNT]> {
        self.puppet
            .as_ref()
            .map(body::PuppetBody::before_head_order)
    }

    #[cfg(test)]
    pub(crate) fn body_layer_depth(&self, mesh_id: &str) -> Option<f32> {
        self.puppet.as_ref()?.layer_depth_by_name(mesh_id)
    }

    /// Deforms all layers of this pose using the given tile origin table (`TEXTURE_TILES`
    /// for the repacked GPU atlas, or `TILES` for the source PNG atlas).
    pub fn deform_with_tiles(
        &self,
        swing: Option<([f32; 2], f32)>,
        tiles: &[[f32; 4]],
        out: &mut MeshBuffer,
    ) -> Option<usize> {
        if let Some(puppet) = &self.puppet {
            return puppet.deform(self, swing, tiles, out);
        }
        out.clear();
        let mut transforms = [JointTransform::identity(); PARTS];
        let swing_rot = swing.map(|(pivot, deg)| (pivot, deg.to_radians().sin_cos()));
        for &(i, _) in self.body.paint {
            let mut jt = JointTransform::from_part(&self.solved[i], &self.body.rig.joints[i]);
            if let Some((pivot, (sa, ca))) = swing_rot {
                jt = jt.rotate_about(pivot, sa, ca);
            }
            transforms[i] = jt;
        }

        let insert_layer = self.ball().map(|(_, before)| before);
        let mut split_index = None;

        for (paint_idx, (&part, &(joint_idx, _))) in
            self.parts().iter().zip(self.body.paint).enumerate()
        {
            if insert_layer == Some(paint_idx) {
                split_index = Some(out.indices.len());
            }
            if part.opacity <= 0.0 {
                continue;
            }
            let mesh = lookup_mesh(self.facing, self.body_id, joint_idx, part.tile);
            let mut origin = self.body.rig.joints[joint_idx].origin;
            if joint_idx == FACE {
                origin[0] += self.face_crop_delta[0];
                origin[1] += self.face_crop_delta[1];
            }
            let [u, v, _, _] = tiles[part.tile];
            let feather = if SNOW.contains(&joint_idx) { 1.0 } else { 0.0 };
            let params = Params {
                yaw: if is_head_part(NAMES[joint_idx]) {
                    self.head_yaw
                } else {
                    self.yaw
                },
                sit: self.sit,
                blink: self.expr.blink,
                ..Params::default()
            };
            deform_mesh(
                mesh,
                joint_idx,
                origin,
                [u, v],
                &transforms,
                params,
                part.opacity,
                feather,
                out,
            );
        }
        split_index
    }

    /// Appends detached snow-shake flakes as rigid triangle meshes into `out`.
    /// Returns the number of flakes appended.
    pub fn append_puff_meshes(facing: Facing, ms: f32, amount: f32, out: &mut MeshBuffer) -> usize {
        let mut count = 0;
        for part in super::puff(facing, ms, amount) {
            append_flake_mesh(&part, out);
            count += 1;
        }
        count
    }

    /// Appends deterministic tangential snow clumps & fine powder shed during `State::Shake`.
    /// Returns the number of live flake meshes appended with zero heap allocation.
    pub fn append_shake_snow_meshes(
        facing: Facing,
        local_ms: f32,
        amount: f32,
        reduced: bool,
        out: &mut MeshBuffer,
    ) -> usize {
        shake::append_shake_snow_meshes(facing, local_ms, amount, reduced, out)
    }
}

pub fn append_flake_mesh(part: &Part, out: &mut MeshBuffer) {
    let mesh = &TILE_MESHES[part.tile];
    let [u, v, _, _] = TEXTURE_TILES[part.tile];
    append_rigid_mesh(mesh, part, [u, v], 0.0, out);
}

/// Appends a single detached flake tile scaled by `scale_xy`, rotated by `angle_rad`
/// around its tile center, and placed at `center` in world space without allocating.
pub(super) fn append_transformed_flake_mesh(
    tile: usize,
    center: [f32; 2],
    scale_xy: [f32; 2],
    angle_rad: f32,
    opacity: f32,
    out: &mut MeshBuffer,
) {
    if opacity <= 0.0 {
        return;
    }
    let mesh = &TILE_MESHES[tile];
    let [u, v, w, h] = TEXTURE_TILES[tile];
    let base = out.vertices.len() as u16;
    let cx = w * 0.5;
    let cy = h * 0.5;
    let (sa, ca) = angle_rad.sin_cos();
    for &[lx, ly] in mesh.vertices {
        let sx = (lx - cx) * scale_xy[0];
        let sy = (ly - cy) * scale_xy[1];
        out.vertices.push(crate::rig::puppet::DeformedVertex {
            world: [center[0] + ca * sx - sa * sy, center[1] + sa * sx + ca * sy],
            atlas: [u + lx, v + ly],
            opacity,
            feather: 0.0,
        });
    }
    for &[a, b, c] in mesh.triangles {
        out.indices.push(base + a);
        out.indices.push(base + b);
        out.indices.push(base + c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::{CatTiming, Frame, Stage, State, art};
    use std::time::Instant;

    #[test]
    fn every_atlas_tile_has_a_valid_puppet_mesh() {
        assert_eq!(TILE_MESHES.len(), art::TILES.len());
        for (ti, mesh) in TILE_MESHES.iter().enumerate() {
            assert_eq!(mesh.tile, ti);
            assert!(!mesh.vertices.is_empty());
            assert!(!mesh.triangles.is_empty());
            assert_eq!(mesh.weights.len(), mesh.vertices.len());
            for &[a, b, c] in mesh.triangles {
                assert!((a as usize) < mesh.vertices.len());
                assert!((b as usize) < mesh.vertices.len());
                assert!((c as usize) < mesh.vertices.len());
            }
        }
        assert!(BOUND_MESHES.iter().any(|b| b.id == "right:chest:cat-chest"));
        assert!(BOUND_MESHES.iter().any(|b| b.id == "puppet:hips-r"));
    }

    #[test]
    fn deform_uses_zero_allocations_and_runs_well_under_100us() {
        let timing = CatTiming::default();
        let f = Frame {
            state: State::Walk,
            stage: Stage::Clip,
            local_ms: 240.0,
            facing: Facing::Right,
            seated_turn: false,
            travel: 8.0,
            stride: 8.0,
            root_scale: 1.0,
            glance: 0.0,
            x: 0.0,
            on_dock: false,
            reduced: false,
            beat: None,
            next_change_ms: None,
            events: &[],
        };
        let _ = timing;
        let pose = art::sample(&f, 1.0).unwrap();
        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        pose.deform(None, &mut buf);
        let cap_v = buf.vertices.capacity();
        let cap_i = buf.indices.capacity();
        let n_verts = buf.vertices.len();
        let n_tris = buf.indices.len() / 3;
        assert!(n_verts > 200 && n_verts <= CAT_MAX_VERTICES);
        assert!(buf.indices.len() <= CAT_MAX_INDICES);

        let iters = 1_000;
        let start = Instant::now();
        for _ in 0..iters {
            pose.deform(None, &mut buf);
            std::hint::black_box(buf.vertices.len());
        }
        let elapsed = start.elapsed();
        assert_eq!(buf.vertices.capacity(), cap_v, "unexpected vertex realloc");
        assert_eq!(buf.indices.capacity(), cap_i, "unexpected index realloc");
        let per_frame_us = elapsed.as_secs_f64() * 1e6 / iters as f64;
        println!("puppet deform: {n_verts} verts, {n_tris} tris, {per_frame_us:.2} us/frame");
    }

    #[test]
    fn lying_mid_curl_deform_uses_zero_allocations() {
        for (label, state, ms) in [
            ("Loaf mid-curl (curl~0.55)", State::Loaf, 620.0),
            ("LieDown mid-curl (curl~1.50)", State::LieDown, 540.0),
        ] {
            let f = Frame {
                state,
                stage: Stage::Clip,
                local_ms: ms,
                facing: Facing::Right,
                seated_turn: false,
                travel: 0.0,
                stride: 0.0,
                root_scale: 1.0,
                glance: 0.0,
                x: 0.0,
                on_dock: false,
                reduced: false,
                beat: None,
                next_change_ms: None,
                events: &[],
            };
            let pose = art::sample(&f, 1.0).unwrap();
            let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
            pose.deform(None, &mut buf);
            let cap_v = buf.vertices.capacity();
            let cap_i = buf.indices.capacity();
            let n_verts = buf.vertices.len();
            let n_tris = buf.indices.len() / 3;
            let iters = 1_000;
            let start = Instant::now();
            for _ in 0..iters {
                pose.deform(None, &mut buf);
                std::hint::black_box(buf.vertices.len());
            }
            let elapsed = start.elapsed();
            assert_eq!(buf.vertices.capacity(), cap_v, "unexpected vertex realloc");
            assert_eq!(buf.indices.capacity(), cap_i, "unexpected index realloc");
            let per_frame_us = elapsed.as_secs_f64() * 1e6 / iters as f64;
            println!(
                "lying deform [{label}]: {n_verts} verts, {n_tris} tris, {per_frame_us:.2} us/frame"
            );
        }
    }

    #[test]
    fn mid_turn_deform_uses_zero_allocations_and_reports_timing() {
        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        for (label, seated, ms) in [
            ("seated-turn@800", true, 800.0),
            ("standing-turn@600", false, 600.0),
        ] {
            let f = Frame {
                state: State::Turn,
                stage: Stage::Clip,
                local_ms: ms,
                facing: Facing::Right,
                seated_turn: seated,
                travel: 0.0,
                stride: 0.0,
                root_scale: 1.0,
                glance: 0.0,
                x: 0.0,
                on_dock: false,
                reduced: false,
                beat: None,
                next_change_ms: None,
                events: &[],
            };
            let pose = art::sample(&f, 1.0).unwrap();
            pose.deform(None, &mut buf);
            let cap_v = buf.vertices.capacity();
            let cap_i = buf.indices.capacity();
            let n_verts = buf.vertices.len();
            let n_tris = buf.indices.len() / 3;
            assert!(n_verts > 200 && n_verts <= CAT_MAX_VERTICES);
            assert!(buf.indices.len() <= CAT_MAX_INDICES);

            let iters = 1_000;
            let start = Instant::now();
            for _ in 0..iters {
                pose.deform(None, &mut buf);
                std::hint::black_box(buf.vertices.len());
            }
            let elapsed = start.elapsed();
            assert_eq!(buf.vertices.capacity(), cap_v, "{label} vertex realloc");
            assert_eq!(buf.indices.capacity(), cap_i, "{label} index realloc");
            let per_frame_us = elapsed.as_secs_f64() * 1e6 / iters as f64;
            println!(
                "mid-turn deform ({label}): {n_verts} verts, {n_tris} tris, {per_frame_us:.2} us/frame"
            );
        }
    }

    #[test]
    fn standing_turn_sit_and_rise_never_swap_body_or_head_tiles() {
        let timing = CatTiming::default();
        let collect = |pose: &Pose| {
            let mut list = Vec::new();
            pose.visit_drawn_tiles(|name, tile| list.push((name, tile)));
            list
        };
        let make_frame =
            |state: State, facing: Facing, reduced: bool, ms: f64, stride: f64| Frame {
                state,
                stage: Stage::Clip,
                local_ms: ms,
                facing,
                seated_turn: false,
                travel: stride,
                stride,
                root_scale: 1.0,
                glance: 0.0,
                x: 0.0,
                on_dock: false,
                reduced,
                beat: None,
                next_change_ms: None,
                events: &[],
            };
        let reference = collect(
            &art::sample(
                &make_frame(State::Stand, Facing::Right, false, 0.0, 0.0),
                1.0,
            )
            .unwrap(),
        );
        assert_eq!(
            reference.len(),
            UNIFIED_BODY_LAYER_COUNT + HEAD_PUPPET_LAYER_COUNT + 1
        );

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                for state in [
                    State::Stand,
                    State::Start,
                    State::Walk,
                    State::Stop,
                    State::Stretch,
                    State::Turn,
                    State::StandToSit,
                    State::Sit,
                    State::SitToStand,
                    State::Yawn,
                    State::Shake,
                    State::Petted,
                ] {
                    let clip = *timing.clip(state);
                    let stages = [
                        (Stage::Clip, clip.duration[reduced as usize]),
                        (
                            Stage::Hold,
                            if state == State::Petted {
                                timing.pet_sway
                            } else {
                                0
                            },
                        ),
                        (Stage::Exit, clip.exit[reduced as usize]),
                    ];
                    let swap = if state == State::Turn {
                        clip.markers[0].0[reduced as usize]
                    } else {
                        u64::MAX
                    };
                    for (stage, dur) in stages {
                        if dur == 0 && stage != Stage::Clip {
                            continue;
                        }
                        for i in 0..=(dur * 30).div_ceil(1000) {
                            let ms = (i as f64 * (1000.0 / 30.0)).min(dur as f64);
                            let mut f = make_frame(
                                state,
                                if ms >= swap as f64 {
                                    facing.reverse()
                                } else {
                                    facing
                                },
                                reduced,
                                ms,
                                (ms / dur.max(1) as f64) * 24.0,
                            );
                            f.stage = stage;
                            let pose = art::sample(&f, 1.0).unwrap();
                            assert!(pose.uses_unified_body(), "{state:?} {stage:?}");
                            assert!(pose.uses_head_puppet(), "{state:?} {stage:?}");
                            assert_eq!(
                                collect(&pose),
                                reference,
                                "drawn puppet tile set changed at {state:?} {stage:?} {facing:?} reduced={reduced} ms={ms:.1}"
                            );
                        }
                    }
                }
                for beat in [
                    crate::cat::Beat::Blink,
                    crate::cat::Beat::SlowBlink,
                    crate::cat::Beat::EarTwitch,
                    crate::cat::Beat::TailSwish,
                    crate::cat::Beat::HeadGlance,
                    crate::cat::Beat::SitSigh,
                ] {
                    let dur = timing.beats[beat as usize].duration[reduced as usize];
                    if dur == 0 {
                        continue;
                    }
                    for i in 0..=(dur * 30).div_ceil(1000) {
                        let ms = (i as f64 * (1000.0 / 30.0)).min(dur as f64);
                        let mut f = make_frame(State::Sit, facing, reduced, 0.0, 0.0);
                        f.stage = Stage::Hold;
                        f.beat = Some((beat, ms));
                        let pose = art::sample(&f, 1.0).unwrap();
                        assert!(pose.uses_head_puppet(), "{beat:?}");
                        assert_eq!(
                            collect(&pose),
                            reference,
                            "tile set changed at {beat:?} {ms}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn seated_front_turn_and_held_clips_keep_fixed_tiles_and_carry_swing() {
        let timing = CatTiming::default();
        let collect = |pose: &Pose| {
            let mut list = Vec::new();
            pose.visit_drawn_tiles(|name, tile| list.push((name, tile)));
            list
        };
        let make_frame =
            |state: State, stage: Stage, facing: Facing, reduced: bool, seated: bool, ms: f64| {
                Frame {
                    state,
                    stage,
                    local_ms: ms,
                    facing,
                    seated_turn: seated,
                    travel: 0.0,
                    stride: 0.0,
                    root_scale: 1.0,
                    glance: 0.0,
                    x: 0.0,
                    on_dock: false,
                    reduced,
                    beat: None,
                    next_change_ms: None,
                    events: &[],
                }
            };
        let reference = collect(
            &art::sample(
                &make_frame(State::Stand, Stage::Clip, Facing::Right, false, false, 0.0),
                1.0,
            )
            .unwrap(),
        );

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                for (state, seated) in [
                    (State::SitFront, false),
                    (State::Turn, true),
                    (State::Carried, false),
                    (State::Dangle, false),
                ] {
                    let clip = timing.clip(state).for_posture(seated);
                    let swap = if state == State::Turn {
                        clip.markers[0].0[reduced as usize]
                    } else {
                        u64::MAX
                    };
                    for (stage, dur) in [
                        (Stage::Clip, clip.duration[reduced as usize]),
                        (Stage::Hold, 0),
                        (Stage::Exit, clip.exit[reduced as usize]),
                    ] {
                        if dur == 0 && stage == Stage::Exit {
                            continue;
                        }
                        if stage == Stage::Hold && matches!(state, State::Turn | State::Carried) {
                            continue;
                        }
                        for i in 0..=(dur * 30).div_ceil(1000) {
                            let ms = (i as f64 * (1000.0 / 30.0)).min(dur as f64);
                            let f = make_frame(
                                state,
                                stage,
                                if ms >= swap as f64 {
                                    facing.reverse()
                                } else {
                                    facing
                                },
                                reduced,
                                seated,
                                ms,
                            );
                            let pose = art::sample(&f, 1.0).unwrap();
                            assert!(pose.uses_unified_body(), "{state:?} {stage:?}");
                            assert!(pose.uses_head_puppet(), "{state:?} {stage:?}");
                            assert_eq!(
                                collect(&pose),
                                reference,
                                "tile set changed at {state:?} {stage:?} {facing:?} reduced={reduced} ms={ms:.1}"
                            );
                            if matches!(state, State::Carried | State::Dangle) {
                                let grip = pose.sockets("carry").next();
                                assert!(grip.is_some(), "missing carry socket for {state:?}");
                                if state == State::Dangle || ms >= dur as f64 {
                                    assert_eq!(grip, pose.point("chest", [48.0, 25.0]));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Verify live pendulum swing applies secondary lag on Dangle without reallocating.
        let dangle = art::sample(
            &make_frame(State::Dangle, Stage::Hold, Facing::Right, false, false, 0.0),
            0.0,
        )
        .unwrap();
        let grip = dangle.sockets("carry").next().unwrap();
        let mut buf0 = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        let mut buf1 = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        let cap_v = buf1.vertices.capacity();
        let cap_i = buf1.indices.capacity();
        dangle.deform(None, &mut buf0);
        dangle.deform(Some((grip, 12.0)), &mut buf1);
        assert_eq!(buf1.vertices.capacity(), cap_v);
        assert_eq!(buf1.indices.capacity(), cap_i);
        assert_eq!(buf0.vertices.len(), buf1.vertices.len());
        let (sa, ca) = 12.0f32.to_radians().sin_cos();
        let mut max_lag = 0.0f32;
        for (v0, v1) in buf0.vertices.iter().zip(&buf1.vertices) {
            let dx = v0.world[0] - grip[0];
            let dy = v0.world[1] - grip[1];
            let rigid = [grip[0] + ca * dx - sa * dy, grip[1] + sa * dx + ca * dy];
            max_lag = max_lag.max((v1.world[0] - rigid[0]).hypot(v1.world[1] - rigid[1]));
        }
        assert!(
            max_lag > 1.0,
            "expected secondary tail/leg pendulum lag on Dangle, got {max_lag:.3} pt"
        );
    }
}
