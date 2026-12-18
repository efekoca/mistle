//! Continuous unified puppet solvers for the play family (`Crouch`, `Bat`, `Pounce`,
//! `Hug`, `Land`, `Startled`) and unified-to-unified `Player` entry/exit blending.

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add,
    canonical_sit_body, cruise, cruise_e, lerp, lerp2, paw_sole_offset, ramp, rot, smoothstep, sub,
};
use crate::cat::art::{Art, Facing, PARTS, Pose};
use crate::cat::{Beat, Frame, Stage};
use std::f32::consts::{PI, TAU};

#[inline]
fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let diff = (b - a + PI).rem_euclid(TAU) - PI;
    a + diff * t
}

#[inline]
fn blend_body(a: &PuppetBody, b: &PuppetBody, t: f32) -> PuppetBody {
    let mut world_pivot = [[0.0f32; 2]; PARTS];
    let mut world_angle = [0.0f32; PARTS];
    for i in 0..PARTS {
        world_pivot[i] = lerp2(a.world_pivot[i], b.world_pivot[i], t);
        world_angle[i] = lerp_angle(a.world_angle[i], b.world_angle[i], t);
    }
    PuppetBody {
        chest_yaw: lerp(a.chest_yaw, b.chest_yaw, t),
        hips_yaw: lerp(a.hips_yaw, b.hips_yaw, t),
        tail_yaw: lerp(a.tail_yaw, b.tail_yaw, t),
        sit: lerp(a.sit, b.sit, t),
        crouch: lerp(a.crouch, b.crouch, t),
        bat: lerp(a.bat, b.bat, t),
        hug: lerp(a.hug, b.hug, t),
        front: lerp(a.front, b.front, t),
        carry: lerp(a.carry, b.carry, t),
        world_pivot,
        world_angle,
        snow_back: lerp(a.snow_back, b.snow_back, t),
        is_transition: true,
    }
}

#[inline]
pub(in crate::cat::art) fn shift_body(body: &mut PuppetBody, dx: f32, dy: f32) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    for p in &mut body.world_pivot {
        p[0] += dx;
        p[1] += dy;
    }
}

/// Smoothly interpolates two unified-puppet poses during `Player` `entryBlend`/`exitBlend`
/// with zero tile swaps and zero opacity crossfades.
pub(in crate::cat::art) fn blend_puppet_pose(src: &Pose, dst: &Pose, t: f32) -> Pose {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return *src;
    }
    if t >= 1.0 {
        return *dst;
    }
    let (Some(sb), Some(db)) = (src.puppet.as_ref(), dst.puppet.as_ref()) else {
        return *dst;
    };
    let mut out = *dst;
    out.puppet = Some(blend_body(sb, db, t));
    out.yaw = lerp(src.yaw, dst.yaw, t);
    out.head_yaw = lerp(src.head_yaw, dst.head_yaw, t);
    out.sit = lerp(src.sit, dst.sit, t);
    out.expr = src.expr.lerp(dst.expr, t);
    out
}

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
        world_pivot: wp,
        world_angle: wa,
        snow_back: snow.clamp(0.0, 1.0),
        is_transition: true,
    }
}

/// Canonical supine ball-cradle (`cradle`, `hug@1550`) puppet skeleton matching `cat_mesh.rs`.
fn canonical_hug_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 45.0 * s;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-5.0 * s, -13.0];
    wp[CHEST] = [-5.5 * s, -22.5];
    wp[HAUNCH] = [-20.5 * s, -15.5];
    wp[NECK] = [12.5 * s, -15.5];
    wa[NECK] = (66.0f32 * s).to_radians();
    wp[COLLAR] = [12.5 * s, -16.0];
    wa[COLLAR] = (66.0f32 * s).to_radians();
    wp[BELL] = [13.6 * s, -9.3];
    wa[BELL] = (66.0f32 * s).to_radians();
    wp[HEAD] = [18.6 * s, -7.9];
    wa[HEAD] = (38.0f32 * s).to_radians();
    wp[SNOW_BACK] = [-6.0 * s, -12.0];

    wp[FORE_NEAR_UPPER] = [7.0 * s, -14.0];
    wa[FORE_NEAR_UPPER] = (-110.0f32 * s).to_radians();
    wp[FORE_NEAR_FORE] = [2.0 * s, -16.0];
    wa[FORE_NEAR_FORE] = (-110.0f32 * s).to_radians();
    wp[FORE_NEAR_PAW] = [0.0, -17.0];
    wa[FORE_NEAR_PAW] = (39.0f32 * s).to_radians();

    wp[FORE_FAR_UPPER] = [7.0 * s, -20.0];
    wa[FORE_FAR_UPPER] = (-135.0f32 * s).to_radians();
    wp[FORE_FAR_FORE] = [2.0 * s, -26.0];
    wa[FORE_FAR_FORE] = (-135.0f32 * s).to_radians();
    wp[FORE_FAR_PAW] = [-0.5 * s, -30.0];
    wa[FORE_FAR_PAW] = (20.0f32 * s).to_radians();

    wp[HIND_NEAR_THIGH] = [-21.0 * s, -14.0];
    wp[HIND_NEAR_SHIN] = [-17.0 * s, -16.0];
    wp[HIND_NEAR_PAW] = [-14.0 * s, -18.0];
    wa[HIND_NEAR_PAW] = (43.0f32 * s).to_radians();

    wp[HIND_FAR_THIGH] = [-22.0 * s, -19.0];
    wp[HIND_FAR_SHIN] = [-18.0 * s, -24.0];
    wp[HIND_FAR_PAW] = [-15.0 * s, -29.0];
    wa[HIND_FAR_PAW] = (16.0f32 * s).to_radians();

    wp[TAIL_1] = [-28.0 * s, -12.0];
    wp[TAIL_2] = [-18.0 * s, -7.0];
    wp[TAIL_3] = [-8.0 * s, -5.0];

    wp[HIND_FAR_HIP] = [-20.0 * s, -16.0];
    wp[HIND_NEAR_HIP] = [-20.0 * s, -15.0];
    wp[FORE_FAR_SHOULDER] = [7.0 * s, -20.0];
    wp[FORE_NEAR_SHOULDER] = [7.0 * s, -14.0];

    PuppetBody {
        chest_yaw: yaw,
        hips_yaw: yaw,
        tail_yaw: yaw,
        sit: 0.0,
        crouch: 0.0,
        bat: 0.0,
        hug: s,
        front: 0.0,
        carry: 0.0,
        world_pivot: wp,
        world_angle: wa,
        snow_back: 0.0,
        is_transition: true,
    }
}

/// Applies the pre-pounce hip wiggle and counter-phase tail swish onto `coil` (`w in [0, 1]`).
fn crouch_wiggle_body(facing: Facing, w: f32, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let mut body = canonical_crouch_body(facing, snow);
    let w = w.clamp(0.0, 1.0);
    let env = smoothstep(ramp(w, 0.0, 0.14));
    let phase = w * 2.25 * TAU;
    let wig = env * phase.sin();

    // Hips and haunch wiggle laterally/vertically while forepaws and focused head stay locked.
    let hip_dx = -s * wig;
    let hip_dy = -0.8 * wig.abs() - 0.45 * wig;
    body.world_pivot[HIPS] = add(body.world_pivot[HIPS], [hip_dx, hip_dy]);
    body.world_angle[HIPS] += (2.5f32 * s * wig).to_radians();
    body.world_pivot[HAUNCH] = add(body.world_pivot[HAUNCH], [hip_dx * 1.1, hip_dy * 0.8]);
    body.world_angle[HAUNCH] += (3.5f32 * s * wig).to_radians();
    body.world_pivot[HIND_NEAR_THIGH] = add(
        body.world_pivot[HIND_NEAR_THIGH],
        [hip_dx * 1.1, hip_dy * 0.8],
    );
    body.world_angle[HIND_NEAR_THIGH] += (3.5f32 * s * wig).to_radians();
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

    // Sequential stepping arcs so at least two paws stay firmly planted on the snow at all times.
    let lift = if reduced { 0.8 } else { 1.3 };
    let arc_ff = (PI * ramp(t, 0.04, 0.56)).sin();
    let arc_fn = (PI * ramp(t, 0.36, 0.88)).sin();
    body.world_pivot[FORE_FAR_PAW][1] -= lift * arc_ff;
    body.world_pivot[FORE_NEAR_PAW][1] -= lift * arc_fn;

    if reduced {
        body.world_angle[BELL] = 0.0;
    }
    body
}

/// Shared clasp pose at `pounce@480` (shifted to local `dx`) and `hug@0` (`dx = 0`).
fn pounce_branch_body(facing: Facing, dx: f32, snow: f32) -> PuppetBody {
    let s = facing.sign() as f32;
    let mut body = canonical_crouch_body(facing, snow);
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
        let mut b = blend_body(&sit, &strike, t);
        let ts = t.powf(0.92);
        b.sit = lerp(sit.sit, strike.sit, ts);
        b.bat = lerp(sit.bat, strike.bat, ts);
        b
    } else if ms <= hold_end {
        let u = (ms - contact) / (hold_end - contact);
        let bump = (PI * u).sin();
        let mut b = strike;
        let arm_follow = if reduced { -2.0 } else { -5.5 };
        rotate_limb_about_root(
            &mut b,
            FORE_NEAR_UPPER,
            FORE_NEAR_FORE,
            FORE_NEAR_PAW,
            (arm_follow * s * bump).to_radians(),
        );
        rotate_tail_chain(&mut b, (3.0f32 * s * bump).to_radians(), 0.0, 0.0);
        b.world_angle[HEAD] += (-2.0f32 * s * bump).to_radians();
        b
    } else {
        let t = (ms - hold_end) / (dur - hold_end);
        let u = 1.0 - cruise(t);
        let mut b = blend_body(&sit, &strike, u);
        // Land the near forepaw before shifting weight back onto the seated support line.
        let retract_arc = (PI * ramp(t, 0.0, 0.78)).sin();
        b.world_pivot[FORE_NEAR_PAW][1] -= (if reduced { 0.6 } else { 1.0 }) * retract_arc;
        let ff_u = smoothstep(ramp(t, 0.68, 1.0));
        b.world_pivot[FORE_FAR_PAW][1] = lerp(
            strike.world_pivot[FORE_FAR_PAW][1],
            sit.world_pivot[FORE_FAR_PAW][1],
            ff_u,
        );
        b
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

    let mut p_catch = canonical_crouch_body(facing, snow);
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
        // Ballistic horizontal travel uses uniform velocity (minimum peak frame step) while
        // limb extension and vertical arc follow projectile motion.
        let t = ms / 210.0;
        let mut b = blend_body(&p0, &p_peak, t);
        let arc_dy = -8.0 * (1.0 - (1.0 - t) * (1.0 - t)) - lerp(0.0, -8.0, t);
        shift_body(&mut b, 0.0, arc_dy * 0.35);
        b
    } else if ms < 420.0 {
        let t = (ms - 210.0) / 210.0;
        let mut b = blend_body(&p_peak, &p_catch, t);
        let arc_dy = -8.0 * (1.0 - t * t) - lerp(-8.0, 0.0, t);
        shift_body(&mut b, 0.0, arc_dy * 0.35);
        b
    } else if ms < 480.0 {
        let u = smoothstep((ms - 420.0) / 60.0);
        blend_body(&p_catch, &p_branch, u)
    } else if ms < 720.0 {
        let u = cruise((ms - 480.0) / 240.0);
        blend_body(&p_branch, &p_end, u)
    } else {
        p_end
    };

    pose.yaw = body.chest_yaw;
    pose.head_yaw = 45.0 * s;
    pose.sit = body.sit;
    pose.puppet = Some(body);
    pose
}

/// Solves unified `Hug` (`2600 ms` Normal; `0 ms` RM approach pose).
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

    // Subtle pre-release opening pose at 2200 ms so the cat uncurls smoothly when the ball pops free.
    let mut release_pose = cradle;
    release_pose.world_angle[HEAD] = (22.0f32 * s).to_radians();
    release_pose.world_angle[NECK] = (48.0f32 * s).to_radians();
    release_pose.world_angle[COLLAR] = (48.0f32 * s).to_radians();
    release_pose.world_pivot[FORE_NEAR_PAW][0] += 1.5 * s;
    release_pose.world_pivot[FORE_FAR_PAW][0] += 1.5 * s;
    release_pose.world_pivot[HIND_NEAR_PAW][0] -= 1.2 * s;
    release_pose.world_pivot[HIND_FAR_PAW][0] -= 1.2 * s;

    let (body, head_yaw) = if ms <= 0.0 {
        (p0, 45.0 * s)
    } else if ms < 420.0 {
        let t = ms / 420.0;
        let u = cruise_e(t, 0.08);
        let mut b = blend_body(&p0, &cradle, u);
        // Keep near planted paws pushing off the snow at roll-in start until the back settles onto y=0.
        let paw_u = cruise_e(ramp(t, 0.14, 0.96), 0.10);
        for j in [FORE_NEAR_PAW, HIND_NEAR_PAW] {
            b.world_pivot[j] = lerp2(p0.world_pivot[j], cradle.world_pivot[j], paw_u);
            b.world_angle[j] = lerp_angle(p0.world_angle[j], cradle.world_angle[j], paw_u);
        }
        // Keep the rolling back/hips flush against the snow throughout the side-to-supine roll.
        let roll_drop = 2.3 * (PI * t).sin().powf(0.75);
        for j in [
            HIPS,
            CHEST,
            HAUNCH,
            HIND_NEAR_THIGH,
            TAIL_1,
            TAIL_2,
            TAIL_3,
            NECK,
            COLLAR,
            BELL,
        ] {
            b.world_pivot[j][1] += roll_drop;
        }
        (b, lerp(45.0 * s, 0.0, u))
    } else if ms < 2200.0 {
        let mut b = cradle;
        // Playful counter-phase bunny kicks over 420..1550 ms; exact rest cradle at 1550 ms.
        let kick_env =
            smoothstep(ramp(ms, 420.0, 540.0)) * (1.0 - smoothstep(ramp(ms, 1320.0, 1545.0)));
        if kick_env > 1e-4 {
            let phase = (ms - 420.0) / 260.0 * TAU;
            let kn = kick_env * phase.sin();
            let kf = kick_env * (phase + PI).sin();
            b.world_pivot[HIND_NEAR_PAW] =
                add(b.world_pivot[HIND_NEAR_PAW], [1.6 * s * kn, -1.7 * kn]);
            b.world_angle[HIND_NEAR_PAW] += (9.0f32 * s * kn).to_radians();
            b.world_angle[HAUNCH] += (5.0f32 * s * kn).to_radians();
            b.world_angle[HIND_NEAR_THIGH] += (5.0f32 * s * kn).to_radians();

            b.world_pivot[HIND_FAR_PAW] =
                add(b.world_pivot[HIND_FAR_PAW], [1.4 * s * kf, -1.5 * kf]);
            b.world_angle[HIND_FAR_PAW] += (7.5f32 * s * kf).to_radians();
            b.world_angle[HIND_FAR_THIGH] += (5.0f32 * s * kf).to_radians();

            let sq = kick_env * (phase * 0.5).sin();
            b.world_pivot[FORE_NEAR_PAW][0] -= 0.6 * s * sq;
            b.world_pivot[FORE_FAR_PAW][0] -= 0.6 * s * sq;
            b.world_angle[HEAD] += (-2.0f32 * s * sq.abs()).to_radians();
            b.world_angle[BELL] += (5.0f32 * s * kn).to_radians();
            b.world_angle[TAIL_1] += (-3.5f32 * s * sq.abs()).to_radians();
        } else if ms > 1560.0 && ms < 2080.0 {
            let br = ((ms - 1560.0) / 520.0 * PI).sin();
            b.world_pivot[CHEST][1] -= 0.35 * br;
            b.world_pivot[FORE_NEAR_PAW][1] -= 0.3 * br;
            b.world_pivot[FORE_FAR_PAW][1] -= 0.3 * br;
        } else if ms >= 2080.0 {
            let u = smoothstep((ms - 2080.0) / 120.0);
            b = blend_body(&cradle, &release_pose, u);
        }
        (b, 0.0)
    } else if ms < 2600.0 {
        let t = (ms - 2200.0) / 400.0;
        let u = cruise_e(t, 0.08);
        let mut b = blend_body(&release_pose, &sit, u);
        // Plant near paws early so the cat pushes upright off the snow before its back leaves y=0.
        let paw_u = cruise_e(ramp(t, 0.04, 0.74), 0.12);
        for j in [FORE_NEAR_PAW, HIND_NEAR_PAW] {
            b.world_pivot[j] = lerp2(release_pose.world_pivot[j], sit.world_pivot[j], paw_u);
            b.world_angle[j] = lerp_angle(release_pose.world_angle[j], sit.world_angle[j], paw_u);
        }
        // Keep the rolling back/hips grounded until the forepaws plant upright in Sit.
        let roll_drop = 1.9 * (PI * t).sin();
        for j in [
            HIPS,
            CHEST,
            HAUNCH,
            HIND_NEAR_THIGH,
            TAIL_1,
            TAIL_2,
            TAIL_3,
            NECK,
            COLLAR,
            BELL,
        ] {
            b.world_pivot[j][1] += roll_drop;
        }
        (b, lerp(0.0, 45.0 * s, u))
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
    frame: &Frame<'_>,
    mut pose: Pose,
    root_dy: f32,
    snow: f32,
) -> Pose {
    let s = frame.facing.sign() as f32;
    let ms = frame.local_ms as f32;
    let mut body = PuppetBody::from_rig_pose(&pose);
    body.snow_back = snow.clamp(0.0, 1.0);
    // Keep airborne vertical drop velocity uniform via `cruise` over 0..160 ms (exact -8 at 0,
    // exact 0 at 160 ms) so whole-body descent never exceeds 2.0 pt/frame at 30 Hz.
    if ms > 0.0 && ms < 160.0 {
        let target_dy = lerp(-8.0, 0.0, cruise(ms / 160.0));
        shift_body(&mut body, 0.0, target_dy - root_dy);
    }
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
        // Uniform ballistic velocity over 12..140 ms peaks at exact 140 ms while staying grounded at frame 1.
        let t = (ms - 12.0) / 128.0;
        blend_body(&flinch, &leap, t)
    } else if ms < 268.0 {
        // Forepaws settle ~25 ms before hind paw for a crisp natural four-paw landing.
        let t = (ms - 140.0) / 128.0;
        let mut b = blend_body(&leap, &land, t);
        let fore_u = ramp(t, 0.0, 0.80);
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
        b
    } else if ms < 520.0 {
        let t = (ms - 260.0) / 260.0;
        let mut b = land;
        b.world_angle[BELL] = lerp(
            (-10.0f32 * s).to_radians(),
            0.0,
            smoothstep(ramp(t, 0.0, 0.6)),
        );
        b.world_angle[HEAD] = lerp((6.0f32 * s).to_radians(), (4.0f32 * s).to_radians(), t);
        let tip_wobble = (-8.0f32 * s * (t * 2.5 * PI).sin()).to_radians();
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
    fn play_key_poses_match_approved_drawings() {
        let cases = [
            (State::Crouch, 420.0, "crouch@420", 0.95),
            (State::Bat, 230.0, "bat@230", 0.96),
            (State::Pounce, 210.0, "pounce@210", 0.98),
            (State::Hug, 1550.0, "hug@1550", 0.96),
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

            // Hug emits a valid ball split_index while attached (< 2200 ms) and None after release.
            let mut buf = MeshBuffer::with_capacity(2048, 4096);
            for ms in [100.0, 800.0, 1550.0, 2190.0] {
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
                &make_frame(State::Hug, facing, false, Stage::Clip, 2250.0),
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
}
