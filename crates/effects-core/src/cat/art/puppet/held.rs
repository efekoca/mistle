//! Unified body puppet solvers for `Carried` (lift-up transition) and `Dangle`
//! (held under the chest with gravity-relaxed legs and pendulum-lagging tail).

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add,
    canonical_sit_body, cruise, cruise_e, head_puppet_pivot_from_pose, lerp, lerp2, part_angle,
    ramp, rot, seated_tail_foreshorten, smootherstep, sub,
};
use crate::cat::Frame;
use crate::cat::art::{PARTS, Pose};

pub(super) const LIFT_TAIL_BASE: [f32; 2] = [-16.0, -20.0];
pub(super) const LIFT_TAIL_D12: [f32; 2] = [-2.0, 3.0];
pub(super) const LIFT_TAIL_D23: [f32; 2] = [-5.0, 8.0];
pub(super) const LIFT_TAIL_UNROT_DEG: [f32; 3] = [69.0, 114.0, 74.0];

pub(super) fn rotate_joints(body: &mut PuppetBody, pivot: [f32; 2], da: f32, joints: &[usize]) {
    if da.abs() <= 1e-5 {
        return;
    }
    for &j in joints {
        body.world_pivot[j] = add(pivot, rot(sub(body.world_pivot[j], pivot), da));
        body.world_angle[j] += da;
    }
}

/// Canonical dangling (`Dangle` rest / `Carried` end) puppet skeleton matched to approved `lift`.
pub(in crate::cat::art) fn canonical_lift_body(reduced: bool) -> PuppetBody {
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[CHEST] = [-1.5, -22.0];
    wp[HIPS] = [-2.0, -23.0];
    wp[HAUNCH] = [-11.5, -23.0];
    wp[NECK] = [1.0, -28.0];
    wa[NECK] = 3.0f32.to_radians();
    wp[COLLAR] = [1.0, -29.0];
    wa[COLLAR] = 3.0f32.to_radians();
    wp[BELL] = [0.90, -26.0];
    wa[BELL] = if reduced { 0.0 } else { 3.0f32.to_radians() };

    let head_rad = 6.0f32.to_radians();
    wp[HEAD] = add([2.0, -35.3], rot([0.0, 4.0], head_rad));
    wa[HEAD] = head_rad;
    wp[SNOW_BACK] = [-8.0, -28.0];

    wp[HIND_FAR_HIP] = [0.0, -20.0];
    wp[HIND_NEAR_HIP] = [-10.0, -20.0];
    wp[FORE_FAR_SHOULDER] = [8.0, -26.0];
    wp[FORE_NEAR_SHOULDER] = [-8.0, -26.0];

    // Left dangling foreleg (-11 deg arm, -34 deg loose wrist).
    let fn_rad = (-11.0f32).to_radians();
    wp[FORE_NEAR_UPPER] = [-10.0, -28.0];
    wa[FORE_NEAR_UPPER] = fn_rad;
    wp[FORE_NEAR_FORE] = add([-10.0, -28.0], rot([0.0, 7.0], fn_rad));
    wa[FORE_NEAR_FORE] = fn_rad;
    wp[FORE_NEAR_PAW] = add([-10.0, -28.0], rot([0.0, 10.0], fn_rad));
    wa[FORE_NEAR_PAW] = (-34.0f32).to_radians();

    // Right dangling foreleg (0 deg arm, +30 deg loose wrist).
    wp[FORE_FAR_UPPER] = [10.0, -28.0];
    wp[FORE_FAR_FORE] = [10.5, -23.0];
    wp[FORE_FAR_PAW] = [11.0, -20.0];
    wa[FORE_FAR_PAW] = 30.0f32.to_radians();

    // Left dangling hind leg.
    wp[HIND_NEAR_THIGH] = [-11.0, -18.0];
    wp[HIND_NEAR_SHIN] = [-11.5, -10.0];
    wp[HIND_NEAR_PAW] = [-12.2, -6.5];
    wa[HIND_NEAR_PAW] = 13.0f32.to_radians();

    // Right dangling hind leg.
    wp[HIND_FAR_THIGH] = [0.0, -18.0];
    wp[HIND_FAR_SHIN] = [0.0, -10.5];
    wp[HIND_FAR_PAW] = [1.0, -9.5];
    wa[HIND_FAR_PAW] = (-20.0f32).to_radians();

    // Drooping tail driven rigidly by `world_angle` (+6 deg matching `dangle` rest key0).
    let t_rad = 6.0f32.to_radians();
    wp[TAIL_1] = LIFT_TAIL_BASE;
    wa[TAIL_1] = (-LIFT_TAIL_UNROT_DEG[0]).to_radians() + t_rad;
    wp[TAIL_2] = add(LIFT_TAIL_BASE, rot(LIFT_TAIL_D12, t_rad));
    wa[TAIL_2] = (-LIFT_TAIL_UNROT_DEG[1]).to_radians() + t_rad;
    wp[TAIL_3] = add(wp[TAIL_2], rot(LIFT_TAIL_D23, t_rad));
    wa[TAIL_3] = (-LIFT_TAIL_UNROT_DEG[2]).to_radians() + t_rad;

    PuppetBody {
        chest_yaw: 0.0,
        hips_yaw: 30.0,
        tail_yaw: 45.0,
        sit: 0.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 1.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 0.0,
        is_transition: false,
    }
}

/// Applies secondary pendulum inertia lag to the dangling hind legs, loose paws,
/// and three-segment tail while the live carry pendulum swings around the chest grip.
pub(super) fn with_swing_lag(mut body: PuppetBody, swing_deg: f32) -> PuppetBody {
    let rad = swing_deg.to_radians() * body.carry;
    if rad.abs() <= 1e-5 {
        return body;
    }
    let hn_p = body.world_pivot[HIND_NEAR_THIGH];
    rotate_joints(
        &mut body,
        hn_p,
        rad * 0.16,
        &[HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW],
    );
    body.world_angle[HIND_NEAR_PAW] += rad * 0.14;
    let hf_p = body.world_pivot[HIND_FAR_THIGH];
    rotate_joints(
        &mut body,
        hf_p,
        rad * 0.16,
        &[HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW],
    );
    body.world_angle[HIND_FAR_PAW] += rad * 0.14;
    body.world_angle[FORE_NEAR_PAW] += rad * 0.18;
    body.world_angle[FORE_FAR_PAW] += rad * 0.18;

    let p1 = body.world_pivot[TAIL_1];
    rotate_joints(&mut body, p1, rad * 0.24, &[TAIL_1, TAIL_2, TAIL_3]);
    let p2 = body.world_pivot[TAIL_2];
    rotate_joints(&mut body, p2, rad * 0.22, &[TAIL_2, TAIL_3]);
    body.world_angle[TAIL_3] += rad * 0.24;
    body
}

/// Computes continuous `Dangle` (600 ms damped sway cycle + Hold) on the unified body puppet.
pub(in crate::cat::art) fn solve_dangle(frame: &Frame<'_>, mut base_pose: Pose) -> Pose {
    let mut body = canonical_lift_body(frame.reduced);
    body.snow_back = base_pose.part("snow-back").map_or(0.0, |p| p.opacity);

    let rest_t = 6.0f32.to_radians();
    let hips_da = part_angle(&base_pose.solved[HIPS]);
    let hn_da = part_angle(&base_pose.solved[HIND_NEAR_THIGH]) - hips_da;
    let hf_da = part_angle(&base_pose.solved[HIND_FAR_THIGH]) - hips_da;
    let t1_da = part_angle(&base_pose.solved[TAIL_1]) - rest_t - hips_da;
    let t2_da = part_angle(&base_pose.solved[TAIL_2]) - part_angle(&base_pose.solved[TAIL_1]);
    let t3_da = part_angle(&base_pose.solved[TAIL_3]) - part_angle(&base_pose.solved[TAIL_2]);

    // Propagate damped pelvis sway down both hanging hind legs and the lagging tail chain.
    rotate_joints(
        &mut body,
        [-2.0, -26.0],
        hips_da,
        &[
            HIPS,
            HAUNCH,
            SNOW_BACK,
            HIND_NEAR_THIGH,
            HIND_NEAR_SHIN,
            HIND_NEAR_PAW,
            HIND_FAR_THIGH,
            HIND_FAR_SHIN,
            HIND_FAR_PAW,
            TAIL_1,
            TAIL_2,
            TAIL_3,
        ],
    );
    let hn_p = body.world_pivot[HIND_NEAR_THIGH];
    rotate_joints(
        &mut body,
        hn_p,
        hn_da,
        &[HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW],
    );
    let hf_p = body.world_pivot[HIND_FAR_THIGH];
    rotate_joints(
        &mut body,
        hf_p,
        hf_da,
        &[HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW],
    );
    let p1 = body.world_pivot[TAIL_1];
    rotate_joints(&mut body, p1, t1_da, &[TAIL_1, TAIL_2, TAIL_3]);
    let p2 = body.world_pivot[TAIL_2];
    rotate_joints(&mut body, p2, t2_da, &[TAIL_2, TAIL_3]);
    body.world_angle[TAIL_3] += t3_da;

    // Loose gravity counter-droop on the hanging paws during sway (suppressed in Reduced Motion).
    if !frame.reduced {
        body.world_angle[FORE_NEAR_PAW] -= hips_da * 0.35;
        body.world_angle[FORE_FAR_PAW] -= hips_da * 0.35;
        body.world_angle[HIND_NEAR_PAW] += hn_da * 0.25;
        body.world_angle[HIND_FAR_PAW] += hf_da * 0.25;
        body.world_angle[BELL] = part_angle(&base_pose.solved[BELL]);
    } else {
        body.world_angle[BELL] = 0.0;
    }

    let (hp, ha) = head_puppet_pivot_from_pose(&base_pose);
    body.world_pivot[HEAD] = hp;
    body.world_angle[HEAD] = ha;

    base_pose.yaw = 0.0;
    base_pose.head_yaw = 0.0;
    base_pose.sit = 0.0;
    base_pose.puppet = Some(body);
    base_pose
}

/// Computes continuous `Carried` lift transition (720 ms Normal / 930 ms RM).
///
/// Keeps `base_pose`'s `lift-up-*` / `lift` body so `pose.sockets("carry")` stays anchored
/// to `[48, 25]` on the chest throughout the lift.
pub(in crate::cat::art) fn solve_carried(
    frame: &Frame<'_>,
    mut base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    if ms <= 0.0 {
        base_pose.yaw = dir * 45.0;
        base_pose.head_yaw = dir * 45.0;
        base_pose.sit = 1.0;
        base_pose.puppet = Some(PuppetBody::from_seated_pose(&base_pose));
        return base_pose;
    }
    if ms >= duration {
        base_pose.yaw = 0.0;
        base_pose.head_yaw = 0.0;
        base_pose.sit = 0.0;
        base_pose.puppet = Some(canonical_lift_body(frame.reduced));
        return base_pose;
    }

    let s = ms / duration;
    let start = canonical_sit_body(facing);
    let end = canonical_lift_body(frame.reduced);

    // Chest and head lift first; hips, dangling legs, and tail trail with gravity.
    let head_u = cruise(ramp(s, 0.00, 0.86));
    let chest_u = cruise(ramp(s, 0.00, 0.90));
    let hips_u = if dir > 0.0 {
        cruise(ramp(s, 0.08, 0.96))
    } else {
        cruise_e(s, 0.14)
    };
    let tail_t = if dir > 0.0 {
        cruise(ramp(s, 0.12, 1.00))
    } else {
        cruise_e(s, 0.04)
    };
    let tail_u = if dir > 0.0 {
        tail_t
    } else {
        tail_t - 0.02 * (std::f32::consts::TAU * tail_t).sin()
    };
    let tail_base_u = if dir > 0.0 {
        tail_t
    } else {
        tail_t + 0.12 * (std::f32::consts::TAU * tail_t).sin()
    };
    let carry_u = if dir > 0.0 {
        cruise(ramp(s, 0.05, 0.95))
    } else {
        cruise_e(s, 0.12)
    };
    let sit_u = 1.0 - carry_u;

    let head_yaw = lerp(dir * 45.0, 0.0, head_u);
    let chest_yaw = lerp(dir * 45.0, 0.0, chest_u);
    let hips_yaw = lerp(dir * 45.0, 30.0, hips_u);
    let tail_yaw = lerp(dir * 45.0, 45.0, tail_u);
    // Keep the torso plump through yaw = 0 when picking up from Left facing.
    let front_u = if dir > 0.0 {
        0.0
    } else {
        0.50 * smootherstep((1.0 - hips_yaw.abs() / 30.0).clamp(0.0, 1.0))
    };

    let drag = if frame.reduced {
        0.0
    } else {
        1.4 * (std::f32::consts::PI * hips_u).sin()
    };

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: sit_u,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: front_u,
        carry: carry_u,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0) * (1.0 - carry_u),
        is_transition: true,
    };

    for j in [
        CHEST,
        NECK,
        COLLAR,
        BELL,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[j] = lerp2(start.world_pivot[j], end.world_pivot[j], chest_u);
        body.world_angle[j] = lerp(start.world_angle[j], end.world_angle[j], chest_u);
    }
    if frame.reduced {
        body.world_angle[BELL] = 0.0;
    }

    body.world_pivot[HEAD] = lerp2(start.world_pivot[HEAD], end.world_pivot[HEAD], head_u);
    body.world_angle[HEAD] = lerp(start.world_angle[HEAD], end.world_angle[HEAD], head_u);

    for j in [HIPS, HAUNCH, SNOW_BACK, HIND_FAR_HIP, HIND_NEAR_HIP] {
        let mut p = lerp2(start.world_pivot[j], end.world_pivot[j], hips_u);
        p[1] += drag;
        body.world_pivot[j] = p;
        body.world_angle[j] = lerp(start.world_angle[j], end.world_angle[j], hips_u);
    }

    // Loose dangling forelegs and hind legs relax downward under gravity; on Left facing,
    // stagger near/far limbs so the four paws stay separated rather than stacking at x = 0.
    let (fn_u, ff_u, hn_u, hf_u) = if dir > 0.0 {
        let u = cruise(ramp(s, 0.10, 0.98));
        (u, u, u, u)
    } else {
        (
            cruise_e(ramp(s, 0.14, 1.00), 0.14),
            cruise_e(ramp(s, 0.00, 0.86), 0.14),
            cruise_e(ramp(s, 0.12, 1.00), 0.14),
            cruise_e(ramp(s, 0.00, 0.86), 0.14),
        )
    };
    for (joints, u, y_drag) in [
        (
            [FORE_NEAR_UPPER, FORE_NEAR_FORE, FORE_NEAR_PAW],
            fn_u,
            drag * 0.6,
        ),
        (
            [FORE_FAR_UPPER, FORE_FAR_FORE, FORE_FAR_PAW],
            ff_u,
            drag * 0.6,
        ),
        ([HIND_NEAR_THIGH, HIND_NEAR_SHIN, HIND_NEAR_PAW], hn_u, drag),
        ([HIND_FAR_THIGH, HIND_FAR_SHIN, HIND_FAR_PAW], hf_u, drag),
    ] {
        for j in joints {
            let mut p = lerp2(start.world_pivot[j], end.world_pivot[j], u);
            p[1] += y_drag;
            body.world_pivot[j] = p;
            body.world_angle[j] = lerp(start.world_angle[j], end.world_angle[j], u);
        }
    }

    // Tail uncurls and droops downward via FK; from Left facing, sweeps cleanly behind hips.
    let tail_base = if dir > 0.0 {
        let mut p = lerp2(start.world_pivot[TAIL_1], end.world_pivot[TAIL_1], tail_u);
        p[1] += drag;
        p
    } else {
        [
            lerp(
                start.world_pivot[TAIL_1][0],
                end.world_pivot[TAIL_1][0],
                tail_base_u,
            ),
            lerp(
                start.world_pivot[TAIL_1][1],
                end.world_pivot[TAIL_1][1],
                tail_t,
            ) + drag,
        ]
    };
    let droop_u = if dir > 0.0 {
        tail_u
    } else {
        cruise_e(ramp(s, 0.36, 1.00), 0.14)
    };
    let a1 = lerp(start.world_angle[TAIL_1], end.world_angle[TAIL_1], droop_u);
    let a2 = lerp(start.world_angle[TAIL_2], end.world_angle[TAIL_2], droop_u);
    let a3 = lerp(start.world_angle[TAIL_3], end.world_angle[TAIL_3], droop_u);
    let lift_local_d12 = rot(LIFT_TAIL_D12, LIFT_TAIL_UNROT_DEG[0].to_radians());
    let lift_local_d23 = rot(LIFT_TAIL_D23, LIFT_TAIL_UNROT_DEG[1].to_radians());
    if dir > 0.0 {
        // Blend exact seated FK vectors into local lift FK vectors so segments swing rigidly.
        let sit_d12 = [-15.0, -2.0];
        let sit_d23 = [-1.0, -9.0];
        let d12 = lerp2(sit_d12, lift_local_d12, carry_u);
        let d23 = lerp2(sit_d23, lift_local_d23, carry_u);
        body.world_pivot[TAIL_1] = tail_base;
        body.world_angle[TAIL_1] = a1;
        body.world_pivot[TAIL_2] = add(tail_base, rot(d12, a1));
        body.world_angle[TAIL_2] = a2;
        body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(d23, a2));
        body.world_angle[TAIL_3] = a3;
    } else {
        // Mirror `emit_layer` yaw-foreshortened sit/carry tracks so both sides meet smoothly at yaw=0.
        let abs_yaw = tail_yaw.abs();
        let sign = if tail_yaw >= 0.0 { 1.0 } else { -1.0 };
        let carry_gate = if tail_yaw >= 0.0 {
            (abs_yaw / 45.0).clamp(0.0, 1.0) * carry_u
        } else {
            0.0
        };
        let pose_w = (sit_u + carry_gate).clamp(0.0, 1.0);
        let scale_x = seated_tail_foreshorten(abs_yaw, pose_w);
        let eval_abs = if abs_yaw < 45.0 && pose_w > 0.0 {
            lerp(abs_yaw, 45.0, pose_w)
        } else {
            abs_yaw
        };
        let (yaw_sx, yaw_sy, yaw_r1_deg) = if eval_abs <= 22.0 {
            let u = eval_abs / 22.0;
            (lerp(0.0, 0.24, u), lerp(0.80, 0.85, u), lerp(0.0, 10.0, u))
        } else {
            let u = ((eval_abs - 22.0) / 23.0).clamp(0.0, 1.0);
            (lerp(0.24, 0.50, u), lerp(0.85, 0.90, u), lerp(10.0, 8.0, u))
        };
        let sit_gate = if abs_yaw < 45.0 && sit_u > 0.0 {
            sit_u
        } else {
            (abs_yaw / 30.0).clamp(0.0, 1.0) * sit_u
        };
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
        body.world_pivot[TAIL_1] = tail_base;
        body.world_angle[TAIL_1] = a1;
        body.world_pivot[TAIL_2] = add(tail_base, [r12[0] * scale_x, r12[1]]);
        body.world_angle[TAIL_2] = a2;
        body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], [r23[0] * scale_x, r23[1]]);
        body.world_angle[TAIL_3] = a3;
    }

    base_pose.yaw = chest_yaw;
    base_pose.head_yaw = head_yaw;
    base_pose.sit = sit_u;
    base_pose.puppet = Some(body);
    base_pose
}
