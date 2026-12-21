//! Continuous airborne righting-reflex and falling posture solvers for `State::Land`.
//!
//! Covers both standalone `Land` airborne frames (`0..160 ms`) and live interrupted
//! drops (`Dangle`/`Carried`/grounded support loss -> `Land`) on the unified body puppet,
//! connecting seamlessly into `Land@160 ms` (fore-paw touchdown) with zero tile swaps,
//! zero crossfades, and zero per-frame allocations.

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add, blend_body,
    canonical_stand_body, cruise, cruise_e, lerp, lerp_angle, lerp2, paw_sole_offset, ramp, rot,
    seated_tail_foreshorten, smootherstep, smoothstep, sub, sync_pose_parts_from_puppet, write_leg,
    write_tail_fk,
};
use super::held::{
    LIFT_TAIL_D12, LIFT_TAIL_D23, LIFT_TAIL_UNROT_DEG, rotate_joints, with_swing_lag,
};
use crate::cat::Frame;
use crate::cat::art::{Facing, PARTS, Pose};
use std::f32::consts::PI;

/// Authored fore-paw touchdown timestamp in `Land`'s local timeline (`Cue::LandFore`).
pub(in crate::cat::art) const LAND_CONTACT_MS: f32 = 160.0;
/// Calm Reduced Motion righting span (`Landing::advance` glides down over 820 ms in RM).
const RM_RIGHTING_WINDOW_MS: f32 = 340.0;
/// Nominal cat righting-reflex duration (middle of the 200-400 ms biological band).
const TARGET_RIGHTING_MS: f32 = 320.0;

#[inline]
fn pose_needs_righting(body: &PuppetBody, facing: Facing) -> bool {
    let target_yaw = 90.0 * facing.sign() as f32;
    body.carry > 0.05
        || body.sit > 0.05
        || body.front > 0.05
        || body.curl > 0.05
        || body.hug.abs() > 0.05
        || (target_yaw - body.chest_yaw).abs() > 25.0
}

/// Local-time window in `Land` over which `solve_drop_fall` owns the airborne pose.
/// Normal mode always connects at exact fore-paw touchdown (`160 ms`); Reduced Motion
/// widens rotational righting (`Dangle`/`Sit`/`Loaf`/`Sleep` -> `Land`) to a calmer
/// `340 ms` while `Landing::advance` glides down over `820 ms`.
pub(in crate::cat::art) fn drop_window_ms(src: &Pose, frame: &Frame<'_>) -> f32 {
    if frame.reduced
        && src
            .puppet
            .as_ref()
            .is_some_and(|b| pose_needs_righting(b, frame.facing))
    {
        RM_RIGHTING_WINDOW_MS
    } else {
        LAND_CONTACT_MS
    }
}

/// Canonical airborne falling posture (`yaw = ±90 deg`, `carry = 0`):
/// convex-upward arched spine, head pitched down watching the landing spot, both
/// forelegs extended forward-and-downward, both hind legs extended downward, flat
/// paw soles facing the floor, and tail lifted back as a balancing rudder.
pub(in crate::cat::art) fn canonical_fall_body(
    facing: Facing,
    reduced: bool,
    snow: f32,
    intensity: f32,
    sway: f32,
) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 90.0 * s;
    let k = intensity.clamp(0.0, 1.0);
    let amp = k * if reduced { 0.45 } else { 1.0 };
    let sway = if reduced { 0.0 } else { sway * k };

    let mut body = canonical_stand_body(facing);
    body.snow_back = snow.clamp(0.0, 1.0);
    body.is_transition = true;

    // Elevate the arched spine enough that all four limbs can stretch ~93-97% downward
    // while every paw sole stays strictly above y = 0 before touchdown.
    let lift_y = -3.8 * k;

    // Convex-upward back arch: chest pitches forward-down, hips pitch back-down, and
    // the waist tightens slightly so chest and hips overlap cleanly without any seam.
    let chest_ang = (14.5 * amp * s).to_radians();
    let hips_ang = (-16.0 * amp * s).to_radians();
    let chest_dy = lift_y - 1.1 * amp;
    let hips_dy = lift_y - 1.7 * amp;

    body.world_pivot[CHEST] = [lerp(4.5, 3.2, amp) * s, -20.5 + chest_dy];
    body.world_angle[CHEST] = chest_ang;

    body.world_pivot[HIPS] = [lerp(-16.0, -14.2, amp) * s, -21.0 + hips_dy];
    body.world_angle[HIPS] = hips_ang;

    body.world_pivot[HAUNCH] = [lerp(-17.0, -15.6, amp) * s, -17.5 + lift_y - 0.8 * amp];
    body.world_angle[HAUNCH] = ((-4.0 - 13.0 * amp) * s).to_radians();

    body.world_pivot[SNOW_BACK] = [lerp(-17.0, -15.2, amp) * s, -30.0 + lift_y - 2.0 * amp];
    body.world_angle[SNOW_BACK] = (-13.0 * amp * s).to_radians();

    body.world_pivot[NECK] = [lerp(10.0, 9.0, amp) * s, -22.5 + lift_y + 0.5 * amp];
    body.world_angle[NECK] = (12.0 * amp * s).to_radians();

    body.world_pivot[COLLAR] = [lerp(10.0, 9.3, amp) * s, -24.0 + lift_y + 0.7 * amp];
    body.world_angle[COLLAR] = (12.0 * amp * s).to_radians();

    body.world_pivot[BELL] = [lerp(16.0, 14.8, amp) * s, -18.0 + lift_y + 1.5 * amp];
    body.world_angle[BELL] = if reduced {
        0.0
    } else {
        (16.0 * amp * s).to_radians()
    };

    // Head tilts down toward the floor, spotting the landing target.
    body.world_pivot[HEAD] = [lerp(19.0, 17.8, amp) * s, -23.0 + lift_y + 2.2 * amp];
    body.world_angle[HEAD] = (17.5 * amp * s).to_radians();

    body.world_pivot[FORE_NEAR_SHOULDER][1] += chest_dy;
    body.world_pivot[FORE_FAR_SHOULDER][1] += chest_dy;
    body.world_pivot[HIND_NEAR_HIP][1] += hips_dy;
    body.world_pivot[HIND_FAR_HIP][1] += hips_dy;

    // Extended downward reaching legs: both forelegs reach forward-down in parallel,
    // both hind legs reach downward beneath the arched haunch, flat soles facing the floor.
    let fn_hip = [lerp(6.69, 6.2, amp) * s, -22.45 + lift_y + 0.5 * amp];
    let ff_hip = [lerp(3.08, 2.8, amp) * s, -22.51 + lift_y + 0.5 * amp];
    let hn_hip = [lerp(-21.74, -18.4, amp) * s, -22.03 + lift_y + 0.3 * amp];
    let hf_hip = [lerp(-19.50, -20.2, amp) * s, -22.29 + lift_y + 0.3 * amp];

    let fn_sole = [lerp(9.61, 13.8, amp) * s, lerp(-0.6, -4.0, k)];
    let ff_sole = [lerp(0.04, 6.8, amp) * s, lerp(-0.6, -4.4, k)];
    let hn_sole = [lerp(-13.91, -16.4, amp) * s, lerp(-3.5, -2.8, k)];
    let hf_sole = [lerp(-27.21, -23.4, amp) * s, lerp(-3.5, -3.2, k)];

    // Flat soles stay parallel to the landing surface (zero toe-down droop).
    let fore_paw_ang = (1.5 * amp * s).to_radians();
    let hind_paw_ang = (-1.5 * amp * s).to_radians();
    let bend = -s * lerp(1.0, 0.42, amp);

    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        yaw,
        12.90,
        6.32,
        bend,
        fore_paw_ang,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        yaw,
        12.91,
        6.32,
        bend,
        fore_paw_ang,
    );
    write_leg(
        &mut body,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        hn_hip,
        hn_sole,
        yaw,
        13.10,
        7.07,
        bend,
        hind_paw_ang,
    );
    write_leg(
        &mut body,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        hf_hip,
        hf_sole,
        yaw,
        13.10,
        7.07,
        bend,
        hind_paw_ang,
    );

    // Tail sweeps back-and-up behind the arched rump as an aerodynamic balance rudder.
    let tail_base = [lerp(-23.0, -21.0, amp) * s, -24.0 + lift_y - 1.5 * amp];
    let t1 = ((-32.0 * amp + 6.0 * sway) * s).to_radians();
    let t2 = ((-16.0 * amp + 10.0 * sway) * s).to_radians();
    let t3 = ((14.0 * amp + 12.0 * sway) * s).to_radians();
    write_tail_fk(&mut body, tail_base, t1, t2, t3, yaw, 0.0);

    body
}

/// Blends two profile-aligned falling/contact bodies (`yaw == ±90 deg`) cleanly via
/// 2-bone leg IK and 3-segment tail FK so bone lengths stay exact at every sample.
fn blend_profile_fall(
    a: &PuppetBody,
    b: &PuppetBody,
    facing: Facing,
    reduced: bool,
    t: f32,
) -> PuppetBody {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    let s = facing.sign() as f32;
    let yaw = 90.0 * s;
    let mut body = blend_body(a, b, t);
    body.chest_yaw = yaw;
    body.hips_yaw = yaw;
    body.tail_yaw = yaw;

    // Re-solve each leg via exact IK between interpolated hips and soles so knees/elbows
    // never shorten or separate while lowering into fore-paw contact.
    let bend = -s * lerp(if reduced { 0.72 } else { 0.45 }, 1.0, t);
    for (upper, lower, paw, l1, l2) in [
        (FORE_NEAR_UPPER, FORE_NEAR_FORE, FORE_NEAR_PAW, 12.90, 6.32),
        (FORE_FAR_UPPER, FORE_FAR_FORE, FORE_FAR_PAW, 12.91, 6.32),
        (HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW, 13.10, 7.07),
        (HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW, 13.10, 7.07),
    ] {
        let off = paw_sole_offset(paw, yaw);
        let s0 = add(a.world_pivot[paw], off);
        let s1 = add(b.world_pivot[paw], off);
        let sole = lerp2(s0, s1, t);
        let hip = lerp2(a.world_pivot[upper], b.world_pivot[upper], t);
        let paw_ang = lerp_angle(a.world_angle[paw], b.world_angle[paw], t);
        write_leg(
            &mut body, upper, lower, paw, hip, sole, yaw, l1, l2, bend, paw_ang,
        );
    }

    write_tail_fk(
        &mut body,
        lerp2(a.world_pivot[TAIL_1], b.world_pivot[TAIL_1], t),
        lerp_angle(a.world_angle[TAIL_1], b.world_angle[TAIL_1], t),
        lerp_angle(a.world_angle[TAIL_2], b.world_angle[TAIL_2], t),
        lerp_angle(a.world_angle[TAIL_3], b.world_angle[TAIL_3], t),
        yaw,
        0.0,
    );

    if reduced {
        body.world_angle[BELL] = 0.0;
    }
    body
}

/// Solves standalone `Land` airborne frames (`local_ms < 160 ms`) so even direct
/// clip sampling shows the arched-back, legs-reaching-down falling pose connecting
/// smoothly into exact `Land@160 ms`.
pub(in crate::cat::art) fn solve_airborne_land(
    frame: &Frame<'_>,
    mut pose: Pose,
    contact_body: &PuppetBody,
    snow: f32,
) -> Pose {
    let s = frame.facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, LAND_CONTACT_MS);
    let fall = canonical_fall_body(frame.facing, frame.reduced, snow, 1.0, 0.0);
    let u = cruise(ms / LAND_CONTACT_MS);
    let body = blend_profile_fall(&fall, contact_body, frame.facing, frame.reduced, u);

    sync_pose_parts_from_puppet(&mut pose, &body, 90.0 * s, true);
    pose.yaw = 90.0 * s;
    pose.head_yaw = 90.0 * s;
    pose.sit = 0.0;
    pose.puppet = Some(body);
    pose
}

/// Writes the 3-segment tail chain across arbitrary `tail_yaw`, `sit`, `carry`, `crouch`,
/// `hug`, and `curl` transitions (including Left-facing righting where `tail_yaw` crosses
/// `0 deg` behind the hips), blending smoothly from `sb`'s actual segment vectors at
/// `seg_u = 0` into `emit_layer`'s exact yaw-gated FK tracks at `seg_u = 1`.
#[allow(clippy::too_many_arguments)]
fn write_righting_tail(
    body: &mut PuppetBody,
    sb: &PuppetBody,
    base: [f32; 2],
    a1: f32,
    a2: f32,
    a3: f32,
    tail_yaw: f32,
    sit: f32,
    carry: f32,
    seg_u: f32,
) {
    let abs_yaw = tail_yaw.abs();
    let sign = if tail_yaw >= 0.0 { 1.0 } else { -1.0 };
    let carry_gate = if tail_yaw >= 0.0 {
        (abs_yaw / 45.0).clamp(0.0, 1.0) * carry
    } else {
        0.0
    };
    let pose_w = (sit + carry_gate).clamp(0.0, 1.0);
    let scale_x = seated_tail_foreshorten(abs_yaw, pose_w);
    let eval_abs = if abs_yaw < 45.0 && pose_w > 0.0 {
        lerp(abs_yaw, 45.0, pose_w)
    } else {
        abs_yaw
    };
    let (yaw_sx, yaw_sy, yaw_r1_deg) = if eval_abs <= 22.0 {
        let u = eval_abs / 22.0;
        (lerp(0.0, 0.24, u), lerp(0.80, 0.85, u), lerp(0.0, 10.0, u))
    } else if eval_abs <= 45.0 {
        let u = (eval_abs - 22.0) / 23.0;
        (lerp(0.24, 0.50, u), lerp(0.85, 0.90, u), lerp(10.0, 8.0, u))
    } else if eval_abs <= 68.0 {
        let u = (eval_abs - 45.0) / 23.0;
        (lerp(0.50, 0.76, u), lerp(0.90, 0.95, u), lerp(8.0, 4.0, u))
    } else {
        let u = ((eval_abs - 68.0) / 22.0).clamp(0.0, 1.0);
        (lerp(0.76, 1.0, u), lerp(0.95, 1.0, u), lerp(4.0, 0.0, u))
    };

    let sit_gate = if abs_yaw < 45.0 && sit > 0.0 {
        sit
    } else {
        (abs_yaw / 30.0).clamp(0.0, 1.0) * sit
    };

    let lift_local_d12 = rot(LIFT_TAIL_D12, LIFT_TAIL_UNROT_DEG[0].to_radians());
    let lift_local_d23 = rot(LIFT_TAIL_D23, LIFT_TAIL_UNROT_DEG[1].to_radians());
    let d12_stand = rot(
        [-8.5 * sign * yaw_sx, -5.0 * yaw_sy],
        yaw_r1_deg.to_radians() * sign,
    );
    let d23_stand = [-2.0 * sign * yaw_sx, -9.0 * yaw_sy];
    let d12 = [
        d12_stand[0]
            + (-15.0 * sign - d12_stand[0]) * sit_gate
            + (lift_local_d12[0] - d12_stand[0]) * carry_gate,
        d12_stand[1]
            + (-2.0 - d12_stand[1]) * sit_gate
            + (lift_local_d12[1] - d12_stand[1]) * carry_gate,
    ];
    let d23 = [
        d23_stand[0]
            + (-sign - d23_stand[0]) * sit_gate
            + (lift_local_d23[0] - d23_stand[0]) * carry_gate,
        d23_stand[1]
            + (-9.0 - d23_stand[1]) * sit_gate
            + (lift_local_d23[1] - d23_stand[1]) * carry_gate,
    ];
    let r12 = rot(d12, a1);
    let r23 = rot(d23, a2);
    let fk12 = [r12[0] * scale_x, r12[1]];
    let fk23 = [r23[0] * scale_x, r23[1]];
    let seg_u = seg_u.clamp(0.0, 1.0);
    let (v12, v23) = if seg_u >= 1.0 {
        (fk12, fk23)
    } else {
        let src12 = rot(
            sub(sb.world_pivot[TAIL_2], sb.world_pivot[TAIL_1]),
            a1 - sb.world_angle[TAIL_1],
        );
        let src23 = rot(
            sub(sb.world_pivot[TAIL_3], sb.world_pivot[TAIL_2]),
            a2 - sb.world_angle[TAIL_2],
        );
        (lerp2(src12, fk12, seg_u), lerp2(src23, fk23, seg_u))
    };
    body.world_pivot[TAIL_1] = base;
    body.world_angle[TAIL_1] = a1;
    body.world_pivot[TAIL_2] = add(base, v12);
    body.world_angle[TAIL_2] = a2;
    body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], v23);
    body.world_angle[TAIL_3] = a3;
}

/// Solves live drop righting and airborne fall from `src` (the last presented unified
/// pose before entering `Land`: `Dangle`, `Carried`, or a grounded pose after support
/// loss) into `contact` (exact `Land@160 ms`) over `0..160 ms` of `frame.local_ms`.
///
/// - Righting reflex runs in ~280 ms real time (200-400 ms band): head leads, then
///   forebody/front legs, then hips/arched back/hind legs, with tail counterbalance.
/// - On short drops where `fall_ms < 310 ms`, righting accelerates proportionally so
///   it always completes cleanly before touchdown without ever collapsing to 1 frame.
/// - In Reduced Motion, back arch and tail whip are calmed while keeping smooth multi-frame
///   rotation and an upright collar bell (`BELL = 0`).
pub(in crate::cat::art) fn solve_drop_fall(
    src: &Pose,
    contact: &Pose,
    frame: &Frame<'_>,
    fall_ms: f32,
    window_ms: f32,
) -> Pose {
    let ms = frame.local_ms as f32;
    if ms <= 0.0 {
        return *src;
    }
    if ms >= window_ms {
        return *contact;
    }
    let (Some(sb), Some(cb)) = (src.puppet.as_ref(), contact.puppet.as_ref()) else {
        return *contact;
    };

    let facing = frame.facing;
    let s = facing.sign() as f32;
    let target_yaw = 90.0 * s;
    let reduced = frame.reduced;

    let eff_fall = if reduced {
        window_ms
    } else {
        fall_ms.max(LAND_CONTACT_MS)
    };
    let u_air = (ms / window_ms).clamp(0.0, 1.0);
    let real_ms = u_air * eff_fall;

    // Gentle aerodynamic balance sway on longer free-falls, smoothly damped into touchdown.
    let needs_righting = pose_needs_righting(sb, facing);
    let right_ms = if reduced {
        eff_fall * 0.96
    } else if needs_righting {
        TARGET_RIGHTING_MS.min(eff_fall * 0.92)
    } else {
        (eff_fall * 0.48).clamp(80.0, 140.0)
    };
    let prep_ms = if reduced {
        (eff_fall * 0.42).clamp(64.0, 140.0)
    } else {
        (eff_fall * 0.42).clamp(60.0, 145.0)
    };
    let drop_scale = smoothstep(ramp(eff_fall, 160.0, 260.0));
    let fall_intensity = if needs_righting {
        // Low releases (`drop-low`, ~160 ms) already touch or hover right above the snow:
        // keep a compact grounded righting arc without hopping up into a high-fall arch.
        // Carry (~310 ms) and high drops (~532 ms) still reach full `1.0` airborne arch.
        0.15 + 0.85 * drop_scale
    } else {
        // Modest 6 pt Dock lowerings get a compact step-down; full Dock loss gets full fall pose.
        0.45 + 0.55 * smoothstep(ramp(eff_fall, 160.0, 225.0))
    };
    let sway_env = smoothstep(ramp(real_ms, right_ms * 0.70, right_ms + 35.0))
        * (1.0 - smoothstep(ramp(real_ms, eff_fall - prep_ms, eff_fall)));
    let sway = sway_env * ((real_ms - right_ms * 0.70) / 140.0 * PI).sin();

    let fall_body = canonical_fall_body(facing, reduced, cb.snow_back, fall_intensity, sway);
    let prep_u = cruise_e(ramp(real_ms, eff_fall - prep_ms, eff_fall), 0.18);
    let target = blend_profile_fall(&fall_body, cb, facing, reduced, prep_u);

    let r = (real_ms / right_ms).clamp(0.0, 1.0);
    if r >= 1.0 {
        let mut out = *contact;
        sync_pose_parts_from_puppet(&mut out, &target, target_yaw, true);
        out.yaw = target_yaw;
        out.head_yaw = target_yaw;
        out.sit = 0.0;
        out.puppet = Some(target);
        return out;
    }

    // Sequential cat righting reflex: head turns first, forebody follows, then hips & tail.
    let (head_u, chest_u, hips_u, tail_u) = if needs_righting {
        (
            cruise_e(ramp(r, 0.00, 0.68), 0.16),
            cruise_e(ramp(r, 0.08, 0.84), 0.16),
            cruise_e(ramp(r, 0.20, 0.97), 0.16),
            cruise_e(
                ramp(r, if sb.hug.abs() > 0.05 { 0.04 } else { 0.16 }, 1.00),
                0.16,
            ),
        )
    } else {
        (
            cruise_e(ramp(r, 0.00, 0.78), 0.16),
            cruise_e(ramp(r, 0.08, 0.94), 0.16),
            cruise_e(ramp(r, 0.14, 1.00), 0.16),
            cruise_e(ramp(r, 0.12, 1.00), 0.16),
        )
    };

    let head_yaw = lerp(src.head_yaw, target_yaw, head_u);
    let chest_yaw = lerp(sb.chest_yaw, target_yaw, chest_u);
    let hips_yaw = lerp(sb.hips_yaw, target_yaw, hips_u);
    let tail_yaw = lerp(sb.tail_yaw, target_yaw, tail_u);

    // Spread `carry` decay cleanly across the forebody/hindquarter righting arc (collar/neck
    // are yaw-gated in `emit_layer` so they never flare sideways once the chest turns off front).
    let carry = sb.carry * (1.0 - cruise_e(ramp(r, 0.08, 0.84), 0.14));
    let sit = sb.sit * (1.0 - hips_u);
    let crouch = sb.crouch * (1.0 - hips_u);
    let bat = sb.bat * (1.0 - hips_u);
    // Spread supine `hug` roll-out across `r: 0.00..0.78` so all supine/standing layers
    // hand off smoothly over ~11 frames instead of exploding in 2–3 frames, while still
    // completing cleanly before airborne legs finish extending into fore-paw contact.
    let hug = sb.hug * (1.0 - cruise_e(ramp(r, 0.00, 0.78), 0.14));
    // Spread `curl` across the full righting arc from r=0 so `SleepBack`/`SleepFold`
    // close smoothly below curl=1.08 before Left-facing `hips_yaw` reaches -14 deg.
    let curl = sb.curl * (1.0 - cruise_e(ramp(r, 0.00, 0.92), 0.14));

    // When hips cross yaw = 0 (e.g. Left-facing Dangle +30 -> -90), add a smooth front
    // torso bridge so the flank stays plump with zero thinning across 0 deg.
    let crossing_zero = sb.hips_yaw * target_yaw < 0.0;
    let front_bridge = if crossing_zero {
        0.48 * smootherstep((1.0 - hips_yaw.abs() / 30.0).clamp(0.0, 1.0)) * (1.0 - carry)
    } else {
        0.0
    };
    let front = (sb.front * (1.0 - cruise_e(ramp(r, 0.00, 0.65), 0.14))).max(front_bridge);

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit,
        crouch,
        bat,
        hug,
        front,
        carry,
        curl,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: lerp(sb.snow_back, target.snow_back, hips_u),
        is_transition: true,
    };

    // Mid-righting dynamic arch and gentle foreleg clearance (scaled by drop height so low
    // releases stay close to the snow and calmed in Reduced Motion).
    let dyn_scale = if reduced {
        0.0
    } else if needs_righting {
        0.20 + 0.80 * drop_scale
    } else {
        0.35
    };
    let arch_pulse = (PI * hips_u).sin() * dyn_scale;
    let tuck_pulse = (PI * chest_u).sin() * dyn_scale * drop_scale;

    // Head yaw and pitch lead first while its pivot stays firmly seated on the neck/collar.
    let neck_u = lerp(chest_u, head_u, 0.45);
    let head_pos_u = lerp(chest_u, head_u, 0.35);
    body.world_pivot[HEAD] = lerp2(sb.world_pivot[HEAD], target.world_pivot[HEAD], head_pos_u);
    body.world_angle[HEAD] = lerp_angle(sb.world_angle[HEAD], target.world_angle[HEAD], head_u)
        + (6.0 * s * (PI * head_u).sin() * dyn_scale).to_radians();

    // Forebody (chest, neck, collar, bell, shoulder caps).
    for j in [CHEST, FORE_FAR_SHOULDER, FORE_NEAR_SHOULDER] {
        body.world_pivot[j] = lerp2(sb.world_pivot[j], target.world_pivot[j], chest_u);
        body.world_angle[j] = lerp_angle(sb.world_angle[j], target.world_angle[j], chest_u);
    }
    for j in [NECK, COLLAR, BELL] {
        body.world_pivot[j] = lerp2(sb.world_pivot[j], target.world_pivot[j], neck_u);
        body.world_angle[j] = lerp_angle(sb.world_angle[j], target.world_angle[j], neck_u);
    }
    body.world_pivot[CHEST][1] -= 0.9 * arch_pulse;
    body.world_angle[CHEST] += (4.0 * s * arch_pulse).to_radians();
    if reduced {
        body.world_angle[BELL] = 0.0;
    }

    // Hindquarter (hips, haunch, snow-back, hip caps).
    for j in [HIPS, HAUNCH, SNOW_BACK, HIND_FAR_HIP, HIND_NEAR_HIP] {
        body.world_pivot[j] = lerp2(sb.world_pivot[j], target.world_pivot[j], hips_u);
        body.world_angle[j] = lerp_angle(sb.world_angle[j], target.world_angle[j], hips_u);
    }
    body.world_pivot[HIPS][1] -= 1.2 * arch_pulse;
    body.world_angle[HIPS] -= (5.0 * s * arch_pulse).to_radians();
    body.world_angle[HAUNCH] -= (4.0 * s * arch_pulse).to_radians();

    // Limbs: profile-to-profile support loss uses exact 2-bone IK throughout;
    // dangling/seated righting blends limbs cleanly with shape-key scale so elbow
    // and ankle sockets stay closed, with a subtle coherent mid-roll foreleg tuck.
    if !needs_righting && sb.carry <= 0.01 && sb.sit <= 0.01 {
        let bend = -s * lerp(1.0, if reduced { 0.72 } else { 0.45 }, hips_u);
        for (upper, lower, paw, l1, l2, u, limb_yaw) in [
            (
                FORE_NEAR_UPPER,
                FORE_NEAR_FORE,
                FORE_NEAR_PAW,
                12.90,
                6.32,
                chest_u,
                chest_yaw,
            ),
            (
                FORE_FAR_UPPER,
                FORE_FAR_FORE,
                FORE_FAR_PAW,
                12.91,
                6.32,
                chest_u,
                chest_yaw,
            ),
            (
                HIND_NEAR_THIGH,
                HIND_NEAR_SHIN,
                HIND_NEAR_PAW,
                13.10,
                7.07,
                hips_u,
                hips_yaw,
            ),
            (
                HIND_FAR_THIGH,
                HIND_FAR_SHIN,
                HIND_FAR_PAW,
                13.10,
                7.07,
                hips_u,
                hips_yaw,
            ),
        ] {
            let off = paw_sole_offset(paw, limb_yaw);
            let s0 = add(sb.world_pivot[paw], off);
            let s1 = add(target.world_pivot[paw], off);
            let sole = lerp2(s0, s1, u);
            let hip = lerp2(sb.world_pivot[upper], target.world_pivot[upper], u);
            let paw_ang = lerp_angle(sb.world_angle[paw], target.world_angle[paw], u);
            write_leg(
                &mut body, upper, lower, paw, hip, sole, limb_yaw, l1, l2, bend, paw_ang,
            );
        }
    } else {
        // Keep limb morph synchronized with `carry` decay while staggering near/far limbs
        // across yaw = 0 so paws stay clearly separated on Left-facing drops too.
        let (fn_u, ff_u, hn_u, hf_u) = if crossing_zero {
            (
                cruise_e(ramp(r, 0.08, 0.74), 0.16),
                cruise_e(ramp(r, 0.16, 0.82), 0.16),
                cruise_e(ramp(r, 0.20, 0.90), 0.16),
                cruise_e(ramp(r, 0.28, 0.98), 0.16),
            )
        } else {
            (chest_u, chest_u, hips_u, hips_u)
        };
        for (joints, u, is_fore) in [
            ([FORE_NEAR_UPPER, FORE_NEAR_FORE, FORE_NEAR_PAW], fn_u, true),
            ([FORE_FAR_UPPER, FORE_FAR_FORE, FORE_FAR_PAW], ff_u, true),
            (
                [HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW],
                hn_u,
                false,
            ),
            ([HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW], hf_u, false),
        ] {
            for j in joints {
                body.world_pivot[j] = lerp2(sb.world_pivot[j], target.world_pivot[j], u);
                body.world_angle[j] = lerp_angle(sb.world_angle[j], target.world_angle[j], u);
            }
            if is_fore && tuck_pulse > 1e-4 {
                // Subtle upward foreleg clearance during high-drop forebody roll without stalling
                // the turning near shoulder backward across the white chest.
                let shift = [0.0, -0.75 * tuck_pulse];
                for j in joints {
                    body.world_pivot[j] = add(body.world_pivot[j], shift);
                }
            }
            // While unwinding from `Dangle`/`Carried`, steer each upper and lower limb segment
            // smoothly along its actual `(child - parent)` bone vector so joints stay collinear
            // across mid-righting instead of crossing the chest at mismatched angles.
            if sb.carry > 0.05 {
                let [upper, lower, paw] = joints;
                let mid_w = (PI * u).sin();
                if mid_w > 1e-4 {
                    let v1 = sub(body.world_pivot[lower], body.world_pivot[upper]);
                    let l1 = v1[0].hypot(v1[1]);
                    let w1 = mid_w * smoothstep(ramp(l1, 4.0, 8.0));
                    if w1 > 1e-4 {
                        let geom_a1 = (-v1[0]).atan2(v1[1]);
                        body.world_angle[upper] = lerp_angle(body.world_angle[upper], geom_a1, w1);
                    }
                    let v2 = sub(body.world_pivot[paw], body.world_pivot[lower]);
                    let l2 = v2[0].hypot(v2[1]);
                    let w2 = mid_w * smoothstep(ramp(l2, 3.0, 6.0));
                    if w2 > 1e-4 {
                        let geom_a2 = (-v2[0]).atan2(v2[1]);
                        body.world_angle[lower] = lerp_angle(body.world_angle[lower], geom_a2, w2);
                    }
                }
            }
        }
    }

    // Counterbalance tail via exact yaw-gated 3-segment FK. When `tail_yaw` crosses 0 deg
    // from a drooping opposite-side tail (Left-facing Dangle +45 -> -90), sweep the tail
    // naturally underneath behind the opaque rump/legs through ±180 deg and out horizontally
    // instead of windshield-wipering over the back through open sky or whipping across yaw = 0.
    let tail_u_eff = if crossing_zero {
        cruise_e(r, 0.20)
    } else {
        tail_u
    };
    let tail_yaw = lerp(sb.tail_yaw, target_yaw, tail_u_eff);
    body.tail_yaw = tail_yaw;
    let tail_base = if crossing_zero {
        let mut p = lerp2(
            sb.world_pivot[TAIL_1],
            target.world_pivot[TAIL_1],
            tail_u_eff,
        );
        p[1] -= 1.0 * arch_pulse;
        p
    } else {
        let mut p = lerp2(sb.world_pivot[TAIL_1], target.world_pivot[TAIL_1], tail_u);
        p[1] -= 1.0 * arch_pulse;
        p
    };
    let whip_amp = if reduced { 0.25 } else { 1.0 } * (1.0 - sb.hug.abs()).clamp(0.0, 1.0);
    let whip_sign = if needs_righting { s } else { -s };
    let droop_under = crossing_zero
        && sb.tail_yaw.abs() > 1.0
        && sb.world_angle[TAIL_2] * sb.tail_yaw.signum() < -0.5;
    let (a1, a2, a3) = if droop_under {
        let dir_sign = sb.tail_yaw.signum();
        let lerp_under = |from: f32, to: f32, u: f32| {
            let mut delta = (to - from).rem_euclid(std::f32::consts::TAU);
            if dir_sign > 0.0 {
                // Rotate negatively (CCW in y-down) through -PI so the tail stays tucked down.
                delta -= std::f32::consts::TAU;
            }
            from + delta * u
        };
        // Center the underneath rotation around `tail_yaw = 0` (`r ≈ 0.36`, where `scale_x ≈ 0`
        // behind the opaque torso) while keeping both the left departure (`r < 0.2`) and right
        // open-sky lift (`r > 0.65`) gentle so the exposed tail tip never pulses.
        let s_center = smoothstep(ramp(r, 0.04, 0.64));
        let ang_u1 = 0.58 * s_center + 0.42 * tail_u_eff;
        let ang_u2 = 0.54 * s_center + 0.46 * tail_u_eff;
        (
            lerp_under(sb.world_angle[TAIL_1], target.world_angle[TAIL_1], ang_u1),
            lerp_under(sb.world_angle[TAIL_2], target.world_angle[TAIL_2], ang_u2),
            lerp_under(sb.world_angle[TAIL_3], target.world_angle[TAIL_3], ang_u2),
        )
    } else if crossing_zero && sb.tail_yaw.abs() > 1.0 {
        (
            lerp_angle(
                sb.world_angle[TAIL_1],
                target.world_angle[TAIL_1],
                tail_u_eff,
            ),
            lerp_angle(
                sb.world_angle[TAIL_2],
                target.world_angle[TAIL_2],
                tail_u_eff,
            ),
            lerp_angle(
                sb.world_angle[TAIL_3],
                target.world_angle[TAIL_3],
                tail_u_eff,
            ),
        )
    } else {
        let tail_whip = (PI * tail_u).sin() * whip_amp;
        (
            lerp_angle(sb.world_angle[TAIL_1], target.world_angle[TAIL_1], tail_u)
                + (-9.0 * whip_sign * tail_whip).to_radians(),
            lerp_angle(sb.world_angle[TAIL_2], target.world_angle[TAIL_2], tail_u)
                + (16.0 * whip_sign * tail_whip).to_radians(),
            lerp_angle(sb.world_angle[TAIL_3], target.world_angle[TAIL_3], tail_u)
                + (22.0 * whip_sign * tail_whip).to_radians(),
        )
    };
    let tail_seg_u = if crossing_zero {
        smootherstep(ramp(tail_u_eff, 0.0, 0.25))
    } else {
        tail_u
    };
    write_righting_tail(
        &mut body, sb, tail_base, a1, a2, a3, tail_yaw, sit, carry, tail_seg_u,
    );

    let mut out = *contact;
    sync_pose_parts_from_puppet(&mut out, &body, head_yaw, true);
    out.yaw = chest_yaw;
    out.head_yaw = head_yaw;
    out.sit = sit;
    out.puppet = Some(body);
    out
}

/// Bakes live carry pendulum rotation and secondary limb/tail lag directly into a
/// cached unified `Pose` so releasing the cat mid-swing starts righting from the
/// exact tilted pose displayed on the last `Dangle` frame with zero angular snap.
pub(in crate::cat::art) fn bake_swing(pose: &mut Pose, pivot: [f32; 2], swing_deg: f32) {
    if swing_deg.abs() <= 1e-4 {
        return;
    }
    let Some(mut body) = pose.puppet else {
        return;
    };
    if body.carry > 0.0 {
        body = with_swing_lag(body, swing_deg);
    }
    let rad = swing_deg.to_radians();
    let mut all = [0usize; PARTS];
    for (i, slot) in all.iter_mut().enumerate() {
        *slot = i;
    }
    rotate_joints(&mut body, pivot, rad, &all);
    sync_pose_parts_from_puppet(pose, &body, pose.head_yaw, true);
    pose.puppet = Some(body);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::art::Player;
    use crate::cat::{CatTiming, Clip, Frame, Stage, State};
    use crate::rig::puppet::MeshBuffer;

    fn frame(
        clip: Clip,
        facing: Facing,
        reduced: bool,
        stage: Stage,
        local_ms: f64,
    ) -> Frame<'static> {
        Frame {
            state: clip.state,
            stage,
            local_ms,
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

    #[test]
    fn righting_leads_with_head_then_chest_then_hips_and_never_snaps() {
        let t = CatTiming::default();
        let dangle = *t.clip(State::Dangle);
        let land = *t.clip(State::Land);

        for facing in [Facing::Right, Facing::Left] {
            let target_yaw = 90.0 * facing.sign() as f32;
            for &(fall_ms, probe_elapsed) in &[(310.0f32, 75.0f64), (532.0, 90.0), (160.0, 33.3)] {
                let mut player = Player::default();
                let p0 = player
                    .sample(&frame(dangle, facing, false, Stage::Hold, 0.0), 0.0)
                    .unwrap();
                let b0 = p0.puppet.unwrap();

                let local_ms = probe_elapsed * LAND_CONTACT_MS as f64 / fall_ms as f64;
                let p1 = player
                    .sample_with_fall(
                        &frame(land, facing, false, Stage::Clip, local_ms),
                        0.0,
                        fall_ms,
                    )
                    .unwrap();
                let b1 = p1.puppet.unwrap();

                let prog = |cur: f32, start: f32| (cur - start) / (target_yaw - start);
                let head_p = prog(p1.head_yaw(), p0.head_yaw());
                let chest_p = prog(b1.chest_yaw, b0.chest_yaw);
                let hips_p = prog(b1.hips_yaw, b0.hips_yaw);

                assert!(
                    head_p > chest_p && chest_p > hips_p && hips_p >= 0.0,
                    "{facing:?} fall={fall_ms}: expected head({head_p:.3}) > chest({chest_p:.3}) > hips({hips_p:.3})"
                );
                assert!(
                    chest_p > 0.02 && chest_p < 0.55,
                    "{facing:?} fall={fall_ms} @ {probe_elapsed:.1}ms: chest_p={chest_p:.3} snapped or stalled"
                );
            }
        }
    }

    #[test]
    fn airborne_fall_arches_back_reaches_downward_and_hands_off_to_land() {
        let t = CatTiming::default();
        let dangle = *t.clip(State::Dangle);
        let land = *t.clip(State::Land);

        for facing in [Facing::Right, Facing::Left] {
            let s = facing.sign() as f32;
            let mut player = Player::default();
            player
                .sample(&frame(dangle, facing, false, Stage::Hold, 0.0), 0.0)
                .unwrap();

            // Mid-air full falling pose on a high drop (real 355 ms of 532 ms -> local 106.8 ms).
            let mid_local = 355.0 * LAND_CONTACT_MS as f64 / 532.0;
            let mid = player
                .sample_with_fall(
                    &frame(land, facing, false, Stage::Clip, mid_local),
                    0.0,
                    532.0,
                )
                .unwrap();
            let mb = mid.puppet.unwrap();

            assert!(
                mb.world_angle[CHEST].to_degrees() * s > 8.0,
                "{facing:?} chest should pitch forward-down for convex arch"
            );
            assert!(
                mb.world_angle[HIPS].to_degrees() * s < -8.0,
                "{facing:?} hips should pitch back-down for convex arch"
            );
            let fn_sole = add(
                mb.world_pivot[FORE_NEAR_PAW],
                paw_sole_offset(FORE_NEAR_PAW, mb.chest_yaw),
            );
            let ff_sole = add(
                mb.world_pivot[FORE_FAR_PAW],
                paw_sole_offset(FORE_FAR_PAW, mb.chest_yaw),
            );
            let hn_sole = add(
                mb.world_pivot[HIND_NEAR_PAW],
                paw_sole_offset(HIND_NEAR_PAW, mb.hips_yaw),
            );
            let hf_sole = add(
                mb.world_pivot[HIND_FAR_PAW],
                paw_sole_offset(HIND_FAR_PAW, mb.hips_yaw),
            );

            assert!(
                (fn_sole[0] - mb.world_pivot[FORE_NEAR_UPPER][0]) * s > 4.0,
                "{facing:?} fore-near should reach forward-and-downward"
            );
            for (name, sole, paw_joint) in [
                ("fore-near", fn_sole, FORE_NEAR_PAW),
                ("fore-far", ff_sole, FORE_FAR_PAW),
                ("hind-near", hn_sole, HIND_NEAR_PAW),
                ("hind-far", hf_sole, HIND_FAR_PAW),
            ] {
                assert!(
                    sole[1] > -6.0 && sole[1] < -0.5,
                    "{facing:?} {name} sole y={:.2} should reach downward above floor",
                    sole[1]
                );
                assert!(
                    mb.world_angle[paw_joint].to_degrees().abs() <= 5.0,
                    "{facing:?} {name} sole should face the floor flatly"
                );
            }

            // Seamless handover into Batur's Land@160 ms contact frame.
            let pre_contact = player
                .sample_with_fall(&frame(land, facing, false, Stage::Clip, 158.0), 0.0, 532.0)
                .unwrap();
            let at_contact = player
                .sample_with_fall(&frame(land, facing, false, Stage::Clip, 160.0), 0.0, 532.0)
                .unwrap();
            let direct_contact = Player::default()
                .sample(&frame(land, facing, false, Stage::Clip, 160.0), 0.0)
                .unwrap();
            let b_pre = pre_contact.puppet.unwrap();
            let b_at = at_contact.puppet.unwrap();
            let b_dir = direct_contact.puppet.unwrap();
            for j in 0..PARTS {
                let d_exact = (b_at.world_pivot[j][0] - b_dir.world_pivot[j][0])
                    .hypot(b_at.world_pivot[j][1] - b_dir.world_pivot[j][1]);
                assert!(
                    d_exact < 1e-4,
                    "{facing:?} joint {j} contact handover mismatch {d_exact}"
                );
                let d_pre = (b_pre.world_pivot[j][0] - b_at.world_pivot[j][0])
                    .hypot(b_pre.world_pivot[j][1] - b_at.world_pivot[j][1]);
                assert!(
                    d_pre < 0.75,
                    "{facing:?} joint {j} pre-contact jump {d_pre}"
                );
            }
        }
    }

    #[test]
    fn reduced_motion_keeps_upright_bell_and_mid_swing_release_has_no_snap_or_alloc() {
        let t = CatTiming::default();
        let dangle = *t.clip(State::Dangle);
        let land = *t.clip(State::Land);

        // Reduced Motion: bell stays upright (0 deg) across the entire 340 ms righting window.
        for facing in [Facing::Right, Facing::Left] {
            let mut player = Player::default();
            player
                .sample(&frame(dangle, facing, true, Stage::Hold, 0.0), 0.0)
                .unwrap();
            for step in 0..=20 {
                let ms = step as f64 * 20.0;
                let p = player
                    .sample_with_fall(&frame(land, facing, true, Stage::Clip, ms), 0.0, 340.0)
                    .unwrap();
                let b = p.puppet.unwrap();
                assert!(
                    b.world_angle[BELL].abs() < 1e-5,
                    "{facing:?} RM bell tilted at {ms}ms: {}",
                    b.world_angle[BELL]
                );
            }
        }

        // Mid-swing release: baking swing matches live `Dangle` swing deformation and allocates nothing.
        let pivot = [0.0, -26.0];
        let swing_deg = 12.0;
        let mut player = Player::default();
        let d_pose = player
            .sample(&frame(dangle, Facing::Right, false, Stage::Hold, 0.0), 0.0)
            .unwrap();
        player.record_swing(Some((pivot, swing_deg)));
        let l0 = player
            .sample_with_fall(
                &frame(land, Facing::Right, false, Stage::Clip, 0.0),
                0.0,
                310.0,
            )
            .unwrap();

        let mut buf_a = MeshBuffer::default();
        let mut buf_b = MeshBuffer::default();
        d_pose.deform(Some((pivot, swing_deg)), &mut buf_a);
        l0.deform(None, &mut buf_b);
        assert_eq!(buf_a.vertices.len(), buf_b.vertices.len());
        let max_err = buf_a
            .vertices
            .iter()
            .zip(buf_b.vertices.iter())
            .map(|(a, b)| (a.world[0] - b.world[0]).hypot(a.world[1] - b.world[1]))
            .fold(0.0f32, f32::max);
        assert!(
            max_err < 1e-3,
            "mid-swing release vertex mismatch: {max_err}"
        );

        // Zero per-frame allocation across the entire drop-to-land deformation loop.
        let v_cap = buf_b.vertices.capacity();
        let i_cap = buf_b.indices.capacity();
        for step in 1..=16 {
            let ms = step as f64 * 10.0;
            let p = player
                .sample_with_fall(
                    &frame(land, Facing::Right, false, Stage::Clip, ms),
                    0.0,
                    310.0,
                )
                .unwrap();
            p.deform(None, &mut buf_b);
            assert_eq!(buf_b.vertices.capacity(), v_cap);
            assert_eq!(buf_b.indices.capacity(), i_cap);
        }
    }

    #[test]
    fn land_handover_poses_match_approved_body_interior_rgb() {
        use crate::cat::art::motion::{render_mesh_at, render_rigid_at};

        let t = CatTiming::default();
        let dangle = *t.clip(State::Dangle);
        let land = *t.clip(State::Land);

        let compare = |pose: &Pose| -> (f64, f64) {
            let rigid = render_rigid_at(pose, 512, 0.25);
            let mesh = render_mesh_at(pose, 512, 0.25);
            let (mut min_a, mut max_a, mut rgb, mut cnt) = (0.0f64, 0.0f64, 0.0f64, 0u64);
            for (r, m) in rigid.iter().zip(&mesh) {
                min_a += f64::from(r[3].min(m[3]));
                max_a += f64::from(r[3].max(m[3]));
                if r[3] >= 0.5 || m[3] >= 0.5 {
                    cnt += 1;
                    rgb +=
                        f64::from((r[0] - m[0]).abs() + (r[1] - m[1]).abs() + (r[2] - m[2]).abs())
                            / 3.0;
                }
            }
            (min_a / max_a, 255.0 * rgb / cnt.max(1) as f64)
        };

        for facing in [Facing::Right, Facing::Left] {
            let mut player = Player::default();
            player
                .sample(&frame(dangle, facing, false, Stage::Hold, 0.0), 0.0)
                .unwrap();
            for &(ms, label, min_body_iou, max_body_rgb) in &[
                (160.0, "land@160", 0.998, 1.5),
                (210.0, "land@210", 0.998, 1.5),
                (320.0, "land@320", 0.998, 1.5),
                (660.0, "land@660", 0.998, 1.5),
            ] {
                let full = player
                    .sample_with_fall(&frame(land, facing, false, Stage::Clip, ms), 0.0, 532.0)
                    .unwrap();
                let mut body = full;
                for h in ["head", "face", "ear-near", "ear-far", "snow"] {
                    body.set_opacity(h, 0.0);
                }
                let (b_iou, b_rgb) = compare(&body);
                let (f_iou, f_rgb) = compare(&full);
                println!(
                    "{label} {facing:?}: body(iou={b_iou:.5} rgb={b_rgb:.3}/255) full(iou={f_iou:.5} rgb={f_rgb:.3}/255)"
                );
                assert!(
                    b_iou >= min_body_iou && b_rgb <= max_body_rgb,
                    "{label} {facing:?} body mismatch: iou={b_iou:.5} rgb={b_rgb:.3}/255"
                );
            }
        }
    }

    #[test]
    fn low_drop_stays_compact_without_high_fall_hop_and_aligns_mid_righting_limbs() {
        let t = CatTiming::default();
        let dangle = *t.clip(State::Dangle);
        let land = *t.clip(State::Land);

        for facing in [Facing::Right, Facing::Left] {
            let mut p_low = Player::default();
            p_low
                .sample(&frame(dangle, facing, false, Stage::Hold, 0.0), 0.0)
                .unwrap();
            let low_mid = p_low
                .sample_with_fall(
                    &frame(land, facing, false, Stage::Clip, 0.55 * 147.2),
                    0.0,
                    160.0,
                )
                .unwrap();
            let bl = low_mid.puppet.unwrap();

            let mut p_high = Player::default();
            p_high
                .sample(&frame(dangle, facing, false, Stage::Hold, 0.0), 0.0)
                .unwrap();
            let high_local = (0.55 * TARGET_RIGHTING_MS) * LAND_CONTACT_MS / 532.0;
            let high_mid = p_high
                .sample_with_fall(
                    &frame(land, facing, false, Stage::Clip, f64::from(high_local)),
                    0.0,
                    532.0,
                )
                .unwrap();
            let bh = high_mid.puppet.unwrap();

            assert!(
                bl.world_angle[CHEST].to_degrees().abs() < 6.0
                    && bl.world_angle[HIPS].to_degrees().abs() < 6.0,
                "{facing:?} drop-low arched too strongly: chest={:.2} deg hips={:.2} deg",
                bl.world_angle[CHEST].to_degrees(),
                bl.world_angle[HIPS].to_degrees()
            );
            assert!(
                bl.world_pivot[HIPS][1] > bh.world_pivot[HIPS][1] + 2.0,
                "{facing:?} drop-low hopped too high: low hips.y={:.2} vs high hips.y={:.2}",
                bl.world_pivot[HIPS][1],
                bh.world_pivot[HIPS][1]
            );

            for (label, b) in [("low", bl), ("high", bh)] {
                let v = sub(
                    b.world_pivot[FORE_NEAR_FORE],
                    b.world_pivot[FORE_NEAR_UPPER],
                );
                if v[0].hypot(v[1]) >= 8.0 {
                    let geom = (-v[0]).atan2(v[1]);
                    let diff = (lerp_angle(b.world_angle[FORE_NEAR_UPPER], geom, 1.0)
                        - b.world_angle[FORE_NEAR_UPPER])
                        .abs()
                        .to_degrees();
                    assert!(
                        diff <= 6.0,
                        "{facing:?} {label} mid-righting fore-near upper misaligned by {diff:.2} deg"
                    );
                }
            }
        }
    }
}
