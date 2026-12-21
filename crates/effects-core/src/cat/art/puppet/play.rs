//! Continuous unified puppet solvers for the play family (`Crouch`, `Bat`, `Pounce`,
//! `Hug`, `Land`, `Startled`).

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add, blend_body,
    canonical_sit_body, cruise, cruise_e, lerp, lerp_angle, lerp2, paw_sole_offset, ramp, rot,
    shift_body, smoothstep, solve_leg_ik, step_sole, sub,
};
use crate::cat::art::{Art, Facing, PARTS, Pose};
use crate::cat::{Beat, Frame, Stage};
use std::f32::consts::{PI, TAU};

/// Rotates a 3-segment tail chain in place around `TAIL_1` -> `TAIL_2` -> `TAIL_3`
/// while preserving exact segment lengths.
fn rotate_tail_chain(body: &mut PuppetBody, d1: f32, d2: f32, d3: f32) {
    let p1 = body.world_pivot[TAIL_1];
    let v12 = sub(body.world_pivot[TAIL_2], p1);
    let v23 = sub(body.world_pivot[TAIL_3], body.world_pivot[TAIL_2]);
    body.world_angle[TAIL_1] += d1;
    body.world_pivot[TAIL_2] = add(p1, rot(v12, d1));
    body.world_angle[TAIL_2] += d1 + d2;
    body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(v23, d1 + d2));
    body.world_angle[TAIL_3] += d1 + d2 + d3;
}

/// Rotates a 3-part limb (`upper` -> `lower` -> `paw`) around `upper`'s pivot.
fn rotate_limb_about_root(
    body: &mut PuppetBody,
    upper: usize,
    lower: usize,
    paw: usize,
    delta: f32,
) {
    let p0 = body.world_pivot[upper];
    let v1 = sub(body.world_pivot[lower], p0);
    let v2 = sub(body.world_pivot[paw], p0);
    body.world_angle[upper] += delta;
    body.world_pivot[lower] = add(p0, rot(v1, delta));
    body.world_angle[lower] += delta;
    body.world_pivot[paw] = add(p0, rot(v2, delta));
    body.world_angle[paw] += delta;
}

/// Canonical crouched (`coil`, `crouch@420`) puppet skeleton matching `cat_mesh.rs`.
fn canonical_crouch_body(facing: Facing, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 45.0 * s;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-11.0 * s, -14.5];
    wp[CHEST] = [5.0 * s, -14.5];
    wp[HAUNCH] = [-17.0 * s, -15.0];
    wa[HAUNCH] = (-8.0f32 * s).to_radians();
    wp[NECK] = [3.0 * s, -16.5];
    wp[COLLAR] = [3.0 * s, -18.0];
    wp[BELL] = [9.0 * s, -12.0];
    wp[HEAD] = [13.04 * s, -10.12];
    wa[HEAD] = (9.0f32 * s).to_radians();
    wp[SNOW_BACK] = [-17.0 * s, -25.0];

    wp[FORE_NEAR_UPPER] = [-4.0 * s, -11.0];
    wa[FORE_NEAR_UPPER] = (-35.0f32 * s).to_radians();
    wp[FORE_NEAR_FORE] = [2.0 * s, -6.0];
    wa[FORE_NEAR_FORE] = (-72.0f32 * s).to_radians();
    wp[FORE_NEAR_PAW] = sub([13.25 * s, 0.0], paw_sole_offset(FORE_NEAR_PAW, yaw));

    wp[FORE_FAR_UPPER] = [10.0 * s, -9.0];
    wa[FORE_FAR_UPPER] = (-50.0f32 * s).to_radians();
    wp[FORE_FAR_FORE] = [16.0 * s, -5.5];
    wa[FORE_FAR_FORE] = (-55.0f32 * s).to_radians();
    wp[FORE_FAR_PAW] = sub([21.75 * s, -1.0], paw_sole_offset(FORE_FAR_PAW, yaw));

    wp[HIND_NEAR_THIGH] = [-20.5 * s, -12.5];
    wa[HIND_NEAR_THIGH] = (-8.0f32 * s).to_radians();
    wp[HIND_NEAR_SHIN] = [-17.0 * s, -7.0];
    wp[HIND_NEAR_PAW] = sub([-11.75 * s, -0.5], paw_sole_offset(HIND_NEAR_PAW, yaw));

    wp[HIND_FAR_THIGH] = [-12.0 * s, -14.0];
    wp[HIND_FAR_SHIN] = [-12.0 * s, -11.0];
    wp[HIND_FAR_PAW] = [-12.0 * s, -9.0];

    wp[TAIL_1] = [-21.0 * s, -17.0];
    wp[TAIL_2] = [-31.0 * s, -19.0];
    wp[TAIL_3] = [-37.0 * s, -27.0];

    wp[HIND_FAR_HIP] = [-12.0 * s, -14.0];
    wp[HIND_NEAR_HIP] = [-16.0 * s, -14.0];
    wp[FORE_FAR_SHOULDER] = [8.0 * s, -12.0];
    wp[FORE_NEAR_SHOULDER] = [-4.0 * s, -12.0];

    PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 0.0,
        crouch: s,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    }
}

/// Canonical batting (`strike`, `bat@230`) puppet skeleton matching `cat_mesh.rs`.
fn canonical_bat_body(facing: Facing, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 45.0 * s;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-6.0 * s, -14.0];
    wp[CHEST] = [1.0 * s, -14.0];
    wp[HAUNCH] = [-15.5 * s, -10.5];
    wp[NECK] = [0.0, -21.0];
    wp[COLLAR] = [0.0, -21.0];
    wp[BELL] = [3.0 * s, -18.0];
    wp[HEAD] = [3.2 * s, -20.6];
    wa[HEAD] = (16.0f32 * s).to_radians();
    wp[SNOW_BACK] = [-16.0 * s, -17.0];
    wa[SNOW_BACK] = (-18.0f32 * s).to_radians();

    wp[FORE_NEAR_UPPER] = [-4.0 * s, -15.0];
    wa[FORE_NEAR_UPPER] = (-42.0f32 * s).to_radians();
    wp[FORE_NEAR_FORE] = [4.0 * s, -9.0];
    wa[FORE_NEAR_FORE] = (-86.0f32 * s).to_radians();
    wp[FORE_NEAR_PAW] = [18.5 * s, -10.0];
    wa[FORE_NEAR_PAW] = (18.0f32 * s).to_radians();

    wp[FORE_FAR_UPPER] = [2.0 * s, -15.0];
    wp[FORE_FAR_FORE] = [1.8 * s, -8.0];
    wp[FORE_FAR_PAW] = sub([1.75 * s, 0.0], paw_sole_offset(FORE_FAR_PAW, yaw));

    wp[HIND_NEAR_THIGH] = [-15.0 * s, -13.0];
    wa[HIND_NEAR_THIGH] = (20.0f32 * s).to_radians();
    wp[HIND_NEAR_SHIN] = [-14.0 * s, -5.0];
    wp[HIND_NEAR_PAW] = sub([-12.75 * s, -1.0], paw_sole_offset(HIND_NEAR_PAW, yaw));

    wp[HIND_FAR_THIGH] = [-10.0 * s, -14.0];
    wp[HIND_FAR_SHIN] = [-10.0 * s, -11.0];
    wp[HIND_FAR_PAW] = [-10.0 * s, -9.0];

    wp[TAIL_1] = [-16.0 * s, -8.0];
    wa[TAIL_1] = (21.0f32 * s).to_radians();
    wp[TAIL_2] = [-29.6 * s, -14.3];
    wa[TAIL_2] = (21.0f32 * s).to_radians();
    wp[TAIL_3] = [-27.4 * s, -23.1];
    wa[TAIL_3] = (21.0f32 * s).to_radians();

    wp[HIND_FAR_HIP] = [-10.0 * s, -14.0];
    wp[HIND_NEAR_HIP] = [-15.0 * s, -13.0];
    wp[FORE_FAR_SHOULDER] = [2.0 * s, -15.0];
    wp[FORE_NEAR_SHOULDER] = [-4.0 * s, -15.0];

    PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 0.0,
        crouch: 0.0,
        bat: s,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    }
}

/// Solves a 2-bone articulated limb (`upper -> lower -> paw`) directly to an ankle/wrist
/// target while clamping cleanly within anatomical bone reach (`[|l1-l2|+0.3, l1+l2-0.05]`).
#[allow(clippy::too_many_arguments)]
fn set_2bone_limb(
    body: &mut PuppetBody,
    upper: usize,
    lower: usize,
    paw: usize,
    root: [f32; 2],
    target_ankle: [f32; 2],
    l1: f32,
    l2: f32,
    bend: f32,
    paw_angle: f32,
) {
    let dx = target_ankle[0] - root[0];
    let dy = target_ankle[1] - root[1];
    let dist = dx.hypot(dy).max(1e-4);
    let min_d = (l1 - l2).abs() + 0.30;
    let max_d = (l1 + l2) - 0.05;
    let d = dist.clamp(min_d, max_d);
    let ankle = [root[0] + dx * (d / dist), root[1] + dy * (d / dist)];
    let (mid, a1, a2) = solve_leg_ik(root, ankle, l1, l2, bend);
    body.world_pivot[upper] = root;
    body.world_angle[upper] = a1;
    body.world_pivot[lower] = mid;
    body.world_angle[lower] = a2;
    body.world_pivot[paw] = ankle;
    body.world_angle[paw] = paw_angle;
}

/// Writes the full-length 3-segment `CopySit` tail chain rigidly from `base` and segment angles.
fn set_sit_tail_chain(body: &mut PuppetBody, s: f32, base: [f32; 2], d1: f32, d2: f32, d3: f32) {
    let v12 = [-15.0 * s, -2.0];
    let v23 = [-s, -9.0];
    body.world_pivot[TAIL_1] = base;
    body.world_angle[TAIL_1] = d1;
    body.world_pivot[TAIL_2] = add(base, rot(v12, d1));
    body.world_angle[TAIL_2] = d1 + d2;
    body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(v23, d1 + d2));
    body.world_angle[TAIL_3] = d1 + d2 + d3;
}

const HUG_FORE_L1: f32 = 6.7;
const HUG_FORE_NEAR_L2: f32 = 7.0;
const HUG_FORE_FAR_L2: f32 = 6.7;
const HUG_HIND_L1: f32 = 10.6;
const HUG_HIND_L2: f32 = 7.8;

/// Canonical supine ball-cradle (`hug@1440..1520`) puppet skeleton using the ONE single living cat
/// (continuous striped back, upturned fluffy white belly, rounded hip, full-length 3-segment
/// tail, and all 4 full-length articulated 2-bone limbs).
fn canonical_hug_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 45.0 * s;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-10.0 * s, -8.8];
    wp[CHEST] = [4.0 * s, -10.0];
    wp[HAUNCH] = [-17.5 * s, -8.5];
    wp[NECK] = [11.5 * s, -10.8];
    wa[NECK] = (56.0f32 * s).to_radians();
    wp[COLLAR] = [11.5 * s, -10.8];
    wa[COLLAR] = (56.0f32 * s).to_radians();
    wp[BELL] = [13.2 * s, -8.0];
    wa[BELL] = (56.0f32 * s).to_radians();
    wp[HEAD] = [17.5 * s, -8.6];
    wa[HEAD] = (34.0f32 * s).to_radians();
    wp[SNOW_BACK] = [-10.0 * s, -12.0];

    wp[HIND_FAR_HIP] = [-16.0 * s, -11.0];
    wp[HIND_NEAR_HIP] = [-16.0 * s, -11.0];
    wp[FORE_FAR_SHOULDER] = [7.0 * s, -14.0];
    wp[FORE_NEAR_SHOULDER] = [7.5 * s, -11.0];

    let mut body = PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 0.0,
        crouch: 0.0,
        bat: 0.0,
        hug: s,
        front: 0.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 0.0,
        is_transition: true,
    };

    // Full-length 3-segment tail resting gracefully along the snow behind the supine rump.
    set_sit_tail_chain(
        &mut body,
        s,
        [-20.0 * s, -7.2],
        (-14.0f32 * s).to_radians(),
        (-12.0f32 * s).to_radians(),
        (-8.0f32 * s).to_radians(),
    );

    // Both full-length front arms wrapping affectionately around the snowball at [-4.5*s, -22.5].
    set_2bone_limb(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        [7.5 * s, -11.0],
        [1.5 * s, -18.5],
        HUG_FORE_L1,
        HUG_FORE_NEAR_L2,
        0.55 * s,
        (70.0f32 * s).to_radians(),
    );
    set_2bone_limb(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        [7.0 * s, -15.0],
        [0.5 * s, -26.0],
        HUG_FORE_L1,
        HUG_FORE_FAR_L2,
        -0.50 * s,
        (45.0f32 * s).to_radians(),
    );

    // Both full-length hind legs bent cleanly at the hock with pink toe-beans pressed against
    // the rear/underside of the snowball, ready to bunny-kick.
    set_2bone_limb(
        &mut body,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        [-17.5 * s, -9.5],
        [-12.0 * s, -20.5],
        HUG_HIND_L1,
        HUG_HIND_L2,
        0.85 * s,
        (58.0f32 * s).to_radians(),
    );
    set_2bone_limb(
        &mut body,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        [-18.0 * s, -13.0],
        [-13.0 * s, -24.5],
        HUG_HIND_L1,
        HUG_HIND_L2,
        0.85 * s,
        (52.0f32 * s).to_radians(),
    );

    body
}

/// Applies the pre-pounce hip wiggle and counter-phase tail swish onto `coil` (`w in [0, 1]`).
fn crouch_wiggle_body(facing: Facing, w: f32, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let mut body = canonical_crouch_body(facing, snow);
    let w = w.clamp(0.0, 1.0);
    let env = smoothstep(ramp(w, 0.0, 0.14)) * (1.0 - smoothstep(ramp(w, 0.80, 1.0)));
    let phase = w * 2.25 * TAU;
    let wig = env * phase.sin();

    // Let the rump settle into the shared low stance for both the wait and the jump.
    let hip_dx = -s * wig;
    let hip_dy = -0.85 * wig * wig - 0.45 * wig;
    // A brief chin tuck leads the launch. The eyes stay on the target.
    let tuck = (PI * ramp(w, 0.64, 1.0)).sin().powi(2);
    body.world_pivot[HEAD][0] -= 1.1 * s * tuck;
    body.world_angle[HEAD] += (3.0 * s * tuck).to_radians();
    body.world_pivot[HIPS] = add(body.world_pivot[HIPS], [hip_dx, hip_dy]);
    body.world_angle[HIPS] += (2.5f32 * s * wig).to_radians();
    body.world_pivot[HAUNCH] = add(body.world_pivot[HAUNCH], [hip_dx * 1.1, hip_dy * 0.8]);
    body.world_angle[HAUNCH] += (3.5f32 * s * wig).to_radians();
    body.world_pivot[HIND_NEAR_THIGH] = add(
        body.world_pivot[HIND_NEAR_THIGH],
        [hip_dx * 1.1, hip_dy * 0.8],
    );
    body.world_angle[HIND_NEAR_THIGH] += (3.5f32 * s * wig).to_radians();
    body.world_pivot[HIND_NEAR_SHIN] = add(
        body.world_pivot[HIND_NEAR_SHIN],
        [hip_dx * 0.30, hip_dy * 0.20],
    );
    body.world_angle[HIND_NEAR_SHIN] += (1.5f32 * s * wig).to_radians();
    body.world_pivot[SNOW_BACK] = add(body.world_pivot[SNOW_BACK], [hip_dx, hip_dy]);
    body.world_pivot[CHEST][1] += -0.25 * wig;

    // Tail base rides the wiggling rump with smooth travelling wave toward the tip.
    body.world_pivot[TAIL_1] = add(body.world_pivot[TAIL_1], [hip_dx, hip_dy]);
    body.world_pivot[TAIL_2] = add(body.world_pivot[TAIL_2], [hip_dx, hip_dy]);
    body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_3], [hip_dx, hip_dy]);
    let t1 = (4.5f32 * s * env * (phase - 0.35).sin()).to_radians();
    let t2 = (7.5f32 * s * env * (phase - 0.70).sin()).to_radians();
    let t3 = (10.5f32 * s * env * (phase - 1.05).sin()).to_radians();
    rotate_tail_chain(&mut body, t1, t2, t3);
    body
}

/// Sink/rise curve between `Sit` (`t = 0`) and `coil` (`t = 1`).
fn crouch_sink_body(facing: Facing, t: f32, reduced: bool, snow: f32) -> PuppetBody {
    let sit = canonical_sit_body(facing);
    let coil = canonical_crouch_body(facing, snow);
    let u = cruise(t.clamp(0.0, 1.0));
    let mut body = blend_body(&sit, &coil, u);
    body.snow_back = snow.clamp(0.0, 1.0);

    // Level hind-near-shin early so the crouching shin never tilts below the floor plane.
    body.world_angle[HIND_NEAR_SHIN] = lerp_angle(
        sit.world_angle[HIND_NEAR_SHIN],
        coil.world_angle[HIND_NEAR_SHIN],
        smoothstep(ramp(t, 0.0, 0.40)),
    );
    // Lift fore-near-fore and hind-near-shin slightly mid-sink so bending joints clear the snow.
    let elbow_clear = (PI * t).sin();
    body.world_pivot[FORE_NEAR_FORE][1] -= 0.75 * elbow_clear;
    body.world_pivot[HIND_NEAR_SHIN][1] -= 0.45 * elbow_clear;

    // Move the feet only during their lift. Lead with the far paw and let the
    // elbows follow the step instead of sliding both paws under the chest.
    let lift = if reduced { 0.9 } else { 1.8 };
    for (paw, elbow, start, end) in [
        (FORE_FAR_PAW, FORE_FAR_FORE, 0.02, 0.62),
        (FORE_NEAR_PAW, FORE_NEAR_FORE, 0.29, 0.92),
    ] {
        let [x0, y0] = sit.world_pivot[paw];
        let [x1, y1] = coil.world_pivot[paw];
        let step = step_sole(t, x0, y0, x1, y1, start, end, lift);
        let delta = sub(step, body.world_pivot[paw]);
        body.world_pivot[paw] = step;
        body.world_pivot[elbow] = add(body.world_pivot[elbow], [0.45 * delta[0], 0.5 * delta[1]]);
    }

    if reduced {
        body.world_angle[BELL] = 0.0;
    }
    body
}

/// Shared clasp pose at `pounce@480` (shifted to local `dx`) and `hug@0` (`dx = 0`).
fn pounce_branch_body(facing: Facing, dx: f32, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let mut body = canonical_crouch_body(facing, snow);
    body.world_pivot[HEAD][1] -= 3.4;
    body.world_angle[HEAD] = (10.0f32 * s).to_radians();
    body.world_angle[BELL] = (-2.0f32 * s).to_radians();
    rotate_tail_chain(&mut body, (9.0f32 * s).to_radians(), 0.0, 0.0);
    shift_body(&mut body, dx, 0.0);
    body
}

/// Solves unified `Crouch` (`Stage::Clip`, `Stage::Hold` + `Beat::TailTip`, `Stage::Exit`).
pub(in crate::cat::art) fn solve_crouch(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    let reduced = frame.reduced;
    let hold_ms = if reduced { 650.0 } else { 420.0 };
    let ms = frame.local_ms as f32;

    let mut body = match frame.stage {
        Stage::Clip => {
            if ms <= 0.0 {
                let mut b = canonical_sit_body(facing);
                b.snow_back = snow.clamp(0.0, 1.0);
                b
            } else if ms < hold_ms {
                crouch_sink_body(facing, ms / hold_ms, reduced, snow)
            } else if reduced {
                let mut b = canonical_crouch_body(facing, snow);
                b.world_angle[BELL] = 0.0;
                b
            } else {
                let w = ((ms - 420.0) / 560.0).clamp(0.0, 1.0);
                crouch_wiggle_body(facing, w, snow)
            }
        }
        Stage::Hold => {
            let mut b = canonical_crouch_body(facing, snow);
            if reduced {
                b.world_angle[BELL] = 0.0;
            } else if let Some((Beat::TailTip, time)) = frame.beat {
                let bt = (time as f32 / 480.0).clamp(0.0, 1.0);
                let env = 1.0 - (2.0 * bt - 1.0).powi(4);
                let tw = env * (bt * TAU).sin();
                rotate_tail_chain(
                    &mut b,
                    0.0,
                    (3.0f32 * s * tw).to_radians(),
                    (11.0f32 * s * tw).to_radians(),
                );
            }
            b
        }
        Stage::Exit => {
            let exit_dur = hold_ms;
            if ms >= exit_dur {
                let mut b = canonical_sit_body(facing);
                b.snow_back = snow.clamp(0.0, 1.0);
                b
            } else {
                let t = 1.0 - (ms / exit_dur).clamp(0.0, 1.0);
                crouch_sink_body(facing, t, reduced, snow)
            }
        }
        Stage::ClearSnow => canonical_crouch_body(facing, snow),
    };

    if reduced {
        body.world_angle[BELL] = 0.0;
    }

    pose.yaw = 45.0 * s;
    pose.head_yaw = 45.0 * s;
    pose.sit = body.sit;
    pose.puppet = Some(body);
    pose
}

/// Solves unified `Bat` (`640 ms` Normal / `820 ms` Reduced Motion, `Cue::BallContact` at `230/330 ms`).
pub(in crate::cat::art) fn solve_bat(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    let reduced = frame.reduced;
    let (dur, contact, hold_end) = if reduced {
        (820.0f32, 330.0f32, 470.0f32)
    } else {
        (640.0f32, 230.0f32, 385.0f32)
    };
    let ms = (frame.local_ms as f32).clamp(0.0, dur);

    let mut sit = canonical_sit_body(facing);
    sit.snow_back = snow.clamp(0.0, 1.0);
    let strike = canonical_bat_body(facing, snow);

    let mut body = if ms <= 0.0 || ms >= dur {
        sit
    } else if ms < contact {
        let t = ms / contact;
        // Load the supporting shoulder before the swat. Lift the wrist
        // first, then accelerate the paw through the ball on the marker.
        let mut b = blend_body(&sit, &strike, t);
        let shoulder = t.powf(0.92);
        b.sit = lerp(sit.sit, strike.sit, shoulder);
        b.bat = lerp(sit.bat, strike.bat, shoulder);
        let wind = (PI * t).sin() * if reduced { 0.5 } else { 1.0 };
        b.world_pivot[FORE_NEAR_PAW][1] -= 1.1 * wind;
        b.world_angle[FORE_NEAR_PAW] += (8.0 * s * wind).to_radians();
        b
    } else if ms <= hold_end {
        let u = (ms - contact) / (hold_end - contact);
        let bump = (PI * u).sin() * (1.25 - 0.5 * u);
        let mut b = strike;
        let arm_follow = if reduced { -2.0 } else { -5.5 };
        rotate_limb_about_root(
            &mut b,
            FORE_NEAR_UPPER,
            FORE_NEAR_FORE,
            FORE_NEAR_PAW,
            (arm_follow * s * bump).to_radians(),
        );
        b.world_pivot[FORE_NEAR_PAW][0] += s * bump * if reduced { 0.4 } else { 1.4 };
        b.world_angle[FORE_NEAR_PAW] -= (10.0 * s * bump).to_radians();
        rotate_tail_chain(&mut b, (3.0f32 * s * bump).to_radians(), 0.0, 0.0);
        b.world_angle[HEAD] += (-2.0f32 * s * bump).to_radians();
        b
    } else {
        let t = (ms - hold_end) / (dur - hold_end);
        let u = 1.0 - cruise(t);
        let mut b = blend_body(&sit, &strike, u);
        // Land the near forepaw before shifting weight back onto the seated support line.
        let retract_arc = (PI * ramp(t, 0.0, 0.78)).sin();
        b.world_pivot[FORE_NEAR_PAW][1] -= (if reduced { 1.1 } else { 2.5 }) * retract_arc;
        b.world_pivot[FORE_NEAR_FORE][1] -= 1.3 * retract_arc;
        b.world_angle[FORE_NEAR_PAW] += (14.0 * s * retract_arc).to_radians();
        let ff_u = smoothstep(ramp(t, 0.68, 1.0));
        b.world_pivot[FORE_FAR_PAW][1] = lerp(
            strike.world_pivot[FORE_FAR_PAW][1],
            sit.world_pivot[FORE_FAR_PAW][1],
            ff_u,
        );
        b
    };

    // A linear shoulder blend points the cuff below the wrist in the
    // middle of the swing. Rotate it through the same arc as the paw.
    let reach = (PI * body.bat.abs()).sin();
    body.world_angle[FORE_NEAR_FORE] -= (18.0 * s * reach).to_radians();

    if reduced {
        body.world_angle[BELL] = 0.0;
    }

    pose.yaw = 45.0 * s;
    pose.head_yaw = 45.0 * s;
    pose.sit = body.sit;
    pose.puppet = Some(body);
    pose
}

/// Solves unified `Pounce` (`720 ms` Normal; `0 ms` RM approach pose).
pub(in crate::cat::art) fn solve_pounce(
    art_active: &'static Art,
    frame: &Frame<'_>,
    mut pose: Pose,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    if frame.reduced {
        let mut b = canonical_crouch_body(facing, snow);
        b.world_angle[BELL] = 0.0;
        pose.yaw = 45.0 * s;
        pose.head_yaw = 45.0 * s;
        pose.sit = 0.0;
        pose.puppet = Some(b);
        return pose;
    }

    let ms = (frame.local_ms as f32).clamp(0.0, 720.0);
    let scale = frame.root_scale;

    let p0 = crouch_wiggle_body(facing, 1.0, snow);
    let peak_frame = Frame {
        local_ms: 210.0,
        ..*frame
    };
    let peak_local = art_active.local(&peak_frame).unwrap();
    let peak_solved = art_active.solve(facing, peak_local, false, snow);
    let mut p_peak = PuppetBody::from_rig_pose(&peak_solved);
    p_peak.snow_back = snow.clamp(0.0, 1.0);
    p_peak.is_transition = true;

    // Streamline mid-air leaping hind legs via clean bone-length FK: tilt the haunch gently
    // back with the launching rump, extend both thighs gracefully backward, align the shins
    // over the thigh tips (eliminating both the rear white shin corner and any lower thigh
    // point), and trail both paws softly backward along the shin axes.
    let set_leap_hind = |body: &mut PuppetBody,
                         thigh: usize,
                         shin: usize,
                         paw: usize,
                         thigh_deg: f32,
                         shin_deg: f32,
                         paw_deg: f32,
                         shin_local_off: [f32; 2]| {
        let p_thigh = body.world_pivot[thigh];
        let v_ts = sub(body.world_pivot[shin], p_thigh);
        let v_sp = sub(body.world_pivot[paw], body.world_pivot[shin]);
        let l_thigh = v_ts[0].hypot(v_ts[1]);
        let l_shin = v_sp[0].hypot(v_sp[1]);
        let a_thigh = thigh_deg.to_radians();
        let a_shin = shin_deg.to_radians();
        let a_paw = paw_deg.to_radians();
        body.world_angle[thigh] = a_thigh;
        body.world_pivot[shin] = add(
            p_thigh,
            rot([shin_local_off[0], l_thigh + shin_local_off[1]], a_thigh),
        );
        body.world_angle[shin] = a_shin;
        body.world_pivot[paw] = add(body.world_pivot[shin], rot([0.0, l_shin], a_shin));
        body.world_angle[paw] = a_paw;
    };
    p_peak.world_angle[HAUNCH] += (10.0f32 * s).to_radians();
    p_peak.world_pivot[HAUNCH] = add(p_peak.world_pivot[HAUNCH], [-0.8 * s, 0.3]);
    set_leap_hind(
        &mut p_peak,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        44.0 * s,
        52.0 * s,
        50.0 * s,
        [1.2 * s, -1.6],
    );
    set_leap_hind(
        &mut p_peak,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        34.0 * s,
        44.0 * s,
        43.0 * s,
        [0.6 * s, -1.0],
    );

    let mut p_catch = canonical_crouch_body(facing, snow);
    p_catch.world_pivot[HEAD][1] -= 2.6;
    p_catch.world_angle[HEAD] = (14.0f32 * s).to_radians();
    p_catch.world_angle[BELL] = (-10.0f32 * s).to_radians();
    p_catch.world_angle[HAUNCH] = (-16.0f32 * s).to_radians();
    p_catch.world_angle[HIND_NEAR_THIGH] = (-16.0f32 * s).to_radians();
    rotate_tail_chain(&mut p_catch, (12.0f32 * s).to_radians(), 0.0, 0.0);
    shift_body(&mut p_catch, 27.0 * s * scale, 0.0);

    let p_branch = pounce_branch_body(facing, 28.0 * s * scale, snow);
    let mut p_end = canonical_sit_body(facing);
    p_end.snow_back = snow.clamp(0.0, 1.0);
    shift_body(&mut p_end, 28.0 * s * scale, 0.0);

    let body = if ms <= 0.0 {
        p0
    } else if ms < 210.0 {
        // Keep the toe push behind the chest. Ease out of the climb
        // without stopping forward travel at the top of the arc.
        let t = ms / 210.0;
        let arc = (PI * t).sin();
        let mut b = blend_body(&p0, &p_peak, t - 0.027 * arc);
        shift_body(&mut b, 0.0, -0.75 * arc);
        b.world_pivot[HIND_NEAR_PAW][1] += 3.4 * arc;
        b.world_pivot[HIND_NEAR_SHIN][1] += 1.6 * arc;
        b.world_pivot[FORE_NEAR_PAW][1] -= 1.5 * arc;
        b.world_angle[FORE_NEAR_PAW] += (16.0 * s * arc).to_radians();
        b
    } else if ms < 420.0 {
        let t = (ms - 210.0) / 210.0;
        let mut b = blend_body(&p_peak, &p_catch, t);
        let arc = (PI * t).sin();
        shift_body(&mut b, 0.0, -1.6 * arc);
        // Reach past the near paw with the far one and keep the hips
        // aloft while the shoulders begin to absorb the landing.
        b.world_pivot[FORE_FAR_PAW][0] += 3.0 * s * arc;
        b.world_pivot[FORE_FAR_FORE][0] += 1.5 * s * arc;
        b.world_pivot[HIND_NEAR_PAW][0] -= 2.0 * s * arc;
        b.world_pivot[HIND_NEAR_SHIN][0] -= s * arc;
        b.world_pivot[HIND_NEAR_PAW][1] -= 1.2 * arc;
        b
    } else if ms < 480.0 {
        let u = smoothstep((ms - 420.0) / 60.0);
        blend_body(&p_catch, &p_branch, u)
    } else if ms < 720.0 {
        let u = cruise((ms - 480.0) / 240.0);
        let mut b = blend_body(&p_branch, &p_end, u);
        let step = (PI * u).sin();
        b.world_pivot[FORE_NEAR_PAW][1] -= 1.7 * step;
        b.world_pivot[FORE_FAR_PAW][1] -= 1.1 * step;
        b
    } else {
        p_end
    };

    pose.yaw = body.chest_yaw;
    pose.head_yaw = 45.0 * s;
    pose.sit = body.sit;
    pose.puppet = Some(body);
    pose
}

/// Roll from the shared clasp into the cradle, kick, then plant and rise.
pub(in crate::cat::art) fn solve_hug(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    if frame.reduced {
        let mut b = canonical_crouch_body(facing, snow);
        b.world_angle[BELL] = 0.0;
        pose.yaw = 45.0 * s;
        pose.head_yaw = 45.0 * s;
        pose.sit = 0.0;
        pose.puppet = Some(b);
        return pose;
    }

    let ms = (frame.local_ms as f32).clamp(0.0, 2600.0);
    let p0 = pounce_branch_body(facing, 0.0, snow);
    let cradle = canonical_hug_body(facing);
    let mut sit = canonical_sit_body(facing);
    sit.snow_back = snow.clamp(0.0, 1.0);

    // Build a supine pose parameterized by torso shift, front paw release, and hind leg targets
    // so cradle, bunny-kicks, deep anticipation coil, explosive kick extension, and follow-through
    // share one exact articulated 2-bone IK/FK skeleton.
    let solve_supine_frame = |hips: [f32; 2],
                              haunch: [f32; 2],
                              chest: [f32; 2],
                              head: [f32; 2],
                              head_deg: f32,
                              fn_wrist: [f32; 2],
                              fn_ang_deg: f32,
                              ff_wrist: [f32; 2],
                              ff_ang_deg: f32,
                              hn_hip: [f32; 2],
                              hn_ankle: [f32; 2],
                              hn_paw_deg: f32,
                              hf_hip: [f32; 2],
                              hf_ankle: [f32; 2],
                              hf_paw_deg: f32,
                              hind_bend: f32,
                              tail_d1_deg: f32,
                              tail_d2_deg: f32,
                              tail_d3_deg: f32,
                              bell_extra_deg: f32|
     -> PuppetBody {
        let mut b = cradle;
        b.world_pivot[HIPS] = hips;
        b.world_pivot[HAUNCH] = haunch;
        b.world_pivot[CHEST] = chest;
        b.world_pivot[HEAD] = head;
        b.world_angle[HEAD] = (head_deg * s).to_radians();
        let head_delta = sub(head, cradle.world_pivot[HEAD]);
        let neck_deg = 56.0 + (head_deg - 34.0) * 0.65;
        b.world_pivot[NECK] = add(
            cradle.world_pivot[NECK],
            [head_delta[0] * 0.5, head_delta[1] * 0.5],
        );
        b.world_angle[NECK] = (neck_deg * s).to_radians();
        b.world_pivot[COLLAR] = b.world_pivot[NECK];
        b.world_angle[COLLAR] = b.world_angle[NECK];
        b.world_pivot[BELL] = add(b.world_pivot[COLLAR], [1.7 * s, 2.8]);
        b.world_angle[BELL] = ((neck_deg + bell_extra_deg) * s).to_radians();

        let chest_delta = sub(chest, cradle.world_pivot[CHEST]);
        let fn_sh = add([7.5 * s, -11.0], chest_delta);
        let ff_sh = add([7.0 * s, -15.0], chest_delta);
        set_2bone_limb(
            &mut b,
            FORE_NEAR_UPPER,
            FORE_NEAR_FORE,
            FORE_NEAR_PAW,
            fn_sh,
            fn_wrist,
            HUG_FORE_L1,
            HUG_FORE_NEAR_L2,
            0.55 * s,
            (fn_ang_deg * s).to_radians(),
        );
        set_2bone_limb(
            &mut b,
            FORE_FAR_UPPER,
            FORE_FAR_FORE,
            FORE_FAR_PAW,
            ff_sh,
            ff_wrist,
            HUG_FORE_L1,
            HUG_FORE_FAR_L2,
            -0.50 * s,
            (ff_ang_deg * s).to_radians(),
        );
        set_2bone_limb(
            &mut b,
            HIND_NEAR_THIGH,
            HIND_NEAR_SHIN,
            HIND_NEAR_PAW,
            hn_hip,
            hn_ankle,
            HUG_HIND_L1,
            HUG_HIND_L2,
            hind_bend * s,
            (hn_paw_deg * s).to_radians(),
        );
        set_2bone_limb(
            &mut b,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            hf_hip,
            hf_ankle,
            HUG_HIND_L1,
            HUG_HIND_L2,
            hind_bend * s,
            (hf_paw_deg * s).to_radians(),
        );
        let rump_delta = sub(haunch, cradle.world_pivot[HAUNCH]);
        set_sit_tail_chain(
            &mut b,
            s,
            add(
                [-20.0 * s, -7.2],
                [rump_delta[0] * 0.65, rump_delta[1] * 0.35],
            ),
            (tail_d1_deg * s).to_radians(),
            (tail_d2_deg * s).to_radians(),
            (tail_d3_deg * s).to_radians(),
        );
        b
    };

    // Deep anticipation coil at 1660 ms: BOTH front paws have visibly released and opened
    // down/forward away from the snowball, while BOTH hind legs coil tight back toward the hips.
    let coil_hips = [-11.2 * s, -8.6];
    let coil_haunch = [-18.8 * s, -8.4];
    let coil_chest = [3.6 * s, -10.0];
    let coil_head = [17.5 * s, -8.8];
    let coil_fn_wrist = [5.0 * s, -11.5];
    let coil_ff_wrist = [6.5 * s, -19.5];
    let coil_hn_hip = [-18.5 * s, -9.2];
    let coil_hn_ankle = [-12.4 * s, -18.0];
    let coil_hf_hip = [-18.8 * s, -12.6];
    let coil_hf_ankle = [-14.0 * s, -21.2];

    // Drive up from the pelvis and separate the feet in projection. The
    // near pad pushes the underside, the far pad braces the back of the ball.
    let kick_hips = [-8.2 * s, -9.2];
    let kick_haunch = [-15.5 * s, -9.0];
    let kick_chest = [4.2 * s, -10.0];
    let kick_head = [16.5 * s, -8.6];
    let kick_fn_wrist = [4.8 * s, -11.0];
    let kick_ff_wrist = [7.0 * s, -18.8];
    let kick_hn_hip = [-10.9 * s, -16.7];
    let kick_hn_ankle = [1.2 * s, -31.1];
    let kick_hf_hip = [-10.9 * s, -19.65];
    let kick_hf_ankle = [-0.6 * s, -34.9];

    // Follow-through hold/soften endpoint at 1910 ms (slight 0.4 pt inertia cushion then head starts lifting).
    let follow_head = [15.8 * s, -8.6];
    let follow_hn_ankle = [0.4 * s, -29.4];
    let follow_hf_ankle = [-1.4 * s, -33.0];

    let (body, head_yaw) = if ms <= 0.0 {
        (p0, 45.0 * s)
    } else if ms < 420.0 {
        // Phase 1 (`0..420 ms`): Living grab & smooth roll onto the back.
        // Convex shape blend (`crouch = s*(1-u)`, `hug = s*u`) keeps ONE continuous torso,
        // collar, full-length tail, and 4 articulated limbs at full volume the entire roll.
        let t = ms / 420.0;
        let u = cruise_e(t, 0.06);
        let u_head = cruise_e(ramp(t, 0.02, 0.90), 0.06);

        let mut b = blend_body(&p0, &cradle, u);
        b.crouch = s * (1.0 - u);
        b.hug = s * u;
        b.sit = 0.0;

        // Grounded rolling torso: keep back/haunch flush with snow (`burial <= 0.5, float <= 0.5`)
        // without creating a dorsal saddle dip between tail and head.
        let early_ground = (PI * ramp(t, 0.0, 0.65)).sin();
        let roll_dip = (PI * t).sin();
        b.world_pivot[HIPS] = add(
            lerp2(p0.world_pivot[HIPS], cradle.world_pivot[HIPS], u),
            [1.32 * s * roll_dip, 0.30 * early_ground],
        );
        b.world_pivot[HAUNCH] = add(
            lerp2(p0.world_pivot[HAUNCH], cradle.world_pivot[HAUNCH], u),
            [0.0, 0.65 * early_ground],
        );
        b.world_pivot[CHEST] = add(
            lerp2(p0.world_pivot[CHEST], cradle.world_pivot[CHEST], u),
            [0.0, 0.40 * early_ground + 0.72 * roll_dip],
        );

        // Head & collar tilt smoothly back onto the snow cushion as the cat hugs the ball.
        b.world_pivot[HEAD] = lerp2(p0.world_pivot[HEAD], cradle.world_pivot[HEAD], u_head);
        // Make room for the real ball to pass under the chin as the
        // shoulders roll. Keep this lift continuous with the catch.
        let lift = (PI * ramp(ms, 0.0, 225.0)).sin();
        b.world_pivot[HEAD][1] -= 2.8 * lift;
        b.world_angle[HEAD] = lerp_angle(p0.world_angle[HEAD], cradle.world_angle[HEAD], u_head);
        b.world_pivot[NECK] = lerp2(p0.world_pivot[NECK], cradle.world_pivot[NECK], u_head);
        b.world_angle[NECK] = lerp_angle(p0.world_angle[NECK], cradle.world_angle[NECK], u_head);
        b.world_pivot[COLLAR] = lerp2(p0.world_pivot[COLLAR], cradle.world_pivot[COLLAR], u_head);
        b.world_angle[COLLAR] =
            lerp_angle(p0.world_angle[COLLAR], cradle.world_angle[COLLAR], u_head);
        b.world_pivot[BELL] = lerp2(p0.world_pivot[BELL], cradle.world_pivot[BELL], u_head);
        b.world_angle[BELL] = lerp_angle(p0.world_angle[BELL], cradle.world_angle[BELL], u_head);

        // Full-length 3-segment tail glides softly down onto the snow behind the rump.
        let p0_v12 = sub(p0.world_pivot[TAIL_2], p0.world_pivot[TAIL_1]);
        let p0_v23 = sub(p0.world_pivot[TAIL_3], p0.world_pivot[TAIL_2]);
        let cr_v12 = sub(cradle.world_pivot[TAIL_2], cradle.world_pivot[TAIL_1]);
        let cr_v23 = sub(cradle.world_pivot[TAIL_3], cradle.world_pivot[TAIL_2]);
        let t_u = cruise_e(ramp(t, 0.04, 1.0), 0.06);
        let t1 = lerp2(p0.world_pivot[TAIL_1], cradle.world_pivot[TAIL_1], t_u);
        let v12 = lerp2(p0_v12, cr_v12, t_u);
        let v23 = lerp2(p0_v23, cr_v23, t_u);
        b.world_pivot[TAIL_1] = t1;
        b.world_angle[TAIL_1] = lerp_angle(p0.world_angle[TAIL_1], cradle.world_angle[TAIL_1], t_u);
        b.world_pivot[TAIL_2] = add(t1, v12);
        b.world_angle[TAIL_2] = lerp_angle(p0.world_angle[TAIL_2], cradle.world_angle[TAIL_2], t_u);
        b.world_pivot[TAIL_3] = add(b.world_pivot[TAIL_2], v23);
        b.world_angle[TAIL_3] = lerp_angle(p0.world_angle[TAIL_3], cradle.world_angle[TAIL_3], t_u);

        // Front arms scoop smoothly around the snowball while keeping shoulder/elbow rotation
        // below 22 deg/frame via direct shortest-arc joint blending from `p0` into `cradle`.
        let u_arm = t;
        let scoop_y = 1.6 * (PI * u_arm).sin() * (1.0 - u_arm);
        for (upper, lower, paw, scoop_x) in [
            (FORE_NEAR_UPPER, FORE_NEAR_FORE, FORE_NEAR_PAW, -1.4 * s),
            (FORE_FAR_UPPER, FORE_FAR_FORE, FORE_FAR_PAW, -6.0 * s),
        ] {
            let arc = (PI * u_arm).sin();
            b.world_pivot[upper] = lerp2(p0.world_pivot[upper], cradle.world_pivot[upper], u_arm);
            b.world_angle[upper] =
                lerp_angle(p0.world_angle[upper], cradle.world_angle[upper], u_arm);
            b.world_pivot[paw] = add(
                lerp2(p0.world_pivot[paw], cradle.world_pivot[paw], u_arm),
                [scoop_x * arc * (1.0 - u_arm), scoop_y],
            );
            b.world_angle[paw] = lerp_angle(p0.world_angle[paw], cradle.world_angle[paw], u_arm);
            b.world_pivot[lower] = add(
                lerp2(p0.world_pivot[lower], cradle.world_pivot[lower], u_arm),
                [0.4 * scoop_x * arc, 0.6 * scoop_y + 1.8 * arc],
            );
            b.world_angle[lower] =
                lerp_angle(p0.world_angle[lower], cradle.world_angle[lower], u_arm);
        }

        // Roll onto the side before lifting the hocks over the back.
        // The paws turn sole-up as the ankles rise toward the snowball.
        let hn_u = cruise_e(ramp(t, 0.08, 1.00), 0.06);
        let hn_bow_y = 4.8 * (PI * hn_u).sin() * (1.0 - hn_u);
        b.world_pivot[HIND_NEAR_THIGH] = lerp2(
            p0.world_pivot[HIND_NEAR_THIGH],
            cradle.world_pivot[HIND_NEAR_THIGH],
            hn_u,
        );
        b.world_angle[HIND_NEAR_THIGH] = lerp_angle(
            p0.world_angle[HIND_NEAR_THIGH],
            cradle.world_angle[HIND_NEAR_THIGH],
            hn_u,
        );
        b.world_pivot[HIND_NEAR_PAW] = add(
            lerp2(
                p0.world_pivot[HIND_NEAR_PAW],
                cradle.world_pivot[HIND_NEAR_PAW],
                hn_u,
            ),
            [-1.2 * s * (PI * hn_u).sin(), hn_bow_y],
        );
        b.world_angle[HIND_NEAR_PAW] = lerp_angle(
            p0.world_angle[HIND_NEAR_PAW],
            cradle.world_angle[HIND_NEAR_PAW],
            hn_u,
        );
        b.world_pivot[HIND_NEAR_SHIN] = add(
            lerp2(
                p0.world_pivot[HIND_NEAR_SHIN],
                cradle.world_pivot[HIND_NEAR_SHIN],
                hn_u,
            ),
            [-0.8 * s * (PI * hn_u).sin(), 0.35 * hn_bow_y],
        );
        b.world_angle[HIND_NEAR_SHIN] = lerp_angle(
            p0.world_angle[HIND_NEAR_SHIN],
            cradle.world_angle[HIND_NEAR_SHIN],
            hn_u,
        );

        let hf_u = cruise_e(ramp(t, 0.10, 1.00), 0.06);
        let hf_bow_y = 4.2 * (PI * hf_u).sin() * (1.0 - hf_u);
        b.world_pivot[HIND_FAR_THIGH] = lerp2(
            p0.world_pivot[HIND_FAR_THIGH],
            cradle.world_pivot[HIND_FAR_THIGH],
            hf_u,
        );
        b.world_angle[HIND_FAR_THIGH] = lerp_angle(
            p0.world_angle[HIND_FAR_THIGH],
            cradle.world_angle[HIND_FAR_THIGH],
            hf_u,
        );
        b.world_pivot[HIND_FAR_PAW] = add(
            lerp2(
                p0.world_pivot[HIND_FAR_PAW],
                cradle.world_pivot[HIND_FAR_PAW],
                hf_u,
            ),
            [-0.8 * s * (PI * hf_u).sin(), hf_bow_y],
        );
        b.world_angle[HIND_FAR_PAW] = lerp_angle(
            p0.world_angle[HIND_FAR_PAW],
            cradle.world_angle[HIND_FAR_PAW],
            hf_u,
        );
        b.world_pivot[HIND_FAR_SHIN] = add(
            lerp2(
                p0.world_pivot[HIND_FAR_SHIN],
                cradle.world_pivot[HIND_FAR_SHIN],
                hf_u,
            ),
            [-0.6 * s * (PI * hf_u).sin(), 0.4 * hf_bow_y],
        );
        b.world_angle[HIND_FAR_SHIN] = lerp_angle(
            p0.world_angle[HIND_FAR_SHIN],
            cradle.world_angle[HIND_FAR_SHIN],
            hf_u,
        );

        (b, lerp(45.0 * s, 0.0, u_head))
    } else if ms < 1440.0 {
        // Phase 2 (`420..1440 ms`): Playful counter-phase articulated 2-bone bunny-kicking!
        let kick_env =
            smoothstep(ramp(ms, 420.0, 540.0)) * (1.0 - smoothstep(ramp(ms, 1280.0, 1430.0)));
        if kick_env <= 1e-4 {
            (cradle, 0.0)
        } else {
            // Let the hocks cycle around one another. Break the symmetry
            // with a softer second pair of kicks and a delayed tail tip.
            let phase = (ms - 420.0) / 250.0 * TAU;
            let squeeze = (phase * 0.5).sin();
            let kn = kick_env * phase.sin() * (0.90 + 0.10 * squeeze);
            let kf = kick_env * (phase + PI - 0.32).sin();
            let sq = kick_env * squeeze;
            let flex = kick_env * phase.cos();
            let b = solve_supine_frame(
                add(cradle.world_pivot[HIPS], [0.4 * s * sq, 0.0]),
                add(cradle.world_pivot[HAUNCH], [0.5 * s * sq, 0.0]),
                cradle.world_pivot[CHEST],
                add(cradle.world_pivot[HEAD], [-0.5 * s * sq, -0.6 * sq * sq]),
                34.0 - 3.5 * sq * sq,
                add([1.5 * s, -18.5], [-0.8 * s * sq, 0.4 * sq]),
                70.0 - 4.0 * sq,
                add([0.5 * s, -26.0], [-0.8 * s * sq, 0.4 * sq]),
                45.0 - 4.0 * sq,
                add([-17.5 * s, -9.5], [0.6 * s * kn, -0.3 * kn]),
                add([-12.0 * s, -20.5], [3.3 * s * kn, -2.1 * kn + 1.2 * flex]),
                58.0 + 7.0 * kn,
                add([-18.0 * s, -13.0], [0.5 * s * kf, -0.3 * kf]),
                add([-13.0 * s, -24.5], [3.0 * s * kf, -2.0 * kf - flex]),
                52.0 + 6.5 * kf,
                0.85,
                -14.0 - 2.0 * sq.abs(),
                -12.0 + 6.0 * sq,
                -8.0 + 11.0 * kick_env * (phase * 0.5 - 0.7).sin(),
                5.0 * kn,
            );
            (b, 0.0)
        }
    } else if ms < 1660.0 {
        // Phase 3 (`1440..1660 ms`): Deep spring coil + smooth visible front-paw release (`220 ms`)!
        // Cat opens eyes looking at the snowball, both front arms let go downward/forward,
        // and both hind legs coil tightly back toward the hips pulling the ball ~2 pt back.
        let u = smoothstep((ms - 1440.0) / 220.0);
        let b = solve_supine_frame(
            lerp2(cradle.world_pivot[HIPS], coil_hips, u),
            lerp2(cradle.world_pivot[HAUNCH], coil_haunch, u),
            lerp2(cradle.world_pivot[CHEST], coil_chest, u),
            lerp2(cradle.world_pivot[HEAD], coil_head, u),
            lerp(34.0, 32.0, u),
            lerp2([1.5 * s, -18.5], coil_fn_wrist, u),
            lerp(70.0, 22.0, u),
            lerp2([0.5 * s, -26.0], coil_ff_wrist, u),
            lerp(45.0, 14.0, u),
            lerp2([-17.5 * s, -9.5], coil_hn_hip, u),
            lerp2([-12.0 * s, -20.5], coil_hn_ankle, u),
            lerp(58.0, 50.0, u),
            lerp2([-18.0 * s, -13.0], coil_hf_hip, u),
            lerp2([-13.0 * s, -24.5], coil_hf_ankle, u),
            lerp(52.0, 46.0, u),
            0.85,
            lerp(-14.0, -16.0, u),
            lerp(-12.0, -17.0, u),
            lerp(-8.0, -14.0, u),
            -3.0 * u,
        );
        (b, lerp(0.0, 10.0 * s, u))
    } else if ms < 1840.0 {
        // The ankles lead the accelerating ball slightly as the pads
        // compress. Drive both legs from the same sampled socket as Desk.
        let u = (ms - 1660.0) / 180.0;
        let ball = pose.grip.expect("hug kick has a ball path");
        let travel = ramp(-ball[1], 21.5, 40.6);
        let k = lerp(u, travel, 0.36);
        let b = solve_supine_frame(
            lerp2(coil_hips, kick_hips, k),
            lerp2(coil_haunch, kick_haunch, k),
            lerp2(coil_chest, kick_chest, k),
            lerp2(coil_head, kick_head, k),
            lerp(32.0, 24.0, k),
            lerp2(coil_fn_wrist, kick_fn_wrist, k),
            lerp(22.0, 14.0, k),
            lerp2(coil_ff_wrist, kick_ff_wrist, k),
            lerp(14.0, 10.0, k),
            lerp2(coil_hn_hip, kick_hn_hip, k),
            lerp2(coil_hn_ankle, kick_hn_ankle, k),
            lerp(50.0, 58.0, k),
            lerp2(coil_hf_hip, kick_hf_hip, k),
            lerp2(coil_hf_ankle, kick_hf_ankle, k),
            lerp(46.0, 52.0, k),
            lerp(0.85, 0.35, k),
            lerp(-16.0, -12.0, k),
            lerp(-17.0, -10.0, k),
            lerp(-14.0, -6.0, k),
            lerp(-3.0, 12.0, k),
        );
        (b, lerp(10.0 * s, 22.0 * s, k))
    } else if ms < 1910.0 {
        // Phase 5a (`1840..1910 ms`): Crisp kick follow-through while the ball arcs overhead!
        let u = smoothstep((ms - 1840.0) / 70.0);
        let cushion = (PI * u).sin();
        let b = solve_supine_frame(
            kick_hips,
            kick_haunch,
            kick_chest,
            lerp2(kick_head, follow_head, u),
            lerp(24.0, 19.0, u),
            kick_fn_wrist,
            14.0,
            kick_ff_wrist,
            10.0,
            kick_hn_hip,
            add(
                lerp2(kick_hn_ankle, follow_hn_ankle, u),
                [0.4 * s * cushion, -0.3 * cushion],
            ),
            lerp(58.0, 54.0, u),
            kick_hf_hip,
            add(
                lerp2(kick_hf_ankle, follow_hf_ankle, u),
                [0.3 * s * cushion, -0.2 * cushion],
            ),
            lerp(52.0, 48.0, u),
            lerp(0.35, 0.45, u),
            -12.0,
            -10.0,
            -6.0,
            lerp(12.0, 4.0, u),
        );
        (b, lerp(22.0 * s, 30.0 * s, u))
    } else if ms < 2600.0 {
        // Keep the exact final follow-through as the start of the roll.
        let start_b = solve_supine_frame(
            kick_hips,
            kick_haunch,
            kick_chest,
            follow_head,
            19.0,
            kick_fn_wrist,
            14.0,
            kick_ff_wrist,
            10.0,
            kick_hn_hip,
            follow_hn_ankle,
            54.0,
            kick_hf_hip,
            follow_hf_ankle,
            48.0,
            0.45,
            -12.0,
            -10.0,
            -6.0,
            4.0,
        );

        let t = (ms - 1910.0) / 690.0;
        let u_shape = cruise_e(t, 0.08);
        let u_head = cruise_e(ramp(t, 0.11, 0.79), 0.08);
        let u_torso = cruise_e(ramp(t, 0.08, 0.94), 0.08);

        let mut b = blend_body(&start_b, &sit, u_shape);
        b.hug = s * (1.0 - u_shape);
        b.sit = u_shape;
        b.crouch = 0.0;

        // 1. Head leads the roll-over, lifting smoothly while watching the snowball land.
        let head_arc = (PI * u_head).sin();
        // Tuck the chin while the ball clears the far ear. Roll up only
        // after the paws have started folding underneath the shoulders.
        let tuck = (PI * ramp(t, 0., 0.42)).sin().powi(2);
        b.world_pivot[HEAD] = add(
            lerp2(start_b.world_pivot[HEAD], sit.world_pivot[HEAD], u_head),
            [(head_arc - 2.4 * tuck) * s, -1.2 * head_arc],
        );
        b.world_angle[HEAD] = lerp_angle(start_b.world_angle[HEAD], sit.world_angle[HEAD], u_head);

        // Neck, collar, and bell stay tucked cleanly under the chin/jaw as the head rises.
        let u_neck_ang = smoothstep(ramp(t, 0.11, 0.69));
        let neck_off0 = sub(start_b.world_pivot[NECK], start_b.world_pivot[HEAD]);
        let neck_off1 = sub(sit.world_pivot[NECK], sit.world_pivot[HEAD]);
        let chin_tuck = (PI * u_head).sin();
        let neck_piv = add(
            b.world_pivot[HEAD],
            add(
                lerp2(neck_off0, neck_off1, u_head),
                [0.8 * s * chin_tuck, 1.8 * chin_tuck],
            ),
        );
        let neck_ang = lerp_angle(start_b.world_angle[NECK], sit.world_angle[NECK], u_neck_ang);
        b.world_pivot[NECK] = neck_piv;
        b.world_angle[NECK] = neck_ang;
        b.world_pivot[COLLAR] = [neck_piv[0], neck_piv[1] - 0.2 * u_head];
        b.world_angle[COLLAR] = neck_ang;
        let bell_off0 = sub(start_b.world_pivot[BELL], start_b.world_pivot[COLLAR]);
        let bell_off1 = sub(sit.world_pivot[BELL], sit.world_pivot[COLLAR]);
        b.world_pivot[BELL] = add(b.world_pivot[COLLAR], lerp2(bell_off0, bell_off1, u_head));
        b.world_angle[BELL] =
            lerp_angle(start_b.world_angle[BELL], sit.world_angle[BELL], u_neck_ang);

        // 2. Continuous torso (`hips`, `chest` + `bib`, `haunch`) stays firmly grounded on snow
        // (`burial <= 0.5, float <= 0.5`); chest leads the rise slightly ahead of hips so the
        // upper back curve stays smooth and convex into `Sit`.
        let hip_lift = cruise_e(ramp(t, 0.34, 0.96), 0.10);
        let chest_push = cruise_e(ramp(t, 0.22, 0.92), 0.10);
        let ground_settle = (PI * ramp(t, 0.08, 0.72)).sin();
        b.world_pivot[HIPS] = [
            lerp(
                start_b.world_pivot[HIPS][0],
                sit.world_pivot[HIPS][0],
                u_torso,
            ),
            lerp(
                start_b.world_pivot[HIPS][1],
                sit.world_pivot[HIPS][1],
                hip_lift,
            ) + 0.10 * ground_settle,
        ];
        b.world_angle[HIPS] = 0.0;
        b.world_pivot[HAUNCH] = add(
            lerp2(
                start_b.world_pivot[HAUNCH],
                sit.world_pivot[HAUNCH],
                u_torso,
            ),
            [0.0, 0.18 * ground_settle],
        );
        b.world_angle[HAUNCH] = 0.0;
        b.world_pivot[CHEST] = [
            lerp(
                start_b.world_pivot[CHEST][0],
                sit.world_pivot[CHEST][0],
                u_torso,
            ),
            lerp(
                start_b.world_pivot[CHEST][1],
                sit.world_pivot[CHEST][1],
                chest_push,
            ),
        ];
        b.world_angle[CHEST] = 0.0;

        // Unfold around the elbow, preserving the bend at both ends.
        // The far wrist swings around the shoulder, plants first and takes
        // the load while the near elbow is still folded under the bib.
        for (upper, lower, paw, start, end, reach) in [
            (FORE_FAR_UPPER, FORE_FAR_FORE, FORE_FAR_PAW, 0.00, 0.53, 6.4),
            (
                FORE_NEAR_UPPER,
                FORE_NEAR_FORE,
                FORE_NEAR_PAW,
                0.06,
                0.66,
                3.6,
            ),
        ] {
            let plant = cruise_e(ramp(t, start, end), 0.20);
            let arc = (PI * plant).sin();
            let shoulder = lerp2(start_b.world_pivot[upper], sit.world_pivot[upper], u_torso);
            let wrist = add(
                lerp2(start_b.world_pivot[paw], sit.world_pivot[paw], plant),
                [reach * s * arc, 0.0],
            );
            let bend = |p: &PuppetBody| {
                sub(
                    p.world_pivot[lower],
                    lerp2(p.world_pivot[upper], p.world_pivot[paw], 0.5),
                )
            };
            let elbow = add(
                lerp2(shoulder, wrist, 0.5),
                lerp2(bend(&start_b), bend(&sit), plant),
            );
            b.world_pivot[upper] = shoulder;
            b.world_pivot[lower] = add(elbow, [-1.8 * s * arc, 1.8 * arc]);
            b.world_pivot[paw] = wrist;
            for j in [upper, lower, paw] {
                b.world_angle[j] = lerp_angle(start_b.world_angle[j], sit.world_angle[j], plant);
            }
        }

        // Fold the near leg into the rolling haunch. Turn the paw sole-down
        // while it is still in the air, then plant it under the haunch.
        let hn_mid_hip = [-13.4 * s, -11.5];
        let hn_mid_ankle = [-9.5 * s, -8.8];
        let mut mid_b = b;
        set_2bone_limb(
            &mut mid_b,
            HIND_NEAR_THIGH,
            HIND_NEAR_SHIN,
            HIND_NEAR_PAW,
            hn_mid_hip,
            hn_mid_ankle,
            HUG_HIND_L1,
            HUG_HIND_L2,
            0.85 * s,
            (18.0f32 * s).to_radians(),
        );
        if u_shape < 0.36 {
            let k = cruise_e(u_shape / 0.36, 0.13);
            for j in [HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW] {
                b.world_pivot[j] = lerp2(start_b.world_pivot[j], mid_b.world_pivot[j], k);
                b.world_angle[j] = lerp_angle(start_b.world_angle[j], mid_b.world_angle[j], k);
            }
        } else {
            let k = cruise_e((u_shape - 0.36) / 0.64, 0.08);
            let k_paw = cruise_e(ramp(k, 0.0, 0.65), 0.08);
            b.world_pivot[HIND_NEAR_THIGH] = lerp2(
                mid_b.world_pivot[HIND_NEAR_THIGH],
                sit.world_pivot[HIND_NEAR_THIGH],
                k,
            );
            b.world_angle[HIND_NEAR_THIGH] = lerp_angle(
                mid_b.world_angle[HIND_NEAR_THIGH],
                sit.world_angle[HIND_NEAR_THIGH],
                k,
            );
            b.world_pivot[HIND_NEAR_PAW] = lerp2(
                mid_b.world_pivot[HIND_NEAR_PAW],
                sit.world_pivot[HIND_NEAR_PAW],
                k_paw,
            );
            b.world_angle[HIND_NEAR_PAW] = lerp_angle(
                mid_b.world_angle[HIND_NEAR_PAW],
                sit.world_angle[HIND_NEAR_PAW],
                k_paw,
            );
            let shin_p = lerp2(
                mid_b.world_pivot[HIND_NEAR_SHIN],
                sit.world_pivot[HIND_NEAR_SHIN],
                k,
            );
            b.world_pivot[HIND_NEAR_SHIN] = [
                shin_p[0],
                shin_p[1].min(b.world_pivot[HIND_NEAR_PAW][1] - 0.5),
            ];
            b.world_angle[HIND_NEAR_SHIN] = lerp_angle(
                mid_b.world_angle[HIND_NEAR_SHIN],
                sit.world_angle[HIND_NEAR_SHIN],
                k,
            );
        }

        // 5. Far hind leg glides smoothly back BEHIND the opaque rolling hips into `sit`
        // via direct shortest-arc joint blending (<= 10 deg/frame, zero angular snap).
        let hf_u = cruise_e(ramp(t, 0.0, 0.63), 0.12);
        for j in [HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW] {
            b.world_pivot[j] = lerp2(start_b.world_pivot[j], sit.world_pivot[j], hf_u);
            b.world_angle[j] = lerp_angle(start_b.world_angle[j], sit.world_angle[j], hf_u);
        }

        // 6. Full-length 3-segment tail glides smoothly along the snow & sweeps up into Sit's J-curve.
        let tail_u = cruise_e(ramp(t, 0.06, 0.98), 0.08);
        set_sit_tail_chain(
            &mut b,
            s,
            lerp2(start_b.world_pivot[TAIL_1], sit.world_pivot[TAIL_1], tail_u),
            lerp((-12.0f32 * s).to_radians(), 0.0, tail_u),
            lerp((-10.0f32 * s).to_radians(), 0.0, tail_u),
            lerp((-6.0f32 * s).to_radians(), 0.0, tail_u),
        );

        (b, lerp(30.0 * s, 45.0 * s, u_head))
    } else {
        (sit, 45.0 * s)
    };

    pose.yaw = body.chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = body.sit;
    pose.puppet = Some(body);
    pose
}

/// Solves unified `Land` (`660 ms` Normal / `820 ms` RM, fore paws at 160 ms, hind paws at 210 ms).
pub(in crate::cat::art) fn solve_land(
    art: &'static Art,
    frame: &Frame<'_>,
    mut pose: Pose,
    snow: f32,
) -> Pose {
    let s = frame.facing.sign() as f32;
    let ms = frame.local_ms as f32;
    if ms < super::fall::LAND_CONTACT_MS {
        let contact_frame = Frame {
            local_ms: f64::from(super::fall::LAND_CONTACT_MS),
            ..*frame
        };
        if let Some(contact_local) = art.local(&contact_frame) {
            let contact_pose = art.solve(frame.facing, contact_local, frame.reduced, snow);
            let mut contact_body = PuppetBody::from_rig_pose(&contact_pose);
            contact_body.snow_back = snow.clamp(0.0, 1.0);
            if frame.reduced {
                contact_body.world_angle[BELL] = 0.0;
            }
            return super::fall::solve_airborne_land(frame, pose, &contact_body, snow);
        }
    }
    let mut body = PuppetBody::from_rig_pose(&pose);
    body.snow_back = snow.clamp(0.0, 1.0);
    if frame.reduced {
        body.world_angle[BELL] = 0.0;
    }

    pose.yaw = 90.0 * s;
    pose.head_yaw = 90.0 * s;
    pose.sit = 0.0;
    pose.puppet = Some(body);
    pose
}

/// Solves unified `Startled` (`920 ms` Normal with recoil leap / `760 ms` RM stationary alert).
pub(in crate::cat::art) fn solve_startled(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    let reduced = frame.reduced;
    let mut sit = canonical_sit_body(facing);
    sit.snow_back = snow.clamp(0.0, 1.0);

    if reduced {
        let dur = 760.0f32;
        let ms = (frame.local_ms as f32).clamp(0.0, dur);
        let mut body = sit;

        let (chest_deg, head_deg, tail_deg) = if ms <= 0.0 || ms >= dur {
            (0.0, 0.0, 0.0)
        } else if ms < 116.0 {
            let u = smoothstep(ms / 116.0);
            (4.0 * u, -4.0 * u, -6.0 * u)
        } else if ms < 430.0 {
            let u = smoothstep((ms - 116.0) / (430.0 - 116.0));
            (lerp(4.0, 2.0, u), lerp(-4.0, 2.0, u), lerp(-6.0, -3.0, u))
        } else {
            let u = smoothstep((ms - 430.0) / (dur - 430.0));
            (lerp(2.0, 0.0, u), lerp(2.0, 0.0, u), lerp(-3.0, 0.0, u))
        };

        body.world_angle[CHEST] += (chest_deg * s).to_radians();
        body.world_angle[HEAD] += (head_deg * s).to_radians();
        body.world_angle[BELL] = 0.0;
        rotate_tail_chain(&mut body, (tail_deg * s).to_radians(), 0.0, 0.0);

        pose.yaw = 45.0 * s;
        pose.head_yaw = 45.0 * s;
        pose.sit = 1.0;
        pose.puppet = Some(body);
        return pose;
    }

    let dur = 920.0f32;
    let ms = (frame.local_ms as f32).clamp(0.0, dur);
    let scale = frame.root_scale;

    // Keyframe poses for Normal Startled: Sit -> Flinch(25) -> Leap(140) -> Land(260) -> Freeze(520) -> Sit(920).
    let mut flinch = sit;
    shift_body(&mut flinch, 0.0, 0.22);
    flinch.world_angle[HEAD] += (-2.5f32 * s).to_radians();

    let rotate_group = |body: &mut PuppetBody, pivot: [f32; 2], da: f32, joints: &[usize]| {
        for &j in joints {
            body.world_pivot[j] = add(pivot, rot(sub(body.world_pivot[j], pivot), da));
            body.world_angle[j] += da;
        }
    };

    let mut leap = sit;
    // Apply seated FK matching `seated` hierarchy: hips (-10*s, -12) drives hind + tail,
    // chest (1*s, -10) drives upper torso + forelegs + head independently (both root-parented).
    rotate_group(
        &mut leap,
        [-10.0 * s, -12.0],
        (-7.2f32 * s).to_radians(),
        &[
            HIPS,
            HAUNCH,
            SNOW_BACK,
            HIND_NEAR_THIGH,
            HIND_NEAR_SHIN,
            HIND_NEAR_PAW,
            TAIL_1,
            TAIL_2,
            TAIL_3,
        ],
    );
    rotate_group(
        &mut leap,
        [1.0 * s, -10.0],
        (-4.0f32 * s).to_radians(),
        &[
            CHEST,
            NECK,
            COLLAR,
            BELL,
            HEAD,
            FORE_NEAR_UPPER,
            FORE_NEAR_FORE,
            FORE_NEAR_PAW,
            FORE_FAR_UPPER,
            FORE_FAR_FORE,
            FORE_FAR_PAW,
        ],
    );
    leap.world_angle[NECK] += (3.0f32 * s).to_radians();
    leap.world_angle[HEAD] += (-6.0f32 * s).to_radians();
    leap.world_angle[BELL] += (14.0f32 * s).to_radians();
    rotate_limb_about_root(
        &mut leap,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        (-20.0f32 * s).to_radians(),
    );
    rotate_limb_about_root(
        &mut leap,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        (-20.0f32 * s).to_radians(),
    );
    let hind_piv = leap.world_pivot[HIND_NEAR_THIGH];
    rotate_group(
        &mut leap,
        hind_piv,
        (24.0f32 * s).to_radians(),
        &[HAUNCH, HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW],
    );
    rotate_tail_chain(
        &mut leap,
        (-12.6f32 * s).to_radians(),
        (-8.82f32 * s).to_radians(),
        (-3.78f32 * s).to_radians(),
    );
    shift_body(&mut leap, -4.5 * s * scale, -5.5);

    let mut land = sit;
    shift_body(&mut land, -5.0 * s * scale, 0.0);
    land.world_angle[HEAD] += (6.0f32 * s).to_radians();
    land.world_angle[BELL] += (-10.0f32 * s).to_radians();
    rotate_tail_chain(
        &mut land,
        (-14.0f32 * s).to_radians(),
        (8.0f32 * s).to_radians(),
        (6.0f32 * s).to_radians(),
    );

    let mut sit_end = sit;
    shift_body(&mut sit_end, -5.0 * s * scale, 0.0);

    let body = if ms <= 0.0 {
        sit
    } else if ms < 12.0 {
        let u = smoothstep(ms / 12.0);
        blend_body(&sit, &flinch, u)
    } else if ms < 140.0 {
        // Parabolic vertical deceleration (`C1` zero vertical velocity at exact 140 ms apex) while
        // keeping horizontal recoil and limb rotations smooth inside the 30 Hz motion-residual cap.
        let t = (ms - 12.0) / 128.0;
        let e = 0.14f32;
        let inv = 1.0 / (1.0 - 0.5 * e);
        let uy = if t <= 1.0 - e {
            t * inv
        } else {
            let u = (t - (1.0 - e)) / e;
            (1.0 - e) * inv + inv * e * (0.5 * u + (PI * u).sin() / (2.0 * PI))
        };
        let mut b = blend_body(&flinch, &leap, t);
        let arc_dy = (-5.5 - 0.22) * (uy - t);
        shift_body(&mut b, 0.0, arc_dy);
        b
    } else if ms < 268.0 {
        // Symmetric zero-velocity launch off the 140 ms apex; forepaws settle ~18 ms early.
        let t = (ms - 140.0) / 128.0;
        let e = 0.14f32;
        let inv = 1.0 / (1.0 - 0.5 * e);
        let uy = if t >= e {
            1.0 - (1.0 - t) * inv
        } else {
            let u = t / e;
            inv * e * (0.5 * u - (PI * u).sin() / (2.0 * PI))
        };
        let mut b = blend_body(&leap, &land, t);
        let fore_u = ramp(t, 0.0, 0.86);
        for j in [
            FORE_NEAR_UPPER,
            FORE_NEAR_FORE,
            FORE_NEAR_PAW,
            FORE_FAR_UPPER,
            FORE_FAR_FORE,
            FORE_FAR_PAW,
        ] {
            b.world_pivot[j] = lerp2(leap.world_pivot[j], land.world_pivot[j], fore_u);
            b.world_angle[j] = lerp_angle(leap.world_angle[j], land.world_angle[j], fore_u);
        }
        let arc_dy = 5.5 * (uy - t);
        shift_body(&mut b, 0.0, arc_dy);
        b
    } else if ms < 520.0 {
        let t = (ms - 268.0) / (520.0 - 268.0);
        let mut b = land;
        b.is_transition = true;
        // Let the chin and shoulders settle over the planted paws. The
        // tail tip trails the landing, then holds through the wide-eyed pause.
        let settle = (PI * ramp(t, 0.0, 0.65)).sin();
        b.world_pivot[HEAD][1] += 1.5 * settle;
        for joint in [NECK, COLLAR, BELL, CHEST] {
            b.world_pivot[joint][1] += 0.8 * settle;
        }
        b.world_angle[BELL] = lerp(
            (-10.0f32 * s).to_radians(),
            0.0,
            smoothstep(ramp(t, 0.0, 0.6)),
        );
        b.world_angle[HEAD] = lerp((6.0f32 * s).to_radians(), (4.0f32 * s).to_radians(), t);
        let tip_wobble =
            (-8.0f32 * s * smoothstep(ramp(t, 0.0, 0.15)) * (t * 2.5 * PI).sin()).to_radians();
        b.world_angle[TAIL_3] += tip_wobble;
        b
    } else if ms < dur {
        let t = (ms - 520.0) / (dur - 520.0);
        let mut freeze_end = land;
        freeze_end.world_angle[BELL] = 0.0;
        freeze_end.world_angle[HEAD] = (4.0f32 * s).to_radians();
        freeze_end.world_angle[TAIL_3] += (-8.0f32 * s * (2.5 * PI).sin()).to_radians();
        blend_body(&freeze_end, &sit_end, smoothstep(t))
    } else {
        sit_end
    };

    pose.yaw = 45.0 * s;
    pose.head_yaw = 45.0 * s;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::art::motion::{render_mesh_at, render_rigid_at};
    use crate::cat::{CatTiming, State, art};

    fn make_frame(
        state: State,
        facing: Facing,
        reduced: bool,
        stage: Stage,
        ms: f64,
    ) -> Frame<'static> {
        Frame {
            state,
            stage,
            local_ms: ms,
            facing,
            seated_turn: false,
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
    }

    fn measure_iou(pose: &Pose) -> (f64, f64, f64) {
        let rigid = render_rigid_at(pose, 512, 0.25);
        let mesh = render_mesh_at(pose, 512, 0.25);
        let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
        let (mut inter, mut uni) = (0u64, 0u64);
        let (mut rgb, mut cnt) = (0.0f64, 0u64);
        for (r, m) in rigid.iter().zip(&mesh) {
            min_a += f64::from(r[3].min(m[3]));
            max_a += f64::from(r[3].max(m[3]));
            let rb = r[3] >= 0.5;
            let mb = m[3] >= 0.5;
            if rb && mb {
                inter += 1;
            }
            if rb || mb {
                uni += 1;
                cnt += 1;
                rgb += f64::from((r[0] - m[0]).abs() + (r[1] - m[1]).abs() + (r[2] - m[2]).abs())
                    / 3.0;
            }
        }
        (
            min_a / max_a,
            inter as f64 / uni as f64,
            255.0 * rgb / cnt.max(1) as f64,
        )
    }

    #[test]
    fn hug_key_pose_matches_approved_body_interior_rgb_across_all_coats() {
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::cat::art::{ATLAS_SIZE, TILES};
        use crate::rig::puppet::MeshBuffer;
        use std::io::Cursor;

        let coats: &[(&str, &[u8])] = &[
            (
                "ginger",
                include_bytes!("../../../../../../assets/art/Cat-ginger.png"),
            ),
            (
                "grey",
                include_bytes!("../../../../../../assets/art/Cat-grey.png"),
            ),
            (
                "black",
                include_bytes!("../../../../../../assets/art/Cat-black.png"),
            ),
            (
                "white",
                include_bytes!("../../../../../../assets/art/Cat-white.png"),
            ),
        ];

        let side = 512usize;
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;

        let edge_fn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };

        let render_mesh_coat = |pose: &Pose, pixels: &[u8]| -> Vec<[f32; 4]> {
            let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
            pose.deform_with_tiles(None, TILES, &mut buf);
            let mut out = vec![[0.0f32; 4]; side * side];
            for tri in buf.indices.chunks_exact(3) {
                let v0 = buf.vertices[tri[0] as usize];
                if v0.feather > 0.5 || v0.opacity <= 0.0 {
                    continue;
                }
                let mut v1 = buf.vertices[tri[1] as usize];
                let mut v2 = buf.vertices[tri[2] as usize];
                let mut area = edge_fn(v0.world, v1.world, v2.world);
                if area.abs() < 1e-5 {
                    continue;
                }
                if area < 0.0 {
                    std::mem::swap(&mut v1, &mut v2);
                    area = -area;
                }
                let inv_area = 1.0 / area;
                let p0 = v0.world;
                let p1 = v1.world;
                let p2 = v2.world;
                let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                for j in j0..j1 {
                    let wy = (j as f32 + 0.5 - half) * pt_per_px;
                    for i in i0..i1 {
                        let wx = (i as f32 + 0.5 - half) * pt_per_px;
                        let p = [wx, wy];
                        let w0 = edge_fn(p1, p2, p);
                        if w0 < -1e-4 {
                            continue;
                        }
                        let w1 = edge_fn(p2, p0, p);
                        if w1 < -1e-4 {
                            continue;
                        }
                        let w2 = edge_fn(p0, p1, p);
                        if w2 < -1e-4 {
                            continue;
                        }
                        let b0 = w0 * inv_area;
                        let b1 = w1 * inv_area;
                        let b2 = w2 * inv_area;
                        let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                        let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                        if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                            continue;
                        }
                        let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                        let alpha = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                        if alpha <= 0.0 {
                            continue;
                        }
                        let d = &mut out[j * side + i];
                        let inv_a = 1.0 - alpha;
                        for ch in 0..3 {
                            d[ch] = f32::from(pixels[k + ch]) / 255.0 * alpha + d[ch] * inv_a;
                        }
                        d[3] = alpha + d[3] * inv_a;
                    }
                }
            }
            out
        };

        let mirror_alpha_iou = |right: &[[f32; 4]], left: &[[f32; 4]]| -> f64 {
            let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
            for j in 0..side {
                let row = j * side;
                for i in 0..side {
                    let ra = right[row + i][3];
                    let la = left[row + (side - 1 - i)][3];
                    min_a += f64::from(ra.min(la));
                    max_a += f64::from(ra.max(la));
                }
            }
            min_a / max_a.max(1e-6)
        };

        // Guard our unified single-living-cat `Hug` across all 4 coats (`ginger`, `grey`,
        // `black`, `white`), both facings, both supine cradle (`1440 ms`) and peak physical
        // kick (`1840 ms`): 1 connected silhouette, strict Left/Right mirror symmetry, zero
        // ghost pixels, and verified physical paw-to-ball contact & thrust during the kick.
        for &(coat_name, bytes) in coats {
            let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            assert_eq!(info.color_type, png::ColorType::Rgba);

            for ms in [1440.0, 1840.0] {
                let pose_r = art::sample(
                    &make_frame(State::Hug, Facing::Right, false, Stage::Clip, ms),
                    1.0,
                )
                .unwrap();
                let pose_l = art::sample(
                    &make_frame(State::Hug, Facing::Left, false, Stage::Clip, ms),
                    1.0,
                )
                .unwrap();
                let img_r = render_mesh_coat(&pose_r, &pixels);
                let img_l = render_mesh_coat(&pose_l, &pixels);
                let (nr, sizes_r) = count_silhouette_islands(&img_r, side, 4);
                let (nl, sizes_l) = count_silhouette_islands(&img_l, side, 4);
                let mirror_iou = mirror_alpha_iou(&img_r, &img_l);
                println!(
                    "hug@{ms:.0} {coat_name:6}: R_area={} L_area={} mirror_iou={mirror_iou:.4}",
                    sizes_r[0], sizes_l[0]
                );
                assert_eq!(nr, 1, "hug@{ms} {coat_name} Right fragmented: {sizes_r:?}");
                assert_eq!(nl, 1, "hug@{ms} {coat_name} Left fragmented: {sizes_l:?}");
                assert!(
                    sizes_r[0] >= 12_000 && sizes_l[0] >= 12_000,
                    "hug@{ms} {coat_name} collapsed silhouette area: R={} L={}",
                    sizes_r[0],
                    sizes_l[0]
                );
                assert!(
                    mirror_iou >= 0.94,
                    "hug@{ms} {coat_name} Left/Right mirror symmetry {mirror_iou:.4} < 0.94"
                );
            }
        }

        // Physical kick contact & thrust guard (`1660..=1840 ms`, both facings):
        // Both articulated hind paws must visibly extend >= 13 pt forward-upward AND stay in
        // direct physical contact with the rear of the r=8 pt snowball every millisecond!
        for facing in [Facing::Right, Facing::Left] {
            let s = facing.sign() as f32;
            let coil = art::sample(
                &make_frame(State::Hug, facing, false, Stage::Clip, 1660.0),
                1.0,
            )
            .unwrap()
            .puppet
            .unwrap();
            let launch = art::sample(
                &make_frame(State::Hug, facing, false, Stage::Clip, 1840.0),
                1.0,
            )
            .unwrap()
            .puppet
            .unwrap();
            let near_thrust = sub(
                launch.world_pivot[HIND_NEAR_PAW],
                coil.world_pivot[HIND_NEAR_PAW],
            );
            let far_thrust = sub(
                launch.world_pivot[HIND_FAR_PAW],
                coil.world_pivot[HIND_FAR_PAW],
            );
            assert!(
                near_thrust[0] * s >= 13.0 && near_thrust[1] <= -3.5,
                "{facing:?} near hind kick thrust too small: {near_thrust:?}"
            );
            assert!(
                far_thrust[0] * s >= 13.0 && far_thrust[1] <= -3.5,
                "{facing:?} far hind kick thrust too small: {far_thrust:?}"
            );
            for step_i in 0..=18 {
                let ms = 1660.0 + step_i as f64 * 10.0;
                let pose =
                    art::sample(&make_frame(State::Hug, facing, false, Stage::Clip, ms), 1.0)
                        .unwrap();
                let ball = pose.sockets("chest-grasp").next().unwrap();
                let b = pose.puppet.unwrap();
                // Heel is at ankle; pink pad center is 2.7 pt along rotated -Y, toes at 6.2 pt.
                for paw in [HIND_NEAR_PAW, HIND_FAR_PAW] {
                    let tip = add(b.world_pivot[paw], rot([0.0, -5.0], b.world_angle[paw]));
                    let d = (tip[0] - ball[0]).hypot(tip[1] - ball[1]);
                    assert!(
                        d <= 9.0,
                        "{facing:?} Hug@{ms:.0} paw {paw} disconnected from ball: tip={tip:?} ball={ball:?} dist={d:.2}pt"
                    );
                }
            }
        }
    }

    #[test]
    fn play_key_poses_match_approved_drawings() {
        let cases = [
            (State::Crouch, 420.0, "crouch@420", 0.95),
            (State::Bat, 230.0, "bat@230", 0.96),
            // Extended trailing hind legs intentionally diverge from the stubby legacy reach-rise drawing.
            (State::Pounce, 210.0, "pounce@210", 0.90),
            (State::Land, 320.0, "land@320", 0.98),
            (State::Land, 660.0, "land@660", 0.99),
            (State::Startled, 140.0, "startled@140", 0.92),
            (State::Startled, 920.0, "startled@920", 0.95),
        ];
        for (state, ms, label, min_iou) in cases {
            for facing in [Facing::Right, Facing::Left] {
                let pose =
                    art::sample(&make_frame(state, facing, false, Stage::Clip, ms), 1.0).unwrap();
                let (alpha_iou, bin_iou, rgb) = measure_iou(&pose);
                assert!(
                    alpha_iou >= min_iou,
                    "{label} {facing:?} alpha IoU {alpha_iou:.5} < {min_iou:.2} (bin={bin_iou:.5} rgb={rgb:.2})"
                );
            }
        }
        // Single-living-cat `Hug` starts bit-continuous with `Pounce@480` and settles directly
        // into `Sit` at `2600 ms` with zero part-swap jumps.
        for facing in [Facing::Right, Facing::Left] {
            let hug_end = art::sample(
                &make_frame(State::Hug, facing, false, Stage::Clip, 2600.0),
                1.0,
            )
            .unwrap();
            let sit = art::sample(
                &make_frame(State::Sit, facing, false, Stage::Hold, 0.0),
                1.0,
            )
            .unwrap();
            let img_hug = render_mesh_at(&hug_end, 512, 0.25);
            let img_sit = render_mesh_at(&sit, 512, 0.25);
            let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
            for (a, b) in img_hug.iter().zip(&img_sit) {
                min_a += f64::from(a[3].min(b[3]));
                max_a += f64::from(a[3].max(b[3]));
            }
            let iou = min_a / max_a.max(1e-6);
            assert!(
                iou >= 0.999,
                "Hug@2600 {facing:?} did not settle cleanly into Sit: iou={iou:.5}"
            );
        }
    }

    #[test]
    fn play_player_blends_keep_fixed_tiles_ball_split_and_reduced_bell() {
        use crate::cat::art::Player;
        use crate::rig::puppet::MeshBuffer;

        let tiles = |pose: &Pose| -> Vec<(&'static str, usize)> {
            let mut v = Vec::new();
            pose.visit_drawn_tiles(|layer, tile| v.push((layer, tile)));
            v
        };

        for facing in [Facing::Right, Facing::Left] {
            let base = art::sample(
                &make_frame(State::Stand, facing, false, Stage::Hold, 0.0),
                1.0,
            )
            .unwrap();
            let base_tiles = tiles(&base);

            // Unified interruptions across entryBlend / exitBlend keep exact fixed tiles.
            let transitions = [
                (State::Stand, Stage::Hold, 0.0, State::Crouch, Stage::Clip),
                (State::Crouch, Stage::Clip, 420.0, State::Bat, Stage::Clip),
                (State::Sit, Stage::Hold, 0.0, State::Land, Stage::Clip),
                (State::Stand, Stage::Hold, 0.0, State::Startled, Stage::Clip),
                (State::Pounce, Stage::Clip, 480.0, State::Hug, Stage::Clip),
                (State::Hug, Stage::Clip, 1550.0, State::Sit, Stage::Clip),
                (State::Crouch, Stage::Hold, 0.0, State::Crouch, Stage::Exit),
            ];
            for (from_s, from_st, from_ms, to_s, to_st) in transitions {
                let mut player = Player::default();
                let p0 = player
                    .sample(&make_frame(from_s, facing, false, from_st, from_ms), 1.0)
                    .unwrap();
                assert_eq!(
                    tiles(&p0),
                    base_tiles,
                    "{from_s:?} {facing:?} tiles drifted"
                );
                for ms in [0.0, 20.0, 45.0, 90.0, 160.0] {
                    let p = player
                        .sample(&make_frame(to_s, facing, false, to_st, ms), 1.0)
                        .unwrap();
                    assert_eq!(
                        tiles(&p),
                        base_tiles,
                        "{from_s:?}->{to_s:?}@{ms} {facing:?} swapped tiles"
                    );
                }
            }

            // Hug emits a valid ball split_index while attached (< 1840 ms) and None after release.
            let mut buf = MeshBuffer::with_capacity(2048, 4096);
            for ms in [100.0, 250.0, 800.0, 1550.0, 1830.0] {
                let pose =
                    art::sample(&make_frame(State::Hug, facing, false, Stage::Clip, ms), 1.0)
                        .unwrap();
                assert!(pose.ball().is_some(), "Hug@{ms} {facing:?} missing ball()");
                buf.clear();
                let split = pose
                    .deform(None, &mut buf)
                    .expect("Hug attached must emit ball split_index");
                assert!(
                    split > 0 && split < buf.indices.len(),
                    "Hug@{ms} {facing:?} split {split} out of 0..{}",
                    buf.indices.len()
                );
            }
            let released = art::sample(
                &make_frame(State::Hug, facing, false, Stage::Clip, 1860.0),
                1.0,
            )
            .unwrap();
            assert!(released.ball().is_none());
            buf.clear();
            assert!(released.deform(None, &mut buf).is_none());

            // Reduced Motion keeps the collar bell strictly upright across all six play states.
            let timing = CatTiming::default();
            for state in [
                State::Crouch,
                State::Bat,
                State::Pounce,
                State::Hug,
                State::Land,
                State::Startled,
            ] {
                let dur = timing.clip(state).duration[1];
                for frac in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let ms = dur as f64 * frac;
                    let pose = art::sample(&make_frame(state, facing, true, Stage::Clip, ms), 1.0)
                        .unwrap();
                    let body = pose.puppet.as_ref().expect("unified puppet body");
                    assert_eq!(
                        body.world_angle[BELL], 0.0,
                        "RM {state:?}@{ms} {facing:?} tilted bell"
                    );
                }
            }
        }
    }

    /// Counts 8-connected components with area >= `min_px` in an alpha >= 0.1 silhouette mask.
    fn count_silhouette_islands(
        img: &[[f32; 4]],
        side: usize,
        min_px: usize,
    ) -> (usize, Vec<usize>) {
        let mut visited = vec![false; side * side];
        let mut stack = Vec::new();
        let mut sizes = Vec::new();
        for start in 0..side * side {
            if visited[start] || img[start][3] < 0.1 {
                continue;
            }
            visited[start] = true;
            stack.push(start);
            let mut count = 0usize;
            while let Some(idx) = stack.pop() {
                count += 1;
                let x = (idx % side) as isize;
                let y = (idx / side) as isize;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x + dx;
                        let ny = y + dy;
                        if nx < 0 || ny < 0 || nx >= side as isize || ny >= side as isize {
                            continue;
                        }
                        let nidx = ny as usize * side + nx as usize;
                        if !visited[nidx] && img[nidx][3] >= 0.1 {
                            visited[nidx] = true;
                            stack.push(nidx);
                        }
                    }
                }
            }
            if count >= min_px {
                sizes.push(count);
            }
        }
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        (sizes.len(), sizes)
    }

    /// Counts pixels at `0.25 pt/px` where the `cat-roll-fold` dark hollow tile is visible
    /// (`alpha >= 0.1` after compositing later foreground cat layers) outside the grasped
    /// snowball's nominal `8.0 pt` radius disk.
    fn count_visible_hollow_pixels(pose: &Pose, pixels: &[u8], fold_tile: usize) -> usize {
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::cat::art::{ATLAS_SIZE, TILES};
        use crate::rig::puppet::MeshBuffer;

        const NOMINAL_BALL_RADIUS_PT: f32 = 8.0;
        let side = 512usize;
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
        let [fl, ft, fw, fh] = TILES[fold_tile];

        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        pose.deform_with_tiles(None, TILES, &mut buf);

        let is_fold_uv = |uv: [f32; 2]| -> bool {
            uv[0] >= fl - 1e-3
                && uv[0] <= fl + fw + 1e-3
                && uv[1] >= ft - 1e-3
                && uv[1] <= ft + fh + 1e-3
        };

        // Fast path: if no triangle samples `cat-roll-fold`, zero hollow pixels can be drawn.
        let mut has_fold = false;
        for tri in buf.indices.chunks_exact(3) {
            let v0 = buf.vertices[tri[0] as usize];
            if v0.feather <= 0.5 && v0.opacity > 0.0 && is_fold_uv(v0.atlas) {
                has_fold = true;
                break;
            }
        }
        if !has_fold {
            return 0;
        }

        let edge_fn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };

        let mut hollow_vis = vec![0.0f32; side * side];
        let mut seen_fold = false;
        for tri in buf.indices.chunks_exact(3) {
            let v0 = buf.vertices[tri[0] as usize];
            if v0.feather > 0.5 || v0.opacity <= 0.0 {
                continue;
            }
            let tri_is_fold = is_fold_uv(v0.atlas);
            if tri_is_fold {
                seen_fold = true;
            } else if !seen_fold {
                continue;
            }
            let mut v1 = buf.vertices[tri[1] as usize];
            let mut v2 = buf.vertices[tri[2] as usize];
            let mut area = edge_fn(v0.world, v1.world, v2.world);
            if area.abs() < 1e-5 {
                continue;
            }
            if area < 0.0 {
                std::mem::swap(&mut v1, &mut v2);
                area = -area;
            }
            let inv_area = 1.0 / area;
            let p0 = v0.world;
            let p1 = v1.world;
            let p2 = v2.world;
            let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                .clamp(0, side as isize) as usize;
            let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                .clamp(0, side as isize) as usize;
            let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                .clamp(0, side as isize) as usize;
            let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                .clamp(0, side as isize) as usize;
            for j in j0..j1 {
                let wy = (j as f32 + 0.5 - half) * pt_per_px;
                for i in i0..i1 {
                    let wx = (i as f32 + 0.5 - half) * pt_per_px;
                    let p = [wx, wy];
                    let w0 = edge_fn(p1, p2, p);
                    if w0 < -1e-4 {
                        continue;
                    }
                    let w1 = edge_fn(p2, p0, p);
                    if w1 < -1e-4 {
                        continue;
                    }
                    let w2 = edge_fn(p0, p1, p);
                    if w2 < -1e-4 {
                        continue;
                    }
                    let b0 = w0 * inv_area;
                    let b1 = w1 * inv_area;
                    let b2 = w2 * inv_area;
                    let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                    let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                    if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                        continue;
                    }
                    let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                    let alpha = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                    if alpha <= 0.0 {
                        continue;
                    }
                    let idx = j * side + i;
                    if tri_is_fold {
                        hollow_vis[idx] = alpha + hollow_vis[idx] * (1.0 - alpha);
                    } else if hollow_vis[idx] > 0.0 {
                        hollow_vis[idx] *= 1.0 - alpha;
                    }
                }
            }
        }

        let ball = pose.ball().map(|(pt, _)| pt);
        let mut count = 0usize;
        for j in 0..side {
            let wy = (j as f32 + 0.5 - half) * pt_per_px;
            for i in 0..side {
                let idx = j * side + i;
                if hollow_vis[idx] < 0.1 {
                    continue;
                }
                if let Some(bc) = ball {
                    let wx = (i as f32 + 0.5 - half) * pt_per_px;
                    if (wx - bc[0]).hypot(wy - bc[1]) <= NOMINAL_BALL_RADIUS_PT {
                        continue;
                    }
                }
                count += 1;
            }
        }
        count
    }

    #[test]
    fn hug_dark_hollow_never_shows_outside_ball() {
        use std::io::Cursor;

        let bytes = include_bytes!("../../../../../../assets/art/Cat-ginger.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);

        // Resolve the `cat-roll-fold` atlas tile index directly from `hug-fold`'s bound mesh.
        let mut fold_tile = None;
        let sample_pose = art::sample(
            &make_frame(State::Hug, Facing::Right, false, Stage::Clip, 0.0),
            1.0,
        )
        .unwrap();
        sample_pose.visit_drawn_tiles(|layer, tile| {
            if layer == "puppet:hug-fold" {
                fold_tile = Some(tile);
            }
        });
        let fold_tile = fold_tile.expect("puppet:hug-fold layer present");

        let timing = CatTiming::default();
        let step = 1000.0 / 30.0;
        let mut worst = (0usize, String::new());
        let mut entry_peak = 0usize;
        let mut hold_peak = 0usize;
        let mut exit_peak = 0usize;

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let dur = timing.clip(State::Hug).duration[reduced as usize];
                let steps = (dur * 30).div_ceil(1000);
                for i in 0..=steps {
                    let ms = (i as f64 * step).min(dur as f64);
                    let pose = art::sample(
                        &make_frame(State::Hug, facing, reduced, Stage::Clip, ms),
                        1.0,
                    )
                    .unwrap();
                    let px = count_visible_hollow_pixels(&pose, &pixels, fold_tile);
                    if !reduced {
                        if ms < 420.0 {
                            entry_peak = entry_peak.max(px);
                        } else if ms <= 1650.0 {
                            hold_peak = hold_peak.max(px);
                        } else {
                            exit_peak = exit_peak.max(px);
                        }
                    }
                    if px > worst.0 {
                        worst = (px, format!("{facing:?} reduced={reduced} ms={ms:.1}"));
                    }
                }
            }
        }
        println!(
            "hug visible dark hollow px outside r=8 ball (0.25 pt/px): entry_peak={entry_peak} hold_peak={hold_peak} exit_peak={exit_peak} worst={} ({})",
            worst.0, worst.1
        );
        // Zero-area collapse guarantees 0 rasterized pixels outside ball coverage; allow 0 px.
        assert_eq!(
            worst.0, 0,
            "dark belly hollow exposed outside ball: {} px at {}",
            worst.0, worst.1
        );
    }

    #[test]
    fn hug_and_joins_silhouette_is_one_connected_component() {
        use crate::cat::art::Player;

        let timing = CatTiming::default();
        let step = 1000.0 / 30.0;
        let side = 512usize;
        let pt_per_px = 0.25f32;
        let min_px = 4usize;

        let mut max_islands = 1usize;
        let mut worst_label = String::new();
        let mut failures = Vec::new();

        let mut check_pose = |label: String, pose: &Pose| {
            let img = render_mesh_at(pose, side, pt_per_px);
            let (n, sizes) = count_silhouette_islands(&img, side, min_px);
            if n > max_islands {
                max_islands = n;
                worst_label = format!("{label} sizes={sizes:?}");
            }
            if n != 1 {
                failures.push(format!("{label}: {n} components {sizes:?}"));
            }
        };

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let motion = if reduced { "reduced" } else { "normal" };
                let dur = timing.clip(State::Hug).duration[reduced as usize];
                let steps = (dur * 30).div_ceil(1000);
                for i in 0..=steps {
                    let ms = (i as f64 * step).min(dur as f64);
                    let pose = art::sample(
                        &make_frame(State::Hug, facing, reduced, Stage::Clip, ms),
                        1.0,
                    )
                    .unwrap();
                    check_pose(format!("{facing:?} {motion} Hug@{ms:.1}"), &pose);
                }

                // Joins: Pounce -> Hug, Hug -> Sit (normal end + mid-hold + mid-exit),
                // Hug -> Carried, Hug -> Startled, Hug -> Land.
                let joins: &[(&str, State, f64, State)] = &[
                    ("Pounce@480->Hug", State::Pounce, 480.0, State::Hug),
                    ("Hug@2600->Sit", State::Hug, 2600.0, State::Sit),
                    ("Hug@1550->Sit", State::Hug, 1550.0, State::Sit),
                    ("Hug@2200->Sit", State::Hug, 2200.0, State::Sit),
                    ("Hug@1550->Carried", State::Hug, 1550.0, State::Carried),
                    ("Hug@1550->Startled", State::Hug, 1550.0, State::Startled),
                    ("Hug@1550->Land", State::Hug, 1550.0, State::Land),
                ];
                for &(tag, from_state, from_ms, to_state) in joins {
                    if reduced && matches!(from_state, State::Pounce | State::Hug) {
                        continue;
                    }
                    let mut player = Player::default();
                    let p0 = player
                        .sample(
                            &make_frame(from_state, facing, reduced, Stage::Clip, from_ms),
                            1.0,
                        )
                        .unwrap();
                    check_pose(format!("{facing:?} {motion} {tag} src"), &p0);
                    let to_dur = timing.clip(to_state).duration[reduced as usize].min(240);
                    let to_steps = (to_dur * 30).div_ceil(1000).max(6);
                    for i in 0..=to_steps {
                        let ms = i as f64 * step;
                        let pose = player
                            .sample(&make_frame(to_state, facing, reduced, Stage::Clip, ms), 1.0)
                            .unwrap();
                        check_pose(format!("{facing:?} {motion} {tag}@{ms:.1}"), &pose);
                    }
                }
            }
        }
        println!("hug silhouette max connected components: {max_islands} ({worst_label})");
        assert!(
            failures.is_empty(),
            "Hug silhouette fragmented into multiple components ({} failing frames):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn hug_hold_deform_zero_allocs_and_reports_timing() {
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::rig::puppet::MeshBuffer;
        use std::time::Instant;

        let pose = art::sample(
            &make_frame(State::Hug, Facing::Right, false, Stage::Clip, 1550.0),
            1.0,
        )
        .unwrap();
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
        let us = start.elapsed().as_secs_f64() * 1e6 / iters as f64;
        assert_eq!(buf.vertices.capacity(), cap_v);
        assert_eq!(buf.indices.capacity(), cap_i);
        println!("hug@1550 deform: {n_verts} verts, {n_tris} tris, {us:.2} us/frame");
    }

    /// Computes upper-silhouette convexity deficit (max drop below the upper convex hull)
    /// and local spike prominence above a ±`half_w_pt` chord along `h(sx) = -y_top(sx)`.
    fn measure_upper_contour_spike(
        img: &[[f32; 4]],
        side: usize,
        pt_per_px: f32,
        sign: f32,
        sx_lo: f32,
        sx_hi: f32,
        half_w_pt: f32,
    ) -> (f32, f32) {
        let half = side as f32 * 0.5;
        let inv = 1.0 / pt_per_px;
        let mut pts: Vec<[f32; 2]> = Vec::new();
        let steps = ((sx_hi - sx_lo) * inv).floor() as isize;
        if steps < 8 {
            return (0.0, 0.0);
        }
        for k in 0..=steps {
            let sx = sx_lo + k as f32 * pt_per_px;
            let wx = sx * sign;
            let i = (wx * inv + half).floor() as isize;
            if !(0..side as isize).contains(&i) {
                continue;
            }
            let ix = i as usize;
            for j in 0..side {
                if img[j * side + ix][3] >= 0.5 {
                    let wy = (j as f32 + 0.5 - half) * pt_per_px;
                    pts.push([sx, -wy]);
                    break;
                }
            }
        }
        if pts.len() < 8 {
            return (0.0, 0.0);
        }
        // Build the upper convex hull (monotone chain from left to right; keep clockwise turns).
        let mut hull: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
        for &p in &pts {
            while hull.len() >= 2 {
                let a = hull[hull.len() - 2];
                let b = hull[hull.len() - 1];
                let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
                if cross >= 0.0 {
                    hull.pop();
                } else {
                    break;
                }
            }
            hull.push(p);
        }
        // Max vertical deficit below the upper convex hull.
        let mut max_deficit = 0.0f32;
        let mut hi = 0usize;
        for &[sx, h] in &pts {
            while hi + 1 < hull.len() && hull[hi + 1][0] < sx {
                hi += 1;
            }
            if hi + 1 < hull.len() {
                let a = hull[hi];
                let b = hull[hi + 1];
                let t = ((sx - a[0]) / (b[0] - a[0]).max(1e-6)).clamp(0.0, 1.0);
                let uh = a[1] + (b[1] - a[1]) * t;
                max_deficit = max_deficit.max(uh - h);
            }
        }
        // Local spike prominence above the ±half_w_pt chord (catches narrow triangular fins).
        let w_px = (half_w_pt * inv).round() as usize;
        let mut max_spike = 0.0f32;
        if pts.len() > 2 * w_px {
            for idx in w_px..(pts.len() - w_px) {
                let l = pts[idx - w_px];
                let c = pts[idx];
                let r = pts[idx + w_px];
                if (r[0] - l[0]) <= 2.0 * half_w_pt + 1.0 {
                    let chord = 0.5 * (l[1] + r[1]);
                    max_spike = max_spike.max(c[1] - chord);
                }
            }
        }
        (max_deficit, max_spike)
    }

    #[test]
    fn hug_back_contour_stays_smooth_convex_without_local_spike() {
        use crate::cat::art::Player;
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::cat::art::{ATLAS_SIZE, TILES};
        use crate::rig::puppet::MeshBuffer;
        use std::io::Cursor;

        let bytes = include_bytes!("../../../../../../assets/art/Cat-ginger.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();

        let names: Vec<String> = {
            let v: serde_json::Value =
                serde_json::from_str(include_str!("../../../../../../assets/art/cat-parts.json"))
                    .unwrap();
            v["atlas"]["tileOrder"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect()
        };
        let is_torso_tile = |ti: usize| -> bool {
            matches!(
                names[ti].as_str(),
                "cat-hips"
                    | "cat-left-hips"
                    | "cat-chest"
                    | "cat-left-chest"
                    | "cat-haunch"
                    | "cat-left-haunch"
                    | "cat-sit-chest"
                    | "cat-roll-back"
            )
        };

        let side = 512usize;
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
        let edge_fn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };

        let render_torso = |pose: &Pose| -> Vec<[f32; 4]> {
            let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
            pose.deform_with_tiles(None, TILES, &mut buf);
            let mut out = vec![[0.0f32; 4]; side * side];
            let find_tile = |u0: [f32; 2], u1: [f32; 2], u2: [f32; 2]| -> usize {
                let cx = (u0[0] + u1[0] + u2[0]) / 3.0;
                let cy = (u0[1] + u1[1] + u2[1]) / 3.0;
                for (ti, &[l, t, w, h]) in TILES.iter().enumerate() {
                    if cx >= l - 0.1 && cx <= l + w + 0.1 && cy >= t - 0.1 && cy <= t + h + 0.1 {
                        return ti;
                    }
                }
                usize::MAX
            };
            for tri in buf.indices.chunks_exact(3) {
                let v0 = buf.vertices[tri[0] as usize];
                if v0.feather > 0.5 || v0.opacity < 0.5 {
                    continue;
                }
                let mut v1 = buf.vertices[tri[1] as usize];
                let mut v2 = buf.vertices[tri[2] as usize];
                let ti = find_tile(v0.atlas, v1.atlas, v2.atlas);
                if ti == usize::MAX || !is_torso_tile(ti) {
                    continue;
                }
                let mut area = edge_fn(v0.world, v1.world, v2.world);
                if area.abs() < 1e-5 {
                    continue;
                }
                if area < 0.0 {
                    std::mem::swap(&mut v1, &mut v2);
                    area = -area;
                }
                let inv_area = 1.0 / area;
                let p0 = v0.world;
                let p1 = v1.world;
                let p2 = v2.world;
                let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                for j in j0..j1 {
                    let wy = (j as f32 + 0.5 - half) * pt_per_px;
                    for i in i0..i1 {
                        let wx = (i as f32 + 0.5 - half) * pt_per_px;
                        let p = [wx, wy];
                        let w0 = edge_fn(p1, p2, p);
                        if w0 < -1e-4 {
                            continue;
                        }
                        let w1 = edge_fn(p2, p0, p);
                        if w1 < -1e-4 {
                            continue;
                        }
                        let w2 = edge_fn(p0, p1, p);
                        if w2 < -1e-4 {
                            continue;
                        }
                        let b0 = w0 * inv_area;
                        let b1 = w1 * inv_area;
                        let b2 = w2 * inv_area;
                        let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                        let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                        if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                            continue;
                        }
                        let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                        let a = f32::from(pixels[k + 3]) / 255.0 * v0.opacity;
                        if a > 0.0 {
                            let d = &mut out[j * side + i];
                            d[3] = a + d[3] * (1.0 - a);
                        }
                    }
                }
            }
            out
        };

        // Smooth convex cat back (radius ~20..30 pt) has hull concavity <= 1.25 pt and
        // ±4 pt chord spike <= 1.50 pt; a triangular fin/ear spike produces > 4-6 pt deficit.
        const MAX_HULL_DEFICIT_PT: f32 = 1.50;
        const MAX_CHORD_SPIKE_PT: f32 = 1.60;

        let timing = CatTiming::default();
        let step = 1000.0 / 60.0;
        let mut worst_torso_def = (0.0f32, String::new());
        let mut worst_torso_spk = (0.0f32, String::new());
        let mut worst_full_def = (0.0f32, String::new());
        let mut worst_full_spk = (0.0f32, String::new());
        let mut failures = Vec::new();

        let mut check = |label: String, pose: &Pose, check_full: bool| {
            let b = pose.puppet.unwrap();
            let s = pose.facing.sign() as f32;
            let sx_tail = b.world_pivot[TAIL_1][0] * s;
            let sx_head = b.world_pivot[HEAD][0] * s;
            let sx_neck = b.world_pivot[NECK][0] * s;
            // Span between tail root and back of head/neck (excluding raised tail tip and ears).
            let sx_lo = (sx_tail + 2.0).max(-24.0);
            let sx_hi = (sx_head - 12.5).min(sx_neck - 1.0);
            if sx_hi - sx_lo < 8.0 {
                return;
            }
            let torso_img = render_torso(pose);
            let (td, ts) =
                measure_upper_contour_spike(&torso_img, side, pt_per_px, s, sx_lo, sx_hi, 4.0);
            if td > worst_torso_def.0 {
                worst_torso_def = (td, label.clone());
            }
            if ts > worst_torso_spk.0 {
                worst_torso_spk = (ts, label.clone());
            }
            if td > MAX_HULL_DEFICIT_PT || ts > MAX_CHORD_SPIKE_PT {
                failures.push(format!(
                    "{label} [torso]: hull_deficit={td:.2}pt (<= {MAX_HULL_DEFICIT_PT:.2}) chord_spike={ts:.2}pt (<= {MAX_CHORD_SPIKE_PT:.2})"
                ));
            }
            if check_full {
                let full_img = render_mesh_at(pose, side, pt_per_px);
                let (fd, fs) =
                    measure_upper_contour_spike(&full_img, side, pt_per_px, s, sx_lo, sx_hi, 4.0);
                if fd > worst_full_def.0 {
                    worst_full_def = (fd, label.clone());
                }
                if fs > worst_full_spk.0 {
                    worst_full_spk = (fs, label.clone());
                }
                if fd > MAX_HULL_DEFICIT_PT || fs > MAX_CHORD_SPIKE_PT {
                    failures.push(format!(
                        "{label} [full]: hull_deficit={fd:.2}pt (<= {MAX_HULL_DEFICIT_PT:.2}) chord_spike={fs:.2}pt (<= {MAX_CHORD_SPIKE_PT:.2})"
                    ));
                }
            }
        };

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let motion = if reduced { "reduced" } else { "normal" };
                let dur = timing.clip(State::Hug).duration[reduced as usize];
                let steps = (dur * 60).div_ceil(1000);
                for i in 0..=steps {
                    let ms = (i as f64 * step).min(dur as f64);
                    let pose = art::sample(
                        &make_frame(State::Hug, facing, reduced, Stage::Clip, ms),
                        1.0,
                    )
                    .unwrap();
                    // Check full silhouette during entry back-roll (before supine paws rise
                    // above the belly) and reduced-motion coil; torso contour over the whole clip.
                    let check_full = reduced || ms <= 280.0;
                    check(
                        format!("{facing:?} {motion} Hug@{ms:.1}"),
                        &pose,
                        check_full,
                    );
                }

                // Pounce -> Hug join via Player (both facings, both reduced-motion modes).
                let mut player = Player::default();
                let src_ms = if reduced { 0.0 } else { 480.0 };
                let p0 = player
                    .sample(
                        &make_frame(State::Pounce, facing, reduced, Stage::Clip, src_ms),
                        1.0,
                    )
                    .unwrap();
                check(format!("{facing:?} {motion} Pounce->Hug src"), &p0, true);
                let join_dur = dur.min(300);
                let join_steps = (join_dur * 60).div_ceil(1000);
                for i in 0..=join_steps {
                    let ms = (i as f64 * step).min(join_dur as f64);
                    let pose = player
                        .sample(
                            &make_frame(State::Hug, facing, reduced, Stage::Clip, ms),
                            1.0,
                        )
                        .unwrap();
                    check(
                        format!("{facing:?} {motion} Pounce->Hug@{ms:.1}"),
                        &pose,
                        reduced || ms <= 280.0,
                    );
                }
            }
        }
        println!(
            "back contour worst: torso(deficit={:.2}pt @ {}, spike={:.2}pt @ {}) full_entry(deficit={:.2}pt @ {}, spike={:.2}pt @ {})",
            worst_torso_def.0,
            worst_torso_def.1,
            worst_torso_spk.0,
            worst_torso_spk.1,
            worst_full_def.0,
            worst_full_def.1,
            worst_full_spk.0,
            worst_full_spk.1
        );
        assert!(
            failures.is_empty(),
            "Upper back contour has local spike(s) ({} failing frames):\n{}",
            failures.len(),
            failures
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn hug_and_joins_keep_all_paws_rigid_within_rest_area_bounds() {
        use crate::cat::art::Player;
        use crate::cat::art::TILES;
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::rig::puppet::MeshBuffer;

        let names: Vec<String> = {
            let v: serde_json::Value =
                serde_json::from_str(include_str!("../../../../../../assets/art/cat-parts.json"))
                    .unwrap();
            v["atlas"]["tileOrder"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect()
        };
        let is_paw_tile = |ti: usize| -> bool {
            matches!(
                names[ti].as_str(),
                "cat-fore-near-paw"
                    | "cat-fore-far-paw"
                    | "cat-pad-near"
                    | "cat-pad-far"
                    | "cat-roll-raised"
            )
        };
        let tri_area = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
            0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
        };
        let find_tile = |u0: [f32; 2], u1: [f32; 2], u2: [f32; 2]| -> usize {
            let cx = (u0[0] + u1[0] + u2[0]) / 3.0;
            let cy = (u0[1] + u1[1] + u2[1]) / 3.0;
            for (ti, &[l, t, w, h]) in TILES.iter().enumerate() {
                if cx >= l - 0.1 && cx <= l + w + 0.1 && cy >= t - 0.1 && cy <= t + h + 0.1 {
                    return ti;
                }
            }
            usize::MAX
        };
        let paw_runs = |pose: &Pose| -> Vec<(usize, f32)> {
            let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
            pose.deform_with_tiles(None, TILES, &mut buf);
            let mut runs: Vec<(usize, f32)> = Vec::new();
            let mut cur_tile = usize::MAX;
            for tri in buf.indices.chunks_exact(3) {
                let v0 = buf.vertices[tri[0] as usize];
                if v0.feather > 0.5 || v0.opacity <= 0.0 {
                    continue;
                }
                let v1 = buf.vertices[tri[1] as usize];
                let v2 = buf.vertices[tri[2] as usize];
                let ti = find_tile(v0.atlas, v1.atlas, v2.atlas);
                if ti != cur_tile {
                    cur_tile = ti;
                    if ti != usize::MAX && is_paw_tile(ti) {
                        runs.push((ti, 0.0));
                    }
                }
                if ti != usize::MAX && is_paw_tile(ti) {
                    runs.last_mut().unwrap().1 += tri_area(v0.world, v1.world, v2.world);
                }
            }
            runs
        };

        // Measure exact rest mesh area per paw tile from Stand and Hug@1550.
        let mut rest_area = std::collections::BTreeMap::<usize, f32>::new();
        for pose in [
            art::sample(
                &make_frame(State::Stand, Facing::Right, false, Stage::Hold, 0.0),
                1.0,
            )
            .unwrap(),
            art::sample(
                &make_frame(State::Hug, Facing::Right, false, Stage::Clip, 1550.0),
                1.0,
            )
            .unwrap(),
        ] {
            for (ti, area) in paw_runs(&pose) {
                if area > 1.0 {
                    rest_area.entry(ti).or_insert(area);
                }
            }
        }
        assert_eq!(
            rest_area.len(),
            4,
            "expected all 4 active paw tiles in rest map"
        );

        const MIN_RATIO: f32 = 0.85;
        const MAX_RATIO: f32 = 1.15;
        let timing = CatTiming::default();
        let step = 1000.0 / 30.0;
        let mut min_seen = (f32::INFINITY, String::new());
        let mut max_seen = (0.0f32, String::new());
        let mut failures = Vec::new();

        let mut check = |label: String, pose: &Pose| {
            let runs = paw_runs(pose);
            for (idx, (ti, area)) in runs.into_iter().enumerate() {
                // Collapsed zero-area paws (e.g. hidden hind-far-paw in Sit/Crouch) are skipped.
                if area < 1e-3 {
                    continue;
                }
                let ratio = area / rest_area[&ti];
                let tag = format!("{label} paw#{idx}({})", names[ti]);
                if ratio < min_seen.0 {
                    min_seen = (ratio, tag.clone());
                }
                if ratio > max_seen.0 {
                    max_seen = (ratio, tag.clone());
                }
                if !(MIN_RATIO..=MAX_RATIO).contains(&ratio) {
                    failures.push(format!(
                        "{tag}: area_ratio={ratio:.3} not in [{MIN_RATIO}, {MAX_RATIO}]"
                    ));
                }
            }
        };

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let motion = if reduced { "reduced" } else { "normal" };
                let dur = timing.clip(State::Hug).duration[reduced as usize];
                let steps = (dur * 30).div_ceil(1000);
                for i in 0..=steps {
                    let ms = (i as f64 * step).min(dur as f64);
                    let pose = art::sample(
                        &make_frame(State::Hug, facing, reduced, Stage::Clip, ms),
                        1.0,
                    )
                    .unwrap();
                    check(format!("{facing:?} {motion} Hug@{ms:.1}"), &pose);
                }

                let joins: &[(&str, State, f64, State)] = &[
                    ("Pounce@480->Hug", State::Pounce, 480.0, State::Hug),
                    ("Hug@2600->Sit", State::Hug, 2600.0, State::Sit),
                    ("Hug@1550->Sit", State::Hug, 1550.0, State::Sit),
                    ("Hug@2200->Sit", State::Hug, 2200.0, State::Sit),
                    ("Hug@1550->Carried", State::Hug, 1550.0, State::Carried),
                    ("Hug@1550->Startled", State::Hug, 1550.0, State::Startled),
                    ("Hug@1550->Land", State::Hug, 1550.0, State::Land),
                ];
                for &(tag, from_state, from_ms, to_state) in joins {
                    if reduced && matches!(from_state, State::Pounce | State::Hug) {
                        continue;
                    }
                    let mut player = Player::default();
                    let p0 = player
                        .sample(
                            &make_frame(from_state, facing, reduced, Stage::Clip, from_ms),
                            1.0,
                        )
                        .unwrap();
                    check(format!("{facing:?} {motion} {tag} src"), &p0);
                    let to_dur = timing.clip(to_state).duration[reduced as usize].min(240);
                    let to_steps = (to_dur * 30).div_ceil(1000).max(6);
                    for i in 0..=to_steps {
                        let ms = i as f64 * step;
                        let pose = player
                            .sample(&make_frame(to_state, facing, reduced, Stage::Clip, ms), 1.0)
                            .unwrap();
                        // After `Carried`'s entryBlend completes (`hug == 0`), `held.rs`
                        // un-collapses the occluded `hind-far-paw` behind the torso; guard
                        // the entire Hug join blend and every non-Carried post-join frame.
                        if to_state == State::Carried && pose.puppet.is_some_and(|b| b.hug == 0.0) {
                            continue;
                        }
                        check(format!("{facing:?} {motion} {tag}@{ms:.1}"), &pose);
                    }
                }
            }
        }
        println!(
            "hug paw area ratio range: min={:.3} ({}) max={:.3} ({})",
            min_seen.0, min_seen.1, max_seen.0, max_seen.1
        );
        assert!(
            failures.is_empty(),
            "Paw rigidity violated ({} failing paw samples):\n{}",
            failures.len(),
            failures
                .iter()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        );
    }

    #[test]
    fn hug_exit_neck_and_bib_stay_tucked_under_head_and_collar() {
        use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
        use crate::cat::art::{ATLAS_SIZE, TILES};
        use crate::rig::puppet::MeshBuffer;
        use std::io::Cursor;

        let bytes = include_bytes!("../../../../../../assets/art/Cat-ginger.png");
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();

        let names: Vec<String> = {
            let v: serde_json::Value =
                serde_json::from_str(include_str!("../../../../../../assets/art/cat-parts.json"))
                    .unwrap();
            v["atlas"]["tileOrder"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect()
        };
        let is_neck_or_bib = |ti: usize| -> bool {
            matches!(
                names[ti].as_str(),
                "cat-neck" | "cat-left-neck" | "cat-sit-neck" | "cat-sit-chest"
            )
        };

        let side = 512usize;
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
        let edge_fn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };

        let count_cheek_spill = |pose: &Pose| -> (usize, usize) {
            let b = pose.puppet.unwrap();
            let s = pose.facing.sign() as f32;
            let hy = b.world_pivot[HEAD][1];

            let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
            pose.deform_with_tiles(None, TILES, &mut buf);
            let mut owner = vec![usize::MAX; side * side];
            let find_tile = |u0: [f32; 2], u1: [f32; 2], u2: [f32; 2]| -> usize {
                let cx = (u0[0] + u1[0] + u2[0]) / 3.0;
                let cy = (u0[1] + u1[1] + u2[1]) / 3.0;
                for (ti, &[l, t, w, h]) in TILES.iter().enumerate() {
                    if cx >= l - 0.1 && cx <= l + w + 0.1 && cy >= t - 0.1 && cy <= t + h + 0.1 {
                        return ti;
                    }
                }
                usize::MAX
            };
            for tri in buf.indices.chunks_exact(3) {
                let v0 = buf.vertices[tri[0] as usize];
                if v0.feather > 0.5 || v0.opacity < 0.5 {
                    continue;
                }
                let mut v1 = buf.vertices[tri[1] as usize];
                let mut v2 = buf.vertices[tri[2] as usize];
                let ti = find_tile(v0.atlas, v1.atlas, v2.atlas);
                let mut area = edge_fn(v0.world, v1.world, v2.world);
                if area.abs() < 1e-5 {
                    continue;
                }
                if area < 0.0 {
                    std::mem::swap(&mut v1, &mut v2);
                    area = -area;
                }
                let inv_area = 1.0 / area;
                let p0 = v0.world;
                let p1 = v1.world;
                let p2 = v2.world;
                let i0 = ((p0[0].min(p1[0]).min(p2[0]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let i1 = ((p0[0].max(p1[0]).max(p2[0]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                let j0 = ((p0[1].min(p1[1]).min(p2[1]) * inv_scale + half).floor() as isize)
                    .clamp(0, side as isize) as usize;
                let j1 = ((p0[1].max(p1[1]).max(p2[1]) * inv_scale + half).ceil() as isize)
                    .clamp(0, side as isize) as usize;
                for j in j0..j1 {
                    let wy = (j as f32 + 0.5 - half) * pt_per_px;
                    for i in i0..i1 {
                        let wx = (i as f32 + 0.5 - half) * pt_per_px;
                        let p = [wx, wy];
                        let w0 = edge_fn(p1, p2, p);
                        if w0 < -1e-4 {
                            continue;
                        }
                        let w1 = edge_fn(p2, p0, p);
                        if w1 < -1e-4 {
                            continue;
                        }
                        let w2 = edge_fn(p0, p1, p);
                        if w2 < -1e-4 {
                            continue;
                        }
                        let b0 = w0 * inv_area;
                        let b1 = w1 * inv_area;
                        let b2 = w2 * inv_area;
                        let au = (b0 * v0.atlas[0] + b1 * v1.atlas[0] + b2 * v2.atlas[0]) * 3.0;
                        let av = (b0 * v0.atlas[1] + b1 * v1.atlas[1] + b2 * v2.atlas[1]) * 3.0;
                        if au < 0.0 || av < 0.0 || au >= atlas_w || av >= atlas_h {
                            continue;
                        }
                        let k = 4 * (av as usize * ATLAS_SIZE[0] + au as usize);
                        if pixels[k + 3] >= 128 {
                            owner[j * side + i] = ti;
                        }
                    }
                }
            }
            // Find the back-cheek boundary of the painted head skull (`sx_cheek`), then count
            // visible neck/bib pixels spilling behind or above the back cheek (`sx < sx_cheek`
            // or above the collar line behind the head center).
            let mut skull_min_sx = f32::INFINITY;
            for j in 0..side {
                for i in 0..side {
                    let ti = owner[j * side + i];
                    if ti != usize::MAX && names[ti] == "cat-puppet-skull" {
                        let sx = (i as f32 + 0.5 - half) * pt_per_px * s;
                        skull_min_sx = skull_min_sx.min(sx);
                    }
                }
            }
            let mut neck_px = 0usize;
            let mut bib_px = 0usize;
            for j in 0..side {
                let wy = (j as f32 + 0.5 - half) * pt_per_px;
                if wy > hy + 3.0 || wy < hy - 16.0 {
                    continue;
                }
                for i in 0..side {
                    let sx = (i as f32 + 0.5 - half) * pt_per_px * s;
                    if sx >= skull_min_sx {
                        continue;
                    }
                    let ti = owner[j * side + i];
                    if ti != usize::MAX && is_neck_or_bib(ti) {
                        if names[ti] == "cat-sit-chest" {
                            bib_px += 1;
                        } else {
                            neck_px += 1;
                        }
                    }
                }
            }
            (neck_px, bib_px)
        };

        let mut worst = (0usize, String::new());
        let mut failures = Vec::new();
        for facing in [Facing::Right, Facing::Left] {
            // Confirm rest Sit itself has 0 cheek spill.
            let sit_pose = art::sample(
                &make_frame(State::Sit, facing, false, Stage::Hold, 0.0),
                1.0,
            )
            .unwrap();
            let (sn, sb) = count_cheek_spill(&sit_pose);
            assert_eq!(
                sn + sb,
                0,
                "Sit {facing:?} baseline spill neck={sn} bib={sb}"
            );

            // Normal Hug exit (1840..=2600 ms): `neck` must NEVER spill behind the back cheek
            // at any frame, and once upright (`ms >= 2350`), the white belly/chest (`bib`) has
            // rolled cleanly under the chin with zero behind-cheek spill.
            for i in 0..=24 {
                let ms = 1840.0 + i as f64 * (760.0 / 24.0);
                let pose =
                    art::sample(&make_frame(State::Hug, facing, false, Stage::Clip, ms), 1.0)
                        .unwrap();
                let (neck_px, bib_px) = count_cheek_spill(&pose);
                let check_bib = if ms >= 2350.0 { bib_px } else { 0 };
                let tot = neck_px + check_bib;
                if tot > worst.0 {
                    worst = (
                        tot,
                        format!("{facing:?} Hug@{ms:.1} (neck={neck_px} bib={check_bib})"),
                    );
                }
                if tot > 0 {
                    failures.push(format!(
                        "{facing:?} Hug@{ms:.1}: neck={neck_px}px bib={check_bib}px"
                    ));
                }
            }
        }
        println!(
            "hug exit behind-cheek neck/bib spill worst: {} px ({})",
            worst.0, worst.1
        );
        assert!(
            failures.is_empty(),
            "Neck/bib fur spilled behind cheek ({} frames):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
}
