//! Unified body puppet solvers for `SitFront` (front-facing seated pose and its
//! entry/exit transitions) and seated `Turn` (`Cue::SwapFacing` while seated).

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add,
    canonical_sit_body, cruise, cruise_e, head_puppet_pivot_from_pose, lerp, lerp2, part_angle,
    paw_sole_offset, ramp, rot, smootherstep, step_sole, sub, sync_pose_parts_from_puppet,
    write_leg, write_tail_fk,
};
use crate::cat::art::{Art, Facing, PARTS, Pose, SEATED_TURN_SWAP};
use crate::cat::{Frame, Stage};

/// Canonical front-facing seated (`SitFront`) puppet skeleton (`yaw = 0°, sit = 1, front = 1`).
///
/// The tail remains curled on the cat's back side (`-facing.sign()`) so turning 45 deg
/// toward the viewer never whips the tail across the rump in 360 ms.
pub(in crate::cat::art) fn canonical_sit_front_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let mut wp = [[0.0f32; 2]; PARTS];
    let wa = [0.0f32; PARTS];

    wp[HIPS] = [0.0, -14.5];
    wp[CHEST] = [0.0, -15.0];
    wp[HAUNCH] = [0.0, -14.5];
    wp[NECK] = [0.0, -20.0];
    wp[COLLAR] = [0.0, -21.0];
    wp[BELL] = [0.0, -18.0];
    wp[HEAD] = [0.0, -24.0];
    wp[SNOW_BACK] = [-10.0 * s, -17.0];

    wp[HIND_FAR_HIP] = [6.0 * s, -14.0];
    wp[HIND_NEAR_HIP] = [-6.0 * s, -14.0];
    wp[FORE_FAR_SHOULDER] = [6.0 * s, -16.0];
    wp[FORE_NEAR_SHOULDER] = [-6.0 * s, -16.0];

    let mut body = PuppetBody {
        chest_yaw: 0.0,
        hips_yaw: 0.0,
        tail_yaw: s * 45.0,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 1.0,
        carry: 0.0,
        curl: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 1.0,
        is_transition: false,
    };

    // Keep screen-left sole at (-4.75, 0) and screen-right sole at (+6.25, 0) on both
    // facings so contact tracking across the sit-front layout endpoint has zero slip.
    let (fn_hip, fn_sole, ff_hip, ff_sole) = if s > 0.0 {
        ([-6.0, -16.0], [-4.75, 0.0], [7.0, -15.0], [6.25, 0.0])
    } else {
        ([7.0, -15.0], [6.25, 0.0], [-6.0, -16.0], [-4.75, 0.0])
    };
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        0.0,
        6.7,
        7.0,
        0.0,
        0.0,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        0.0,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    // Tucked outer hind paws peeking cleanly at the bottom corners of cat-front-hips.
    let hn_sole = [-11.0 * s, -1.6];
    let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, 0.0));
    body.world_pivot[HIND_NEAR_THIGH] = [-6.0 * s, -11.0];
    body.world_pivot[HIND_NEAR_SHIN] = [hn_ankle[0], hn_ankle[1] - 0.5];
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;

    let hf_sole = [9.5 * s, -1.6];
    let hf_ankle = sub(hf_sole, paw_sole_offset(HIND_FAR_PAW, 0.0));
    body.world_pivot[HIND_FAR_THIGH] = [12.0 * s, -8.0];
    body.world_pivot[HIND_FAR_SHIN] = [10.0 * s, -10.0];
    body.world_pivot[HIND_FAR_PAW] = hf_ankle;

    write_tail_fk(&mut body, [-11.0 * s, -7.0], 0.0, 0.0, 0.0, s * 45.0, 1.0);
    body
}

/// Composes live `SitFront` Hold sub-beat overlays (head glance, sigh, tail swish) on top of
/// `canonical_sit_front_body`.
fn from_sit_front_pose(pose: &Pose) -> PuppetBody {
    let mut body = canonical_sit_front_body(pose.facing);
    body.snow_back = pose.part("snow-back").map_or(0.0, |p| p.opacity);

    let (hp, ha) = head_puppet_pivot_from_pose(pose);
    body.world_pivot[HEAD] = hp;
    body.world_angle[HEAD] = ha;

    let t1 = part_angle(&pose.solved[TAIL_1]);
    let t2 = part_angle(&pose.solved[TAIL_2]);
    let t3 = part_angle(&pose.solved[TAIL_3]);
    if t1.abs() + t2.abs() + t3.abs() > 1e-4 {
        let p1 = body.world_pivot[TAIL_1];
        let d12 = sub(body.world_pivot[TAIL_2], p1);
        let d23 = sub(body.world_pivot[TAIL_3], body.world_pivot[TAIL_2]);
        body.world_angle[TAIL_1] += t1;
        body.world_pivot[TAIL_2] = add(p1, rot(d12, t1));
        body.world_angle[TAIL_2] += t2;
        body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(d23, t2));
        body.world_angle[TAIL_3] += t3;
    }
    body
}

/// Computes continuous `SitFront` across `Clip` (360 / 540 ms), `Hold`, and `Exit` (360 / 540 ms).
pub(in crate::cat::art) fn solve_sit_front(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    clip_dur: f32,
    exit_dur: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;

    if frame.stage == Stage::Hold {
        let mut p = base_pose;
        p.yaw = 0.0;
        p.head_yaw = 0.0;
        p.sit = 1.0;
        p.puppet = Some(from_sit_front_pose(&p));
        return p;
    }

    let is_exit = frame.stage == Stage::Exit;
    let duration = if is_exit { exit_dur } else { clip_dur };
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    let at_sit = (!is_exit && ms <= 0.0) || (is_exit && ms >= duration);
    if at_sit {
        let mut p = base_pose;
        p.yaw = dir * 45.0;
        p.head_yaw = dir * 45.0;
        p.sit = 1.0;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        return p;
    }
    let at_front = (!is_exit && ms >= duration) || (is_exit && ms <= 0.0);
    if at_front {
        let mut p = base_pose;
        p.yaw = 0.0;
        p.head_yaw = 0.0;
        p.sit = 1.0;
        p.puppet = Some(from_sit_front_pose(&p));
        return p;
    }

    let u = ms / duration;
    let sit = canonical_sit_body(facing);
    let front_end = canonical_sit_front_body(facing);

    // Head leads turning both toward and away from the viewer.
    let (head_u, chest_u, hips_u, front_u, tail_u) = if !is_exit {
        (
            cruise(ramp(u, 0.00, 0.85)),
            cruise(ramp(u, 0.08, 0.94)),
            cruise(ramp(u, 0.10, 0.96)),
            smootherstep(ramp(u, 0.10, 0.96)),
            cruise(ramp(u, 0.14, 1.00)),
        )
    } else {
        (
            1.0 - cruise(ramp(u, 0.00, 0.85)),
            1.0 - cruise(ramp(u, 0.08, 0.94)),
            1.0 - cruise(ramp(u, 0.10, 0.96)),
            1.0 - smootherstep(ramp(u, 0.10, 0.96)),
            1.0 - cruise(ramp(u, 0.14, 1.00)),
        )
    };

    let head_yaw = lerp(dir * 45.0, 0.0, head_u);
    let chest_yaw = lerp(dir * 45.0, 0.0, chest_u);
    let hips_yaw = lerp(dir * 45.0, 0.0, hips_u);
    let tail_yaw = dir * 45.0;

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: front_u,
        carry: 0.0,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    body.world_pivot[HIPS] = lerp2(sit.world_pivot[HIPS], front_end.world_pivot[HIPS], hips_u);
    body.world_pivot[CHEST] = lerp2(
        sit.world_pivot[CHEST],
        front_end.world_pivot[CHEST],
        chest_u,
    );
    body.world_pivot[HAUNCH] = lerp2(
        sit.world_pivot[HAUNCH],
        front_end.world_pivot[HAUNCH],
        hips_u,
    );
    body.world_pivot[NECK] = lerp2(sit.world_pivot[NECK], front_end.world_pivot[NECK], chest_u);
    body.world_pivot[COLLAR] = lerp2(
        sit.world_pivot[COLLAR],
        front_end.world_pivot[COLLAR],
        chest_u,
    );
    body.world_pivot[BELL] = lerp2(sit.world_pivot[BELL], front_end.world_pivot[BELL], chest_u);
    body.world_pivot[HEAD] = lerp2(sit.world_pivot[HEAD], front_end.world_pivot[HEAD], head_u);
    body.world_pivot[SNOW_BACK] = lerp2(
        sit.world_pivot[SNOW_BACK],
        front_end.world_pivot[SNOW_BACK],
        hips_u,
    );
    if !frame.reduced {
        body.world_angle[HEAD] = (head_yaw - chest_yaw).to_radians() * 0.08;
        body.world_angle[CHEST] = (chest_yaw - hips_yaw).to_radians() * 0.06;
    }

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(sit.world_pivot[cap], front_end.world_pivot[cap], hips_u);
    }

    // Small alternating front-paw steps so one forepaw always stays solidly planted at y = 0.
    let fn_s0 = add(
        sit.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 45.0),
    );
    let fn_s1 = add(
        front_end.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, 0.0),
    );
    let ff_s0 = add(
        sit.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 45.0),
    );
    let ff_s1 = add(
        front_end.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, 0.0),
    );

    let lift = if frame.reduced { 1.35 } else { 1.75 };
    let (ff_sole, fn_sole) = if !is_exit {
        (
            step_sole(u, ff_s0[0], ff_s0[1], ff_s1[0], ff_s1[1], 0.04, 0.46, lift),
            step_sole(u, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.50, 0.96, lift),
        )
    } else {
        (
            step_sole(u, ff_s1[0], ff_s1[1], ff_s0[0], ff_s0[1], 0.50, 0.96, lift),
            step_sole(u, fn_s1[0], fn_s1[1], fn_s0[0], fn_s0[1], 0.04, 0.46, lift),
        )
    };

    let fn_hip = lerp2(
        sit.world_pivot[FORE_NEAR_UPPER],
        front_end.world_pivot[FORE_NEAR_UPPER],
        chest_u,
    );
    let ff_hip = lerp2(
        sit.world_pivot[FORE_FAR_UPPER],
        front_end.world_pivot[FORE_FAR_UPPER],
        chest_u,
    );
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        chest_yaw,
        6.7,
        7.0,
        0.0,
        0.0,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        chest_yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    // Tucked hind paws glide cleanly above the ground line.
    let hn_s0 = add(
        sit.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 45.0),
    );
    let hn_s1 = add(
        front_end.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, 0.0),
    );
    let hn_sole = lerp2(hn_s0, hn_s1, hips_u);
    let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, hips_yaw));
    body.world_pivot[HIND_NEAR_THIGH] = lerp2(
        sit.world_pivot[HIND_NEAR_THIGH],
        front_end.world_pivot[HIND_NEAR_THIGH],
        hips_u,
    );
    body.world_pivot[HIND_NEAR_SHIN] = [hn_ankle[0], hn_ankle[1] - 0.5];
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;

    body.world_pivot[HIND_FAR_THIGH] = lerp2(
        sit.world_pivot[HIND_FAR_THIGH],
        front_end.world_pivot[HIND_FAR_THIGH],
        hips_u,
    );
    body.world_pivot[HIND_FAR_SHIN] = lerp2(
        sit.world_pivot[HIND_FAR_SHIN],
        front_end.world_pivot[HIND_FAR_SHIN],
        hips_u,
    );
    let hf_sole = add(
        front_end.world_pivot[HIND_FAR_PAW],
        paw_sole_offset(HIND_FAR_PAW, 0.0),
    );
    body.world_pivot[HIND_FAR_PAW] = lerp2(
        sit.world_pivot[HIND_FAR_PAW],
        sub(hf_sole, paw_sole_offset(HIND_FAR_PAW, hips_yaw)),
        front_u,
    );

    let tail_base = lerp2(
        sit.world_pivot[TAIL_1],
        front_end.world_pivot[TAIL_1],
        tail_u,
    );
    write_tail_fk(&mut body, tail_base, 0.0, 0.0, 0.0, tail_yaw, 1.0);

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, false);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous seated `Turn` (1600 ms Normal / 1860 ms RM, both directions).
///
/// The solver depends only on `(from, ms, reduced)` where `from` is invariant across
/// `Cue::SwapFacing` (`800 / 930 ms`), guaranteeing zero discontinuity at the midpoint.
pub(in crate::cat::art) fn solve_seated_turn(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    snow: f32,
) -> Pose {
    let swap = SEATED_TURN_SWAP[frame.reduced as usize] as f32;
    let duration = 2.0 * swap;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);
    let from = if ms >= swap {
        frame.facing.reverse()
    } else {
        frame.facing
    };
    let to = from.reverse();
    let dir = from.sign() as f32;

    if ms <= 0.0 {
        let mut p = base_pose;
        p.yaw = dir * 45.0;
        p.head_yaw = dir * 45.0;
        p.sit = 1.0;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        return p;
    }
    if ms >= duration {
        let mut p = base_pose;
        p.yaw = -dir * 45.0;
        p.head_yaw = -dir * 45.0;
        p.sit = 1.0;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        return p;
    }

    let s = ms / duration;
    let start_body = canonical_sit_body(from);
    let end_body = canonical_sit_body(to);

    // Head leads the turn; chest, hips, and curled tail follow in sync with the forepaw steps
    // so the head does not stall at the end while the far forepaw is still crossing over.
    let head_u = cruise_e(ramp(s, 0.00, 0.90), 0.14);
    let chest_u = cruise_e(ramp(s, 0.07, 0.95), 0.14);
    let hips_u = cruise_e(ramp(s, 0.11, 0.98), 0.14);
    let tail_u = cruise_e(ramp(s, 0.13, 1.00), 0.14);

    let head_yaw = lerp(dir * 45.0, -dir * 45.0, head_u);
    let chest_yaw = lerp(dir * 45.0, -dir * 45.0, chest_u);
    let hips_yaw = lerp(dir * 45.0, -dir * 45.0, hips_u);
    let tail_yaw = lerp(dir * 45.0, -dir * 45.0, tail_u);

    let front = smootherstep((1.0 - hips_yaw.abs() / 45.0).clamp(0.0, 1.0));
    let lin_c = chest_yaw / 45.0;
    let lin_h = hips_yaw / 45.0;
    let lin_t = tail_yaw / 45.0;

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front,
        carry: 0.0,
        curl: 0.0,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    body.world_pivot[HIPS] = [-4.0 * lin_h, lerp(-15.5, -14.5, front)];
    body.world_pivot[CHEST] = [4.0 * lin_c, lerp(-14.0, -15.0, front)];
    body.world_pivot[HAUNCH] = [-10.5 * lin_h, lerp(-10.5, -14.5, front)];
    body.world_pivot[NECK] = [2.5 * lin_c, lerp(-22.0, -20.0, front)];
    body.world_pivot[COLLAR] = [2.5 * lin_c, lerp(-22.2, -21.0, front)];
    let bell_lin = lerp2(
        start_body.world_pivot[BELL],
        end_body.world_pivot[BELL],
        chest_u,
    );
    body.world_pivot[BELL] = lerp2(bell_lin, [0.0, -18.0], front);
    body.world_pivot[HEAD] = [4.5 * (head_yaw / 45.0), -24.0];
    body.world_pivot[SNOW_BACK] = [-12.0 * lin_h, lerp(-18.0, -17.0, front)];
    if !frame.reduced {
        body.world_angle[HEAD] = (head_yaw - chest_yaw).to_radians() * 0.10;
        body.world_angle[CHEST] = (chest_yaw - hips_yaw).to_radians() * 0.08;
    }

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(
            start_body.world_pivot[cap],
            end_body.world_pivot[cap],
            hips_u,
        );
    }

    // Four alternating small front-paw steps (two per half, one paw always planted).
    // Half 1 opens into a balanced symmetric front stance (-4.4 / +5.0).
    // In Half 2 (`s >= 0.50`), `fore-near` steps first onto the new near side (`+0.75 * dir`)
    // keeping >= 4.25 pt separation through `s = 0.72` while `chest_u` turns in lockstep,
    // then `fore-far` steps behind `bib` to the new far side (`-10.25 * dir`) finishing
    // together with the torso at `s = 0.94` instead of dragging late after the head stops.
    let fn_x0 = -0.75 * dir;
    let fn_xm = -4.4 * dir;
    let fn_x1 = 0.75 * dir;
    let ff_x0 = 10.25 * dir;
    let ff_xm = 5.0 * dir;
    let ff_x1 = -10.25 * dir;

    let lift_fn = if frame.reduced { 1.45 } else { 1.95 };
    let lift_ff = if frame.reduced { 1.80 } else { 2.35 };

    let fn_sole = if s < 0.50 {
        step_sole(s, fn_x0, 0.0, fn_xm, 0.0, 0.28, 0.49, lift_fn)
    } else {
        step_sole(s, fn_xm, 0.0, fn_x1, 0.0, 0.51, 0.70, lift_fn)
    };
    let mut ff_sole = if s < 0.50 {
        step_sole(s, ff_x0, -1.0, ff_xm, -0.35, 0.04, 0.26, lift_ff)
    } else {
        step_sole(s, ff_xm, -0.35, ff_x1, -0.45, 0.72, 0.94, lift_ff)
    };
    if s > 0.94 {
        ff_sole[1] = lerp(-0.45, -1.0, smootherstep(ramp(s, 0.94, 1.0)));
    }

    // Keep each seated foreleg shoulder aligned cleanly under the turning chest throughout
    // both halves (matching exact `start_body` / `end_body` offsets at `s = 0` and `s = 1`,
    // while softly pulling `fore-far`'s shoulder toward the chest center in Half 2 so it
    // never drifts out past the trailing flank before `fore-far` steps across).
    let fn_hip_off = lerp(-1.25 * dir, 1.25 * dir, chest_u);
    let ff_hip_off = lerp(0.75 * dir, -0.75 * dir, chest_u);
    let ff_tuck_in = (std::f32::consts::PI * ramp(s, 0.50, 0.92)).sin();
    let fn_hip = [fn_sole[0] + fn_hip_off, lerp(-16.0, -15.5, front)];
    let ff_hip_raw = ff_sole[0] + ff_hip_off;
    let ff_hip = [
        lerp(
            ff_hip_raw,
            body.world_pivot[CHEST][0] + 1.5 * dir,
            0.30 * ff_tuck_in,
        ),
        lerp(-16.0, -15.5, front),
    ];
    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        chest_yaw,
        6.7,
        7.0,
        0.0,
        0.0,
    );
    write_leg(
        &mut body,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        ff_hip,
        ff_sole,
        chest_yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    // Near hind paw tucks cleanly behind the front paws as the seated rump turns through yaw = 0.
    let hn_sole = [lerp(-7.75 * dir, 7.75 * dir, hips_u), -1.0 - 3.0 * front];
    let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, hips_yaw));
    body.world_pivot[HIND_NEAR_THIGH] = lerp2(
        start_body.world_pivot[HIND_NEAR_THIGH],
        end_body.world_pivot[HIND_NEAR_THIGH],
        hips_u,
    );
    body.world_pivot[HIND_NEAR_SHIN] = [hn_ankle[0], hn_ankle[1] - 0.5];
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;

    body.world_pivot[HIND_FAR_THIGH] = lerp2(
        start_body.world_pivot[HIND_FAR_THIGH],
        end_body.world_pivot[HIND_FAR_THIGH],
        hips_u,
    );
    body.world_pivot[HIND_FAR_SHIN] = lerp2(
        start_body.world_pivot[HIND_FAR_SHIN],
        end_body.world_pivot[HIND_FAR_SHIN],
        hips_u,
    );
    let hf_front_ankle = sub([6.5 * dir, -1.8], paw_sole_offset(HIND_FAR_PAW, hips_yaw));
    body.world_pivot[HIND_FAR_PAW] = lerp2(
        lerp2(
            start_body.world_pivot[HIND_FAR_PAW],
            end_body.world_pivot[HIND_FAR_PAW],
            hips_u,
        ),
        hf_front_ankle,
        front,
    );

    // Tail sweeps smoothly behind the seated rump, narrowing to zero width at yaw = 0.
    let tail_tuck = 4.0 * (1.0 - lin_t.abs()).powi(2);
    let tail_base = [-16.0 * lin_t, -7.0 - tail_tuck];
    write_tail_fk(&mut body, tail_base, 0.0, 0.0, 0.0, tail_yaw, 1.0);

    let mut pose = art_active.solve_stand(frame.facing, frame.reduced, snow);
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, false);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}
