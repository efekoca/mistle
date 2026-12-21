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
//!     yawn and subtle peak tremble (`~4 Hz`) while the cat glances gently toward the viewer.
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
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, add, apply_stand_leg_calibration,
    canonical_stand_body, lerp, lerp2, paw_sole_offset, ramp, smootherstep, smoothstep, step_sole,
    sub, sync_pose_parts_from_puppet, write_leg, write_tail_fk,
};
use crate::cat::Frame;
use crate::cat::art::Pose;
use std::f32::consts::TAU;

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

#[inline]
fn pulse_smooth(ms: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    if ms <= a || ms >= d {
        0.0
    } else if ms < b {
        smoothstep(ramp(ms, a, b))
    } else if ms <= c {
        1.0
    } else {
        1.0 - smoothstep(ramp(ms, c, d))
    }
}

/// C¹ soft-shoulder ramp (`0 -> 1`) with lower peak slope (`~1.33` vs `1.50` for `smoothstep`)
/// so the rear paw points gracefully once lifted clear of the snow without spinning fast near
/// the ground or approaching the 25 deg/frame angular speed ceiling.
#[inline]
fn gentle_ramp(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    const W: f32 = 0.25;
    let m = 1.0 / (1.0 - W);
    if t < W {
        0.5 * m * t * t / W
    } else if t > 1.0 - W {
        let r = 1.0 - t;
        1.0 - 0.5 * m * r * r / W
    } else {
        0.5 * m * W + m * (t - W)
    }
}

/// Evaluates the rear-leg extension sole trajectory over `[t0, t1]` with clean vertical
/// lift/touchdown so the near hind paw never slides along the snow at takeoff or landing
/// and only begins pointing once lifted cleanly above the snow.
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
        // Clear the snow vertically first, then sweep smoothly backward and upward along a clean
        // diagonal arc around the hip while delaying paw plantarflexion until off the ground.
        let ux = smoothstep(ramp(u, 0.06, 0.96)).powf(0.88);
        let uy = 0.16 * smoothstep(ramp(u, 0.0, 0.18)) + 0.84 * smoothstep(ramp(u, 0.22, 0.98));
        let x = lerp(rest[0], peak[0], ux);
        let y = lerp(rest[1], peak[1], uy);
        ([x, y], gentle_ramp(ramp(u, 0.17, 0.95)))
    } else if ms <= t_hold1 {
        (peak, 1.0)
    } else {
        let u = (ms - t_hold1) / (t_down - t_hold1);
        // Mirror the sweeping arc on return: relax the paw back to flat well before touchdown
        // so it plants smoothly without spinning near the ground.
        let ux = 1.0 - smoothstep(ramp(1.0 - u, 0.06, 0.96)).powf(0.88);
        let uy = 0.84 * smoothstep(ramp(u, 0.02, 0.78)) + 0.16 * smoothstep(ramp(u, 0.82, 1.0));
        let x = lerp(peak[0], rest[0], ux);
        let y = lerp(peak[1], rest[1], uy);
        ([x, y], 1.0 - gentle_ramp(ramp(u, 0.05, 0.83)))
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
        let re = pulse_smooth(ms, 2320.0, 2740.0, 3000.0, 3420.0);
        (b * depth, rs, re)
    };

    // Subtle organic peak tremble during the deepest part of the front hold (Normal only)
    // and a tiny quiver at the hind-leg extension peak. Paws remain strictly motionless.
    let bow_tremble = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 880.0, 1020.0, 1340.0, 1500.0);
        0.48 * env * (TAU * 4.0 * (ms - 880.0) / 1000.0).sin()
    };
    let rear_tremble = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 2740.0, 2800.0, 2940.0, 3000.0);
        0.6 * env * (TAU * 4.5 * (ms - 2740.0) / 1000.0).sin()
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

    // Hind-near paw: strictly planted through the front bow, then lifts and extends long,
    // straight, back and slightly up well behind the planted far hind leg with pointed toes.
    let (hn_sole, hn_point) = if frame.reduced {
        (hn_rest, 0.0)
    } else {
        let peak_pt = [
            -40.0 * s - 0.22 * s * rear_tremble,
            -13.2 + 0.12 * rear_tremble,
        ];
        rear_extend_sole(ms, hn_rest, peak_pt, 2320.0, 2740.0, 3000.0, 3420.0)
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
    let neck_bow = [11.0 * s, -15.5];
    let collar_bow = [10.8 * s, -15.8];
    let bell_bow = [15.0 * s, -11.6];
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
    body.world_angle[HIPS] = (18.5 * bow - 3.0 * rear_ext + 0.65 * bow_tremble).to_radians() * s;

    body.world_pivot[CHEST] = chest_p;
    body.world_angle[CHEST] = (14.5 * bow - 2.6 * rear_ext + 0.85 * bow_tremble).to_radians() * s;

    body.world_pivot[HAUNCH] = haunch_p;
    body.world_angle[HAUNCH] =
        stand.world_angle[HAUNCH] + (14.0 * bow - 12.0 * rear_ext).to_radians() * s;

    body.world_pivot[NECK] = neck_p;
    body.world_angle[NECK] = (8.5 * bow - 5.0 * rear_ext + 0.6 * bow_tremble).to_radians() * s;

    body.world_pivot[COLLAR] = collar_p;
    body.world_angle[COLLAR] = (9.0 * bow - 4.0 * rear_ext + 0.6 * bow_tremble).to_radians() * s;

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

    // Keep both ears sealed to the skull (no rigid flap opening at the crown seam).
    pose.ear_flap = [0.0, 0.0];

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
    // During rear extension, hind-near hip tracks back-and-slightly-high at the rump rear so
    // the leg extends long, straight, and slightly upward behind the planted far hind leg.
    let hn_hip = add(
        lerp2(stand.world_pivot[HIND_NEAR_THIGH], hn_hip_bow, bow),
        [
            (1.6 * rear_shift - 0.4 * rear_ext) * s + 0.12 * s * bow_tremble,
            0.2 * rear_ext,
        ],
    );
    let hf_hip = add(
        lerp2(stand.world_pivot[HIND_FAR_THIGH], hf_hip_bow, bow),
        [
            (0.6 * rear_shift) * s + 0.12 * s * bow_tremble,
            0.45 * rear_shift,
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

    let stand_w = if frame.reduced {
        ((1.0 - smootherstep(ramp(ms, 140.0, 280.0))) + smootherstep(ramp(ms, 2100.0, 2240.0)))
            .clamp(0.0, 1.0)
    } else {
        ((1.0 - smootherstep(ramp(ms, 20.0, 140.0))) + smootherstep(ramp(ms, 3380.0, 3540.0)))
            .clamp(0.0, 1.0)
    };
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
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        l_fn1,
        l_fn2,
        stand_w,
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
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
        l_ff1,
        l_ff2,
        stand_w,
    );

    // Near hind leg: tall & straight during the front bow, then extends long, straight,
    // back and slightly up with pointed toes during Phase 4. Elongated IK lengths match the
    // extended-yaw haunch + shin shape keys (`|hips_yaw| = 90..120`) and stay well clear of
    // the 2-bone IK singularity; early bend relaxation spreads shin swing evenly across frames.
    let bend_u = if frame.reduced {
        0.0
    } else {
        pulse_smooth(ms, 2320.0, 2640.0, 3100.0, 3420.0)
    };
    let hn_bend = lerp(-1.0, -0.20, bend_u) * s;
    let hn_paw_ang = (148.0 * hn_point).to_radians() * s;
    // Grow IK reach smoothly as the leg swings clear behind the hip so the knee stays open.
    let reach_u = rear_ext * rear_ext;
    let l_hn1_eff = lerp(l_hn1, l_hn1 + 2.9, reach_u);
    let l_hn2_eff = lerp(l_hn2, l_hn2 + 2.2, reach_u);
    write_leg(
        &mut body,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        hn_hip,
        hn_sole,
        yaw,
        l_hn1_eff,
        l_hn2_eff,
        hn_bend,
        hn_paw_ang,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        l_hn1,
        l_hn2,
        stand_w,
    );
    // Drive the sleek tapering haunch + tucked underside/hip-cap + elongated white shin keys
    // via `hips_yaw` beyond ±90° (all other hip-region tracks clamp cleanly at ±90°).
    body.hips_yaw = s * (90.0 + 30.0 * rear_ext);
    // Anchor the lit striped haunch (`cat-haunch`) deeply inside the rump and align it
    // colinearly along the extending hind thigh so its bright upper highlight and tabby
    // stripes taper monotonically from the rounded rump straight into the white shin.
    if rear_ext > 0.0 {
        let knee = body.world_pivot[HIND_NEAR_SHIN];
        let ext_haunch_p = lerp2(hn_hip, knee, 0.39);
        // On Left facing, rotating `cat-left-haunch` +90 deg CW relative to the thigh keeps its
        // top bright highlight (`-Y`) facing the top-left scene light and its shaded underside
        // (`+Y`) below, while `+X` runs cleanly from rump to knee without twisting the mesh.
        let ext_haunch_ang = if s < 0.0 {
            body.world_angle[HIND_NEAR_THIGH] + std::f32::consts::FRAC_PI_2 - (0.5f32).to_radians()
        } else {
            body.world_angle[HIND_NEAR_THIGH] + (0.5f32).to_radians()
        };
        let ang_w = if s < 0.0 {
            rear_ext
        } else {
            smoothstep(ramp(rear_ext, 0.0, 0.65))
        };
        let pos_w = if s < 0.0 {
            rear_ext
        } else {
            smoothstep(ramp(rear_ext, 0.0, 0.78))
        };
        body.world_pivot[HAUNCH] = lerp2(haunch_p, ext_haunch_p, pos_w);
        body.world_angle[HAUNCH] = lerp(
            stand.world_angle[HAUNCH] + (14.0 * bow).to_radians() * s,
            ext_haunch_ang,
            ang_w,
        );
    }
    let hf_bend = lerp(-1.0, -0.45, rear_shift) * s;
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
        hf_bend,
        0.0,
    );
    apply_stand_leg_calibration(
        &mut body,
        &stand,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
        l_hf1,
        l_hf2,
        stand_w,
    );

    // --- Tail: rises tall with a graceful, kink-free hooked curve during both stretch phases ---
    let tail_sway = if frame.reduced {
        0.0
    } else {
        let env = pulse(ms, 560.0, 780.0, 1480.0, 1740.0);
        4.5 * env * (TAU * 1.4 * (ms - 560.0) / 1000.0).sin()
    };
    let tail_base_bow = [-24.0 * s, -27.4];
    let tail_base = add(
        lerp2(stand.world_pivot[TAIL_1], tail_base_bow, bow),
        [
            (2.0 * rear_shift) * s + 0.14 * s * bow_tremble,
            -0.6 * rear_ext,
        ],
    );
    let ta1 = (24.0 * bow + 16.0 * rear_ext + 0.35 * tail_sway).to_radians() * s;
    let ta2 = (20.0 * bow + 14.0 * rear_ext + 0.65 * tail_sway).to_radians() * s;
    let ta3 = (8.0 * bow + 6.0 * rear_ext + 0.95 * tail_sway).to_radians() * s;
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

                // Rear-extension peak (2870 ms): verify both unwarped skeleton fidelity against
                // rigid-quad reference and warped tapering-thigh palette/stripe fidelity.
                {
                    let mut pose = art::sample(&make_frame(facing, false, 2870.0), 1.0).unwrap();
                    for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                        pose.set_opacity(h, 0.0);
                    }
                    let mut unwarped = pose;
                    if let Some(b) = unwarped.puppet.as_mut() {
                        b.hips_yaw = 90.0 * facing.sign() as f32;
                    }
                    let (unw_iou, unw_irgb, _) = compare(
                        &render_rigid_coat(&pose, &pixels, 512, 0.25),
                        &render_mesh_coat(&unwarped, &pixels, 512, 0.25),
                    );
                    let (iou, irgb, urgb) = compare(
                        &render_rigid_coat(&pose, &pixels, 512, 0.25),
                        &render_mesh_coat(&pose, &pixels, 512, 0.25),
                    );
                    println!(
                        "stretch@rear  {coat_name:6} {facing:?}: unwarped(iou={unw_iou:.5} inter_rgb={unw_irgb:.3}/255) warped(iou={iou:.5} inter_rgb={irgb:.3}/255 union_rgb={urgb:.3}/255)"
                    );
                    assert!(
                        unw_iou >= 0.992 && unw_irgb <= 1.2,
                        "stretch@rear unwarped {coat_name} {facing:?} mismatch: iou={unw_iou:.5} inter={unw_irgb:.3}"
                    );
                    assert!(
                        iou >= 0.92 && irgb <= 10.0,
                        "stretch@rear warped {coat_name} {facing:?} mismatch: iou={iou:.5} inter={irgb:.3}"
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

        // Also verify zero-allocation timing at the hind-leg extension peak (2870 ms).
        let rear_pose = art::sample(&make_frame(Facing::Right, false, 2870.0), 1.0).unwrap();
        rear_pose.deform(None, &mut buf);
        let r_verts = buf.vertices.len();
        let r_tris = buf.indices.len() / 3;
        let r_start = Instant::now();
        for _ in 0..iters {
            rear_pose.deform(None, &mut buf);
            std::hint::black_box(buf.vertices.len());
        }
        let r_elapsed = r_start.elapsed();
        assert_eq!(buf.vertices.capacity(), cap_v, "unexpected vertex realloc");
        assert_eq!(buf.indices.capacity(), cap_i, "unexpected index realloc");
        let rear_us = r_elapsed.as_secs_f64() * 1e6 / iters as f64;
        println!("stretch rear deform: {r_verts} verts, {r_tris} tris, {rear_us:.2} us/frame");
    }

    fn sample_bilinear_coat(pixels: &[u8], au: f32, av: f32) -> [f32; 4] {
        let w = ATLAS_SIZE[0] as isize;
        let h = ATLAS_SIZE[1] as isize;
        let x = au - 0.5;
        let y = av - 0.5;
        let x0 = x.floor() as isize;
        let y0 = y.floor() as isize;
        let fx = x - x0 as f32;
        let fy = y - y0 as f32;
        let mut acc = [0.0f32; 4];
        for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
            let yy = (y0 + dy).clamp(0, h - 1) as usize;
            for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                let xx = (x0 + dx).clamp(0, w - 1) as usize;
                let k = 4 * (yy * ATLAS_SIZE[0] + xx);
                let wt = wx * wy;
                for ch in 0..4 {
                    acc[ch] += (f32::from(pixels[k + ch]) / 255.0) * wt;
                }
            }
        }
        acc
    }

    fn rasterize_patch_bilinear(
        pose: &Pose,
        pixels: &[u8],
        center: [f32; 2],
        side: usize,
        pt_per_px: f32,
    ) -> Vec<[f32; 4]> {
        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        pose.deform_with_tiles(None, TILES, &mut buf);
        let half = side as f32 * 0.5;
        let inv_scale = 1.0 / pt_per_px;
        let atlas_w = ATLAS_SIZE[0] as f32;
        let atlas_h = ATLAS_SIZE[1] as f32;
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
            let i0 = (((p0[0].min(p1[0]).min(p2[0]) - center[0]) * inv_scale + half).floor()
                as isize)
                .clamp(0, side as isize) as usize;
            let i1 = (((p0[0].max(p1[0]).max(p2[0]) - center[0]) * inv_scale + half).ceil()
                as isize)
                .clamp(0, side as isize) as usize;
            let j0 = (((p0[1].min(p1[1]).min(p2[1]) - center[1]) * inv_scale + half).floor()
                as isize)
                .clamp(0, side as isize) as usize;
            let j1 = (((p0[1].max(p1[1]).max(p2[1]) - center[1]) * inv_scale + half).ceil()
                as isize)
                .clamp(0, side as isize) as usize;
            for j in j0..j1 {
                let wy = center[1] + (j as f32 + 0.5 - half) * pt_per_px;
                for i in i0..i1 {
                    let wx = center[0] + (i as f32 + 0.5 - half) * pt_per_px;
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
                    let s = sample_bilinear_coat(pixels, au, av);
                    let alpha = s[3] * v0.opacity;
                    if alpha <= 0.0 {
                        continue;
                    }
                    let d = &mut out[j * side + i];
                    let inv_a = 1.0 - alpha;
                    for ch in 0..3 {
                        d[ch] = s[ch] * alpha + d[ch] * inv_a;
                    }
                    d[3] = alpha + d[3] * inv_a;
                }
            }
        }
        out
    }

    #[test]
    fn stretch_hind_thigh_keeps_lit_interior_and_width_during_extension() {
        let luma = |rgb: [f32; 3]| 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let coats: &[(&str, &[u8], f32, f32)] = &[
            (
                "ginger",
                include_bytes!("../../../../../../assets/art/Cat-ginger.png"),
                0.76,
                28.0,
            ),
            (
                "grey",
                include_bytes!("../../../../../../assets/art/Cat-grey.png"),
                0.72,
                36.0,
            ),
            (
                "black",
                include_bytes!("../../../../../../assets/art/Cat-black.png"),
                0.64,
                22.0,
            ),
            (
                "white",
                include_bytes!("../../../../../../assets/art/Cat-white.png"),
                0.85,
                26.0,
            ),
        ];
        let side = 240usize; // 60 pt x 60 pt at 4 px/pt
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;

        for &(coat_name, bytes, min_luma_ratio_limit, max_rgb_diff_limit) in coats {
            let pixels = load_coat(bytes);
            for facing in [Facing::Right, Facing::Left] {
                let s = facing.sign() as f32;
                // Measure approved Stand rest haunch interior luminance & mean RGB.
                let mut stand_f = make_frame(facing, false, 0.0);
                stand_f.state = State::Stand;
                let stand_p = art::sample(&stand_f, 0.0).unwrap();
                let (hc, _) = stand_p.puppet_joint(HAUNCH).unwrap();
                let stand_img = rasterize_patch_bilinear(&stand_p, &pixels, hc, side, pt_per_px);
                let mut rest_rgb = [0.0f64; 3];
                let mut rest_n = 0u64;
                for j in 0..side {
                    let wy = hc[1] + (j as f32 + 0.5 - half) * pt_per_px;
                    if (wy - hc[1]).abs() > 5.5 {
                        continue;
                    }
                    for i in 0..side {
                        let wx = hc[0] + (i as f32 + 0.5 - half) * pt_per_px;
                        if (wx - hc[0]).abs() > 5.5 {
                            continue;
                        }
                        let px = stand_img[j * side + i];
                        if px[3] >= 0.9 {
                            for ch in 0..3 {
                                rest_rgb[ch] += f64::from(px[ch] / px[3]);
                            }
                            rest_n += 1;
                        }
                    }
                }
                assert!(rest_n > 100);
                let rest_mean = [
                    (rest_rgb[0] / rest_n as f64) as f32,
                    (rest_rgb[1] / rest_n as f64) as f32,
                    (rest_rgb[2] / rest_n as f64) as f32,
                ];
                let rest_luma = luma(rest_mean);

                // Sample every 30 Hz frame through the hind-leg extension window (2600..=3140 ms).
                let mut min_width = f32::INFINITY;
                let mut min_ratio = f32::INFINITY;
                let mut max_ratio = 0.0f32;
                let mut max_rgb_diff = 0.0f32;
                let mut min_top_minus_bot = f32::INFINITY;
                let mut frame_idx = 0usize;
                loop {
                    let ms = 2600.0 + frame_idx as f32 * (1000.0 / 30.0);
                    if ms > 3140.0 {
                        break;
                    }
                    frame_idx += 1;
                    let pose = art::sample(&make_frame(facing, false, f64::from(ms)), 0.0).unwrap();
                    let (hip, _) = pose.puppet_joint(HIND_NEAR_THIGH).unwrap();
                    let (knee, _) = pose.puppet_joint(HIND_NEAR_SHIN).unwrap();
                    let dx = knee[0] - hip[0];
                    let dy = knee[1] - hip[1];
                    let len = dx.hypot(dy).max(1e-3);
                    let ax = [dx / len, dy / len];
                    let up = [-s * ax[1], s * ax[0]];
                    let center = [0.5 * (hip[0] + knee[0]), 0.5 * (hip[1] + knee[1])];
                    let img = rasterize_patch_bilinear(&pose, &pixels, center, side, pt_per_px);

                    let mut sum_rgb = [0.0f64; 3];
                    let mut cnt = 0u64;
                    let mut sum_top_luma = 0.0f64;
                    let mut cnt_top = 0u64;
                    let mut sum_bot_luma = 0.0f64;
                    let mut cnt_bot = 0u64;
                    for st in 0..=10 {
                        let t = 0.30 + 0.50 * (st as f32 / 10.0);
                        let cx = hip[0] + dx * t;
                        let cy = hip[1] + dy * t;
                        let mut op_lo = f32::INFINITY;
                        let mut op_hi = f32::NEG_INFINITY;
                        let mut slice_samples = Vec::new();
                        for k in -40i32..=40 {
                            let off = k as f32 * pt_per_px;
                            let wx = cx + up[0] * off;
                            let wy = cy + up[1] * off;
                            let ix = ((wx - center[0]) / pt_per_px + half).floor() as isize;
                            let iy = ((wy - center[1]) / pt_per_px + half).floor() as isize;
                            if ix < 0 || ix >= side as isize || iy < 0 || iy >= side as isize {
                                continue;
                            }
                            let px = img[iy as usize * side + ix as usize];
                            if px[3] >= 0.5 {
                                op_lo = op_lo.min(off);
                                op_hi = op_hi.max(off);
                                if px[3] >= 0.9 {
                                    let rgb = [px[0] / px[3], px[1] / px[3], px[2] / px[3]];
                                    for ch in 0..3 {
                                        sum_rgb[ch] += f64::from(rgb[ch]);
                                    }
                                    cnt += 1;
                                    slice_samples.push((off, luma(rgb)));
                                }
                            }
                        }
                        min_width = min_width.min((op_hi - op_lo).max(0.0));
                        if op_hi > op_lo + 1.0 {
                            let mid = 0.5 * (op_lo + op_hi);
                            for (off, l) in slice_samples {
                                if off > mid + 0.25 {
                                    sum_top_luma += f64::from(l);
                                    cnt_top += 1;
                                } else if off < mid - 0.25 {
                                    sum_bot_luma += f64::from(l);
                                    cnt_bot += 1;
                                }
                            }
                        }
                    }
                    assert!(
                        cnt > 50 && cnt_top > 10 && cnt_bot > 10,
                        "empty thigh sample at {coat_name} {facing:?} ms={ms:.1}"
                    );
                    let top_luma = (sum_top_luma / cnt_top as f64) as f32;
                    let bot_luma = (sum_bot_luma / cnt_bot as f64) as f32;
                    min_top_minus_bot = min_top_minus_bot.min(top_luma - bot_luma);
                    let ext_mean = [
                        (sum_rgb[0] / cnt as f64) as f32,
                        (sum_rgb[1] / cnt as f64) as f32,
                        (sum_rgb[2] / cnt as f64) as f32,
                    ];
                    let ratio = luma(ext_mean) / rest_luma.max(1e-4);
                    let rgb_diff = ((ext_mean[0] - rest_mean[0]).abs()
                        + (ext_mean[1] - rest_mean[1]).abs()
                        + (ext_mean[2] - rest_mean[2]).abs())
                        / 3.0
                        * 255.0;
                    min_ratio = min_ratio.min(ratio);
                    max_ratio = max_ratio.max(ratio);
                    max_rgb_diff = max_rgb_diff.max(rgb_diff);
                }
                println!(
                    "stretch thigh {coat_name:6} {facing:?}: rest_luma={rest_luma:.4} min_w={min_width:.2}pt luma_ratio=[{min_ratio:.3},{max_ratio:.3}] max_rgb_diff={max_rgb_diff:.1}/255 top-bot={min_top_minus_bot:+.4}"
                );
                // Minimum visible width stays well above the ~2 pt sliver floor (>= 4.0 pt),
                // mean luminance stays within a justified band of the rest haunch (rejecting
                // the ~0.62x dark underside plank), mean interior RGB tracks approved art, and
                // top-left scene light keeps the upper half brighter than the lower underside.
                assert!(
                    min_width >= 4.0,
                    "stretch thigh {coat_name} {facing:?}: thin thigh width {min_width:.2} pt < 4.0 pt"
                );
                assert!(
                    min_ratio >= min_luma_ratio_limit && max_ratio <= 1.25,
                    "stretch thigh {coat_name} {facing:?}: luminance ratio [{min_ratio:.3},{max_ratio:.3}] outside [{min_luma_ratio_limit:.2}, 1.25]"
                );
                assert!(
                    max_rgb_diff <= max_rgb_diff_limit,
                    "stretch thigh {coat_name} {facing:?}: interior RGB drift {max_rgb_diff:.1}/255 > {max_rgb_diff_limit:.1}/255"
                );
                let min_top_bot_limit = if coat_name == "white" { -0.005 } else { 0.015 };
                assert!(
                    min_top_minus_bot >= min_top_bot_limit,
                    "stretch thigh {coat_name} {facing:?}: underside brighter than upper edge (top-bot={min_top_minus_bot:+.4} < {min_top_bot_limit:+.4})"
                );
            }
        }
    }

    #[test]
    fn stretch_keeps_front_bow_collar_bell_clear_and_rear_leg_diagonal() {
        for facing in [Facing::Right, Facing::Left] {
            let s = facing.sign() as f32;
            let bow = art::sample(&make_frame(facing, false, 1100.0), 0.0).unwrap();
            let (neck_p, _) = bow.puppet_joint(NECK).unwrap();
            let (collar_p, _) = bow.puppet_joint(COLLAR).unwrap();
            let (bell_p, _) = bow.puppet_joint(BELL).unwrap();
            let neck_gap = (neck_p[0] - collar_p[0]).hypot(neck_p[1] - collar_p[1]);
            assert!(
                neck_gap <= 1.0,
                "{facing:?} front-bow neck drifted from collar by {neck_gap:.2} pt"
            );
            assert!(
                bell_p[1] <= -11.0,
                "{facing:?} front-bow bell dropped too low onto forearm: y={:.2}",
                bell_p[1]
            );

            let rear = art::sample(&make_frame(facing, false, 2870.0), 0.0).unwrap();
            let (hip, _) = rear.puppet_joint(HIND_NEAR_THIGH).unwrap();
            let (paw, _) = rear.puppet_joint(HIND_NEAR_PAW).unwrap();
            let dx = (hip[0] - paw[0]) * s;
            let dy = paw[1] - hip[1];
            let deg_from_down = dx.atan2(dy).to_degrees();
            assert!(
                (68.0..=82.0).contains(&deg_from_down),
                "{facing:?} rear-stretch leg angle {deg_from_down:.1} deg outside diagonal band 68..82 deg"
            );
        }
    }
}
