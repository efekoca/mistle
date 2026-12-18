//! Continuous unified puppet solvers for the play family (`Crouch`, `Bat`, `Pounce`,
//! `Hug`, `Land`, `Startled`).

use super::body::{
    BELL, CHEST, COLLAR, FORE_FAR_FORE, FORE_FAR_PAW, FORE_FAR_SHOULDER, FORE_FAR_UPPER,
    FORE_NEAR_FORE, FORE_NEAR_PAW, FORE_NEAR_SHOULDER, FORE_NEAR_UPPER, HAUNCH, HEAD, HIND_FAR_HIP,
    HIND_FAR_PAW, HIND_FAR_SHIN, HIND_FAR_THIGH, HIND_NEAR_HIP, HIND_NEAR_PAW, HIND_NEAR_SHIN,
    HIND_NEAR_THIGH, HIPS, NECK, PuppetBody, SNOW_BACK, TAIL_1, TAIL_2, TAIL_3, add, blend_body,
    canonical_sit_body, cruise, cruise_e, lerp, lerp_angle, lerp2, paw_sole_offset, ramp, rot,
    shift_body, smoothstep, sub,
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

/// Canonical supine ball-cradle (`cradle`, `hug@1550`) puppet skeleton matching `cat_mesh.rs`.
fn canonical_hug_body(facing: Facing) -> PuppetBody {
    let s = facing.sign() as f32;
    let yaw = 45.0 * s;
    let mut wp = [[0.0f32; 2]; PARTS];
    let mut wa = [0.0f32; PARTS];

    wp[HIPS] = [-6.0 * s, -7.0];
    wp[CHEST] = [-5.0 * s, -22.5];
    wp[HAUNCH] = [-20.5 * s, -15.5];
    wp[NECK] = [12.0 * s, -13.0];
    wa[NECK] = (66.0f32 * s).to_radians();
    wp[COLLAR] = [12.0 * s, -13.0];
    wa[COLLAR] = (66.0f32 * s).to_radians();
    wp[BELL] = [13.626_946 * s, -9.345_818];
    wa[BELL] = (66.0f32 * s).to_radians();
    wp[HEAD] = [18.613_862 * s, -7.665_941];
    wa[HEAD] = (38.0f32 * s).to_radians();
    wp[SNOW_BACK] = [-6.0 * s, -12.0];

    wp[FORE_NEAR_UPPER] = [7.0 * s, -14.0];
    wp[FORE_NEAR_FORE] = [2.0 * s, -16.0];
    wp[FORE_NEAR_PAW] = [0.0, -17.0];
    wa[FORE_NEAR_PAW] = (39.0f32 * s).to_radians();

    wp[FORE_FAR_UPPER] = [7.0 * s, -20.0];
    wp[FORE_FAR_FORE] = [2.0 * s, -26.0];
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
        curl: 0.0,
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

    // Relaxed belly-up pose at 1940 ms after kicking the ball off: clean light belly,
    // paws softly curled inward, head beginning to turn upright to watch the ball roll away.
    let mut relaxed = cradle;
    relaxed.world_pivot[HEAD] = [16.8 * s, -9.6];
    relaxed.world_angle[HEAD] = (28.0f32 * s).to_radians();
    relaxed.world_pivot[NECK] = [11.2 * s, -13.9];
    relaxed.world_angle[NECK] = (56.0f32 * s).to_radians();
    relaxed.world_pivot[COLLAR] = [11.2 * s, -13.9];
    relaxed.world_angle[COLLAR] = (56.0f32 * s).to_radians();
    relaxed.world_pivot[BELL] = [12.8 * s, -10.3];
    relaxed.world_angle[BELL] = (56.0f32 * s).to_radians();
    relaxed.world_pivot[FORE_NEAR_PAW][0] += 1.0 * s;
    relaxed.world_pivot[FORE_NEAR_PAW][1] += 0.6;
    relaxed.world_pivot[FORE_FAR_PAW][0] += 1.0 * s;
    relaxed.world_pivot[FORE_FAR_PAW][1] += 0.8;
    relaxed.world_pivot[HIND_NEAR_PAW][0] -= 0.8 * s;
    relaxed.world_pivot[HIND_NEAR_PAW][1] += 0.5;
    relaxed.world_pivot[HIND_FAR_PAW][0] -= 0.8 * s;
    relaxed.world_pivot[HIND_FAR_PAW][1] += 0.8;

    let blend_joints =
        |b: &mut PuppetBody, a: &PuppetBody, c: &PuppetBody, joints: &[usize], u: f32| {
            for &j in joints {
                b.world_pivot[j] = lerp2(a.world_pivot[j], c.world_pivot[j], u);
                b.world_angle[j] = lerp_angle(a.world_angle[j], c.world_angle[j], u);
            }
        };

    const HEAD_NECK_JOINTS: &[usize] = &[HEAD, NECK, COLLAR, BELL];
    const TORSO_HIPS_JOINTS: &[usize] = &[HIPS, HAUNCH, SNOW_BACK];
    const FORE_LIMB_JOINTS: &[usize] = &[
        FORE_NEAR_SHOULDER,
        FORE_NEAR_UPPER,
        FORE_NEAR_FORE,
        FORE_NEAR_PAW,
        FORE_FAR_SHOULDER,
        FORE_FAR_UPPER,
        FORE_FAR_FORE,
        FORE_FAR_PAW,
    ];
    const HIND_LIMB_JOINTS: &[usize] = &[
        HIND_NEAR_HIP,
        HIND_NEAR_THIGH,
        HIND_NEAR_SHIN,
        HIND_NEAR_PAW,
        HIND_FAR_HIP,
        HIND_FAR_THIGH,
        HIND_FAR_SHIN,
        HIND_FAR_PAW,
    ];

    let (body, head_yaw) = if ms <= 0.0 {
        (p0, 45.0 * s)
    } else if ms < 420.0 {
        // Real-cat roll onto the back: head & shoulders tip sideways first, back settles onto
        // the snow while crouched limbs & tail smoothly tuck into their sockets, then supine
        // limbs, pink pads, and curled tail unfold cleanly around the arriving snowball.
        let t = ms / 420.0;
        let u = cruise_e(t, 0.04);
        let u_chest = cruise_e(ramp(t, 0.00, 0.88), 0.05);
        let u_hips = cruise_e(ramp(t, 0.06, 0.94), 0.05);
        let u_limb = cruise_e(ramp(t, 0.14, 0.96), 0.05);
        let u_paw = cruise_e(ramp(t, 0.22, 1.00), 0.05);
        let u_tail_outer = cruise_e(ramp(t, 0.12, 1.00), 0.05);

        let mut b = blend_body(&p0, &cradle, u);
        b.crouch = s;
        b.sit = 0.0;
        b.hug = s * u;
        blend_joints(&mut b, &p0, &cradle, HEAD_NECK_JOINTS, u_chest);
        blend_joints(&mut b, &p0, &cradle, &[CHEST], u_chest);
        blend_joints(&mut b, &p0, &cradle, TORSO_HIPS_JOINTS, u_hips);
        blend_joints(&mut b, &p0, &cradle, FORE_LIMB_JOINTS, u_limb);
        blend_joints(&mut b, &p0, &cradle, HIND_LIMB_JOINTS, u_limb);
        blend_joints(
            &mut b,
            &p0,
            &cradle,
            &[HIND_NEAR_PAW, HIND_FAR_PAW, FORE_NEAR_PAW],
            u_paw,
        );
        // Glide the wide-travelling far forepaw evenly across the full 420 ms.
        blend_joints(&mut b, &p0, &cradle, &[FORE_FAR_PAW], u);
        // Keep crouched tail-2/3 aligned while StandTail tucks (`u < 0.46`), then glide smoothly.
        blend_joints(&mut b, &p0, &cradle, &[TAIL_1], u_hips);
        blend_joints(&mut b, &p0, &cradle, &[TAIL_2, TAIL_3], u_tail_outer);

        // Settle the rolling back smoothly down to y=0 as hug-back swells along the snow line,
        // keeping continuous ground support with zero hover or burial.
        let hip_y_u = cruise_e(ramp(t, 0.00, 0.56), 0.08);
        b.world_pivot[HIPS][1] = lerp(
            p0.world_pivot[HIPS][1],
            cradle.world_pivot[HIPS][1],
            hip_y_u,
        ) + 1.15 * (PI * ramp(t, 0.28, 0.72)).sin();
        let shoulder_dip = 0.75 * (PI * u_chest).sin();
        for &j in HEAD_NECK_JOINTS {
            b.world_pivot[j][1] += shoulder_dip * 0.45;
        }
        (b, lerp(45.0 * s, 0.0, u_chest))
    } else if ms < 1940.0 {
        let mut b = cradle;
        let mut hy = 0.0;
        // Playful counter-phase bunny kicks over 420..1550 ms; exact approved cradle at 1550 ms.
        let kick_env =
            smoothstep(ramp(ms, 420.0, 540.0)) * (1.0 - smoothstep(ramp(ms, 1320.0, 1545.0)));
        if kick_env > 1e-4 {
            let phase = (ms - 420.0) / 260.0 * TAU;
            let kn = kick_env * phase.sin();
            let kf = kick_env * (phase + PI).sin();

            // Near hind thigh + pink pad kick together around the hip socket.
            let near_hip = b.world_pivot[HIND_NEAR_THIGH];
            let near_da = (6.5f32 * s * kn).to_radians();
            b.world_angle[HIND_NEAR_THIGH] += near_da;
            let near_v = sub(b.world_pivot[HIND_NEAR_PAW], near_hip);
            b.world_pivot[HIND_NEAR_PAW] =
                add(add(near_hip, rot(near_v, near_da)), [1.1 * s * kn, -kn]);
            b.world_angle[HIND_NEAR_PAW] += near_da + (5.0f32 * s * kn).to_radians();

            // Far hind thigh + pink pad kick in counter-phase.
            let far_hip = b.world_pivot[HIND_FAR_THIGH];
            let far_da = (6.0f32 * s * kf).to_radians();
            b.world_angle[HIND_FAR_THIGH] += far_da;
            let far_v = sub(b.world_pivot[HIND_FAR_PAW], far_hip);
            b.world_pivot[HIND_FAR_PAW] =
                add(add(far_hip, rot(far_v, far_da)), [0.9 * s * kf, -0.9 * kf]);
            b.world_angle[HIND_FAR_PAW] += far_da + (4.5f32 * s * kf).to_radians();

            let sq = kick_env * (phase * 0.5).sin();
            b.world_pivot[FORE_NEAR_PAW][0] -= 0.55 * s * sq;
            b.world_pivot[FORE_FAR_PAW][0] -= 0.55 * s * sq;
            b.world_angle[HEAD] += (-2.0f32 * s * sq.abs()).to_radians();
            b.world_angle[BELL] += (4.5f32 * s * kn).to_radians();
            b.world_angle[TAIL_1] += (-3.0f32 * s * sq.abs()).to_radians();
        } else if ms > 1650.0 {
            // Hind-leg kick pushes the snowball off the belly (1650..1860 ms), then the cat
            // relaxes belly-up for a beat with its light belly and softly curled paws.
            let relax = smoothstep(ramp(ms, 1660.0, 1940.0));
            b = blend_body(&cradle, &relaxed, relax);
            hy = lerp(0.0, 8.0 * s, relax);

            let push_near = (PI * ramp(ms, 1650.0, 1870.0)).sin();
            if push_near > 1e-4 {
                let hip = b.world_pivot[HIND_NEAR_THIGH];
                let da = (9.5f32 * s * push_near).to_radians();
                b.world_angle[HIND_NEAR_THIGH] += da;
                let v = sub(b.world_pivot[HIND_NEAR_PAW], hip);
                b.world_pivot[HIND_NEAR_PAW] = add(
                    add(hip, rot(v, da)),
                    [-1.1 * s * push_near, -0.9 * push_near],
                );
                b.world_angle[HIND_NEAR_PAW] += da + (6.0f32 * s * push_near).to_radians();
                b.world_angle[BELL] += (3.5f32 * s * push_near).to_radians();
            }
            let push_far = (PI * ramp(ms, 1680.0, 1890.0)).sin();
            if push_far > 1e-4 {
                let hip = b.world_pivot[HIND_FAR_THIGH];
                let da = (7.0f32 * s * push_far).to_radians();
                b.world_angle[HIND_FAR_THIGH] += da;
                let v = sub(b.world_pivot[HIND_FAR_PAW], hip);
                b.world_pivot[HIND_FAR_PAW] =
                    add(add(hip, rot(v, da)), [-0.8 * s * push_far, -0.7 * push_far]);
                b.world_angle[HIND_FAR_PAW] += da + (4.5f32 * s * push_far).to_radians();
            }
        }
        (b, hy)
    } else if ms < 2600.0 {
        // Unhurried real-cat roll onto the side and rise to Sit (660 ms):
        // supine paws curl into the torso first (`a: 1.0 -> 0.70`), limbs and tail transition
        // smoothly without velocity jumps across the sequential layer handoffs, and the seated
        // chest & forelegs push upright along the near flank into Sit.
        let t = (ms - 1940.0) / 660.0;
        let u = cruise_e(t, 0.08);
        let a = 1.0 - u;
        let u_head = cruise_e(ramp(t, 0.00, 0.94), 0.08);
        let u_chest = cruise_e(ramp(t, 0.08, 0.98), 0.08);
        let u_hips = cruise_e(ramp(t, 0.10, 0.96), 0.08);
        let u_limb = cruise_e(ramp(t, 0.16, 0.92), 0.08);
        let u_fore_far_paw = cruise_e(ramp(t, 0.12, 0.96), 0.08);
        let u_tail_outer = cruise_e(ramp(t, 0.04, 0.62), 0.08);

        let mut b = blend_body(&relaxed, &sit, u);
        b.sit = 1.0;
        b.crouch = 0.0;
        b.hug = s * a;
        blend_joints(&mut b, &relaxed, &sit, HEAD_NECK_JOINTS, u_head);
        blend_joints(&mut b, &relaxed, &sit, &[CHEST], u_chest);
        blend_joints(&mut b, &relaxed, &sit, TORSO_HIPS_JOINTS, u_hips);
        blend_joints(&mut b, &relaxed, &sit, FORE_LIMB_JOINTS, u_limb);
        blend_joints(&mut b, &relaxed, &sit, HIND_LIMB_JOINTS, u_limb);
        blend_joints(&mut b, &relaxed, &sit, &[FORE_FAR_PAW], u_fore_far_paw);
        // Move tail-2/3 into Sit's curled curve while StandTail is still closed (`a >= 0.44`),
        // so the seated tail sweeps up cleanly behind the haunch with zero crossing knot.
        blend_joints(&mut b, &relaxed, &sit, &[TAIL_1], u_hips);
        blend_joints(&mut b, &relaxed, &sit, &[TAIL_2, TAIL_3], u_tail_outer);

        // Route the connected near forelimb slightly toward the near flank as the chest rises.
        let flank_arc = (PI * u_limb).sin();
        for &j in &[FORE_NEAR_UPPER, FORE_NEAR_FORE, FORE_NEAR_PAW] {
            b.world_pivot[j][0] -= 0.9 * s * flank_arc;
        }

        // Keep the rolling back resting on y=0 until seated forepaws & haunch take the weight,
        // then lift smoothly to Sit's hip height with zero float or burial.
        let hip_lift = cruise_e(ramp(t, 0.54, 0.96), 0.08);
        b.world_pivot[HIPS][1] = lerp(
            relaxed.world_pivot[HIPS][1] + 0.50 * (PI * ramp(t, 0.36, 0.70)).sin(),
            sit.world_pivot[HIPS][1],
            hip_lift,
        );

        (b, lerp(8.0 * s, 45.0 * s, u_head))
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

        let render_rigid_coat = |pose: &Pose, pixels: &[u8]| -> Vec<[f32; 4]> {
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

        let compare = |rigid: &[[f32; 4]], mesh: &[[f32; 4]]| -> (f64, f64, f64) {
            let (mut min_a, mut max_a) = (0.0f64, 0.0f64);
            let (mut inter_rgb, mut inter_px) = (0.0f64, 0u64);
            let (mut union_rgb, mut union_px) = (0.0f64, 0u64);
            for (r, m) in rigid.iter().zip(mesh) {
                min_a += f64::from(r[3].min(m[3]));
                max_a += f64::from(r[3].max(m[3]));
                let rb = r[3] >= 0.5;
                let mb = m[3] >= 0.5;
                if rb || mb {
                    let diff =
                        f64::from((r[0] - m[0]).abs() + (r[1] - m[1]).abs() + (r[2] - m[2]).abs())
                            / 3.0;
                    union_rgb += diff;
                    union_px += 1;
                    if rb && mb {
                        inter_rgb += diff;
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
            let mut reader = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
            let mut pixels = vec![0u8; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            assert_eq!(info.color_type, png::ColorType::Rgba);

            for facing in [Facing::Right, Facing::Left] {
                let mut full = art::sample(
                    &make_frame(State::Hug, facing, false, Stage::Clip, 1550.0),
                    1.0,
                )
                .unwrap();
                // The rigid cradle `chest` tile (`cat-roll-fold`, 23x19 pt) extends ~979 px
                // outside the nominal r=8 pt snowball; the puppet intentionally collapses
                // `puppet:hug-fold` to zero area so the light belly always stays clean.
                full.set_opacity("chest", 0.0);
                let mut body = full;
                for h in ["head", "face", "ear-near", "ear-far", "snow"] {
                    body.set_opacity(h, 0.0);
                }
                let (body_iou, body_inter_rgb, body_union_rgb) = compare(
                    &render_rigid_coat(&body, &pixels),
                    &render_mesh_coat(&body, &pixels),
                );
                let (full_iou, full_inter_rgb, full_union_rgb) = compare(
                    &render_rigid_coat(&full, &pixels),
                    &render_mesh_coat(&full, &pixels),
                );
                println!(
                    "hug@1550 {coat_name:6} {facing:?}: body(iou={body_iou:.5} inter_rgb={body_inter_rgb:.3}/255 union_rgb={body_union_rgb:.3}/255) full(iou={full_iou:.5} inter_rgb={full_inter_rgb:.3}/255 union_rgb={full_union_rgb:.3}/255)"
                );
                assert!(
                    body_iou >= 0.998 && body_inter_rgb <= 0.5 && body_union_rgb <= 0.5,
                    "hug@1550 {coat_name} {facing:?} body mismatch: iou={body_iou:.5} inter_rgb={body_inter_rgb:.3}/255 union_rgb={body_union_rgb:.3}/255"
                );
                assert!(
                    full_iou >= 0.985,
                    "hug@1550 {coat_name} {facing:?} full alpha IoU {full_iou:.5} < 0.985"
                );
            }
        }
    }

    #[test]
    fn play_key_poses_match_approved_drawings() {
        let cases = [
            (State::Crouch, 420.0, "crouch@420", 0.95),
            (State::Bat, 230.0, "bat@230", 0.96),
            (State::Pounce, 210.0, "pounce@210", 0.98),
            (State::Hug, 1550.0, "hug@1550", 0.99),
            (State::Land, 320.0, "land@320", 0.98),
            (State::Land, 660.0, "land@660", 0.99),
            (State::Startled, 140.0, "startled@140", 0.92),
            (State::Startled, 920.0, "startled@920", 0.95),
        ];
        for (state, ms, label, min_iou) in cases {
            for facing in [Facing::Right, Facing::Left] {
                let mut pose =
                    art::sample(&make_frame(state, facing, false, Stage::Clip, ms), 1.0).unwrap();
                if state == State::Hug {
                    // Exclude rigid `cat-roll-fold` hollow (`chest`), collapsed on the puppet.
                    pose.set_opacity("chest", 0.0);
                }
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
}
