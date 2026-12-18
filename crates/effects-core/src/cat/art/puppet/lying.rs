//! Unified continuous body puppet solvers for the lying family:
//! `Loaf` (Clip / Hold / Exit), `LieDown`, `Sleep` (with `SleepSigh` / `DreamTwitch`),
//! and `WakeUp`. Both facings stay at `yaw = ±45 deg` throughout (Left Sleep mirrors
//! the curl cleanly instead of passing through a front view).

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, add, canonical_sit_body, cruise,
    head_puppet_pivot_from_pose, lerp, lerp2, paw_sole_offset, ramp, smootherstep, smoothstep,
    step_sole, sub, sync_pose_parts_from_puppet, write_leg, write_tail_fk,
};
use crate::cat::art::{Art, Facing, PARTS, Pose};
use crate::cat::{Beat, Frame, Stage};

/// Canonical resting `Loaf` puppet skeleton (`yaw = ±45 deg`, `sit = 1`, `curl = 1`).
pub(super) fn canonical_loaf_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = s * 45.0;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-4.0 * s, -15.5];
    wp[CHEST] = if s > 0.0 {
        [7.0, -10.0]
    } else {
        [-8.33, -10.0]
    };
    wp[HAUNCH] = [-10.5 * s, -10.5];

    wp[NECK] = if s > 0.0 {
        [6.5, -14.0]
    } else {
        [-6.59, -13.92]
    };
    wp[COLLAR] = if s > 0.0 {
        [6.5, -14.5]
    } else {
        [-6.51, -14.42]
    };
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

    let sit = canonical_sit_body(facing);
    write_lying_tail_and_hind(&mut body, facing, 1.0, &sit);
    body
}

/// Canonical resting `Sleep` puppet skeleton for a given facing (`yaw = ±45 deg`, `sit = 1`,
/// `curl = 2`; Left mirrors the curl horizontally; eyes driven by `expressions.rs`).
pub(super) fn canonical_sleep_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = s * 45.0;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-3.5 * s, -16.0];
    wp[CHEST] = [7.5 * s, -10.0];
    wp[HAUNCH] = [-10.0 * s, -11.0];
    wp[NECK] = [6.5 * s, -12.0];
    wp[COLLAR] = [6.5 * s, -12.0];
    wp[BELL] = [9.0 * s, -10.5];
    wp[HEAD] = [8.049_164 * s, -9.601_587];
    wa[HEAD] = 9.0f32.to_radians() * s;
    wp[SNOW_BACK] = [-15.25 * s, -29.33];

    wp[HIND_FAR_HIP] = [-8.0 * s, -12.0];
    wp[HIND_NEAR_HIP] = [-10.0 * s, -11.0];
    wp[FORE_FAR_SHOULDER] = [12.0 * s, -11.0];
    wp[FORE_NEAR_SHOULDER] = [6.0 * s, -11.0];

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
        [10.5 * s, -12.0],
        [14.75 * s, -1.83],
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
        [16.0 * s, -12.0],
        [20.25 * s, -3.33],
        yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    let sit = canonical_sit_body(facing);
    write_lying_tail_and_hind(&mut body, facing, 2.0, &sit);
    body
}

/// Drives the seated tail (`TAIL_1/2/3`), tucked near hind leg (`HIND_NEAR_*`), and seated
/// haunch/thigh pivots continuously from `curl`:
/// - `TAIL_1/2/3` sweeps its curled tip down toward the ground and slides smoothly behind the
///   opaque rump (`curl = 0.0..0.48`) at full thickness so it never shrinks or splits in open air.
/// - `HIND_NEAR_PAW` stays low along the ground/belly (`y = -1..-2`) while tucking under, with
///   `HIND_NEAR_SHIN` locked strictly behind it so zero white flecks ever appear.
/// - `HAUNCH` and `HIND_NEAR_THIGH` track `HIPS` rigidly across `curl < 0.34` so the seated
///   rump matches `puppet:tuck-back` on the exact shared contour at handoff.
fn write_lying_tail_and_hind(body: &mut PuppetBody, facing: Facing, curl: f32, sit: &PuppetBody) {
    let dir = facing.sign() as f32;
    let yaw = dir * 45.0;

    // Lock seated haunch and under-haunch cushion to HIPS for exact Sit <-> Loaf contour match.
    let hc = body.world_pivot[HIPS];
    body.world_pivot[HAUNCH] = add(hc, [-6.5 * dir, 5.0]);
    body.world_angle[HAUNCH] = 0.0;
    body.world_pivot[HIND_NEAR_THIGH] = add(hc, [-6.0 * dir, 2.5]);
    body.world_angle[HIND_NEAR_THIGH] = 0.0;

    // Keep near hind paw low under the haunch/belly (never lifting onto the orange flank),
    // and keep hind-near-shin strictly hidden behind the paw.
    let hn_s0 = add(
        sit.world_pivot[HIND_NEAR_PAW],
        paw_sole_offset(HIND_NEAR_PAW, yaw),
    );
    let hn_u = smoothstep(ramp(curl, 0.02, 0.26));
    let hn_sole = lerp2(hn_s0, [-3.5 * dir, -2.0], hn_u);
    let hn_ankle = sub(hn_sole, paw_sole_offset(HIND_NEAR_PAW, yaw));
    body.world_pivot[HIND_NEAR_PAW] = hn_ankle;
    body.world_angle[HIND_NEAR_PAW] = 0.0;
    body.world_pivot[HIND_NEAR_SHIN] = [hn_ankle[0], hn_ankle[1] - 0.5];
    body.world_angle[HIND_NEAR_SHIN] = 0.0;

    body.world_pivot[HIND_FAR_THIGH] = sit.world_pivot[HIND_FAR_THIGH];
    body.world_angle[HIND_FAR_THIGH] = 0.0;
    body.world_pivot[HIND_FAR_SHIN] = sit.world_pivot[HIND_FAR_SHIN];
    body.world_pivot[HIND_FAR_PAW] = sit.world_pivot[HIND_FAR_PAW];

    // Sweep the seated tail down along the ground first (`curl_in`: `0.00..0.54` lowers `tail-2/3`
    // cleanly below the back line so the white tip never pokes above the rump while staying well
    // under the 4 pt/frame speed cap), then glide the lowered tail inward behind the opaque hip
    // (`slide_u`: `0.12..0.60`) until 100% occluded before early-return at `0.62`.
    let raw_curl = ramp(curl, 0.00, 0.56);
    let curl_in = 0.85 * raw_curl + 0.15 * smoothstep(raw_curl);
    let raw_slide = ramp(curl, 0.10, 0.60);
    let slide_u = 0.85 * raw_slide + 0.15 * smoothstep(raw_slide);
    let tail_base = [
        lerp(sit.world_pivot[TAIL_1][0], 1.5 * dir, slide_u),
        lerp(sit.world_pivot[TAIL_1][1], -8.0, slide_u),
    ];
    let a1 = -18.0f32.to_radians() * dir * curl_in;
    let a2 = 60.0f32.to_radians() * dir * curl_in;
    let a3 = 68.0f32.to_radians() * dir * curl_in;
    write_tail_fk(body, tail_base, a1, a2, a3, yaw, 1.0);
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
/// - `Stage::Clip`: `Sit -> Loaf` (forepaws walk forward, chest lowers, hips round, tail sweeps & wraps).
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
    let yaw = dir * 45.0;

    match frame.stage {
        Stage::Hold => finish_rest_loaf(base_pose, facing, frame, snow),
        Stage::Clip => {
            let ms = (frame.local_ms as f32).clamp(0.0, duration);
            if ms <= 0.0 {
                let mut p = base_pose;
                p.puppet = Some(PuppetBody::from_seated_pose(&p));
                p.yaw = yaw;
                p.head_yaw = yaw;
                p.sit = 1.0;
                return p;
            }
            if ms >= duration {
                return finish_rest_loaf(base_pose, facing, frame, snow);
            }

            let s = ms / duration;
            let sit = canonical_sit_body(facing);
            let loaf = canonical_loaf_body(facing);

            let curl_u = cruise(ramp(s, 0.10, 0.94));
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

            let mut neck = lerp2(sit.world_pivot[NECK], loaf.world_pivot[NECK], lower_u);
            neck[0] += 1.0 * dir * lean;
            let mut collar = lerp2(sit.world_pivot[COLLAR], loaf.world_pivot[COLLAR], lower_u);
            collar[0] += 1.0 * dir * lean;
            body.world_pivot[NECK] = neck;
            body.world_pivot[COLLAR] = collar;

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

            write_lying_tail_and_hind(&mut body, facing, curl_u, &sit);

            let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
            sync_lying_pose_parts(&mut pose, &body, yaw, curl_u < 0.06);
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
                p.yaw = yaw;
                p.head_yaw = yaw;
                p.sit = 1.0;
                return p;
            }

            let s = ms / exit_duration;
            let loaf = canonical_loaf_body(facing);
            let sit = canonical_sit_body(facing);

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

            body.world_pivot[NECK] = lerp2(loaf.world_pivot[NECK], sit.world_pivot[NECK], rise_u);
            body.world_pivot[COLLAR] =
                lerp2(loaf.world_pivot[COLLAR], sit.world_pivot[COLLAR], rise_u);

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

            write_lying_tail_and_hind(&mut body, facing, curl_u, &sit);

            let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
            sync_lying_pose_parts(&mut pose, &body, yaw, curl_u < 0.06);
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
/// Both Right (`+45 deg`) and Left (`-45 deg`) stay on their own facing side throughout while
/// hips roll onto the flank, head settles onto cheek-tucked paws, eyes close, and tail wraps
/// around the nose.
pub(in crate::cat::art) fn solve_lie_down(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let yaw = dir * 45.0;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    if ms <= 0.0 {
        return finish_rest_loaf(base_pose, facing, frame, snow);
    }
    if ms >= duration {
        return finish_rest_sleep(base_pose, facing, frame, snow);
    }

    let s = ms / duration;
    let loaf = canonical_loaf_body(facing);
    let sleep = canonical_sleep_body(facing);
    let sit = canonical_sit_body(facing);

    let curl_u = 1.0 + cruise(ramp(s, 0.08, 0.94));
    let hips_u = cruise(ramp(s, 0.02, 0.98));
    let head_u = cruise(ramp(s, 0.02, 0.94));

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

    let roll = (std::f32::consts::PI * ramp(s, 0.08, 0.78)).sin();
    let mut hc = lerp2(loaf.world_pivot[HIPS], sleep.world_pivot[HIPS], hips_u);
    hc[1] -= if frame.reduced { 0.3 } else { 0.6 } * roll;
    body.world_pivot[HIPS] = hc;
    body.world_angle[HIPS] = -0.8f32.to_radians() * dir * roll;

    body.world_pivot[CHEST] = lerp2(loaf.world_pivot[CHEST], sleep.world_pivot[CHEST], head_u);
    body.world_pivot[NECK] = lerp2(loaf.world_pivot[NECK], sleep.world_pivot[NECK], head_u);
    body.world_pivot[COLLAR] = lerp2(loaf.world_pivot[COLLAR], sleep.world_pivot[COLLAR], head_u);
    body.world_pivot[BELL] = lerp2(loaf.world_pivot[BELL], sleep.world_pivot[BELL], head_u);
    body.world_angle[BELL] = if frame.reduced {
        0.0
    } else {
        -3.0f32.to_radians() * dir * roll
    };

    let mut hp = lerp2(loaf.world_pivot[HEAD], sleep.world_pivot[HEAD], head_u);
    hp[1] -= 0.5 * (std::f32::consts::PI * head_u).sin();
    body.world_pivot[HEAD] = hp;
    body.world_angle[HEAD] = lerp(loaf.world_angle[HEAD], sleep.world_angle[HEAD], head_u);

    let snow_u = cruise(ramp(s, 0.12, 0.90));
    body.world_pivot[SNOW_BACK] = lerp2(
        loaf.world_pivot[SNOW_BACK],
        sleep.world_pivot[SNOW_BACK],
        snow_u,
    );

    for cap in [
        HIND_FAR_HIP,
        HIND_NEAR_HIP,
        FORE_FAR_SHOULDER,
        FORE_NEAR_SHOULDER,
    ] {
        body.world_pivot[cap] = lerp2(loaf.world_pivot[cap], sleep.world_pivot[cap], hips_u);
    }

    // Forepaws lift gently into cheek-pillow spots (torso already rests on floor y = 0).
    let fn_s0 = add(
        loaf.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, yaw),
    );
    let fn_s1 = add(
        sleep.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, yaw),
    );
    let ff_s0 = add(
        loaf.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, yaw),
    );
    let ff_s1 = add(
        sleep.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, yaw),
    );

    let lift = if frame.reduced { 1.0 } else { 1.4 };
    let ff_sole = step_sole(s, ff_s0[0], ff_s0[1], ff_s1[0], ff_s1[1], 0.36, 0.78, lift);
    let fn_sole = step_sole(s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.46, 0.88, lift);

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
        ff_hip,
        ff_sole,
        yaw,
        6.7,
        6.7,
        0.0,
        0.0,
    );

    write_lying_tail_and_hind(&mut body, facing, curl_u, &sit);

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    sync_lying_pose_parts(&mut pose, &body, yaw, false);

    pose.yaw = yaw;
    pose.head_yaw = yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

fn finish_rest_sleep(mut pose: Pose, facing: Facing, frame: &Frame<'_>, snow: f32) -> Pose {
    let dir = facing.sign() as f32;
    let yaw = dir * 45.0;
    let mut body = canonical_sleep_body(facing);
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
                body.world_angle[FORE_NEAR_PAW] += (8.0 * w * dir).to_radians();
                body.world_pivot[FORE_NEAR_PAW][1] -= 0.45 * w.max(0.0);
                body.world_angle[HEAD] -= (1.4 * w * dir).to_radians();
                body.curl = (2.0 + 0.015 * w).clamp(1.98, 2.05);
            }
            _ => {}
        }
    }

    if facing == Facing::Left {
        // Mirror `snow-back` (and its root-attached parent `chest`) plus the `head` root group
        // onto the mirrored Left Sleep pose so `back_contact`, rigid parent-joint checks, and
        // `LieDown`/`WakeUp` head-center continuity all stay exact.
        let shift_group = |pose: &mut Pose, ids: &[usize], delta: [f32; 2]| {
            for &id in ids {
                let shifted = [
                    pose.solved[id].origin[0] + delta[0],
                    pose.solved[id].origin[1] + delta[1],
                ];
                if let Some(slot) = pose.body.paint.iter().position(|&(pid, _)| pid == id) {
                    pose.parts[slot].origin = shifted;
                }
                pose.solved[id].origin = shifted;
            }
        };
        let wp = body.world_pivot[SNOW_BACK];
        let j = &pose.body.rig.joints[SNOW_BACK];
        let old = pose.solved[SNOW_BACK].origin;
        let orig = [
            wp[0] - (j.pivot[0] - j.origin[0]),
            wp[1] - (j.pivot[1] - j.origin[1]),
        ];
        shift_group(
            &mut pose,
            &[CHEST, SNOW_BACK],
            [orig[0] - old[0], orig[1] - old[1]],
        );

        let (cur_hp, cur_ha) = head_puppet_pivot_from_pose(&pose);
        let da = body.world_angle[HEAD] - cur_ha;
        let (sda, cda) = da.sin_cos();
        let wp_head = body.world_pivot[HEAD];
        let xform_pt = |p: [f32; 2]| -> [f32; 2] {
            let dx = p[0] - cur_hp[0];
            let dy = p[1] - cur_hp[1];
            [
                wp_head[0] + cda * dx - sda * dy,
                wp_head[1] + sda * dx + cda * dy,
            ]
        };
        for slot in 0..pose.body.paint.len() {
            let id = pose.body.paint[slot].0;
            if id == HEAD || pose.body.rig.joints[id].parent == HEAD {
                let mut part = pose.parts[slot];
                let [c, s] = part.rotation;
                part.origin = xform_pt(part.origin);
                part.rotation = [c * cda - s * sda, s * cda + c * sda];
                pose.parts[slot] = part;
                pose.solved[id].origin = part.origin;
                pose.solved[id].rotation = part.rotation;
            }
        }
        pose.face_origin = xform_pt(pose.face_origin);
    }

    pose.yaw = yaw;
    pose.head_yaw = yaw;
    pose.sit = 1.0;
    pose.puppet = Some(body);
    pose
}

/// Computes continuous `Sleep` with breathing (`Beat::SleepSigh`) and dream twitches (`Beat::DreamTwitch`).
pub(in crate::cat::art) fn solve_sleep(frame: &Frame<'_>, base_pose: Pose, snow: f32) -> Pose {
    finish_rest_sleep(base_pose, frame.facing, frame, snow)
}

/// Computes continuous `WakeUp` (`Sleep -> Sit`, 1360 ms Normal / 1760 ms RM).
///
/// Eyes open and head lifts first while the torso still rests, tail unwraps along the ground,
/// then forepaws plant without slip and push the torso upright into `Sit`. Symmetric across
/// Right (`+45 deg`) and Left (`-45 deg`).
pub(in crate::cat::art) fn solve_wake_up(
    art_active: &'static Art,
    frame: &Frame<'_>,
    base_pose: Pose,
    duration: f32,
    snow: f32,
) -> Pose {
    let facing = frame.facing;
    let dir = facing.sign() as f32;
    let yaw = dir * 45.0;
    let ms = (frame.local_ms as f32).clamp(0.0, duration);

    if ms <= 0.0 {
        return finish_rest_sleep(base_pose, facing, frame, snow);
    }
    if ms >= duration {
        let mut p = base_pose;
        p.puppet = Some(PuppetBody::from_seated_pose(&p));
        p.yaw = yaw;
        p.head_yaw = yaw;
        p.sit = 1.0;
        return p;
    }

    let s = ms / duration;
    let sleep = canonical_sleep_body(facing);
    let loaf = canonical_loaf_body(facing);
    let sit = canonical_sit_body(facing);

    let curl_u = 2.0 * (1.0 - (0.50 * s + 0.50 * smoothstep(s)));
    let hips_u = cruise(ramp(s, 0.04, 0.96));
    let chest_u = cruise(ramp(s, 0.04, 0.94));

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

    // Head lifts first (sleep -> loaf height), then rides up with chest to Sit.
    let head_phase1 = cruise(ramp(s, 0.10, 0.54));
    let head_phase2 = cruise(ramp(s, 0.36, 0.96));
    let head_mid = lerp2(sleep.world_pivot[HEAD], loaf.world_pivot[HEAD], head_phase1);
    let mut hp = lerp2(head_mid, sit.world_pivot[HEAD], head_phase2);
    let push = (std::f32::consts::PI * ramp(s, 0.40, 0.86)).sin();
    hp[1] -= if frame.reduced { 0.3 } else { 0.6 } * push;
    body.world_pivot[HEAD] = hp;
    let head_ang_mid = lerp(sleep.world_angle[HEAD], loaf.world_angle[HEAD], head_phase1);
    body.world_angle[HEAD] = lerp(head_ang_mid, sit.world_angle[HEAD], head_phase2)
        - (if frame.reduced { 0.8f32 } else { 1.8 }).to_radians() * dir * push;

    // Torso uncurls through loaf into upright seated posture.
    let mid_u = cruise(ramp(s, 0.10, 0.56));
    let end_u = cruise(ramp(s, 0.42, 0.96));
    body.world_pivot[HIPS] = lerp2(
        lerp2(sleep.world_pivot[HIPS], loaf.world_pivot[HIPS], mid_u),
        sit.world_pivot[HIPS],
        end_u,
    );
    body.world_angle[HIPS] = lerp(sleep.world_angle[HIPS], sit.world_angle[HIPS], hips_u);

    let mut cc = lerp2(
        lerp2(sleep.world_pivot[CHEST], loaf.world_pivot[CHEST], mid_u),
        sit.world_pivot[CHEST],
        end_u,
    );
    cc[0] += 0.8 * dir * push;
    body.world_pivot[CHEST] = cc;
    body.world_angle[CHEST] = 2.0f32.to_radians() * dir * push;

    body.world_pivot[NECK] = lerp2(
        lerp2(sleep.world_pivot[NECK], loaf.world_pivot[NECK], head_phase1),
        sit.world_pivot[NECK],
        head_phase2,
    );
    body.world_pivot[COLLAR] = lerp2(
        lerp2(
            sleep.world_pivot[COLLAR],
            loaf.world_pivot[COLLAR],
            head_phase1,
        ),
        sit.world_pivot[COLLAR],
        head_phase2,
    );
    body.world_pivot[BELL] = lerp2(
        lerp2(sleep.world_pivot[BELL], loaf.world_pivot[BELL], head_phase1),
        sit.world_pivot[BELL],
        head_phase2,
    );
    body.world_angle[BELL] = if frame.reduced {
        0.0
    } else {
        3.5f32.to_radians() * dir * push
    };

    let snow_u = cruise(ramp(s, 0.16, 0.92));
    let mut sb = lerp2(
        sleep.world_pivot[SNOW_BACK],
        sit.world_pivot[SNOW_BACK],
        snow_u,
    );
    sb[1] += 1.6 * (std::f32::consts::PI * snow_u).sin();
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

    // Pull the extended far cheek-pillow paw back behind the white bib first while the head lifts,
    // then step the near forepaw back into Sit as the chest rises.
    let fn_s0 = add(
        sleep.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, yaw),
    );
    let fn_s1 = add(
        sit.world_pivot[FORE_NEAR_PAW],
        paw_sole_offset(FORE_NEAR_PAW, yaw),
    );
    let ff_s0 = add(
        sleep.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, yaw),
    );
    let ff_s1 = add(
        sit.world_pivot[FORE_FAR_PAW],
        paw_sole_offset(FORE_FAR_PAW, yaw),
    );

    let lift_n = if frame.reduced { 1.3 } else { 1.5 };
    let lift_f = if frame.reduced { 1.0 } else { 1.3 };
    let fn_sole = step_sole(
        s, fn_s0[0], fn_s0[1], fn_s1[0], fn_s1[1], 0.28, 0.74, lift_n,
    );
    let mut ff_sole = step_sole(
        s, ff_s0[0], ff_s0[1], ff_s1[0], ff_s1[1], 0.10, 0.46, lift_f,
    );
    if s > 0.46 {
        let brace = smootherstep(ramp(s, 0.46, 0.54)) * (1.0 - smootherstep(ramp(s, 0.68, 0.78)));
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
    let bend_u = (std::f32::consts::PI * ramp(s, 0.44, 0.94)).sin();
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
        yaw,
        6.7,
        6.7,
        -0.30 * dir * bend_u,
        0.0,
    );

    write_lying_tail_and_hind(&mut body, facing, curl_u, &sit);

    let mut pose = art_active.solve_stand(facing, frame.reduced, snow);
    sync_lying_pose_parts(&mut pose, &body, yaw, curl_u < 0.06);

    pose.yaw = yaw;
    pose.head_yaw = yaw;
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
