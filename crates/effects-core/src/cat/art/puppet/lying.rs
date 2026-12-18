//! Unified continuous body puppet solvers for the lying family:
//! `Loaf` (Clip / Hold / Exit), `LieDown`, `Sleep` (with `SleepSigh` / `DreamTwitch`),
//! and `WakeUp`.

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add,
    canonical_sit_body, cruise, lerp, lerp_angle, lerp2, paw_sole_offset, ramp, smootherstep,
    smoothstep, solve_leg_ik, step_sole, sub, sync_pose_parts_from_puppet, write_leg,
    write_tail_fk,
};
use crate::cat::art::{Art, Facing, PARTS, Pose};
use crate::cat::{Beat, Frame, Stage};

/// Canonical resting `Loaf` puppet skeleton (`yaw = ±45 deg`, `sit = 1`, `curl = 1`).
pub(super) fn canonical_loaf_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = s * 45.0;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = if s > 0.0 { [-4.0, -15.5] } else { [8.0, -15.5] };
    wp[CHEST] = if s > 0.0 { [7.0, -10.0] } else { [-8.5, -10.0] };
    wp[HAUNCH] = [-12.5 * s, -10.5];
    wa[HAUNCH] = -4.0f32.to_radians() * s;

    wp[NECK] = [6.5 * s, -13.8];
    wp[COLLAR] = [6.5 * s, -13.8];
    wp[HEAD] = [8.4654 * s, -15.5181];
    wa[HEAD] = 2.0f32.to_radians() * s;
    wp[BELL] = if s > 0.0 {
        [10.125, -11.5]
    } else {
        [-10.43, -12.01]
    };
    wp[SNOW_BACK] = [-14.25 * s, -29.0];

    wp[HIND_FAR_HIP] = [-8.0 * s, -12.0];
    wp[HIND_NEAR_HIP] = [-10.0 * s, -11.0];
    wp[FORE_FAR_SHOULDER] = [8.0 * s, -12.0];
    wp[FORE_NEAR_SHOULDER] = [0.0, -12.0];

    let mut body = PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 1.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 1.0,
        is_transition: false,
    };

    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        [4.0 * s, -11.5],
        [6.25 * s, 0.0],
        yaw,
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
        [11.0 * s, -11.5],
        [13.25 * s, -1.0],
        yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    // Hind legs folded horizontally high inside the loaf cushion so they stay occluded even at yaw = 0.
    body.world_pivot[HIND_NEAR_THIGH] = [-7.0 * s, -18.5];
    body.world_angle[HIND_NEAR_THIGH] = 85.0f32.to_radians() * s;
    body.world_pivot[HIND_NEAR_SHIN] = [-10.0 * s, -11.0];
    body.world_angle[HIND_NEAR_SHIN] = -24.0f32.to_radians() * s;
    body.world_pivot[HIND_NEAR_PAW] = [-9.5 * s, -9.0];
    body.world_pivot[HIND_FAR_THIGH] = [-6.0 * s, -18.5];
    body.world_angle[HIND_FAR_THIGH] = 85.0f32.to_radians() * s;
    body.world_pivot[HIND_FAR_SHIN] = [-6.0 * s, -12.0];
    body.world_pivot[HIND_FAR_PAW] = [-6.0 * s, -10.0];

    // Tail root matches `cat-tuck-tail` / `cat-left-tuck-tail` pivot (`[-23*s, -14]`).
    body.world_pivot[TAIL_1] = [-23.0 * s, -14.0];
    body.world_pivot[TAIL_2] = [-23.0 * s, -14.0];
    body.world_pivot[TAIL_3] = [-23.0 * s, -14.0];
    body
}

/// Canonical resting `Sleep` puppet skeleton shared across both facings
/// (`yaw = +45 deg`, `sit = 1`, `curl = 2`; eyes driven by `expressions.rs`).
pub(super) fn canonical_sleep_body() -> PuppetBody {
    let yaw = 45.0;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-3.5, -16.0];
    wp[CHEST] = [9.0, -9.0];
    wp[HAUNCH] = [-11.0, -10.0];
    wp[NECK] = [6.5, -12.0];
    wp[COLLAR] = [6.5, -12.0];
    wp[BELL] = [9.0, -10.5];
    wp[HEAD] = [8.049_164, -9.601_587];
    wa[HEAD] = 9.0f32.to_radians();
    wp[SNOW_BACK] = [-15.25, -29.33];

    wp[HIND_FAR_HIP] = [-8.0, -12.0];
    wp[HIND_NEAR_HIP] = [-10.0, -11.0];
    wp[FORE_FAR_SHOULDER] = [12.0, -11.0];
    wp[FORE_NEAR_SHOULDER] = [6.0, -11.0];

    let mut body = PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: 2.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 1.0,
        is_transition: false,
    };

    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        [10.5, -12.0],
        [14.75, -1.83],
        yaw,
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
        [16.0, -12.0],
        [20.25, -3.33],
        yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    body.world_pivot[HIND_NEAR_THIGH] = [-7.0, -18.5];
    body.world_angle[HIND_NEAR_THIGH] = 85.0f32.to_radians();
    body.world_pivot[HIND_NEAR_SHIN] = [-10.0, -11.0];
    body.world_pivot[HIND_NEAR_PAW] = [-9.5, -9.0];
    body.world_pivot[HIND_FAR_THIGH] = [-6.0, -18.5];
    body.world_angle[HIND_FAR_THIGH] = 85.0f32.to_radians();
    body.world_pivot[HIND_FAR_SHIN] = [-6.0, -12.0];
    body.world_pivot[HIND_FAR_PAW] = [-6.0, -10.0];

    body.world_pivot[TAIL_1] = [-27.0, -15.33];
    body.world_pivot[TAIL_2] = [-27.0, -15.33];
    body.world_pivot[TAIL_3] = [-27.0, -15.33];
    body
}

#[inline]
fn sine_in_out(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    0.5 * (1.0 - (std::f32::consts::PI * x).cos())
}

/// Syncs `pose.parts` / `pose.solved` from `body`, hiding far hind leg and (once tucked) near hind leg.
fn sync_lying_pose_parts(
    pose: &mut Pose,
    body: &PuppetBody,
    head_yaw: f32,
    include_hind_near: bool,
) {
    sync_pose_parts_from_puppet(pose, body, head_yaw, false);
    if !include_hind_near {
        for name in [
            "hind-near-hip",
            "hind-near-thigh",
            "hind-near-shin",
            "hind-near-paw",
        ] {
            pose.set_opacity(name, 0.0);
        }
    }
}

fn finish_rest_loaf(mut pose: Pose, facing: Facing, frame: &Frame<'_>, snow: f32) -> Pose {
    let dir = facing.sign() as f32;
    let mut body = canonical_loaf_body(facing);
    body.snow_back = snow.clamp(0.0, 1.0);

    // Apply subtle live sub-beat motion in Loaf Hold (`SitSigh`, `EarTwitch`, `HeadGlance`, blinks).
    if let Some((beat, time)) = frame.beat {
        let ms = time as f32;
        match beat {
            Beat::SitSigh => {
                let dur = if frame.reduced { 3200.0 } else { 2200.0 };
                let u = (ms / dur).clamp(0.0, 1.0);
                let swell = (std::f32::consts::PI * u).sin();
                let amp = if frame.reduced { 0.04 } else { 0.07 };
                body.curl = 1.0 + amp * swell;
                body.world_pivot[SNOW_BACK][1] -= if frame.reduced { 0.25 } else { 0.45 } * swell;
                body.world_pivot[HEAD][1] -= if frame.reduced { 0.15 } else { 0.30 } * swell;
            }
            Beat::HeadGlance => {
                let dur = if frame.reduced { 1200.0 } else { 900.0 };
                let u = (ms / dur).clamp(0.0, 1.0);
                let wave = (std::f32::consts::PI * u).sin();
                let g = frame.glance.clamp(-1.0, 1.0);
                let max_yaw = if frame.reduced { 8.0 } else { 14.0 };
                pose.head_yaw = (dir * 45.0 + g * max_yaw * wave).clamp(-75.0, 75.0);
                body.world_angle[HEAD] += (2.5 * g * wave).to_radians();
            }
            Beat::EarTwitch if !frame.reduced => {
                let u = (ms / 240.0).clamp(0.0, 1.0);
                let w = (std::f32::consts::TAU * u).sin() * (1.0 - u);
                body.world_angle[HEAD] += (1.2 * w * dir).to_radians();
            }
            _ => {}
        }
    }

    pose.yaw = dir * 45.0;
    if !matches!(frame.beat, Some((Beat::HeadGlance, _))) {
        pose.head_yaw = dir * 45.0;
    }
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous `Loaf`:
/// - `Stage::Clip`: `Sit -> Loaf` (forepaws walk forward, chest lowers, hips round, tail wraps).
/// - `Stage::Hold`: resting loaf with continuous beats and drowsy puppet head.
/// - `Stage::Exit`: `Loaf -> Sit` (eyes open, head lifts, forepaws un-tuck and push torso upright).
pub(in crate::cat::art) fn solve_loaf(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    exit_duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;

    match frame.stage {
        Stage::Hold => finish_rest_loaf(base_pose, facing, frame, snow),
        Stage::Clip => {
            let ms = (frame.local_ms as f32).clamp(0.0, duration);
            if ms <= 0.0 {
                let mut p = base_pose;
                p.puppet = Some(PuppetBody::from_seated_pose(&p));
                p.yaw = dir * 45.0;
                p.head_yaw = dir * 45.0;
                p.sit = 1.0;
                return p;
            }
            if ms >= duration {
                return finish_rest_loaf(base_pose, facing, frame, snow);
            }

            let s = ms / duration;
            let sit = canonical_sit_body(facing);
            let loaf = canonical_loaf_body(facing);
            let yaw = dir * 45.0;

            let curl_u = cruise(ramp(s, 0.14, 0.94));
            let lower_u = smootherstep(ramp(s, 0.22, 0.88));
            let head_u = smootherstep(ramp(s, 0.18, 0.86));
            let hips_u = cruise(ramp(s, 0.20, 0.90));
            let lean = (std::f32::consts::PI * ramp(s, 0.02, 0.44)).sin();

            let mut body = PuppetBody {
                chest_yaw: yaw,
                hips_yaw: yaw,
                tail_yaw: yaw,
                sit: 1.0,
                crouch: 0.0,
                bat: 0.0,
                hug: 0.0,
                front: 0.0,
                carry: 0.0,
                curl: curl_u,
                world_pivot: [[0.0; 2]; PARTS],
                world_angle: [0.0; PARTS],
                snow_back: snow.clamp(0.0, 1.0),
                is_transition: true,
            };

            // Torso settles downward and rounds into loaf dome after forepaws step forward.
            let mut hc = lerp2(sit.world_pivot[HIPS], loaf.world_pivot[HIPS], hips_u);
            hc[0] += 0.6 * dir * lean;
            body.world_pivot[HIPS] = hc;
            body.world_angle[HIPS] = lerp(sit.world_angle[HIPS], loaf.world_angle[HIPS], hips_u)
                + 2.0f32.to_radians() * dir * lean;

            let mut cc = lerp2(sit.world_pivot[CHEST], loaf.world_pivot[CHEST], lower_u);
            cc[0] += 1.0 * dir * lean;
            body.world_pivot[CHEST] = cc;
            body.world_angle[CHEST] = 2.0f32.to_radians() * dir * lean;

            body.world_pivot[HAUNCH] =
                lerp2(sit.world_pivot[HAUNCH], loaf.world_pivot[HAUNCH], hips_u);
            body.world_angle[HAUNCH] =
                lerp(sit.world_angle[HAUNCH], loaf.world_angle[HAUNCH], hips_u);

            let mut neck = lerp2(sit.world_pivot[NECK], loaf.world_pivot[NECK], lower_u);
            neck[0] += 1.0 * dir * lean;
            body.world_pivot[NECK] = neck;
            body.world_pivot[COLLAR] = neck;

            let mut hp = lerp2(sit.world_pivot[HEAD], loaf.world_pivot[HEAD], head_u);
            hp[0] += 1.2 * dir * lean;
            if !frame.reduced {
                hp[1] += 0.4 * (std::f32::consts::PI * ramp(s, 0.72, 1.0)).sin();
            }
            body.world_pivot[HEAD] = hp;
            body.world_angle[HEAD] = lerp(sit.world_angle[HEAD], loaf.world_angle[HEAD], head_u)
                + (if frame.reduced { 1.0f32 } else { 2.2 }).to_radians() * dir * lean;

            let mut bell = lerp2(sit.world_pivot[BELL], loaf.world_pivot[BELL], lower_u);
            bell[0] += 1.0 * dir * lean;
            body.world_pivot[BELL] = bell;
            body.world_angle[BELL] = if frame.reduced {
                0.0
            } else {
                -4.5f32.to_radians() * dir * (std::f32::consts::PI * ramp(s, 0.16, 0.80)).sin()
            };

            // Snow rides smoothly up the rounding back crest while staying on opaque fur.
            let snow_u = smootherstep(ramp(s, 0.18, 0.90));
            let mut sb = lerp2(
                sit.world_pivot[SNOW_BACK],
                loaf.world_pivot[SNOW_BACK],
                snow_u,
            );
            sb[1] += 1.5 * (std::f32::consts::PI * snow_u).sin();
            body.world_pivot[SNOW_BACK] = sb;
            body.world_angle[SNOW_BACK] = lerp(
                sit.world_angle[SNOW_BACK],
                loaf.world_angle[SNOW_BACK],
                snow_u,
            );

            for cap in [
                HIND_FAR_HIP,
                HIND_NEAR_HIP,
                FORE_FAR_SHOULDER,
                FORE_NEAR_SHOULDER,
            ] {
                body.world_pivot[cap] = lerp2(sit.world_pivot[cap], loaf.world_pivot[cap], lower_u);
            }

            // Forepaws walk forward alternately with zero slip, then elbows fold beneath chest.
            let fn_s0 = add(
                sit.world_pivot[FORE_NEAR_PAW],
                paw_sole_offset(FORE_NEAR_PAW, yaw),
            );
            let fn_s1 = add(
                loaf.world_pivot[FORE_NEAR_PAW],
                paw_sole_offset(FORE_NEAR_PAW, yaw),
            );
            let ff_s0 = add(
                sit.world_pivot[FORE_FAR_PAW],
                paw_sole_offset(FORE_FAR_PAW, yaw),
            );
            let ff_s1 = add(
                loaf.world_pivot[FORE_FAR_PAW],
                paw_sole_offset(FORE_FAR_PAW, yaw),
            );

            let lift_f = if frame.reduced { 1.3 } else { 1.8 };
            let lift_n = if frame.reduced { 1.4 } else { 2.0 };
            let ff_brace = lerp(
                ff_s1[1],
                -0.35,
                smootherstep(ramp(s, 0.24, 0.34)) * (1.0 - smootherstep(ramp(s, 0.52, 0.64))),
            );
            let ff_sole = step_sole(
                s, ff_s0[0], ff_s0[1], ff_s1[0], ff_brace, 0.04, 0.28, lift_f,
            );
            let fn_sole = step_sole(
                s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.24, 0.56, lift_n,
            );

            let fn_hip = lerp2(
                sit.world_pivot[FORE_NEAR_UPPER],
                loaf.world_pivot[FORE_NEAR_UPPER],
                lower_u,
            );
            let ff_hip = lerp2(
                sit.world_pivot[FORE_FAR_UPPER],
                loaf.world_pivot[FORE_FAR_UPPER],
                lower_u,
            );
            // Bend elbows during visible foreleg walk/descent, then straighten to 0 as curl reaches 1
            // so dual-complex forearm collapse stays strictly zero-area.
            let bend_u = (std::f32::consts::PI * ramp(s, 0.14, 0.88)).sin();
            write_leg(
                &mut body,
                FORE_NEAR_UPPER,
                FORE_NEAR_FORE,
                FORE_NEAR_PAW,
                fn_hip,
                fn_sole,
                yaw,
                6.7,
                7.0,
                -0.42 * dir * bend_u,
                0.0,
            );
            write_leg(
                &mut body,
                FORE_FAR_UPPER,
                FORE_FAR_FORE,
                FORE_FAR_PAW,
                ff_hip,
                ff_sole,
                yaw,
                6.7,
                6.7,
                -0.42 * dir * bend_u,
                0.0,
            );

            // Near hind lifts off floor vertically before tucking inside the loaf cushion.
            let hn_s0 = add(
                sit.world_pivot[HIND_NEAR_PAW],
                paw_sole_offset(HIND_NEAR_PAW, yaw),
            );
            let hn_tuck = smootherstep(ramp(s, 0.16, 0.62));
            let hn_sole = step_sole(
                s,
                hn_s0[0],
                hn_s0[1],
                loaf.world_pivot[HIND_NEAR_PAW][0],
                loaf.world_pivot[HIND_NEAR_PAW][1],
                0.16,
                0.62,
                1.6,
            );
            let hn_off = paw_sole_offset(HIND_NEAR_PAW, yaw);
            let hn_ankle = sub(hn_sole, hn_off);
            let hn_hip = lerp2(
                sit.world_pivot[HIND_NEAR_THIGH],
                loaf.world_pivot[HIND_NEAR_THIGH],
                hn_tuck,
            );
            let (ik_mid, ik_a1, ik_a2) = solve_leg_ik(hn_hip, hn_ankle, 13.10, 7.07, -dir);
            body.world_pivot[HIND_NEAR_THIGH] = hn_hip;
            body.world_angle[HIND_NEAR_THIGH] =
                lerp(sit.world_angle[HIND_NEAR_THIGH], ik_a1, hn_tuck * 0.4);
            body.world_pivot[HIND_NEAR_SHIN] =
                lerp2(sit.world_pivot[HIND_NEAR_SHIN], ik_mid, hn_tuck * 0.4);
            body.world_angle[HIND_NEAR_SHIN] =
                lerp(sit.world_angle[HIND_NEAR_SHIN], ik_a2, hn_tuck * 0.4);
            body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
            body.world_pivot[HIND_FAR_THIGH] = loaf.world_pivot[HIND_FAR_THIGH];
            body.world_pivot[HIND_FAR_SHIN] = loaf.world_pivot[HIND_FAR_SHIN];
            body.world_pivot[HIND_FAR_PAW] = loaf.world_pivot[HIND_FAR_PAW];

            // Seated tail swings downward and tucks behind the rump pocket before `tail-wrap`
            // unrolls at `curl > 0.42`, keeping one continuous wrapping motion with zero overlap.
            let tail_y_u = smoothstep(ramp(s, 0.18, 0.50));
            let tail_x_u = cruise(ramp(s, 0.34, 0.84));
            let tail_base = [
                lerp(
                    sit.world_pivot[TAIL_1][0],
                    loaf.world_pivot[TAIL_1][0],
                    tail_x_u,
                ),
                lerp(
                    sit.world_pivot[TAIL_1][1],
                    loaf.world_pivot[TAIL_1][1],
                    tail_y_u,
                ),
            ];
            let tail_tuck_u = smoothstep(ramp(s, 0.08, 0.48));
            // Keep `TAIL_1` upright (`0.0`) so `puppet:tail-wrap` stays level on the floor while
            // `TAIL_2`/`TAIL_3` sweep down behind the rump pocket before handoff.
            let tail_a1 = sit.world_angle[TAIL_1];
            let tail_a2 = sit.world_angle[TAIL_2] - 22.0f32.to_radians() * dir * tail_tuck_u;
            let tail_a3 = sit.world_angle[TAIL_3] - 32.0f32.to_radians() * dir * tail_tuck_u;
            write_tail_fk(&mut body, tail_base, tail_a1, tail_a2, tail_a3, yaw, 1.0);

            let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
            sync_lying_pose_parts(&mut pose, &body, yaw, s < 0.22);
            pose.yaw = yaw;
            pose.head_yaw = yaw;
            pose.sit = 1.0;
            pose.puppet = Some(body);
            pose
        }
        Stage::Exit => {
            let ms = (frame.local_ms as f32).clamp(0.0, exit_duration);
            if ms <= 0.0 {
                return finish_rest_loaf(base_pose, facing, frame, snow);
            }
            if ms >= exit_duration {
                let mut p = base_pose;
                p.puppet = Some(PuppetBody::from_seated_pose(&p));
                p.yaw = dir * 45.0;
                p.head_yaw = dir * 45.0;
                p.sit = 1.0;
                return p;
            }

            let s = ms / exit_duration;
            let loaf = canonical_loaf_body(facing);
            let sit = canonical_sit_body(facing);
            let yaw = dir * 45.0;

            let head_u = cruise(ramp(s, 0.02, 0.84));
            let rise_u = cruise(ramp(s, 0.08, 0.92));
            let hips_u = cruise(ramp(s, 0.10, 0.94));
            let curl_u = 1.0 - cruise(ramp(s, 0.02, 0.96));

            let mut body = PuppetBody {
                chest_yaw: yaw,
                hips_yaw: yaw,
                tail_yaw: yaw,
                sit: 1.0,
                crouch: 0.0,
                bat: 0.0,
                hug: 0.0,
                front: 0.0,
                carry: 0.0,
                curl: curl_u,
                world_pivot: [[0.0; 2]; PARTS],
                world_angle: [0.0; PARTS],
                snow_back: snow.clamp(0.0, 1.0),
                is_transition: true,
            };

            let push = (std::f32::consts::PI * ramp(s, 0.18, 0.72)).sin();
            body.world_pivot[HIPS] = lerp2(loaf.world_pivot[HIPS], sit.world_pivot[HIPS], hips_u);
            body.world_angle[HIPS] = lerp(loaf.world_angle[HIPS], sit.world_angle[HIPS], hips_u);

            let mut cc = lerp2(loaf.world_pivot[CHEST], sit.world_pivot[CHEST], rise_u);
            cc[0] += 0.8 * dir * push;
            body.world_pivot[CHEST] = cc;
            body.world_angle[CHEST] = 2.0f32.to_radians() * dir * push;

            body.world_pivot[HAUNCH] =
                lerp2(loaf.world_pivot[HAUNCH], sit.world_pivot[HAUNCH], hips_u);
            body.world_angle[HAUNCH] =
                lerp(loaf.world_angle[HAUNCH], sit.world_angle[HAUNCH], hips_u);

            let neck = lerp2(loaf.world_pivot[NECK], sit.world_pivot[NECK], rise_u);
            body.world_pivot[NECK] = neck;
            body.world_pivot[COLLAR] = neck;

            let mut hp = lerp2(loaf.world_pivot[HEAD], sit.world_pivot[HEAD], head_u);
            hp[1] -= if frame.reduced { 0.3 } else { 0.7 } * push;
            body.world_pivot[HEAD] = hp;
            body.world_angle[HEAD] = lerp(loaf.world_angle[HEAD], sit.world_angle[HEAD], head_u)
                - (if frame.reduced { 1.0f32 } else { 2.0 }).to_radians() * dir * push;

            body.world_pivot[BELL] = lerp2(loaf.world_pivot[BELL], sit.world_pivot[BELL], rise_u);
            body.world_angle[BELL] = if frame.reduced {
                0.0
            } else {
                3.5f32.to_radians() * dir * push
            };

            let snow_u = smootherstep(ramp(s, 0.14, 0.90));
            let mut sb = lerp2(
                loaf.world_pivot[SNOW_BACK],
                sit.world_pivot[SNOW_BACK],
                snow_u,
            );
            sb[1] += 1.5 * (std::f32::consts::PI * snow_u).sin();
            body.world_pivot[SNOW_BACK] = sb;
            body.world_angle[SNOW_BACK] = lerp(
                loaf.world_angle[SNOW_BACK],
                sit.world_angle[SNOW_BACK],
                snow_u,
            );

            for cap in [
                HIND_FAR_HIP,
                HIND_NEAR_HIP,
                FORE_FAR_SHOULDER,
                FORE_NEAR_SHOULDER,
            ] {
                body.world_pivot[cap] = lerp2(loaf.world_pivot[cap], sit.world_pivot[cap], rise_u);
            }

            // Forepaws step back alternately into seated stance with zero slip.
            // Fore-far presses firmly onto the floor while fore-near lifts to step back.
            let fn_s0 = add(
                loaf.world_pivot[FORE_NEAR_PAW],
                paw_sole_offset(FORE_NEAR_PAW, yaw),
            );
            let fn_s1 = add(
                sit.world_pivot[FORE_NEAR_PAW],
                paw_sole_offset(FORE_NEAR_PAW, yaw),
            );
            let ff_s0 = add(
                loaf.world_pivot[FORE_FAR_PAW],
                paw_sole_offset(FORE_FAR_PAW, yaw),
            );
            let ff_s1 = add(
                sit.world_pivot[FORE_FAR_PAW],
                paw_sole_offset(FORE_FAR_PAW, yaw),
            );

            let lift_n = if frame.reduced { 1.3 } else { 1.7 };
            let lift_f = if frame.reduced { 1.2 } else { 1.5 };
            let fn_sole = step_sole(
                s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.24, 0.62, lift_n,
            );
            let ff_brace = lerp(
                ff_s0[1],
                -0.35,
                smootherstep(ramp(s, 0.04, 0.24)) * (1.0 - smootherstep(ramp(s, 0.56, 0.64))),
            );
            let ff_sole = step_sole(
                s, ff_s0[0], ff_brace, ff_s1[0], ff_s1[1], 0.64, 0.96, lift_f,
            );

            let fn_hip = lerp2(
                loaf.world_pivot[FORE_NEAR_UPPER],
                sit.world_pivot[FORE_NEAR_UPPER],
                rise_u,
            );
            let ff_hip = lerp2(
                loaf.world_pivot[FORE_FAR_UPPER],
                sit.world_pivot[FORE_FAR_UPPER],
                rise_u,
            );
            let bend_u = (std::f32::consts::PI * ramp(s, 0.12, 0.88)).sin();
            write_leg(
                &mut body,
                FORE_NEAR_UPPER,
                FORE_NEAR_FORE,
                FORE_NEAR_PAW,
                fn_hip,
                fn_sole,
                yaw,
                6.7,
                7.0,
                -0.42 * dir * bend_u,
                0.0,
            );
            write_leg(
                &mut body,
                FORE_FAR_UPPER,
                FORE_FAR_FORE,
                FORE_FAR_PAW,
                ff_hip,
                ff_sole,
                yaw,
                6.7,
                6.7,
                -0.42 * dir * bend_u,
                0.0,
            );

            // Near hind emerges smoothly and plants at Sit's `[-7.75*dir, -1.0]`.
            let hn_s1 = add(
                sit.world_pivot[HIND_NEAR_PAW],
                paw_sole_offset(HIND_NEAR_PAW, yaw),
            );
            let hn_u = smootherstep(ramp(s, 0.46, 0.90));
            let hn_sole = step_sole(
                s,
                loaf.world_pivot[HIND_NEAR_PAW][0],
                loaf.world_pivot[HIND_NEAR_PAW][1],
                hn_s1[0],
                hn_s1[1],
                0.46,
                0.90,
                1.4,
            );
            let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, yaw));
            body.world_pivot[HIND_NEAR_THIGH] = lerp2(
                loaf.world_pivot[HIND_NEAR_THIGH],
                sit.world_pivot[HIND_NEAR_THIGH],
                hn_u,
            );
            body.world_angle[HIND_NEAR_THIGH] = lerp(
                loaf.world_angle[HIND_NEAR_THIGH],
                sit.world_angle[HIND_NEAR_THIGH],
                hn_u,
            );
            body.world_pivot[HIND_NEAR_SHIN] = lerp2(
                loaf.world_pivot[HIND_NEAR_SHIN],
                sit.world_pivot[HIND_NEAR_SHIN],
                hn_u,
            );
            body.world_angle[HIND_NEAR_SHIN] = lerp(
                loaf.world_angle[HIND_NEAR_SHIN],
                sit.world_angle[HIND_NEAR_SHIN],
                hn_u,
            );
            body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
            body.world_pivot[HIND_FAR_THIGH] = sit.world_pivot[HIND_FAR_THIGH];
            body.world_pivot[HIND_FAR_SHIN] = sit.world_pivot[HIND_FAR_SHIN];
            body.world_pivot[HIND_FAR_PAW] = sit.world_pivot[HIND_FAR_PAW];

            // Hold tail root at y = -14 until `tail-wrap` finishes retracting (curl <= 0.42),
            // then sweep the seated tail smoothly up out of the rump pocket into Sit.
            let tail_x_u = cruise(ramp(s, 0.24, 0.94));
            let tail_y_u = smoothstep(ramp(s, 0.56, 0.96));
            let tail_unfurl = smoothstep(ramp(s, 0.54, 0.98));
            let tail_base = [
                lerp(
                    loaf.world_pivot[TAIL_1][0],
                    sit.world_pivot[TAIL_1][0],
                    tail_x_u,
                ),
                lerp(
                    loaf.world_pivot[TAIL_1][1],
                    sit.world_pivot[TAIL_1][1],
                    tail_y_u,
                ),
            ];
            write_tail_fk(
                &mut body,
                tail_base,
                sit.world_angle[TAIL_1],
                lerp(
                    -22.0f32.to_radians() * dir,
                    sit.world_angle[TAIL_2],
                    tail_unfurl,
                ),
                lerp(
                    -32.0f32.to_radians() * dir,
                    sit.world_angle[TAIL_3],
                    tail_unfurl,
                ),
                yaw,
                1.0,
            );

            let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
            sync_lying_pose_parts(&mut pose, &body, yaw, s > 0.86);
            pose.yaw = yaw;
            pose.head_yaw = yaw;
            pose.sit = 1.0;
            pose.puppet = Some(body);
            pose
        }
        Stage::ClearSnow => finish_rest_loaf(base_pose, facing, frame, snow),
    }
}

/// Computes continuous `LieDown` (`Loaf -> Sleep`, 1080 ms Normal / 1420 ms RM).
///
/// Right facing stays at `yaw = +45 deg` while hips roll onto the flank, head settles onto
/// cheek-tucked paws, eyes close, and tail wraps around the nose. Left facing circles smoothly
/// from `yaw = -45 deg` through `0 deg` into the shared right-curled `Sleep` (`yaw = +45 deg`).
pub(in crate::cat::art) fn solve_lie_down(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    if ms <= 0.0 {
        return finish_rest_loaf(base_pose, facing, frame, snow);
    }
    if ms >= duration {
        return finish_rest_sleep(base_pose, frame, snow);
    }

    let s = ms / duration;
    let loaf = canonical_loaf_body(facing);
    let sleep = canonical_sleep_body();

    // Spread head -> chest -> hips turn evenly across the full clip so 90 deg Left LieDown
    // keeps peak angular speed below 3.4 deg/frame, then curls into Sleep after passing yaw = 0.
    let head_yaw_u = cruise(ramp(s, 0.00, 0.94));
    let chest_yaw_u = cruise(ramp(s, 0.02, 0.98));
    let hips_yaw_u = 0.5 * s + 0.5 * smoothstep(s);
    let tail_yaw_u = cruise(ramp(s, 0.02, 0.96));

    let head_yaw = lerp(dir * 45.0, 45.0, head_yaw_u);
    let chest_yaw = lerp(dir * 45.0, 45.0, chest_yaw_u);
    let hips_yaw = lerp(dir * 45.0, 45.0, hips_yaw_u);
    let tail_yaw = lerp(dir * 45.0, 45.0, tail_yaw_u);

    // Keep `curl >= 1.0` throughout LieDown; use a wide cruise span on Left so `sleep-back`
    // and `tail-wrap-r` unfold evenly without stacking velocity around `s = 0.72`.
    let curl_u = if facing == Facing::Right {
        1.0 + cruise(ramp(s, 0.08, 0.94))
    } else {
        1.0 + ramp(s, 0.48, 1.00)
    };
    let hips_u = cruise(ramp(s, 0.02, 0.98));
    let head_u = cruise(ramp(s, 0.02, 0.94));

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: curl_u,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    let roll = (std::f32::consts::PI * ramp(s, 0.08, 0.78)).sin();
    let mut hc = lerp2(loaf.world_pivot[HIPS], sleep.world_pivot[HIPS], hips_u);
    if facing == Facing::Right {
        hc[1] -= if frame.reduced { 0.3 } else { 0.6 } * roll;
    } else {
        // Keep the turning back dome flush on the snow while handing off to `sleep-back`.
        hc[1] += 0.55 * (std::f32::consts::PI * ramp(s, 0.48, 0.96)).sin();
    }
    body.world_pivot[HIPS] = hc;
    body.world_angle[HIPS] = if facing == Facing::Right {
        -0.8f32.to_radians() * roll
    } else {
        0.0
    };

    body.world_pivot[CHEST] = lerp2(
        loaf.world_pivot[CHEST],
        sleep.world_pivot[CHEST],
        chest_yaw_u,
    );
    body.world_pivot[HAUNCH] = lerp2(loaf.world_pivot[HAUNCH], sleep.world_pivot[HAUNCH], hips_u);
    body.world_angle[HAUNCH] = lerp(loaf.world_angle[HAUNCH], sleep.world_angle[HAUNCH], hips_u);

    let neck = lerp2(loaf.world_pivot[NECK], sleep.world_pivot[NECK], head_u);
    body.world_pivot[NECK] = neck;
    body.world_pivot[COLLAR] = neck;
    body.world_pivot[BELL] = lerp2(loaf.world_pivot[BELL], sleep.world_pivot[BELL], head_u);
    body.world_angle[BELL] = if frame.reduced {
        0.0
    } else {
        -3.0f32.to_radians() * roll
    };

    let mut hp = lerp2(loaf.world_pivot[HEAD], sleep.world_pivot[HEAD], head_u);
    hp[1] -= 0.5 * (std::f32::consts::PI * head_u).sin();
    body.world_pivot[HEAD] = hp;
    body.world_angle[HEAD] = lerp(loaf.world_angle[HEAD], sleep.world_angle[HEAD], head_u);

    // Keep snow-back firmly on the rounded dorsal fur throughout Right roll and Left turn.
    let snow_u = if facing == Facing::Left {
        cruise(ramp(s, 0.16, 0.96))
    } else {
        cruise(ramp(s, 0.12, 0.90))
    };
    let mut sb = lerp2(
        loaf.world_pivot[SNOW_BACK],
        sleep.world_pivot[SNOW_BACK],
        snow_u,
    );
    if facing == Facing::Left {
        sb[1] += 1.2 * (std::f32::consts::PI * snow_u).sin();
    }
    body.world_pivot[SNOW_BACK] = sb;

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
    ] {
        body.world_pivot[cap] = lerp2(loaf.world_pivot[cap], sleep.world_pivot[cap], hips_u);
    }
    // Keep folded hind thighs quietly tucked inside the hips (strictly zero-area via `curl`).
    body.world_angle[HIND_NEAR_THIGH] = lerp(
        loaf.world_angle[HIND_NEAR_THIGH],
        sleep.world_angle[HIND_NEAR_THIGH],
        hips_u,
    );
    body.world_angle[HIND_FAR_THIGH] = body.world_angle[HIND_NEAR_THIGH];

    // Forepaws lift gently into cheek-pillow spots (torso already rests on floor y = 0).
    let fn_s0 = add(
        loaf.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 45.0),
    );
    let fn_s1 = add(
        sleep.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, 45.0),
    );
    let ff_s0 = add(
        loaf.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 45.0),
    );
    let ff_s1 = add(
        sleep.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, 45.0),
    );

    let (ff_sole, fn_sole) = if facing == Facing::Right {
        let lift = if frame.reduced { 1.0 } else { 1.4 };
        (
            step_sole(s, ff_s0[0], ff_s0[1], ff_s1[0], ff_s1[1], 0.06, 0.48, lift),
            step_sole(s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.34, 0.78, lift),
        )
    } else {
        // Lift paws cleanly before translating horizontally (zero slip) at constant cruise speed.
        let lift = if frame.reduced { 1.4 } else { 1.6 };
        let ff_lift = ramp(s, 0.04, 0.96);
        let ff_x = cruise(ramp(s, 0.08, 0.94));
        let fn_lift = ramp(s, 0.02, 0.92);
        let fn_x = cruise(ramp(s, 0.08, 0.88));
        let ff = [
            lerp(ff_s0[0], ff_s1[0], ff_x),
            lerp(ff_s0[1], ff_s1[1], ff_lift)
                - lift * (std::f32::consts::PI * ff_lift).sin().max(0.0).powf(0.45),
        ];
        let fn_ = [
            lerp(fn_s0[0], fn_s1[0], fn_x),
            lerp(fn_s0[1], fn_s1[1], fn_lift)
                - lift * (std::f32::consts::PI * fn_lift).sin().max(0.0).powf(0.45),
        ];
        (ff, fn_)
    };

    let fn_hip = lerp2(
        loaf.world_pivot[FORE_NEAR_UPPER],
        sleep.world_pivot[FORE_NEAR_UPPER],
        hips_u,
    );
    let ff_hip = lerp2(
        loaf.world_pivot[FORE_FAR_UPPER],
        sleep.world_pivot[FORE_FAR_UPPER],
        hips_u,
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

    // Tail wraps last around the nose; on Left LieDown wait until `curl > 1.0` (`s > 0.55`)
    // before raising `TAIL_1.y` from Loaf (-14.0) to Sleep (-15.33) so the tail stays flush on snow.
    let tail_x_u = cruise(ramp(s, 0.14, 0.96));
    let tail_y_u = if facing == Facing::Left {
        smoothstep(ramp(s, 0.58, 0.96))
    } else {
        smoothstep(ramp(s, 0.04, 0.62))
    };
    let tail_p = [
        lerp(
            loaf.world_pivot[TAIL_1][0],
            sleep.world_pivot[TAIL_1][0],
            tail_x_u,
        ),
        lerp(
            loaf.world_pivot[TAIL_1][1],
            sleep.world_pivot[TAIL_1][1],
            tail_y_u,
        ),
    ];
    body.world_pivot[TAIL_1] = tail_p;
    body.world_pivot[TAIL_2] = tail_p;
    body.world_pivot[TAIL_3] = tail_p;

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    sync_lying_pose_parts(&mut pose, &body, head_yaw, false);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

fn finish_rest_sleep(mut pose: Pose, frame: &Frame<'_>, snow: f32) -> Pose {
    let mut body = canonical_sleep_body();
    body.snow_back = snow.clamp(0.0, 1.0);

    if let Some((beat, time)) = frame.beat {
        let ms = time as f32;
        match beat {
            Beat::SleepSigh => {
                let (peak_ms, dur_ms, curl_amp, snow_lift) = if frame.reduced {
                    (2100.0, 4800.0, 0.085, 0.40)
                } else {
                    (1400.0, 3200.0, 0.15, 0.70)
                };
                let breath = if ms <= 0.0 || ms >= dur_ms {
                    0.0
                } else if ms < peak_ms {
                    sine_in_out(ms / peak_ms)
                } else {
                    1.0 - sine_in_out((ms - peak_ms) / (dur_ms - peak_ms))
                };
                body.curl = 2.0 + curl_amp * breath;
                body.world_pivot[SNOW_BACK][1] -= snow_lift * breath;
            }
            Beat::DreamTwitch if !frame.reduced => {
                let env = |ms: f32| -> f32 {
                    if ms <= 0.0 || ms >= 340.0 {
                        0.0
                    } else if ms < 70.0 {
                        smoothstep(ms / 70.0)
                    } else if ms < 150.0 {
                        lerp(1.0, -0.25, smoothstep((ms - 70.0) / 80.0))
                    } else if ms < 240.0 {
                        lerp(-0.25, 0.38, smoothstep((ms - 150.0) / 90.0))
                    } else {
                        lerp(0.38, 0.0, smoothstep((ms - 240.0) / 100.0))
                    }
                };
                let w = env(ms);
                body.world_angle[FORE_NEAR_PAW] += (8.0 * w).to_radians();
                body.world_pivot[FORE_NEAR_PAW][1] -= 0.45 * w.max(0.0);
                body.world_angle[HEAD] -= (1.4 * w).to_radians();
                body.world_angle[TAIL_1] += (1.2 * w).to_radians();
            }
            _ => {}
        }
    }

    pose.yaw = 45.0;
    pose.head_yaw = 45.0;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous `Sleep` with breathing (`Beat::SleepSigh`) and dream twitches (`Beat::DreamTwitch`).
pub(in crate::cat::art) fn solve_sleep(frame: &Frame<'_>, base_pose: Pose, snow: f32) -> Pose {
    finish_rest_sleep(base_pose, frame, snow)
}

/// Computes continuous `WakeUp` (`Sleep -> Sit`, 1360 ms Normal / 1760 ms RM).
///
/// Eyes open and head lifts first while the torso still rests, tail loosens from the chin,
/// then forepaws plant without slip and push the torso upright into `Sit`.
pub(in crate::cat::art) fn solve_wake_up(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    if ms <= 0.0 {
        return finish_rest_sleep(base_pose, frame, snow);
    }
    if ms >= duration {
        let mut p = base_pose;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        p.yaw = dir * 45.0;
        p.head_yaw = dir * 45.0;
        p.sit = 1.0;
        return p;
    }

    let s = ms / duration;
    let sleep = canonical_sleep_body();
    let loaf = canonical_loaf_body(facing);
    let sit = canonical_sit_body(facing);

    // Spread head/chest/hips yaw across the full clip on Left WakeUp, and ease `tail_yaw` gently
    // across `0 -> -14 deg` so `tail-1/2/3-l` unfurls without a single-frame spike.
    let head_yaw_u = cruise(ramp(s, 0.00, 0.94));
    let chest_yaw_u = cruise(ramp(s, 0.04, 0.96));
    let hips_yaw_u = cruise(ramp(s, 0.06, 0.98));

    let head_yaw = lerp(45.0, dir * 45.0, head_yaw_u);
    let chest_yaw = lerp(45.0, dir * 45.0, chest_yaw_u);
    let hips_yaw = lerp(45.0, dir * 45.0, hips_yaw_u);
    let tail_yaw = if facing == Facing::Left {
        lerp(45.0, -45.0, cruise(ramp(s, 0.00, 0.96)))
    } else {
        45.0
    };

    let curl_u = 2.0 * (1.0 - (0.50 * s + 0.50 * smoothstep(s)));
    let hips_u = cruise(ramp(s, 0.04, 0.96));
    let chest_u = cruise(ramp(s, 0.04, 0.94));

    let mut body = PuppetBody {
        chest_yaw,
        hips_yaw,
        tail_yaw,
        sit: 1.0,
        crouch: 0.0,
        bat: 0.0,
        hug: 0.0,
        front: 0.0,
        carry: 0.0,
        curl: curl_u,
        world_pivot: [[0.0; 2]; PARTS],
        world_angle: [0.0; PARTS],
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    };

    // Head lifts first (sleep -> loaf height), then rides up with chest to Sit on even cruise curves.
    // On Left WakeUp, interpolate X directly from Sleep to Sit (avoiding a 4 pt lateral overshoot
    // past Left Sit through Left Loaf) while still lifting Y through loaf height first.
    let head_phase1 = cruise(ramp(s, 0.02, 0.46));
    let head_phase2 = cruise(ramp(s, 0.30, 0.96));
    let mut hp = if facing == Facing::Left {
        [
            lerp(
                sleep.world_pivot[HEAD][0],
                sit.world_pivot[HEAD][0],
                head_yaw_u,
            ),
            lerp(
                lerp(
                    sleep.world_pivot[HEAD][1],
                    loaf.world_pivot[HEAD][1],
                    head_phase1,
                ),
                sit.world_pivot[HEAD][1],
                head_phase2,
            ),
        ]
    } else {
        let head_mid = lerp2(sleep.world_pivot[HEAD], loaf.world_pivot[HEAD], head_phase1);
        lerp2(head_mid, sit.world_pivot[HEAD], head_phase2)
    };
    let push = (std::f32::consts::PI * ramp(s, 0.40, 0.86)).sin();
    hp[1] -= if frame.reduced { 0.3 } else { 0.6 } * push;
    body.world_pivot[HEAD] = hp;
    let head_ang_mid = lerp(sleep.world_angle[HEAD], loaf.world_angle[HEAD], head_phase1);
    body.world_angle[HEAD] = lerp(head_ang_mid, sit.world_angle[HEAD], head_phase2)
        - (if frame.reduced { 0.8f32 } else { 1.8 }).to_radians() * dir * push;

    // Torso uncurls through loaf into upright seated posture without lateral overshoot on Left.
    let mid_u = cruise(ramp(s, 0.10, 0.56));
    let end_u = cruise(ramp(s, 0.42, 0.96));
    let hc = if facing == Facing::Left {
        [
            lerp(sleep.world_pivot[HIPS][0], sit.world_pivot[HIPS][0], hips_u),
            lerp(
                lerp(sleep.world_pivot[HIPS][1], loaf.world_pivot[HIPS][1], mid_u),
                sit.world_pivot[HIPS][1],
                end_u,
            ),
        ]
    } else {
        lerp2(
            lerp2(sleep.world_pivot[HIPS], loaf.world_pivot[HIPS], mid_u),
            sit.world_pivot[HIPS],
            end_u,
        )
    };
    body.world_pivot[HIPS] = hc;
    body.world_angle[HIPS] = lerp(sleep.world_angle[HIPS], sit.world_angle[HIPS], hips_u);

    let mut cc = if facing == Facing::Left {
        [
            lerp(
                sleep.world_pivot[CHEST][0],
                sit.world_pivot[CHEST][0],
                chest_u,
            ),
            lerp(
                lerp(
                    sleep.world_pivot[CHEST][1],
                    loaf.world_pivot[CHEST][1],
                    mid_u,
                ),
                sit.world_pivot[CHEST][1],
                end_u,
            ),
        ]
    } else {
        lerp2(
            lerp2(sleep.world_pivot[CHEST], loaf.world_pivot[CHEST], mid_u),
            sit.world_pivot[CHEST],
            end_u,
        )
    };
    cc[0] += 0.8 * dir * push;
    body.world_pivot[CHEST] = cc;
    body.world_angle[CHEST] = 2.0f32.to_radians() * dir * push;

    body.world_pivot[HAUNCH] = lerp2(sleep.world_pivot[HAUNCH], sit.world_pivot[HAUNCH], hips_u);
    body.world_angle[HAUNCH] = lerp(sleep.world_angle[HAUNCH], sit.world_angle[HAUNCH], hips_u);

    let neck = if facing == Facing::Left {
        [
            lerp(
                sleep.world_pivot[NECK][0],
                sit.world_pivot[NECK][0],
                chest_u,
            ),
            lerp(
                lerp(
                    sleep.world_pivot[NECK][1],
                    loaf.world_pivot[NECK][1],
                    head_phase1,
                ),
                sit.world_pivot[NECK][1],
                head_phase2,
            ),
        ]
    } else {
        lerp2(
            lerp2(sleep.world_pivot[NECK], loaf.world_pivot[NECK], head_phase1),
            sit.world_pivot[NECK],
            head_phase2,
        )
    };
    body.world_pivot[NECK] = neck;
    body.world_pivot[COLLAR] = neck;
    body.world_pivot[BELL] = if facing == Facing::Left {
        [
            lerp(
                sleep.world_pivot[BELL][0],
                sit.world_pivot[BELL][0],
                chest_u,
            ),
            lerp(
                lerp(
                    sleep.world_pivot[BELL][1],
                    loaf.world_pivot[BELL][1],
                    head_phase1,
                ),
                sit.world_pivot[BELL][1],
                head_phase2,
            ),
        ]
    } else {
        lerp2(
            lerp2(sleep.world_pivot[BELL], loaf.world_pivot[BELL], head_phase1),
            sit.world_pivot[BELL],
            head_phase2,
        )
    };
    body.world_angle[BELL] = if frame.reduced {
        0.0
    } else {
        3.5f32.to_radians() * dir * push
    };

    // Snow rides smoothly along the back dome down onto the seated slope.
    let snow_u = if facing == Facing::Left {
        cruise(ramp(s, 0.08, 0.92))
    } else {
        cruise(ramp(s, 0.16, 0.92))
    };
    let mut sb = lerp2(
        sleep.world_pivot[SNOW_BACK],
        sit.world_pivot[SNOW_BACK],
        snow_u,
    );
    let snow_dip = if facing == Facing::Left { 2.0 } else { 1.6 };
    sb[1] += snow_dip * (std::f32::consts::PI * snow_u).sin();
    body.world_pivot[SNOW_BACK] = sb;
    body.world_angle[SNOW_BACK] = lerp(
        sleep.world_angle[SNOW_BACK],
        sit.world_angle[SNOW_BACK],
        snow_u,
    );

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(sleep.world_pivot[cap], sit.world_pivot[cap], chest_u);
    }

    // Forepaws plant firmly without slip to push the chest upright.
    // Raise shoulder pivots slightly ahead of paw plant so elbows bend smoothly without spikes.
    let fn_s0 = add(
        sleep.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, 45.0),
    );
    let fn_s1 = add(
        sit.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, dir * 45.0),
    );
    let ff_s0 = add(
        sleep.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, 45.0),
    );
    let ff_s1 = add(
        sit.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, dir * 45.0),
    );

    // On Right WakeUp, pull the extended far cheek-pillow paw (`+20.25`) back behind the white
    // bib FIRST while the head lifts, then step the near forepaw back into Sit as the chest rises.
    let (fn_win, ff_win, lift_n, lift_f) = if facing == Facing::Right {
        (
            (0.24, 0.72),
            (0.04, 0.42),
            if frame.reduced { 1.3 } else { 1.5 },
            if frame.reduced { 1.0 } else { 1.3 },
        )
    } else {
        (
            (0.08, 0.42),
            (0.36, 0.74),
            if frame.reduced { 1.3 } else { 1.5 },
            if frame.reduced { 1.3 } else { 1.5 },
        )
    };
    let fn_sole = step_sole(
        s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], fn_win.0, fn_win.1, lift_n,
    );
    let mut ff_sole = step_sole(
        s, ff_s0[0], ff_s0[1], ff_s1[0], ff_s1[1], ff_win.0, ff_win.1, lift_f,
    );
    if facing == Facing::Right && s > 0.42 {
        let brace = smootherstep(ramp(s, 0.42, 0.50)) * (1.0 - smootherstep(ramp(s, 0.68, 0.78)));
        ff_sole[1] = lerp(ff_s1[1], -0.45, brace);
    }

    let hip_y_u = smoothstep(ramp(s, 0.12, 0.62));
    let fn_hip = [
        lerp(
            sleep.world_pivot[FORE_NEAR_UPPER][0],
            sit.world_pivot[FORE_NEAR_UPPER][0],
            chest_u,
        ),
        lerp(
            sleep.world_pivot[FORE_NEAR_UPPER][1],
            sit.world_pivot[FORE_NEAR_UPPER][1],
            hip_y_u,
        ),
    ];
    let ff_hip = [
        lerp(
            sleep.world_pivot[FORE_FAR_UPPER][0],
            sit.world_pivot[FORE_FAR_UPPER][0],
            chest_u,
        ),
        lerp(
            sleep.world_pivot[FORE_FAR_UPPER][1],
            sit.world_pivot[FORE_FAR_UPPER][1],
            hip_y_u,
        ),
    ];
    // Bend fore-elbows only while arms are actually unfolded (curl < 1.0), keeping curl >= 1.0 straight.
    let bend_u = (std::f32::consts::PI * ramp(s, 0.44, 0.94)).sin();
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
        -0.30 * dir * bend_u,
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
        -0.30 * dir * bend_u,
        0.0,
    );

    // Near hind unfolds from haunch and touches down vertically into Sit; keep thighs folded up
    // inside the torso while crossing yaw = 0 on Left facing.
    let hn_s1 = add(
        sit.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, dir * 45.0),
    );
    let (hn_t0, hn_t1) = if facing == Facing::Right {
        (0.46, 0.84)
    } else {
        (0.58, 0.94)
    };
    let hn_u = smootherstep(ramp(s, hn_t0, hn_t1));
    let hn_sole = step_sole(
        s,
        sleep.world_pivot[HIND_NEAR_PAW][0],
        sleep.world_pivot[HIND_NEAR_PAW][1],
        hn_s1[0],
        hn_s1[1],
        hn_t0,
        hn_t1,
        1.4,
    );
    let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, hips_yaw));
    body.world_pivot[HIND_NEAR_THIGH] = lerp2(
        sleep.world_pivot[HIND_NEAR_THIGH],
        sit.world_pivot[HIND_NEAR_THIGH],
        hn_u,
    );
    body.world_angle[HIND_NEAR_THIGH] = if facing == Facing::Left {
        let up_u = cruise(ramp(s, 0.14, 0.54));
        let mid_ang = if up_u < 0.5 {
            lerp(85.0f32.to_radians(), std::f32::consts::PI, up_u * 2.0)
        } else {
            lerp(
                -std::f32::consts::PI,
                -85.0f32.to_radians(),
                (up_u - 0.5) * 2.0,
            )
        };
        lerp_angle(
            mid_ang,
            sit.world_angle[HIND_NEAR_THIGH],
            smootherstep(ramp(s, 0.50, 0.78)),
        )
    } else {
        let thigh_u = smootherstep(ramp(s, 0.36, 0.72));
        lerp(
            sleep.world_angle[HIND_NEAR_THIGH],
            sit.world_angle[HIND_NEAR_THIGH],
            thigh_u,
        )
    };
    body.world_pivot[HIND_NEAR_SHIN] = lerp2(
        sleep.world_pivot[HIND_NEAR_SHIN],
        sit.world_pivot[HIND_NEAR_SHIN],
        hn_u,
    );
    body.world_angle[HIND_NEAR_SHIN] = lerp(
        sleep.world_angle[HIND_NEAR_SHIN],
        sit.world_angle[HIND_NEAR_SHIN],
        hn_u,
    );
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
    body.world_pivot[HIND_FAR_THIGH] = lerp2(
        sleep.world_pivot[HIND_FAR_THIGH],
        sit.world_pivot[HIND_FAR_THIGH],
        hn_u,
    );
    body.world_angle[HIND_FAR_THIGH] = if facing == Facing::Left {
        let up_u = cruise(ramp(s, 0.18, 0.72));
        if up_u < 0.5 {
            lerp(85.0f32.to_radians(), std::f32::consts::PI, up_u * 2.0)
        } else {
            lerp(
                -std::f32::consts::PI,
                -85.0f32.to_radians(),
                (up_u - 0.5) * 2.0,
            )
        }
    } else {
        85.0f32.to_radians()
    };
    body.world_pivot[HIND_FAR_SHIN] = sit.world_pivot[HIND_FAR_SHIN];
    body.world_pivot[HIND_FAR_PAW] = sit.world_pivot[HIND_FAR_PAW];

    // Move `TAIL_1.y` smoothly from Sleep (-15.33) -> Loaf (-14.0) while uncurling 2.0 -> 1.0
    // so `tail-wrap-r` stays flush on the snow, then hold at -14.0 until it retracts (`curl <= 0.42`).
    let tail_x_u = if facing == Facing::Left {
        cruise(ramp(s, 0.04, 0.60))
    } else {
        cruise(ramp(s, 0.14, 0.94))
    };
    let tail_y = if facing == Facing::Right {
        let p1 = smoothstep(ramp(s, 0.00, 0.44));
        let p2 = smoothstep(ramp(s, 0.76, 0.99));
        lerp(
            lerp(
                sleep.world_pivot[TAIL_1][1],
                loaf.world_pivot[TAIL_1][1],
                p1,
            ),
            sit.world_pivot[TAIL_1][1],
            p2,
        )
    } else {
        let p1 = smoothstep(ramp(s, 0.00, 0.24));
        let p2 = cruise(ramp(s, 0.46, 0.98));
        lerp(
            lerp(
                sleep.world_pivot[TAIL_1][1],
                loaf.world_pivot[TAIL_1][1],
                p1,
            ),
            sit.world_pivot[TAIL_1][1],
            p2,
        )
    };
    let tail_base = [
        lerp(
            sleep.world_pivot[TAIL_1][0],
            sit.world_pivot[TAIL_1][0],
            tail_x_u,
        ),
        tail_y,
    ];
    let tail_unfurl = smoothstep(ramp(s, 0.56, 0.96));
    write_tail_fk(
        &mut body,
        tail_base,
        sit.world_angle[TAIL_1],
        lerp(
            -22.0f32.to_radians() * dir,
            sit.world_angle[TAIL_2],
            tail_unfurl,
        ),
        lerp(
            -32.0f32.to_radians() * dir,
            sit.world_angle[TAIL_3],
            tail_unfurl,
        ),
        tail_yaw,
        1.0,
    );

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    sync_lying_pose_parts(&mut pose, &body, head_yaw, s > 0.88);
    pose.yaw = chest_yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

#[cfg(test)]
mod tests {
    use super::super::{
        CAT_MAX_INDICES, CAT_MAX_VERTICES, HEAD_PUPPET_LAYER_COUNT, UNIFIED_BODY_LAYER_COUNT,
    };
    use crate::cat::{Beat, CatTiming, Facing, Frame, Stage, State, art};
    use crate::rig::puppet::MeshBuffer;

    fn make_frame(
        state: State,
        stage: Stage,
        facing: Facing,
        reduced: bool,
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

    #[test]
    fn lying_family_and_entry_blends_never_swap_tiles() {
        let timing = CatTiming::default();
        let collect = |pose: &art::Pose| {
            let mut list = Vec::new();
            pose.visit_drawn_tiles(|name, tile| list.push((name, tile)));
            list
        };
        let reference = collect(
            &art::sample(
                &make_frame(State::Sit, Stage::Clip, Facing::Right, false, 0.0),
                1.0,
            )
            .unwrap(),
        );
        assert_eq!(
            reference.len(),
            UNIFIED_BODY_LAYER_COUNT + HEAD_PUPPET_LAYER_COUNT + 1
        );

        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        let cap_v = buf.vertices.capacity();
        let cap_i = buf.indices.capacity();

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let mode = reduced as usize;
                for state in [State::Loaf, State::LieDown, State::Sleep, State::WakeUp] {
                    let clip = *timing.clip(state);
                    for (stage, dur) in [
                        (Stage::Clip, clip.duration[mode]),
                        (Stage::Hold, 0),
                        (Stage::Exit, clip.exit[mode]),
                    ] {
                        if dur == 0 && stage == Stage::Exit {
                            continue;
                        }
                        if stage == Stage::Hold && !matches!(state, State::Loaf | State::Sleep) {
                            continue;
                        }
                        let steps = (dur * 30).div_ceil(1000).max(1);
                        for i in 0..=steps {
                            let ms = (i as f64 * (1000.0 / 30.0)).min(dur as f64);
                            let pose =
                                art::sample(&make_frame(state, stage, facing, reduced, ms), 1.0)
                                    .unwrap();
                            assert!(pose.uses_unified_body(), "{state:?} {stage:?}");
                            assert!(pose.uses_head_puppet(), "{state:?} {stage:?}");
                            assert_eq!(
                                collect(&pose),
                                reference,
                                "{state:?} {stage:?} {facing:?} reduced={reduced} ms={ms:.1}"
                            );
                            pose.deform(None, &mut buf);
                            assert_eq!(buf.vertices.capacity(), cap_v);
                            assert_eq!(buf.indices.capacity(), cap_i);
                        }
                    }
                }

                // Live Sleep beats keep exact fixed tile set and zero allocations.
                for (beat, ms) in [(Beat::SleepSigh, 1400.0), (Beat::DreamTwitch, 70.0)] {
                    let mut f = make_frame(State::Sleep, Stage::Clip, facing, reduced, 0.0);
                    f.beat = Some((beat, ms));
                    let pose = art::sample(&f, 1.0).unwrap();
                    assert_eq!(collect(&pose), reference, "Sleep beat {beat:?}");
                    pose.deform(None, &mut buf);
                    assert_eq!(buf.vertices.capacity(), cap_v);
                    assert_eq!(buf.indices.capacity(), cap_i);
                }

                // Interrupted entryBlend joins across Loaf/LieDown/Sleep/WakeUp/Petted keep fixed layers.
                let mut player = art::Player::default();
                for (state, stage, ms) in [
                    (State::Loaf, Stage::Hold, 0.0),
                    (State::Petted, Stage::Clip, 0.0),
                    (State::Petted, Stage::Clip, 55.0),
                    (State::Loaf, Stage::Clip, 60.0),
                    (State::LieDown, Stage::Clip, 40.0),
                    (State::Sleep, Stage::Clip, 40.0),
                    (State::WakeUp, Stage::Clip, 40.0),
                    (State::Sit, Stage::Clip, 40.0),
                ] {
                    let pose = player
                        .sample(&make_frame(state, stage, facing, reduced, ms), 1.0)
                        .unwrap();
                    assert!(pose.uses_unified_body(), "entryBlend {state:?}");
                    assert!(pose.uses_head_puppet(), "entryBlend {state:?}");
                    assert_eq!(collect(&pose), reference, "entryBlend {state:?}");
                    pose.deform(None, &mut buf);
                    assert_eq!(buf.vertices.capacity(), cap_v);
                    assert_eq!(buf.indices.capacity(), cap_i);
                }
            }
        }
    }
}
