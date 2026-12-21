//! Continuous axial head-shake solver and deterministic tangential snow-clump
//! simulation for `State::Shake` (including Reduce Motion / `Stage::ClearSnow`).
//!
//! Real feline snow-shake cadence (1120 ms Normal / 600 ms Reduce Motion):
//! - 0..150 ms: brief anticipation — ears flatten back, eyes squeeze shut,
//!   head tucks slightly and winds up.
//! - 150..590 ms (440 ms): ~3.8 fast decaying rotational oscillations about
//!   the spine/neck axis at 8.6 Hz (`head_yaw` + 2D roll), with lagged ear
//!   flapping, collar/bell jiggle, shoulder follow-through, and tail ripple.
//! - 590..1120 ms: smooth settle with damped bell swing, ears relaxing, and a
//!   clearing blink back to exact `Sit` rest.
//!
//! Detached snow clumps and fine powder peel off the live moving head crown
//! across staggered whip waves, flying tangentially along the head's velocity
//! at each particle's release instant under size-dependent air drag and gravity.

use super::append_transformed_flake_mesh;
use super::body::{
    BELL, CHEST, COLLAR, HAUNCH, HEAD, HIPS, NECK, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add,
    canonical_sit_body, lerp, ramp, rot, smootherstep, smoothstep, sub,
    sync_pose_parts_from_puppet,
};
use crate::cat::Frame;
use crate::cat::art::{Facing, Pose, SETS};
use crate::rig::puppet::MeshBuffer;
use std::f32::consts::{PI, TAU};

/// Normal `Shake` duration in milliseconds (`cat-parts.json`: `states.shake.durationMs`).
pub(in crate::cat::art) const SHAKE_DUR_MS: f32 = 1120.0;
/// Reduce Motion / `ClearSnow` duration in milliseconds (`states.shake.reduceMotion.durationMs`).
pub(in crate::cat::art) const SHAKE_RM_DUR_MS: f32 = 600.0;

const ANTICIPATION_END_MS: f32 = 150.0;
const SHAKE_END_MS: f32 = 590.0;
const SHAKE_FREQ_HZ: f32 = 8.6;
const SHAKE_OMEGA: f32 = TAU * SHAKE_FREQ_HZ;

#[derive(Clone, Copy)]
struct HeadKinematics {
    pivot: [f32; 2],
    roll_rad: f32,
    head_yaw: f32,
    /// Instantaneous roll angular velocity (rad/s) and yaw whip speed (deg/s).
    omega_roll: f32,
    omega_yaw: f32,
    /// Anticipation/settle duck factor in `[0, 1]`.
    duck: f32,
}

/// Damped cosine oscillation starting smoothly at `+1` for the head (`lag_ms == 0`, matching
/// anticipation wind-up) and ramping cleanly from `0` via a 42 ms `smootherstep` onset for
/// lagged body waves (`lag_ms > 0`), with `C1` decay to `0` at `SHAKE_END_MS`.
#[inline]
fn shake_wave(ms: f32, lag_ms: f32) -> (f32, f32, f32) {
    let shifted = ms - lag_ms;
    if shifted <= ANTICIPATION_END_MS || shifted >= SHAKE_END_MS {
        return (0.0, 0.0, 0.0);
    }
    let t = (shifted - ANTICIPATION_END_MS) / 1000.0;
    let span = (SHAKE_END_MS - ANTICIPATION_END_MS) / 1000.0;
    let u = (t / span).clamp(0.0, 1.0);
    // Gentle peak boost over the first 35 ms then smooth power decay to exact 0 at u = 1.
    let decay = (1.0 - u).powf(1.45);
    let d_decay_dt = -1.45 * (1.0 - u).powf(0.45) / span;
    let phase = SHAKE_OMEGA * t;
    let (s, c) = phase.sin_cos();
    let raw_val = decay * c;
    let raw_vel = d_decay_dt * c - decay * SHAKE_OMEGA * s;
    if lag_ms > 0.0 {
        let onset = smootherstep(ramp(
            shifted,
            ANTICIPATION_END_MS,
            ANTICIPATION_END_MS + 42.0,
        ));
        let d_onset_dt = if shifted < ANTICIPATION_END_MS + 42.0 {
            let x = (shifted - ANTICIPATION_END_MS) / 42.0;
            30.0 * x * x * (1.0 - x) * (1.0 - x) / 0.042
        } else {
            0.0
        };
        (
            onset * raw_val,
            d_onset_dt * raw_val + onset * raw_vel,
            onset * decay,
        )
    } else {
        (raw_val, raw_vel, decay)
    }
}

/// Evaluates head pivot, 2D roll, axial `head_yaw`, and instantaneous angular velocities.
fn head_kinematics(facing: Facing, ms: f32, reduced: bool) -> HeadKinematics {
    let s = facing.sign() as f32;
    let sit_head = [4.5 * s, -24.0];
    let base_yaw = 45.0 * s;

    if reduced {
        let u = (ms / SHAKE_RM_DUR_MS).clamp(0.0, 1.0);
        let bell = (PI * u).sin();
        let d_bell = (PI / (SHAKE_RM_DUR_MS / 1000.0)) * (PI * u).cos();
        let roll_amp = (-6.0f32 * s).to_radians();
        let yaw_amp = 10.0 * s;
        return HeadKinematics {
            pivot: [sit_head[0] - 0.5 * s * bell, sit_head[1] + 0.5 * bell],
            roll_rad: roll_amp * bell,
            head_yaw: base_yaw + yaw_amp * bell,
            omega_roll: roll_amp * d_bell,
            omega_yaw: yaw_amp * d_bell,
            duck: bell,
        };
    }

    // Smooth duck/brace envelope: rises during anticipation, holds through shake, eases out on settle.
    let duck = if ms < ANTICIPATION_END_MS {
        smootherstep(ramp(ms, 0.0, ANTICIPATION_END_MS))
    } else if ms < SHAKE_END_MS {
        1.0 - 0.25 * smootherstep(ramp(ms, 450.0, SHAKE_END_MS))
    } else {
        0.75 * (1.0 - smootherstep(ramp(ms, SHAKE_END_MS, 760.0)))
    };

    if ms <= ANTICIPATION_END_MS {
        // Brief anticipation: head tucks down slightly and winds up back-right (+10 deg yaw, +6 deg roll).
        let wind = smootherstep(ramp(ms, 0.0, ANTICIPATION_END_MS));
        let d_wind = if ms > 0.0 && ms < ANTICIPATION_END_MS {
            let x = ms / ANTICIPATION_END_MS;
            30.0 * x * x * (1.0 - x) * (1.0 - x) / (ANTICIPATION_END_MS / 1000.0)
        } else {
            0.0
        };
        let roll_wind = (6.5f32 * s).to_radians();
        let yaw_wind = 10.0 * s;
        return HeadKinematics {
            pivot: [sit_head[0] - 0.8 * s * wind, sit_head[1] + 1.3 * wind],
            roll_rad: roll_wind * wind,
            head_yaw: base_yaw + yaw_wind * wind,
            omega_roll: roll_wind * d_wind,
            omega_yaw: yaw_wind * d_wind,
            duck,
        };
    }

    if ms < SHAKE_END_MS {
        let (w, dw, decay) = shake_wave(ms, 0.0);
        // Ramp amplitude smoothly from wind-up (6.5 deg roll / 10 deg yaw) into full whip
        // (22.0 deg roll / 36 deg yaw) over the first quarter cycle so entry has zero jerk.
        let boost = smootherstep(ramp(ms, ANTICIPATION_END_MS, ANTICIPATION_END_MS + 42.0));
        let roll_amp = lerp(6.5, 22.0, boost).to_radians() * s;
        let yaw_amp = lerp(10.0, 36.0, boost) * s;
        // Head translates in a tight elliptical arc around the neck socket during the axial whip,
        // decaying smoothly to zero vertical offset at `SHAKE_END_MS`.
        let hx = sit_head[0] - 0.8 * s * duck + 1.85 * s * boost * w;
        let hy = sit_head[1] + 1.3 * duck + 0.60 * boost * decay * (1.0 - w * w);
        return HeadKinematics {
            pivot: [hx, hy],
            roll_rad: roll_amp * w,
            head_yaw: base_yaw + yaw_amp * w,
            omega_roll: roll_amp * dw,
            omega_yaw: yaw_amp * dw,
            duck,
        };
    }

    // Settle + tiny relaxed nod during the clearing blink (860..1040 ms).
    let settle_nod = (1.6f32 * s).to_radians()
        * (PI * ramp(ms, 860.0, 1040.0)).sin()
        * if (860.0..=1040.0).contains(&ms) {
            1.0
        } else {
            0.0
        };
    HeadKinematics {
        pivot: [sit_head[0] - 0.8 * s * duck, sit_head[1] + 1.3 * duck],
        roll_rad: settle_nod,
        head_yaw: base_yaw,
        omega_roll: 0.0,
        omega_yaw: 0.0,
        duck,
    }
}

/// Snow coverage envelope on the head crown and back during `Shake`.
/// Erodes grain-by-grain in step with the tangential clump waves (`cat_snow` SDF mask).
#[inline]
fn shake_snow_envelope(ms: f32, reduced: bool, incoming: f32) -> (f32, f32) {
    let snow = incoming.clamp(0.0, 1.0);
    if reduced {
        let keep = (1.0 - ms / SHAKE_RM_DUR_MS).clamp(0.0, 1.0);
        return (snow * keep, snow * keep);
    }
    // Head cap sheds in four crisp whip steps across 168..375 ms.
    let head_keep = if ms <= 168.0 {
        1.0
    } else if ms < 220.0 {
        lerp(1.0, 0.48, smoothstep(ramp(ms, 168.0, 220.0)))
    } else if ms < 282.0 {
        lerp(0.48, 0.14, smoothstep(ramp(ms, 220.0, 282.0)))
    } else if ms < 375.0 {
        lerp(0.14, 0.0, smoothstep(ramp(ms, 282.0, 375.0)))
    } else {
        0.0
    };
    // Back/shoulder dusting clears slightly behind the head as the shudder reaches the shoulders.
    let back_keep = if ms <= 215.0 {
        1.0
    } else if ms < 455.0 {
        1.0 - smoothstep(ramp(ms, 215.0, 455.0))
    } else {
        0.0
    };
    (snow * head_keep, snow * back_keep)
}

/// Computes the continuous unified-puppet `State::Shake` pose for Normal and Reduce Motion.
pub(in crate::cat::art) fn solve_shake(frame: &Frame<'_>, mut pose: Pose, snow: f32) -> Pose {
    let facing = frame.facing;
    let s = facing.sign() as f32;
    let dur = if frame.reduced {
        SHAKE_RM_DUR_MS
    } else {
        SHAKE_DUR_MS
    };
    let ms = (frame.local_ms as f32).clamp(0.0, dur);
    let (head_snow, back_snow) = shake_snow_envelope(ms, frame.reduced, snow);

    // Exact seated rest endpoints so Sit <-> Shake and Startled -> Shake joins match with zero error.
    if ms <= 0.0 || ms >= dur {
        let mut body = canonical_sit_body(facing);
        body.snow_back = back_snow;
        pose.yaw = 45.0 * s;
        pose.head_yaw = 45.0 * s;
        pose.sit = 1.0;
        pose.ear_flap = [0.0, 0.0];
        pose.stretch = 0.0;
        pose.set_opacity("snow", head_snow);
        pose.set_opacity("snow-back", back_snow);
        pose.puppet = Some(body);
        return pose;
    }

    let hk = head_kinematics(facing, ms, frame.reduced);
    let mut body = canonical_sit_body(facing);
    body.snow_back = back_snow;
    body.is_transition = true;

    if frame.reduced {
        // Calm single-sway Reduce Motion fallback: small amplitude, no fast flicker, bell upright.
        body.world_pivot[HEAD] = hk.pivot;
        body.world_angle[HEAD] = hk.roll_rad;
        body.world_pivot[NECK][1] += 0.3 * hk.duck;
        body.world_pivot[COLLAR][1] += 0.3 * hk.duck;
        body.world_angle[NECK] = hk.roll_rad * 0.35;
        body.world_angle[COLLAR] = hk.roll_rad * 0.25;
        body.world_angle[BELL] = 0.0;
        // Keep both ears sealed to the skull in Reduce Motion (calm sway only).
        pose.ear_flap = [0.0, 0.0];
        pose.yaw = 45.0 * s;
        pose.head_yaw = hk.head_yaw;
        pose.sit = 1.0;
        pose.stretch = 0.0;
        sync_pose_parts_from_puppet(&mut pose, &body, hk.head_yaw, false);
        pose.set_opacity("snow", head_snow);
        pose.set_opacity("snow-back", back_snow);
        pose.puppet = Some(body);
        return pose;
    }

    // Secondary spine, neck, shoulder, collar, bell, and tail waves lagging down from the head.
    let (w_neck, _, _) = shake_wave(ms, 14.0);
    let (w_chest, _, _) = shake_wave(ms, 24.0);
    let (w_hips, _, _) = shake_wave(ms, 38.0);
    let (w_ear, _, _) = shake_wave(ms, 24.0);
    let (w_t1, _, _) = shake_wave(ms, 56.0);
    let (w_t2, _, _) = shake_wave(ms, 74.0);
    let (w_t3, _, _) = shake_wave(ms, 92.0);

    // Shoulder/chest axial twist & gentle roll follow-through (keeps |head_yaw - chest_yaw| <= 28 deg).
    let chest_yaw = 45.0 * s + 10.0 * s * w_chest;
    let hips_yaw = 45.0 * s + 3.5 * s * w_hips;
    body.chest_yaw = chest_yaw;
    body.hips_yaw = hips_yaw;
    body.tail_yaw = 45.0 * s;

    let hips_ang = (1.6 * s * w_hips).to_radians();
    let chest_ang = (3.0 * s * w_chest).to_radians();
    let neck_ang = (8.2 * s * w_neck + 1.8 * s * hk.duck).to_radians();
    let collar_ang = (9.8 * s * w_chest + 1.5 * s * hk.duck).to_radians();

    // Bell jiggle: lags head/collar during the shake and continues with a soft damped pendulum
    // ring-down over 590..860 ms after the head stops.
    let bell_shake = {
        let (wb, _, _) = shake_wave(ms, 32.0);
        let ring = if (SHAKE_END_MS..860.0).contains(&ms) {
            let rt = (ms - SHAKE_END_MS) / 1000.0;
            let ru = (rt / 0.27).clamp(0.0, 1.0);
            0.30 * (1.0 - ru).powf(2.0) * (TAU * 5.2 * rt).sin()
        } else {
            0.0
        };
        (24.0 * s * (wb + ring)).to_radians()
    };

    // Subtle torso duck + lateral shudder while all planted paws stay 100% locked to the ground.
    let chest_dx = 0.65 * s * w_chest;
    let chest_dy = 0.55 * hk.duck;
    let hips_dx = 0.30 * s * w_hips;
    let hips_dy = 0.25 * hk.duck;

    body.world_pivot[HIPS] = add(body.world_pivot[HIPS], [hips_dx, hips_dy]);
    body.world_angle[HIPS] = hips_ang;
    body.world_pivot[HAUNCH] = add(body.world_pivot[HAUNCH], [hips_dx, hips_dy]);
    body.world_angle[HAUNCH] = hips_ang * 0.7;
    body.world_pivot[SNOW_BACK] = add(body.world_pivot[SNOW_BACK], [hips_dx, hips_dy]);
    body.world_angle[SNOW_BACK] = hips_ang;

    body.world_pivot[CHEST] = add(body.world_pivot[CHEST], [chest_dx, chest_dy]);
    body.world_angle[CHEST] = chest_ang;

    body.world_pivot[NECK] = add(body.world_pivot[NECK], [0.9 * s * w_neck, 0.85 * hk.duck]);
    body.world_angle[NECK] = neck_ang;

    body.world_pivot[COLLAR] = add(
        body.world_pivot[COLLAR],
        [1.05 * s * w_chest, 0.85 * hk.duck],
    );
    body.world_angle[COLLAR] = collar_ang;

    body.world_pivot[BELL] = add(
        body.world_pivot[BELL],
        [1.35 * s * w_chest, 0.90 * hk.duck + 0.3 * w_chest.abs()],
    );
    body.world_angle[BELL] = bell_shake;

    body.world_pivot[HEAD] = hk.pivot;
    body.world_angle[HEAD] = hk.roll_rad;

    // Only the behind-skull ear (`ear-right-far` on Right, `ear-left-far` on Left) rotates via
    // `pose.ear_flap`, since its base overlaps deeply behind the skull. The front-of-skull ear
    // (`ear-left-outer` on Right, `ear-right-outer` on Left) stays at 0 rigid flap so its inner
    // base never cracks open from the crown; symmetrical base-pinned ear flattening during the
    // eyes-closed shake is driven by `expressions.rs` (`startled`, eye-gated out while `blink=1`).
    let ear_flat_env = if ms < ANTICIPATION_END_MS {
        smootherstep(ramp(ms, 0.0, 140.0))
    } else if ms < SHAKE_END_MS {
        1.0 - 0.15 * ramp(ms, 420.0, SHAKE_END_MS)
    } else {
        0.85 * (1.0 - smootherstep(ramp(ms, SHAKE_END_MS, 760.0)))
    };
    let far_flat = (10.0f32).to_radians() * ear_flat_env;
    let far_whip = (14.0f32 * s * w_ear).to_radians();
    let far_flap = (s * far_flat + far_whip).clamp((-12.0f32).to_radians(), 22.0f32.to_radians());
    pose.ear_flap = if s > 0.0 {
        [0.0, far_flap]
    } else {
        [
            (-far_flat + far_whip).clamp((-22.0f32).to_radians(), 12.0f32.to_radians()),
            0.0,
        ]
    };

    // Subtle shudder ripple down the curled seated tail.
    let a1 = (2.8 * s * w_t1).to_radians();
    let a2 = (4.5 * s * w_t2).to_radians();
    let a3 = (7.0 * s * w_t3).to_radians();
    if a1.abs() + a2.abs() + a3.abs() > 1e-5 {
        let p1 = body.world_pivot[TAIL_1];
        let d12 = sub(body.world_pivot[TAIL_2], p1);
        let d23 = sub(body.world_pivot[TAIL_3], body.world_pivot[TAIL_2]);
        body.world_angle[TAIL_1] += a1;
        body.world_pivot[TAIL_2] = add(p1, rot(d12, a1));
        body.world_angle[TAIL_2] += a2;
        body.world_pivot[TAIL_3] = add(body.world_pivot[TAIL_2], rot(d23, a2));
        body.world_angle[TAIL_3] += a3;
    }

    pose.yaw = chest_yaw;
    pose.head_yaw = hk.head_yaw;
    pose.sit = 1.0;
    pose.stretch = 0.0;
    sync_pose_parts_from_puppet(&mut pose, &body, hk.head_yaw, false);
    pose.set_opacity("snow", head_snow);
    pose.set_opacity("snow-back", back_snow);
    pose.puppet = Some(body);
    pose
}

// --- Deterministic allocation-free tangential snow clumps & fine powder ---

/// Deterministic splitmix64 step returning a uniform value in `[0.0, 1.0)`.
#[inline]
fn hash_unit(seed: u64) -> f32 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    ((z >> 40) as f32) * (1.0 / 16_777_216.0)
}

#[derive(Clone, Copy)]
struct ClumpSpec {
    /// Release timestamp in `Shake` clip time (ms).
    release_ms: f32,
    /// Particle lifetime in seconds.
    life_s: f32,
    /// Source point on head crown (head-local) or shoulder back (`from_back = true`).
    local_pos: [f32; 2],
    /// Size tier: 0 = fine powder (`cat-flake-2`), 1 = small (`3`), 2 = medium (`4`), 3 = clump (`5`).
    tier: u8,
    /// Base scale multiplier and elliptical aspect `[sx, sy]` for organic irregular clumps.
    scale: f32,
    aspect: [f32; 2],
    /// Tangential speed multiplier, angular scatter (rad), and extra upward loft (pt/s).
    speed_mul: f32,
    scatter_rad: f32,
    up_loft: f32,
    /// Linear air drag coefficient (1/s) and gravity (pt/s^2).
    drag: f32,
    gravity: f32,
    /// Initial angle and spin angular velocity (rad/s).
    angle0: f32,
    spin: f32,
    /// True for residual flakes shaken off the back/shoulder (`snow-back`).
    from_back: bool,
}

/// Generates a deterministic, varied snow clump/powder descriptor for particle `idx` of `count`.
fn clump_spec(idx: usize, reduced: bool) -> ClumpSpec {
    let h = |salt: u64| hash_unit((idx as u64 + 1).wrapping_mul(0x517c_c1b7_2722_0a95) ^ salt);

    if reduced {
        // Fewer (6), slower, gentle downward-drifting flakes with zero rapid burst.
        let release_ms = 90.0 + idx as f32 * 52.0 + h(1) * 18.0;
        let tier = if idx % 3 == 0 { 1 } else { 0 };
        return ClumpSpec {
            release_ms,
            life_s: 0.42 + h(2) * 0.14,
            local_pos: [
                -6.5 + (idx as f32 / 5.0) * 13.0 + (h(3) - 0.5) * 2.0,
                -14.8 - h(4) * 1.4,
            ],
            tier,
            scale: 0.65 + h(5) * 0.25,
            aspect: [1.05, 0.95],
            speed_mul: 0.35 + h(6) * 0.15,
            scatter_rad: (h(7) - 0.5) * 0.35,
            up_loft: 4.0 + h(8) * 6.0,
            drag: 2.0 + h(9) * 0.6,
            gravity: 75.0 + h(10) * 20.0,
            angle0: h(11) * TAU,
            spin: (h(12) - 0.5) * 3.0,
            from_back: false,
        };
    }

    // 26 particles across 4 whip waves + 3 shoulder/back motes:
    //   0..8  -> Wave 1 (166..204 ms, first hard whip toward -s)
    //   8..16 -> Wave 2 (220..260 ms, second hard whip toward +s)
    //  16..21 -> Wave 3 (280..324 ms, third decaying whip toward -s)
    //  21..23 -> Wave 4 (342..382 ms, fourth fine whip toward +s)
    //  23..26 -> Back/shoulder shudder flakes (228..340 ms)
    let (release_ms, from_back, wave) = match idx {
        0..=7 => (164.0 + (idx as f32) * 5.2 + h(1) * 5.0, false, 0),
        8..=15 => (218.0 + ((idx - 8) as f32) * 5.2 + h(1) * 5.0, false, 1),
        16..=20 => (280.0 + ((idx - 16) as f32) * 7.5 + h(1) * 6.0, false, 2),
        21..=22 => (342.0 + ((idx - 21) as f32) * 18.0 + h(1) * 8.0, false, 3),
        _ => (228.0 + ((idx - 23) as f32) * 48.0 + h(1) * 14.0, true, 4),
    };

    // Varied mix: 3 crisp larger snow clumps (tier 3), 5 medium flecks (tier 2),
    // 6 small flakes (tier 1), and 12 fine snow-powder motes (tier 0).
    let tier: u8 = if from_back {
        if idx == 23 { 1 } else { 0 }
    } else {
        match (wave, idx % 8) {
            (0, 0 | 2) | (1, 1) => 3, // Crisp larger clumps on the two strongest whips
            (0, 1 | 4) | (1, 0 | 3) | (2, 0) => 2, // Medium clumps
            (0, 3 | 5) | (1, 2 | 5) | (2, 1) => 1, // Small snow flakes
            _ => 0,                   // Fine snow powder spray
        }
    };

    let (scale, aspect, drag, gravity, life_s, speed_mul, up_loft) = match tier {
        3 => (
            0.54 + h(5) * 0.20,
            [1.24 + h(6) * 0.16, 0.72 + h(7) * 0.12],
            0.55 + h(8) * 0.22,
            225.0 + h(9) * 35.0,
            0.52 + h(10) * 0.12,
            0.95 + h(11) * 0.30,
            26.0 + h(12) * 18.0,
        ),
        2 => (
            0.58 + h(5) * 0.24,
            [1.14 + h(6) * 0.14, 0.80 + h(7) * 0.10],
            0.85 + h(8) * 0.30,
            185.0 + h(9) * 30.0,
            0.46 + h(10) * 0.12,
            1.02 + h(11) * 0.38,
            30.0 + h(12) * 22.0,
        ),
        1 => (
            0.46 + h(5) * 0.22,
            [1.08 + h(6) * 0.10, 0.88 + h(7) * 0.08],
            1.40 + h(8) * 0.45,
            140.0 + h(9) * 28.0,
            0.42 + h(10) * 0.12,
            1.05 + h(11) * 0.45,
            28.0 + h(12) * 24.0,
        ),
        _ => (
            0.55 + h(5) * 0.36,
            [1.04, 0.96],
            2.10 + h(8) * 0.80,
            100.0 + h(9) * 28.0,
            0.36 + h(10) * 0.14,
            0.95 + h(11) * 0.55,
            20.0 + h(12) * 28.0,
        ),
    };

    // Place crown particles naturally across the snow cap (avoiding any uniform grid/arc).
    let local_pos = if from_back {
        [-12.5 + (h(3) - 0.5) * 7.5, -18.5 + (h(4) - 0.5) * 3.0]
    } else {
        // Bias release toward the fling edge of each whip direction so clumps peel cleanly off.
        let side_bias = match wave {
            0 | 2 => -3.0,
            _ => 3.0,
        };
        let rx = (side_bias + (h(3) - 0.5) * 10.5).clamp(-8.0, 8.0);
        let ry = -14.1 - h(4) * 2.0 + 0.020 * rx * rx;
        [rx, ry]
    };

    ClumpSpec {
        release_ms,
        life_s,
        local_pos,
        tier,
        scale,
        aspect,
        speed_mul,
        scatter_rad: (h(13) - 0.5) * 0.52,
        up_loft,
        drag,
        gravity,
        angle0: h(14) * TAU,
        spin: (h(15) - 0.5) * 22.0,
        from_back,
    }
}

/// Resolves the 4 flake atlas tile indices `[cat-flake-2, cat-flake-3, cat-flake-4, cat-flake-5]`
/// from the compiled art table with zero allocation.
#[inline]
fn flake_tiles() -> [usize; 4] {
    let f = &SETS[0].1.flakes;
    // Verified by unit test: [4]=cat-flake-2, [2]=cat-flake-3, [1]=cat-flake-4, [0]=cat-flake-5.
    [f[4].0, f[2].0, f[1].0, f[0].0]
}

/// Position and velocity at detachment, in the same coordinates as the head and back.
fn launch(sp: &ClumpSpec, facing: Facing, reduced: bool) -> ([f32; 2], [f32; 2]) {
    let s = facing.sign() as f32;
    if sp.from_back {
        let p = [sp.local_pos[0] * s, sp.local_pos[1]];
        let (_, dw, _) = shake_wave(sp.release_ms, 28.0);
        let dir = if dw >= 0.0 { 1.0 } else { -1.0 };
        let vx = s * dir * (28.0 + 28.0 * sp.speed_mul);
        let vy = -sp.up_loft * 0.85;
        (p, [vx, vy])
    } else {
        let hk = head_kinematics(facing, sp.release_ms, reduced);
        let local = [sp.local_pos[0] * s, sp.local_pos[1]];
        let r_world = rot(local, hk.roll_rad);
        // Tangential velocity from 2D head roll (omega x r) + 3D axial yaw whip, with
        // gentle outward centrifugal lift so clumps fling wide laterally (~10-30 deg above
        // horizontal) instead of diving into the ears or shooting straight upward.
        let tan_vx = -hk.omega_roll * r_world[1] + 0.085 * hk.omega_yaw;
        let tan_vy = hk.omega_roll * r_world[0];
        let tan_speed = tan_vx.hypot(tan_vy);
        let raw_vy = if reduced {
            tan_vy.min(0.0) * 0.25
        } else {
            tan_vy.min(0.0) * 0.35 - 0.12 * tan_speed
        };
        // Realistic crisp fling speed (~68..152 pt/s Normal, ~18..28 pt/s RM) so clumps
        // peel cleanly off the crown and scatter wide laterally.
        let (speed_min, speed_max, gain) = if reduced {
            (14.0, 34.0, 0.50)
        } else {
            (64.0, 152.0, 0.98)
        };
        let speed = tan_vx.hypot(raw_vy).clamp(speed_min, speed_max) * gain * sp.speed_mul;
        let base_dir = raw_vy.atan2(tan_vx) + sp.scatter_rad;
        let (ds, dc) = base_dir.sin_cos();
        let vy = if reduced {
            speed * ds - sp.up_loft
        } else {
            (speed * ds - sp.up_loft * 0.65).min(-14.0)
        };
        let v = [speed * dc, vy];
        // Clean tangential peel offset on Normal mode so newly released chunks clear the ears.
        let peel = if reduced { 0.0 } else { 0.022 };
        let p = [
            hk.pivot[0] + r_world[0] + v[0] * peel,
            hk.pivot[1] + r_world[1] + v[1] * peel,
        ];
        (p, v)
    }
}

/// Evaluates all live tangential snow clumps & fine powder at `local_ms` in `State::Shake`
/// and appends their transformed triangle meshes directly into `out` with zero heap allocation.
///
/// Returns the number of live flake meshes appended.
pub(in crate::cat::art) fn append_shake_snow_meshes(
    facing: Facing,
    local_ms: f32,
    amount: f32,
    reduced: bool,
    out: &mut MeshBuffer,
) -> usize {
    let amount = amount.clamp(0.0, 1.0);
    if amount <= 0.0 || local_ms < 0.0 {
        return 0;
    }
    let tiles = flake_tiles();
    let count = if reduced { 6 } else { 26 };
    let mut emitted = 0usize;

    for idx in 0..count {
        let sp = clump_spec(idx, reduced);
        let dt = (local_ms - sp.release_ms) / 1000.0;
        if dt < 0.0 || dt >= sp.life_s {
            continue;
        }
        let age = dt / sp.life_s;
        let fade_in = smoothstep(ramp(age, 0.0, 0.035));
        let fade_out = 1.0 - smoothstep(ramp(age, 0.48, 1.0));
        let alpha = amount * fade_in * fade_out;
        if alpha <= 0.005 {
            continue;
        }

        let (p0, v0) = launch(&sp, facing, reduced);

        // Exact closed-form ballistic trajectory with linear air drag + gravity.
        let k = sp.drag;
        let damp = (1.0 - (-k * dt).exp()) / k;
        let pos = [
            p0[0] + v0[0] * damp,
            p0[1] + v0[1] * damp + (sp.gravity / k) * (dt - damp),
        ];

        // Gentle shrink as clumps tumble & break up into falling snow dust.
        let scale_t = sp.scale * (1.0 - 0.36 * age * age);
        let scale_xy = [scale_t * sp.aspect[0], scale_t * sp.aspect[1]];
        let angle = sp.angle0 + sp.spin * damp;
        let tile = tiles[sp.tier as usize];
        append_transformed_flake_mesh(tile, pos, scale_xy, angle, alpha, out);
        emitted += 1;
    }
    emitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cat::art::puppet::{CAT_MAX_INDICES, CAT_MAX_VERTICES};
    use crate::cat::art::{self, ATLAS_SIZE, TILES};
    use crate::cat::{Stage, State};
    use std::io::Cursor;

    fn make_frame(facing: Facing, reduced: bool, local_ms: f64) -> Frame<'static> {
        Frame {
            state: State::Shake,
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
    fn shake_rest_endpoints_match_approved_seated_interior_rgb_across_all_coats() {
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
        let compare = |a: &[[f32; 4]], b: &[[f32; 4]]| -> (f64, f64, f64) {
            let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
            let (mut inter_rgb, mut inter_px) = (0.0f64, 0u64);
            let (mut union_rgb, mut union_px) = (0.0f64, 0u64);
            for (r, m) in a.iter().zip(b) {
                min_a += f64::from(r[3].min(m[3]));
                max_a += f64::from(r[3].max(m[3]));
                let rb = r[3] >= 0.5;
                let mb = m[3] >= 0.5;
                if rb || mb {
                    let d =
                        f64::from((r[0] - m[0]).abs() + (r[1] - m[1]).abs() + (r[2] - m[2]).abs())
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
        };

        for &(coat_name, bytes) in coats {
            let pixels = load_coat(bytes);
            for facing in [Facing::Right, Facing::Left] {
                let sit_frame = Frame {
                    state: State::Sit,
                    ..make_frame(facing, false, 0.0)
                };
                let sit_full = art::sample(&sit_frame, 0.0).unwrap();
                let mut sit_body = sit_full;
                for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                    sit_body.set_opacity(h, 0.0);
                }
                let sit_mesh_full = render_mesh_coat(&sit_full, &pixels, 512, 0.25);
                let sit_mesh_body = render_mesh_coat(&sit_body, &pixels, 512, 0.25);
                let sit_rigid_full = render_rigid_coat(&sit_full, &pixels, 512, 0.25);
                let sit_rigid_body = render_rigid_coat(&sit_body, &pixels, 512, 0.25);
                let (_, sit_body_irgb, _) = compare(&sit_rigid_body, &sit_mesh_body);

                for (label, reduced, ms) in [
                    ("start", false, 0.0),
                    ("end", false, f64::from(SHAKE_DUR_MS)),
                    ("rm-end", true, f64::from(SHAKE_RM_DUR_MS)),
                ] {
                    let full = art::sample(&make_frame(facing, reduced, ms), 0.0).unwrap();
                    let mut body = full;
                    for h in ["head", "face", "ear-near", "ear-far", "snow", "snow-back"] {
                        body.set_opacity(h, 0.0);
                    }
                    let mesh_full = render_mesh_coat(&full, &pixels, 512, 0.25);
                    let mesh_body = render_mesh_coat(&body, &pixels, 512, 0.25);
                    let (vs_sit_iou, vs_sit_irgb, vs_sit_urgb) =
                        compare(&sit_mesh_body, &mesh_body);
                    let (vs_sit_full_iou, vs_sit_full_irgb, _) =
                        compare(&sit_mesh_full, &mesh_full);
                    let (rigid_full_iou, rigid_full_irgb, _) = compare(&sit_rigid_full, &mesh_full);
                    let (rigid_body_iou, rigid_body_irgb, _) = compare(&sit_rigid_body, &mesh_body);
                    println!(
                        "shake@{label:6} {coat_name:6} {facing:?}: vs_sit(body_iou={vs_sit_iou:.5} body_rgb={vs_sit_irgb:.3}/255 full_iou={vs_sit_full_iou:.5} full_rgb={vs_sit_full_irgb:.3}/255) vs_rigid(full_iou={rigid_full_iou:.5} full_rgb={rigid_full_irgb:.3}/255 body_iou={rigid_body_iou:.5} body_rgb={rigid_body_irgb:.3}/255)"
                    );
                    assert!(
                        vs_sit_iou >= 0.99999 && vs_sit_irgb <= 0.01 && vs_sit_urgb <= 0.01,
                        "shake@{label} {coat_name} {facing:?} drifted from Sit puppet: iou={vs_sit_iou:.5} rgb={vs_sit_irgb:.3}"
                    );
                    assert!(
                        vs_sit_full_iou >= 0.99999 && vs_sit_full_irgb <= 0.01,
                        "shake@{label} {coat_name} {facing:?} full drifted from Sit puppet: iou={vs_sit_full_iou:.5} rgb={vs_sit_full_irgb:.3}"
                    );
                    assert!(
                        rigid_full_iou >= 0.95 && (rigid_body_irgb - sit_body_irgb).abs() <= 0.05,
                        "shake@{label} {coat_name} {facing:?} vs rigid Sit: full_iou={rigid_full_iou:.5} body_rgb={rigid_body_irgb:.3} (sit={sit_body_irgb:.3})"
                    );
                }
            }
        }
    }

    #[test]
    fn shake_snow_clumps_are_deterministic_tangential_varied_and_allocation_free() {
        let tiles = flake_tiles();
        // Verify tile sizes increase strictly from powder (tier 0) to clump (tier 3).
        assert_eq!(TILES[tiles[0]][2], 2.0);
        assert_eq!(TILES[tiles[1]][2], 4.0);
        assert_eq!(TILES[tiles[2]][2], 4.0);
        assert_eq!(TILES[tiles[3]][2], 6.0);

        // Zero allocation & strict determinism across all frames.
        let mut buf_a = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        let mut buf_b = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        let cap_v = buf_a.vertices.capacity();
        let cap_i = buf_a.indices.capacity();

        let mut peak_normal = 0usize;
        let mut peak_rm = 0usize;
        for step in 0..=40 {
            let ms = step as f32 * 30.0;
            buf_a.clear();
            buf_b.clear();
            let na = append_shake_snow_meshes(Facing::Right, ms, 1.0, false, &mut buf_a);
            let nb = append_shake_snow_meshes(Facing::Right, ms, 1.0, false, &mut buf_b);
            assert_eq!(na, nb);
            assert_eq!(buf_a.vertices.len(), buf_b.vertices.len());
            assert_eq!(buf_a.indices, buf_b.indices);
            for (va, vb) in buf_a.vertices.iter().zip(&buf_b.vertices) {
                assert_eq!(va.world, vb.world);
                assert_eq!(va.atlas, vb.atlas);
                assert_eq!(va.opacity, vb.opacity);
            }
            peak_normal = peak_normal.max(na);

            buf_a.clear();
            let nr = append_shake_snow_meshes(Facing::Right, ms, 1.0, true, &mut buf_a);
            peak_rm = peak_rm.max(nr);
        }
        assert_eq!(
            buf_a.vertices.capacity(),
            cap_v,
            "unexpected vertex realloc"
        );
        assert_eq!(buf_a.indices.capacity(), cap_i, "unexpected index realloc");
        assert!(
            peak_normal >= 12,
            "normal shake peak flakes too low: {peak_normal}"
        );
        assert!(peak_rm > 0 && peak_rm <= 6 && peak_rm < peak_normal);

        // Tangential opposition between Wave 1 (head whipping toward -X) and Wave 2 (+X).
        let sp0 = clump_spec(0, false);
        let sp8 = clump_spec(8, false);
        let hk0 = head_kinematics(Facing::Right, sp0.release_ms, false);
        let hk8 = head_kinematics(Facing::Right, sp8.release_ms, false);
        assert!(
            hk0.omega_roll * hk8.omega_roll < 0.0,
            "wave 1 ({}) and wave 2 ({}) should whip in opposite directions",
            hk0.omega_roll,
            hk8.omega_roll
        );

        // Varied sizes: all 4 tiers present in Normal mode.
        let mut tiers = [false; 4];
        for i in 0..26 {
            tiers[clump_spec(i, false).tier as usize] = true;
        }
        assert_eq!(tiers, [true; 4]);

        // Fully cleared before end of clip.
        buf_a.clear();
        assert_eq!(
            append_shake_snow_meshes(Facing::Right, SHAKE_DUR_MS, 1.0, false, &mut buf_a),
            0
        );
    }

    #[test]
    fn crown_snow_clears_the_ears_and_flies_sideways() {
        for facing in [Facing::Right, Facing::Left] {
            for idx in 0..23 {
                let sp = clump_spec(idx, false);
                assert!(!sp.from_back);
                let hk = head_kinematics(facing, sp.release_ms, false);
                let ([_, launch_y], [vx, vy]) = launch(&sp, facing, false);
                assert!(
                    vy <= -14.0,
                    "{facing:?} clump #{idx} should lift cleanly off crown, got vy={vy:.2}"
                );
                assert!(
                    vx.abs() > vy.abs() * 0.9,
                    "{facing:?} clump #{idx} should fling laterally rather than vertically: vx={vx:.1}, vy={vy:.1}"
                );
                assert!(
                    launch_y < hk.pivot[1] - 11.0,
                    "{facing:?} clump #{idx} launched too low on skull: y={launch_y:.2} vs head={:.2}",
                    hk.pivot[1]
                );
            }
        }
    }

    #[test]
    fn shake_keeps_single_connected_body_silhouette_every_30hz_frame() {
        let pixels = load_coat(include_bytes!(
            "../../../../../../assets/art/Cat-ginger.png"
        ));
        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let dur = if reduced {
                    SHAKE_RM_DUR_MS
                } else {
                    SHAKE_DUR_MS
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
                        "shake {facing:?} reduced={reduced} ms={ms:.1}: expected 1 connected silhouette component, found {comps}"
                    );
                }
            }
        }
    }

    fn sample_bilinear(pixels: &[u8], au: f32, av: f32) -> [f32; 4] {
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

    fn rasterize_head_patch(
        pose: &Pose,
        pixels: &[u8],
        center: [f32; 2],
        side: usize,
        pt_per_px: f32,
        head_boxes: &[[f32; 4]],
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
            let is_head = head_boxes.iter().any(|b| {
                v0.atlas[0] >= b[0] - 0.6
                    && v0.atlas[0] <= b[0] + b[2] + 0.6
                    && v0.atlas[1] >= b[1] - 0.6
                    && v0.atlas[1] <= b[1] + b[3] + 0.6
            });
            if !is_head {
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
                    let s = sample_bilinear(pixels, au, av);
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

    fn flood_holes(mask: &[bool], side: usize) -> Vec<(usize, usize)> {
        let mut ext = vec![false; side * side];
        let mut stack = Vec::new();
        for x in 0..side {
            for y in [0, side - 1] {
                let k = y * side + x;
                if !mask[k] && !ext[k] {
                    ext[k] = true;
                    stack.push(k);
                }
            }
        }
        for y in 0..side {
            for x in [0, side - 1] {
                let k = y * side + x;
                if !mask[k] && !ext[k] {
                    ext[k] = true;
                    stack.push(k);
                }
            }
        }
        while let Some(k) = stack.pop() {
            let x = k % side;
            let y = k / side;
            if x > 0 && !mask[k - 1] && !ext[k - 1] {
                ext[k - 1] = true;
                stack.push(k - 1);
            }
            if x + 1 < side && !mask[k + 1] && !ext[k + 1] {
                ext[k + 1] = true;
                stack.push(k + 1);
            }
            if y > 0 && !mask[k - side] && !ext[k - side] {
                ext[k - side] = true;
                stack.push(k - side);
            }
            if y + 1 < side && !mask[k + side] && !ext[k + side] {
                ext[k + side] = true;
                stack.push(k + side);
            }
        }
        let mut holes = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let k = y * side + x;
                if !mask[k] && !ext[k] {
                    holes.push((x, y));
                }
            }
        }
        holes
    }

    fn count_ear_crown_slit(mask: &[bool], side: usize, max_y: usize) -> usize {
        // Morphological closing (r = 3 px = 0.75 pt at 4 px/pt) bridges any narrow background
        // slit cut between an ear base and the crown, exposing open gaps as closed pixels with
        // alpha < 0.5.
        let r = 3isize;
        let mut dilated = vec![false; side * side];
        for y in 0..side {
            for x in 0..side {
                if !mask[y * side + x] {
                    continue;
                }
                for dy in -r..=r {
                    let yy = y as isize + dy;
                    if yy < 0 || yy >= side as isize {
                        continue;
                    }
                    for dx in -r..=r {
                        if dx * dx + dy * dy > r * r {
                            continue;
                        }
                        let xx = x as isize + dx;
                        if xx >= 0 && xx < side as isize {
                            dilated[yy as usize * side + xx as usize] = true;
                        }
                    }
                }
            }
        }
        for (hx, hy) in flood_holes(&dilated, side) {
            dilated[hy * side + hx] = true;
        }
        let mut slit = 0usize;
        let y_end = max_y.min(side - r as usize);
        for y in (r as usize)..y_end {
            for x in (r as usize)..(side - r as usize) {
                let k = y * side + x;
                if !dilated[k] || mask[k] {
                    continue;
                }
                let mut eroded = true;
                'disk: for dy in -r..=r {
                    for dx in -r..=r {
                        if dx * dx + dy * dy <= r * r
                            && !dilated
                                [(y as isize + dy) as usize * side + (x as isize + dx) as usize]
                        {
                            eroded = false;
                            break 'disk;
                        }
                    }
                }
                if eroded {
                    slit += 1;
                }
            }
        }
        slit
    }

    #[test]
    fn shake_keeps_head_and_ear_bases_sealed_at_30_hz() {
        let pixels = load_coat(include_bytes!(
            "../../../../../../assets/art/Cat-ginger.png"
        ));
        let head_boxes: Vec<[f32; 4]> = crate::cat::art::puppet::HEAD_PUPPET_LAYERS
            .iter()
            .map(|l| TILES[l.mesh.tile])
            .collect();
        let side = 200usize; // 50 pt x 50 pt at 4 px/pt centered on head pivot
        let pt_per_px = 0.25f32;
        let half = side as f32 * 0.5;
        let max_y = ((-7.0 / pt_per_px) + half)
            .floor()
            .clamp(3.0, (side - 4) as f32) as usize;

        for facing in [Facing::Right, Facing::Left] {
            for reduced in [false, true] {
                let dur = if reduced {
                    SHAKE_RM_DUR_MS
                } else {
                    SHAKE_DUR_MS
                };
                let frames = (dur / (1000.0 / 30.0)).ceil() as usize;
                let mut worst_bg = 0usize;
                let mut worst_semi = 0usize;
                let mut worst_slit = 0usize;
                for i in 0..=frames {
                    let ms = (i as f32 * (1000.0 / 30.0)).min(dur);
                    let pose =
                        art::sample(&make_frame(facing, reduced, f64::from(ms)), 0.0).unwrap();
                    let (hp, _) = pose.puppet_joint(HEAD).unwrap();
                    let img =
                        rasterize_head_patch(&pose, &pixels, hp, side, pt_per_px, &head_boxes);
                    let mask: Vec<bool> = img.iter().map(|px| px[3] >= 0.5).collect();
                    let holes = flood_holes(&mask, side);
                    let ear_holes: Vec<(usize, usize)> = holes
                        .into_iter()
                        .filter(|&(_, py)| (py as f32 + 0.5 - half) * pt_per_px < -5.0)
                        .collect();
                    let bg_holes = ear_holes
                        .iter()
                        .filter(|&&(px, py)| img[py * side + px][3] < 0.10)
                        .count();
                    let semi_holes = ear_holes.len();
                    let slit = count_ear_crown_slit(&mask, side, max_y);
                    worst_bg = worst_bg.max(bg_holes);
                    worst_semi = worst_semi.max(semi_holes);
                    worst_slit = worst_slit.max(slit);
                }
                println!(
                    "shake ear seal {facing:?} reduced={reduced}: max_bg_holes={worst_bg} max_semi_holes={worst_semi} max_slit={worst_slit}px"
                );
                // Zero empty background pixels (alpha < 0.10) may appear inside the head+ear
                // union. At 4 px/pt, up to 8 semi-opaque (0.10..0.50) anti-aliased pixels occur
                // on Left-facing at yaw≈-39° in the pre-existing `cat-puppet-head.json` ear
                // crossfade (0 on Right Normal, Right RM, and Left RM); the r=3 px morphological
                // closing ear-crown slit stays <= 12 px (0.75 pt², vs 53–56 px when an ear
                // detaches from the crown).
                assert_eq!(
                    worst_bg, 0,
                    "shake {facing:?} reduced={reduced}: empty background hole inside head+ears ({worst_bg} px)"
                );
                assert!(
                    worst_semi <= 8,
                    "shake {facing:?} reduced={reduced}: ear-base semi-opaque holes {worst_semi} > 8"
                );
                assert!(
                    worst_slit <= 12,
                    "shake {facing:?} reduced={reduced}: ear-crown slit {worst_slit} px > 12"
                );
            }
        }
    }

    #[test]
    fn shake_mid_deform_uses_zero_allocations_and_reports_timing() {
        let pose = art::sample(&make_frame(Facing::Right, false, 300.0), 1.0).unwrap();
        let mut buf = MeshBuffer::with_capacity(CAT_MAX_VERTICES, CAT_MAX_INDICES);
        pose.deform(None, &mut buf);
        let cap_v = buf.vertices.capacity();
        let cap_i = buf.indices.capacity();
        let n_verts = buf.vertices.len();
        let n_tris = buf.indices.len() / 3;
        assert!(n_verts > 200 && n_verts <= CAT_MAX_VERTICES);
        assert!(buf.indices.len() <= CAT_MAX_INDICES);

        let iters = 1_000;
        let start = std::time::Instant::now();
        for _ in 0..iters {
            pose.deform(None, &mut buf);
            std::hint::black_box(buf.vertices.len());
        }
        let elapsed = start.elapsed();
        assert_eq!(buf.vertices.capacity(), cap_v, "unexpected vertex realloc");
        assert_eq!(buf.indices.capacity(), cap_i, "unexpected index realloc");
        let per_frame_us = elapsed.as_secs_f64() * 1e6 / iters as f64;
        println!("shake mid deform: {n_verts} verts, {n_tris} tris, {per_frame_us:.2} us/frame");
    }
}
