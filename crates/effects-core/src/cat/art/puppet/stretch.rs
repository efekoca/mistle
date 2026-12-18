//! Continuous deep feline front-bow and hind-leg extension solver for `State::Stretch`
//! (both Normal and Reduce Motion).
//!
//! Real feline stretch sequence:
//! - Normal (`3550 ms`):
//!   - Phase 1 (`0..530 ms`): brief anticipation onto the haunches, then sequential non-slip
//!     walk-out of the far (`120..380 ms`) and near (`250..530 ms`) forepaws as the chest
//!     sinks almost to the snow, hips stay high over straight hind legs, back scoops into a
//!     deep concave curve, forearms lay flat along the ground, and tail rises high.
//!   - Phase 2 (`530..1690 ms`, `1.16 s` hold): all four paws stay strictly planted with
//!     zero gap and zero slide; front toes spread, chest and head stay low with a blissful
//!     yawn and subtle peak tremble (`~10.5 Hz`) while the cat glances gently toward the viewer.
//!   - Phase 3 (`1690..2200 ms`): rises smoothly through the shoulders while the near
//!     (`1690..1950 ms`) and far (`1860..2120 ms`) forepaws step back to exact `Stand`.
//!   - Phase 4 (`2200..3550 ms`): weight shifts forward onto three planted paws while the
//!     near hind leg lifts vertically, extends straight back (`2320..3420 ms`, hold
//!     `2680..3060 ms`) with pointed paw, sleek straightened back, high tail and drowsy
//!     squint, then plants back onto exact `Stand`.
//! - Reduce Motion (`2300 ms`):
//!   - Calm front-bow stretch (`frontPlantMs = [620, 1720]`, `1.10 s` hold) at ~78% depth,
//!     soft drowsy eyes, zero tremble, upright bell (`0°`), and no rear-leg extension.

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, add, canonical_stand_body,
    cruise_e, lerp, lerp2, paw_sole_offset, ramp, smootherstep, smoothstep, step_sole, sub,
    sync_pose_parts_from_puppet, write_leg, write_tail_fk,
};
use crate::cat::Frame;
use crate::cat::art::Pose;
use std::f32::consts::{PI, TAU};

/// Normal `Stretch` duration in milliseconds (`cat-parts.json`: `states.stretch.durationMs`).
pub(in crate::cat::art) const STRETCH_DUR_MS: f32 = 3550.0;
/// Reduce Motion `Stretch` duration in milliseconds (`states.stretch.reduceMotion.durationMs`).
pub(in crate::cat::art) const STRETCH_RM_DUR_MS: f32 = 2300.0;

#[inline]
fn bone_len(body: &PuppetBody, a: usize, b: usize) -> f32 {
    let d = sub(body.world_pivot[b], body.world_pivot[a]);
    d[0].hypot(d[1])
}

#[inline]
fn stand_sole(body: &PuppetBody, paw: usize, yaw: f32) -> [f32; 2] {
    add(body.world_pivot[paw], paw_sole_offset(paw, yaw))
}

#[inline]
fn pulse(ms: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    if ms <= a || ms >= d {
        0.0
    } else if ms < b {
        smootherstep(ramp(ms, a, b))
    } else if ms <= c {
        1.0
    } else {
        1.0 - smootherstep(ramp(ms, c, d))
    }
}

/// Evaluates the rear-leg extension sole trajectory over `[t0, t1]` with steep vertical
/// lift/touchdown so the near hind paw never slides along the snow at takeoff or landing.
#[allow(clippy::too_many_arguments)]
fn rear_extend_sole(
    ms: f32,
    rest: [f32; 2],
    peak: [f32; 2],
    t_up: f32,
    t_hold0: f32,
    t_hold1: f32,
    t_down: f32,
) -> ([f32; 2], f32) {
    if ms <= t_up || ms >= t_down {
        return (rest, 0.0);
    }
    if ms < t_hold0 {
        let u = (ms - t_up) / (t_hold0 - t_up);
        // Lift vertically off the snow (`u in 0..0.10`) before sweeping smoothly backward.
        let ux = cruise_e(ramp(u, 0.08, 0.96), 0.22);
        let uy = smoothstep(ramp(u, 0.0, 0.42));
        let arch = 0.35 * (PI * u).sin();
        let x = lerp(rest[0], peak[0], ux);
        let y = lerp(rest[1], peak[1], uy) - arch;
        ([x, y], smoothstep(ramp(u, 0.16, 0.95)))
    } else if ms <= t_hold1 {
        (peak, 1.0)
    } else {
        let u = (ms - t_hold1) / (t_down - t_hold1);
        // Bring paw cleanly over rest X before touching down vertically (`u in 0.90..1.0`).
        let ux = cruise_e(ramp(u, 0.04, 0.92), 0.22);
        let uy = smoothstep(ramp(u, 0.58, 1.0));
        let arch = 0.35 * (PI * u).sin();
        let x = lerp(peak[0], rest[0], ux);
        let y = lerp(peak[1], rest[1], uy) - arch;
        ([x, y], 1.0 - smoothstep(ramp(u, 0.05, 0.84)))
    }
}

/// Computes the continuous unified-puppet `State::Stretch` pose for Normal and Reduce Motion.
pub(in crate::cat::art) fn solve_stretch(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    let yaw = 90.0 * s;
    let dur = if frame.reduced {
        STRETCH_RM_DUR_MS
    } else {
        STRETCH_DUR_MS
    };
    let ms = (frame.local_ms as f32).clamp(0.0, dur);
    let stand = canonical_stand_body(facing);

    // Exact standing rest endpoints so Stand <-> Stretch joins match with zero error.
    if ms <= 0.0 || ms >= dur {
        let mut body = stand;
        body.snow_back = snow.clamp(0.0, 1.0);
        pose.yaw = yaw;
        pose.head_yaw = yaw;
        pose.sit = 0.0;
        pose.ear_flap = [0.0, 0.0];
        pose.stretch = 0.0;
        pose.puppet = Some(body);
        return pose;
    }

    // Exact Stand bone lengths and rest soles.
    let l_fn1 = bone_len(&stand, FORE_NEAR_UPPER, FORE_NEAR_FORE);
    let l_fn2 = bone_len(&stand, FORE_NEAR_FORE, FORE_NEAR_PAW);
    let l_ff1 = bone_len(&stand, FORE_FAR_UPPER, FORE_FAR_FORE);
    let l_ff2 = bone_len(&stand, FORE_FAR_FORE, FORE_FAR_PAW);
    let l_hn1 = bone_len(&stand, HIND_NEAR_THIGH, HIND_NEAR_SHIN);
    let l_hn2 = bone_len(&stand, HIND_NEAR_SHIN, HIND_NEAR_PAW);
    let l_hf1 = bone_len(&stand, HIND_FAR_THIGH, HIND_FAR_SHIN);
    let l_hf2 = bone_len(&stand, HIND_FAR_SHIN, HIND_FAR_PAW);

    let fn_rest = stand_sole(&stand, FORE_NEAR_PAW, yaw);
    let ff_rest = stand_sole(&stand, FORE_FAR_PAW, yaw);
    let hn_rest = stand_sole(&stand, HIND_NEAR_PAW, yaw);
    let hf_rest = stand_sole(&stand, HIND_FAR_PAW, yaw);

    // Front bow and rear-stretch phase envelopes.
    // The chest lowers in harmony with the sequential forepaw walk-out (100..540 ms Normal,
    // 140..630 ms RM) and rises smoothly through the shoulders as the forepaws pull back
    // (1680..2120 ms Normal, 1710..2230 ms RM), keeping elbows clear of the ground and all
    // planted legs comfortably inside reach.
    let depth = if frame.reduced { 0.78 } else { 1.0 };
    let (bow, rear_shift, rear_ext) = if frame.reduced {
        // Reduce Motion: calm single front bow (frontPlantMs = [620, 1720]), no rear stretch.
        let b = if ms <= 140.0 || ms >= 2230.0 {
            0.0
        } else if ms < 630.0 {
            smoothstep(ramp(ms, 140.0, 630.0))
        } else if ms <= 1710.0 {
            1.0
        } else {
            1.0 - smoothstep(ramp(ms, 1710.0, 2230.0))
        };
        (b * depth, 0.0, 0.0)
    } else {
        // Normal: deep front bow (frontPlantMs = [530, 1690]), then hind-leg extension (2200..3550).
        let b = if ms <= 100.0 || ms >= 2120.0 {
            0.0
        } else if ms < 540.0 {
            smoothstep(ramp(ms, 100.0, 540.0))
        } else if ms <= 1680.0 {
            1.0
        } else {
            1.0 - smoothstep(ramp(ms, 1680.0, 2120.0))
        };
        let rs = pulse(ms, 2200.0, 2380.0, 3360.0, 3540.0);
        let re = pulse(ms, 2320.0, 2780.0, 3000.0, 3420.0);
        (b * depth, rs, re)
    };

    // Subtle organic peak tremble during the deepest part of the front hold (Normal only)
    // and a tiny quiver at the hind-leg extension peak. Paws remain strictly motionless.
    let bow_tremble = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 880.0, 1020.0, 1340.0, 1500.0);
        env * (TAU * 10.5 * (ms - 880.0) / 1000.0).sin()
    };
    let rear_tremble = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 2700.0, 2790.0, 2970.0, 3060.0);
        env * (TAU * 9.5 * (ms - 2700.0) / 1000.0).sin()
    };

    // Forepaw walk-out and pull-back target soles.
    // Forearms lay flat along the snow during the hold (exact y = 0.0, zero slide).
    let ff_peak_x = lerp(ff_rest[0], 19.4 * s, depth);
    let fn_peak_x = lerp(fn_rest[0], 24.4 * s, depth);

    let (ff_sole, fn_sole) = if frame.reduced {
        let ff = if ms < 1100.0 {
            step_sole(ms, ff_rest[0], 0.0, ff_peak_x, 0.0, 150.0, 460.0, 2.2)
        } else {
            step_sole(ms, ff_peak_x, 0.0, ff_rest[0], 0.0, 1940.0, 2240.0, 2.2)
        };
        let fn_s = if ms < 1100.0 {
            step_sole(ms, fn_rest[0], 0.0, fn_peak_x, 0.0, 310.0, 620.0, 2.4)
        } else {
            step_sole(ms, fn_peak_x, 0.0, fn_rest[0], 0.0, 1720.0, 2020.0, 2.4)
        };
        (ff, fn_s)
    } else {
        let ff = if ms < 1100.0 {
            step_sole(ms, ff_rest[0], 0.0, ff_peak_x, 0.0, 120.0, 380.0, 2.5)
        } else {
            step_sole(ms, ff_peak_x, 0.0, ff_rest[0], 0.0, 1860.0, 2120.0, 2.5)
        };
        let fn_s = if ms < 1100.0 {
            step_sole(ms, fn_rest[0], 0.0, fn_peak_x, 0.0, 250.0, 530.0, 2.7)
        } else {
            step_sole(ms, fn_peak_x, 0.0, fn_rest[0], 0.0, 1690.0, 1950.0, 2.7)
        };
        (ff, fn_s)
    };

    // Hind-near paw: strictly planted through the front bow, then lifts & extends straight back
    // well clear behind the planted far hind leg with pointed ballet toes.
    let (hn_sole, hn_point) = if frame.reduced {
        (hn_rest, 0.0)
    } else {
        let peak_pt = [
            -34.0 * s - 0.35 * s * rear_tremble,
            -4.8 + 0.16 * rear_tremble,
        ];
        rear_extend_sole(ms, hn_rest, peak_pt, 2320.0, 2780.0, 3000.0, 3420.0)
    };
    let hf_sole = hf_rest;

    // --- Torso, spine, shoulders, neck, collar, bell, head ---
    // Front bow: hips stay high over straight hind legs, chest drops nearly to the snow,
    // hips tilt rump-high (+21 deg) while chest scoops forward (+13 deg) into a deep concave arch.
    // Rear stretch: torso shifts slightly forward onto the 3 planted paws, spine straightens sleekly.
    let mut body = stand;
    body.snow_back = snow.clamp(0.0, 1.0);
    body.is_transition = true;

    let hips_bow = [-18.2 * s, -22.8];
    let chest_bow = [2.6 * s, -13.1];
    let haunch_bow = [-19.0 * s, -19.0];
    let neck_bow = [10.4 * s, -14.9];
    let collar_bow = [10.2 * s, -15.7];
    let bell_bow = [14.2 * s, -10.5];
    let snow_back_bow = [-19.4 * s, -30.8];

    // Anticipation micro-shift onto haunches (0..180 ms) before stepping out.
    let antic = if frame.reduced {
        0.0
    } else {
        pulse(ms, 0.0, 80.0, 110.0, 240.0)
    };

    let hips_p = add(
        lerp2(stand.world_pivot[HIPS], hips_bow, bow),
        [
            (-0.6 * antic + 2.3 * rear_shift) * s + 0.18 * s * bow_tremble,
            0.3 * antic - 0.4 * rear_ext + 0.12 * bow_tremble,
        ],
    );
    let chest_p = add(
        lerp2(stand.world_pivot[CHEST], chest_bow, bow),
        [
            (-0.4 * antic + 2.1 * rear_shift) * s + 0.28 * s * bow_tremble,
            0.4 * antic - 0.6 * rear_ext + 0.28 * bow_tremble,
        ],
    );
    let haunch_p = add(
        lerp2(stand.world_pivot[HAUNCH], haunch_bow, bow),
        [
            (-0.6 * antic + 1.4 * rear_shift) * s + 0.15 * s * bow_tremble,
            0.3 * antic + 0.2 * rear_ext,
        ],
    );
    let neck_p = add(
        lerp2(stand.world_pivot[NECK], neck_bow, bow),
        [
            (-0.2 * antic + 2.3 * rear_shift) * s + 0.30 * s * bow_tremble,
            0.3 * antic - 0.7 * rear_ext + 0.28 * bow_tremble,
        ],
    );
    let collar_p = add(
        lerp2(stand.world_pivot[COLLAR], collar_bow, bow),
        [
            (-0.2 * antic + 2.3 * rear_shift) * s + 0.28 * s * bow_tremble,
            0.3 * antic - 0.7 * rear_ext + 0.26 * bow_tremble,
        ],
    );
    let bell_p = add(
        lerp2(stand.world_pivot[BELL], bell_bow, bow),
        [
            (-0.2 * antic + 2.3 * rear_shift) * s + 0.32 * s * bow_tremble,
            0.3 * antic - 0.6 * rear_ext + 0.22 * bow_tremble,
        ],
    );

    body.world_pivot[HIPS] = hips_p;
    body.world_angle[HIPS] = (21.0 * bow - 3.0 * rear_ext + 0.65 * bow_tremble).to_radians() * s;

    body.world_pivot[CHEST] = chest_p;
    body.world_angle[CHEST] = (13.0 * bow - 2.6 * rear_ext + 0.85 * bow_tremble).to_radians() * s;

    body.world_pivot[HAUNCH] = haunch_p;
    body.world_angle[HAUNCH] =
        stand.world_angle[HAUNCH] + (14.0 * bow - 12.0 * rear_ext).to_radians() * s;

    body.world_pivot[NECK] = neck_p;
    body.world_angle[NECK] = (6.0 * bow - 5.0 * rear_ext + 0.6 * bow_tremble).to_radians() * s;

    body.world_pivot[COLLAR] = collar_p;
    body.world_angle[COLLAR] = (10.0 * bow - 4.0 * rear_ext + 0.6 * bow_tremble).to_radians() * s;

    body.world_pivot[BELL] = bell_p;
    body.world_angle[BELL] = if frame.reduced {
        0.0
    } else {
        (-8.0 * bow + 4.0 * rear_ext + 2.2 * bow_tremble).to_radians() * s
    };

    body.world_pivot[SNOW_BACK] = add(
        lerp2(stand.world_pivot[SNOW_BACK], snow_back_bow, bow),
        [2.0 * rear_shift * s, -0.5 * rear_ext],
    );
    body.world_angle[SNOW_BACK] = (18.0 * bow - 4.5 * rear_ext).to_radians() * s;

    // Head: low and reaching forward over the outstretched forearms; lifts chin gently
    // during the blissful yawn while glancing slightly toward the viewer (head_yaw -> ±56 deg)
    // so the open yawn mouth renders crisply without crossing the ±45 deg neck twist limit.
    let yawn_env = if frame.reduced {
        0.0
    } else {
        pulse(ms, 620.0, 860.0, 1280.0, 1560.0)
    };
    let head_bow = [20.6 * s, -13.6];
    let head_p = add(
        lerp2(stand.world_pivot[HEAD], head_bow, bow),
        [
            (2.8 * rear_shift + 0.4 * yawn_env) * s + 0.34 * s * bow_tremble,
            -1.4 * rear_ext - 1.5 * yawn_env + 0.30 * bow_tremble,
        ],
    );
    body.world_pivot[HEAD] = head_p;
    // Slight head-low posture into the stretch, chin lifting pleasantly on the yawn,
    // and proud alert lift during the rear-leg stretch.
    let head_deg = 8.5 * bow - 15.0 * yawn_env - 6.5 * rear_ext + 0.9 * bow_tremble;
    body.world_angle[HEAD] = head_deg.to_radians() * s;
    let head_yaw = yaw - 34.0 * s * yawn_env;

    // Soft relaxed ear flatten during the deep stretch yawn.
    let ear_relax = if frame.reduced {
        (4.0f32).to_radians() * bow
    } else {
        (6.5f32).to_radians() * bow + (5.5f32).to_radians() * yawn_env
    };
    pose.ear_flap = [-ear_relax, ear_relax];

    // --- Shoulders, hips & 2-bone IK legs ---
    let fn_hip_bow = [6.4 * s, -12.9];
    let ff_hip_bow = [3.6 * s, -13.0];
    let hn_hip_bow = [-18.9 * s, -23.0];
    let hf_hip_bow = [-21.8 * s, -22.9];

    let fn_hip = add(
        lerp2(stand.world_pivot[FORE_NEAR_UPPER], fn_hip_bow, bow),
        [
            (1.6 * rear_shift) * s + 0.22 * s * bow_tremble,
            -0.3 * rear_ext + 0.22 * bow_tremble,
        ],
    );
    let ff_hip = add(
        lerp2(stand.world_pivot[FORE_FAR_UPPER], ff_hip_bow, bow),
        [
            (1.6 * rear_shift) * s + 0.20 * s * bow_tremble,
            -0.3 * rear_ext + 0.20 * bow_tremble,
        ],
    );
    // During rear extension, hind-near hip tracks back-and-slightly-low so the extended leg
    // reaches -35.8*s cleanly behind the planted far hind paw with a sleek straight silhouette.
    let hn_hip = add(
        lerp2(stand.world_pivot[HIND_NEAR_THIGH], hn_hip_bow, bow),
        [
            (1.2 * rear_shift - 1.4 * rear_ext) * s + 0.12 * s * bow_tremble,
            1.4 * rear_ext,
        ],
    );
    let hf_hip = add(
        lerp2(stand.world_pivot[HIND_FAR_THIGH], hf_hip_bow, bow),
        [
            (0.6 * rear_shift) * s + 0.12 * s * bow_tremble,
            1.4 * rear_shift,
        ],
    );

    // Offset center-pivoted shoulder/hip sockets by each limb's hip displacement so ms=0..1 has zero jump.
    body.world_pivot[FORE_NEAR_SHOULDER] = add(
        stand.world_pivot[FORE_NEAR_SHOULDER],
        sub(fn_hip, stand.world_pivot[FORE_NEAR_UPPER]),
    );
    body.world_angle[FORE_NEAR_SHOULDER] =
        stand.world_angle[FORE_NEAR_SHOULDER] + (14.0 * bow).to_radians() * s;
    body.world_pivot[FORE_FAR_SHOULDER] = add(
        stand.world_pivot[FORE_FAR_SHOULDER],
        sub(ff_hip, stand.world_pivot[FORE_FAR_UPPER]),
    );
    body.world_angle[FORE_FAR_SHOULDER] =
        stand.world_angle[FORE_FAR_SHOULDER] + (14.0 * bow).to_radians() * s;
    body.world_pivot[HIND_NEAR_HIP] = add(
        stand.world_pivot[HIND_NEAR_HIP],
        sub(hn_hip, stand.world_pivot[HIND_NEAR_THIGH]),
    );
    body.world_angle[HIND_NEAR_HIP] =
        stand.world_angle[HIND_NEAR_HIP] + (16.0 * bow - 8.0 * rear_ext).to_radians() * s;
    body.world_pivot[HIND_FAR_HIP] = add(
        stand.world_pivot[HIND_FAR_HIP],
        sub(hf_hip, stand.world_pivot[HIND_FAR_THIGH]),
    );
    body.world_angle[HIND_FAR_HIP] =
        stand.world_angle[HIND_FAR_HIP] + (16.0 * bow - 4.0 * rear_ext).to_radians() * s;

    write_leg(
        &mut body,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        fn_hip,
        fn_sole,
        yaw,
        l_fn1,
        l_fn2,
        -s,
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
        l_ff1,
        l_ff2,
        -s,
        0.0,
    );

    // Near hind leg: tall & straight during the front bow, then extends sleekly backward
    // with pointed paw well behind the planted far hind leg during Phase 4.
    let hn_bend = lerp(-1.0, -0.50, rear_ext) * s;
    let hn_paw_ang = (34.0 * hn_point).to_radians() * s;
    write_leg(
        &mut body,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        hn_hip,
        hn_sole,
        yaw,
        l_hn1,
        l_hn2,
        hn_bend,
        hn_paw_ang,
    );
    write_leg(
        &mut body,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        hf_hip,
        hf_sole,
        yaw,
        l_hf1,
        l_hf2,
        -s,
        0.0,
    );

    // --- Tail: rises tall with a graceful hooked tip curve during both stretch phases ---
    let tail_sway = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 560.0, 780.0, 1480.0, 1740.0);
        4.5 * env * (TAU * 1.4 * (ms - 560.0) / 1000.0).sin()
    };
    let tail_base_bow = [-24.4 * s, -27.2];
    let tail_base = add(
        lerp2(stand.world_pivot[TAIL_1], tail_base_bow, bow),
        [
            (2.0 * rear_shift) * s + 0.14 * s * bow_tremble,
            -0.6 * rear_ext,
        ],
    );
    let ta1 = (32.0 * bow + 22.0 * rear_ext + 0.35 * tail_sway).to_radians() * s;
    let ta2 = (22.0 * bow + 12.0 * rear_ext + 0.75 * tail_sway).to_radians() * s;
    let ta3 = (-16.0 * bow - 12.0 * rear_ext + 1.20 * tail_sway).to_radians() * s;
    write_tail_fk(&mut body, tail_base, ta1, ta2, ta3, yaw, 0.0);

    // Shape-key stretch factor: concave spine scoop, sleek horizontal forearms, spread front toes.
    pose.stretch = s * bow;
    pose.yaw = yaw;
    pose.head_yaw = head_yaw;
    pose.sit = 0.0;
    sync_pose_parts_from_puppet(&mut pose, &body, head_yaw, true);
    pose.puppet = Some(body);
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
    use crate::cat::art::{self, ATLAS_SIZE, Facing, TILES};
    use crate::cat::{Stage, State};
    use crate::rig::puppet::MeshBuffer;
    use std::io::Cursor;
    use std::time::Instant;

    fn make_frame(facing: Facing, reduced: bool, local_ms: f64) -> Frame<'static> {
        Frame {
            state: State::Stretch,
            stage: Stage::Clip,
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

    fn edge_fn(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    fn load_coat(bytes: &[u8]) -> Vec<u8> {
        let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        pixels
    }

    fn render_rigid_coat(pose: &Pose, pixels: &[u8], side: usize, pt_per_px: f32) -> Vec<[f32; 4]> {
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let world = |i: usize| (i as f32 + 0.5 - half) * pt_per_px;
        let mut out = vec![[0.0f32; 4]; side * side];
        for (p, snow) in pose.layers() {
            if snow || p.opacity <= 0.0 {
                continue;
            }
            let [left, top, w, h] = TILES[p.tile];
            let [c, s] = p.rotation;
            let cx = p.origin[0] + (w * c - h * s) * 0.5;
            let cy = p.origin[1] + (w * s + h * c) * 0.5;
            let reach = inv_scale * w.hypot(h);
            let span = |m: f32| {
                let mid = inv_scale * m + half;
                (mid - reach).max(0.0) as usize..((mid + reach) as usize).min(side)
            };
            for j in span(cy) {
                for i in span(cx) {
                    let dx = world(i) - p.origin[0];
                    let dy = world(j) - p.origin[1];
                    let u = c * dx + s * dy;
                    let v = c * dy - s * dx;
                    if !(0.0..w).contains(&u) || !(0.0..h).contains(&v) {
                        continue;
                    }
                    let k = 4
                        * (((top + v) * 3.0) as usize * ATLAS_SIZE[0]
                            + ((left + u) * 3.0) as usize);
                    let a = f32::from(pixels[k + 3]) / 255.0 * p.opacity;
                    let d = &mut out[j * side + i];
                    for ch in 0..3 {
                        d[ch] = f32::from(pixels[k + ch]) / 255.0 * a + d[ch] * (1.0 - a);
                    }
                    d[3] = a + d[3] * (1.0 - a);
                }
            }
        }
        out
    }

    fn render_mesh_coat(pose: &Pose, pixels: &[u8], side: usize, pt_per_px: f32) -> Vec<[f32; 4]> {
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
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
    }

    fn compare(rigid: &[[f32; 4]], mesh: &[[f32; 4]]) -> (f64, f64, f64) {
        let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
        let (mut inter_rgb, mut inter_px) = (0.0f64, 0u64);
        let (mut union_rgb, mut union_px) = (0.0f64, 0u64);
        for (r, m) in rigid.iter().zip(mesh) {
            min_a += f64::from(r[3].min(m[3]));
            max_a += f64::from(r[3].max(m[3]));
            let rb = r[3] >= 0.5;
            let mb = m[3] >= 0.5;
            if rb || mb {
                let d = f64::from((r[0] - m[0]).abs() + (r[1] - m[1]).abs() + (r[2] - m[2]).abs())
                    / 3.0;
                union_rgb += d;
                union_px += 1;
                if rb && mb {
                    inter_rgb += d;
                    inter_px += 1;
                }
            }
        }
        (
            min_a / max_a,
            255.0 * inter_rgb / inter_px.max(1) as f64,
            255.0 * union_rgb / union_px.max(1) as f64,
        )
    }

    fn connected_components(img: &[[f32; 4]], side: usize) -> usize {
        let mut seen = vec![false; side * side];
        let mut stack = Vec::new();
        let mut comps = 0usize;
        for start in 0..(side * side) {
            if seen[start] || img[start][3] < 0.5 {
                continue;
            }
            comps += 1;
            seen[start] = true;
            stack.push(start);
            while let Some(idx) = stack.pop() {
                let x = idx % side;
                let y = idx / side;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if (0..side as isize).contains(&nx) && (0..side as isize).contains(&ny) {
                            let ni = ny as usize * side + nx as usize;
                            if !seen[ni] && img[ni][3] >= 0.5 {
                                seen[ni] = true;
                                stack.push(ni);
                            }
                        }
                    }
                }
            }
        }
        comps
    }

    #[test]
    fn stretch_endpoints_and_peak_match_approved_body_interior_rgb_across_all_coats() {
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
        for &(coat_name, bytes) in coats {
            let pixels = load_coat(bytes);
            for facing in [Facing::Right, Facing::Left] {
                // Rest endpoints (0 ms & end) match approved Stand rigid body art near-identically.
                for (label, ms) in [("start", 0.0), ("end", f64::from(STRETCH_DUR_MS))] {
                    let mut pose = art::sample(&make_frame(facing, false, ms), 1.0).unwrap();
                    for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                        pose.set_opacity(h, 0.0);
                    }
                    let (iou, irgb, urgb) = compare(
                        &render_rigid_coat(&pose, &pixels, 512, 0.25),
                        &render_mesh_coat(&pose, &pixels, 512, 0.25),
                    );
                    println!(
                        "stretch@{label:5} {coat_name:6} {facing:?}: body(iou={iou:.5} inter_rgb={irgb:.3}/255 union_rgb={urgb:.3}/255)"
                    );
                    assert!(
                        iou >= 0.998 && irgb <= 0.5 && urgb <= 0.5,
                        "stretch@{label} {coat_name} {facing:?} mismatch: iou={iou:.5} inter={irgb:.3} union={urgb:.3}"
                    );
                }

                // Rear-extension peak (2870 ms, stretch=0): pure skinned body matches rigid-quad reference.
                {
                    let mut pose = art::sample(&make_frame(facing, false, 2870.0), 1.0).unwrap();
                    for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                        pose.set_opacity(h, 0.0);
                    }
                    let (iou, irgb, urgb) = compare(
                        &render_rigid_coat(&pose, &pixels, 512, 0.25),
                        &render_mesh_coat(&pose, &pixels, 512, 0.25),
                    );
                    println!(
                        "stretch@rear  {coat_name:6} {facing:?}: body(iou={iou:.5} inter_rgb={irgb:.3}/255 union_rgb={urgb:.3}/255)"
                    );
                    assert!(
                        iou >= 0.992 && irgb <= 1.2,
                        "stretch@rear {coat_name} {facing:?} mismatch: iou={iou:.5} inter={irgb:.3}"
                    );
                }

                // Front-stretch peak (1100 ms): verify interior RGB fidelity with stretch shape key active
                // (comparing unwarped body vs rigid reference at peak skeleton, and checking warped peak
                // preserves coat palette/stripes with zero triangle inversions or tears).
                {
                    let mut peak = art::sample(&make_frame(facing, false, 1100.0), 1.0).unwrap();
                    for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                        peak.set_opacity(h, 0.0);
                    }
                    let mut peak_unwarped = peak;
                    peak_unwarped.stretch = 0.0;
                    let (unw_iou, unw_irgb, _) = compare(
                        &render_rigid_coat(&peak, &pixels, 512, 0.25),
                        &render_mesh_coat(&peak_unwarped, &pixels, 512, 0.25),
                    );
                    let (warped_iou, warped_irgb, _) = compare(
                        &render_rigid_coat(&peak, &pixels, 512, 0.25),
                        &render_mesh_coat(&peak, &pixels, 512, 0.25),
                    );
                    println!(
                        "stretch@peak  {coat_name:6} {facing:?}: unwarped(iou={unw_iou:.5} inter_rgb={unw_irgb:.3}/255) warped(iou={warped_iou:.5} inter_rgb={warped_irgb:.3}/255)"
                    );
                    assert!(
                        unw_iou >= 0.992 && unw_irgb <= 1.2,
                        "stretch@peak unwarped {coat_name} {facing:?}: iou={unw_iou:.5} inter={unw_irgb:.3}"
                    );
                    assert!(
                        warped_iou >= 0.88 && warped_irgb <= 18.0,
                        "stretch@peak warped {coat_name} {facing:?}: iou={warped_iou:.5} inter={warped_irgb:.3}"
                    );
                }
            }
        }
    }

    #[test]
    fn stretch_keeps_single_connected_body_silhouette_every_30hz_frame() {
        let pixels = load_coat(include_bytes!(
            "../../../../../../assets/art/Cat-ginger.png"
        ));
        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let dur = if reduced {
                    STRETCH_RM_DUR_MS
                } else {
                    STRETCH_DUR_MS
                };
                let frames = (dur / (1000.0 / 30.0)).ceil() as usize;
                for i in 0..=frames {
                    let ms = (i as f32 * (1000.0 / 30.0)).min(dur);
                    let pose =
                        art::sample(&make_frame(facing, reduced, f64::from(ms)), 0.0).unwrap();
                    let img = render_mesh_coat(&pose, &pixels, 256, 0.5);
                    let comps = connected_components(&img, 256);
                    assert_eq!(
                        comps, 1,
                        "stretch {facing:?} reduced={reduced} ms={ms:.1}: expected 1 connected silhouette component, found {comps}"
                    );
                }
            }
        }
    }

    #[test]
    fn stretch_peak_deform_uses_zero_allocations_and_reports_timing() {
        let pose = art::sample(&make_frame(Facing::Right, false, 1100.0), 1.0).unwrap();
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
        println!("stretch peak deform: {n_verts} verts, {n_tris} tris, {per_frame_us:.2} us/frame");
    }
}
