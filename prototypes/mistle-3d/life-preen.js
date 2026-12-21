import { lids } from './affection.js';
import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

const clamp01 = (x) => (x <= 0 ? 0 : x >= 1 ? 1 : x);
const span = (t, a, b, c, d) => curve(a, b, t) * (1 - curve(c, d, t));
const pulse = (t, a, b) => Math.sin(pi * curve(a, b, t));

const axisZ = v(0, 0, 1);
const tailStep = tailLength / tailCount;

// Smooth C1 interpolation through ordered [frame, value] extrema.
function track(f, keys) {
  if (f <= keys[0][0]) return keys[0][1];
  for (let i = 1; i < keys.length; i++) {
    const [f1, v1] = keys[i];
    if (f <= f1) {
      const [f0, v0] = keys[i - 1];
      return mix(v0, v1, curve(f0, f1, f));
    }
  }
  return keys[keys.length - 1][1];
}

// Asymmetric lick tongue envelope: swift extension, full contact dwell across
// the fur-direction sweep, and clean retraction before lift-off.
function lickWave(f, start, peak, hold, end) {
  if (f <= start || f >= end) return 0;
  if (f < peak) return curve(start, peak, f);
  if (f <= hold) return 1;
  return 1 - curve(hold, end, f);
}

// Keep both planted forelegs anchored at their seated wrists and paws while
// the shoulders follow the gently rounded spine.
function solvePlantedLeg({ shoulder, elbow, wrist }) {
  const upper = v(0, 0, 1).applyQuaternion(shoulder.q);
  const lower = v(0, 0, 1).applyQuaternion(elbow.q);
  const axis = wrist.p.clone().sub(shoulder.p);
  const dist = axis.length();
  axis.divideScalar(dist);
  const along = (upperLength ** 2 + dist ** 2 - foreLength ** 2) / (2 * dist);
  const bend = v(0, -axis.z, axis.y).normalize();
  elbow.p
    .copy(shoulder.p)
    .addScaledVector(axis, along)
    .addScaledVector(bend, Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2)));
  shoulder.q.premultiply(q().setFromUnitVectors(upper, elbow.p.clone().sub(shoulder.p).normalize()));
  elbow.q.premultiply(q().setFromUnitVectors(lower, wrist.p.clone().sub(elbow.p).normalize()));
  wrist.q.copy(elbow.q);
}

// Grounded base rings stay fixed while a quiet, contented ripple travels along
// the free plume.
function preenTail(tail, t) {
  const tangent = v();
  for (let i = 6; i <= tailCount; i++) {
    const along = i / tailCount;
    const delay = t - 0.045 * (along - 0.3);
    const bend = curve(0.28, 0.84, along);
    const tip = curve(0.52, 1, along);

    const settle = span(delay, 0.05, 0.2, 0.78, 0.94);
    const sway =
      0.22 * pulse(delay, 0.14, 0.36) -
      0.18 * pulse(delay, 0.35, 0.58) +
      0.22 * pulse(delay, 0.57, 0.79) +
      0.4 * pulse(delay, 0.76, 0.97);

    const yaw = 0.055 * settle * bend + 0.09 * sway * tip;
    const pitch = -0.038 * settle * bend - 0.072 * sway * tip;

    const bone = tail[i];
    bone.q.premultiply(q(0, yaw)).multiply(q(pitch));
    if (i < tailCount) {
      tangent.copy(axisZ).applyQuaternion(bone.q);
      const floorY = 0.19 - 0.063 * curve(0.25, 0.98, along);
      if (bone.p.y + tailStep * tangent.y < floorY) {
        const dy = Math.max(-1, Math.min(1, (floorY - bone.p.y) / tailStep));
        const yawAngle = Math.atan2(tangent.x, tangent.z);
        bone.q.copy(q(-Math.asin(dy), yawAngle));
        tangent.copy(axisZ).applyQuaternion(bone.q);
      }
      tail[i + 1].p.copy(bone.p).addScaledVector(tangent, tailStep);
    }
  }
}

// Phase-overlapped grooming tracks over f = 0..144 (4.8 s at 30 fps):
//   combKeys: front-mid shoulder (0) -> upper-rear shoulder (1) along fur flow.
//   liftKeys: contact flush on coat (0) -> pullback hover off coat (1).
// Overlapping the return arc and dip eliminates velocity spikes and pauses
// between strokes while keeping all four licks and interruption cuts aligned.
const combKeys = [
  [27.5, 0.0],
  [41.5, 1.0],
  [53.0, 0.0],
  [62.5, 0.76],
  [70.5, 0.0],
  [79.0, 0.8],
  [90.5, 0.0],
  [104.5, 1.0],
];

const liftKeys = [
  [22.0, 1.0],
  [29.0, 0.0],
  [40.5, 0.0],
  [48.5, 0.82],
  [56.0, 0.0],
  [61.5, 0.0],
  [66.2, 0.64],
  [71.0, 0.0],
  [78.0, 0.0],
  [85.2, 0.84],
  [92.0, 0.0],
  [103.5, 0.0],
  [112.0, 1.0],
];

// 4.8-second (145-frame at 30 fps) seated shoulder preening cycle.
// Preserves exact spine and neck bone lengths, keeps all four paws planted,
// returns strictly to neutral at u = 0 and u = 1, and returns instantaneous
// tongue extension in [0, 1].
export function preen(cat, u) {
  pose(cat, 0);
  const t = Number.isFinite(u) ? clamp01(u) : 0;
  if (t <= 0 || t >= 1) {
    syncBones(cat);
    return 0;
  }

  const f = 144 * t;
  const { hips, lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;

  // Capture rest parent-local transforms so spine and neck articulate by pure
  // FK without stretching the neck or compressing torso volume.
  const restLumbarPos = lumbar.position.clone();
  const restLumbarQuat = lumbar.quaternion.clone();
  const restRibsPos = ribs.position.clone();
  const restRibsQuat = ribs.quaternion.clone();
  const restChestPos = chest.position.clone();
  const restChestQuat = chest.quaternion.clone();
  const restNeckPos = neck.position.clone();
  const restNeckWorldQ = neck.q.clone();
  const restHeadPos = head.position.clone();
  const restHeadQuat = head.quaternion.clone();
  const restBellQuat = bell.quaternion.clone();
  const restChestWorldP = chest.p.clone();

  const engage = span(f, 5.5, 24.5, 108.5, 134.5);
  const spineEnv = span(f, 4.5, 24.0, 109.0, 135.5);
  const turnArc = pulse(f, 5, 22) + 0.65 * pulse(f, 107.5, 128);

  const comb = track(f, combKeys);
  const lift = track(f, liftKeys);
  const contact = 1 - lift;

  const tongue = clamp01(
    0.94 * lickWave(f, 27.6, 30.2, 39.2, 42.2) +
      0.92 * lickWave(f, 54.6, 57.0, 60.32, 62.87) +
      0.92 * lickWave(f, 69.6, 72.0, 76.6, 79.2) +
      0.94 * lickWave(f, 90.6, 93.2, 102.0, 105.6),
  );

  // Quiet breathing throughout plus a soft contented exhale after returning.
  const breath = Math.sin(tau * 1.5 * t) * span(t, 0, 0.08, 0.92, 1);
  const afterglow = span(f, 111, 121.5, 128, 139);
  const sighExhale = pulse(f, 116, 138);

  // --- Exact-length FK spine rounding toward near shoulder (-X) ---
  const settle = 0.014 * contact * engage - 0.008 * breath + 0.012 * sighExhale;

  lumbar.p.copy(restLumbarPos).applyQuaternion(hips.q).add(hips.p);
  lumbar.q
    .copy(hips.q)
    .multiply(restLumbarQuat)
    .multiply(q((0.035 + 0.25 * settle) * spineEnv, -0.07 * spineEnv, 0.03 * spineEnv));

  ribs.p.copy(restRibsPos).applyQuaternion(lumbar.q).add(lumbar.p);
  ribs.q
    .copy(lumbar.q)
    .multiply(restRibsQuat)
    .multiply(q((0.058 + 0.45 * settle) * spineEnv, -0.13 * spineEnv, 0.04 * spineEnv));

  chest.p.copy(restChestPos).applyQuaternion(ribs.q).add(ribs.p);
  chest.q
    .copy(ribs.q)
    .multiply(restChestQuat)
    .multiply(q((0.09 + 0.55 * settle) * spineEnv, (-0.19 - 0.015 * comb) * spineEnv, 0.03 * spineEnv));

  // Keep both shoulders seated in Coat while wrists and paws remain planted.
  const chestDelta = chest.p.clone().sub(restChestWorldP);
  legs[0].shoulder.p.add(v(0.75 * chestDelta.x, 0.55 * chestDelta.y, 0.65 * chestDelta.z));
  legs[1].shoulder.p.add(v(0.75 * chestDelta.x, 0.85 * chestDelta.y, 0.75 * chestDelta.z));
  solvePlantedLeg(legs[0]);
  solvePlantedLeg(legs[1]);

  // --- Neck, collar, bell, and head (exact rest lengths preserved) ---
  neck.p.copy(restNeckPos).applyQuaternion(chest.q).add(chest.p);

  // Follow the measured flush Coat surface along the near shoulder:
  //   comb = 0 (front-mid shoulder) -> neck(0.315, -1.14, 0.055), headRel(0.341, -1.26, 0.04)
  //   comb = 1 (upper-rear shoulder) -> neck(0.285, -1.26, 0.050), headRel(0.137, -1.38, 0.03)
  const targetNeckQ = q(
    mix(0.315, 0.285, comb) - 0.03 * lift - 0.045 * turnArc,
    mix(-1.14, -1.26, comb) + 0.015 * lift,
    mix(0.055, 0.05, comb) - 0.012 * lift - 0.038 * turnArc,
  );
  neck.q.copy(restNeckWorldQ).slerp(targetNeckQ, engage);
  neck.q.multiply(q(0.022 * sighExhale, 0, 0));

  // Keep the bell bail on the collar strap (r = 0.482, y = -0.026 in neck space)
  // and counter-slide it gently toward the front chest.
  const bellPhi = (0.62 + 0.05 * comb - 0.02 * lift) * engage;
  const bellSwing = 0.024 * (comb - 0.5) * engage - 0.025 * sighExhale;
  bell.p
    .set(0.482 * Math.sin(bellPhi), -0.026, 0.482 * Math.cos(bellPhi))
    .applyQuaternion(neck.q)
    .add(neck.p);
  const bellTargetQ = q(0, bellPhi, 0).multiply(q(-0.64 - 0.015 * contact * engage, 0, bellSwing));
  bell.q.copy(neck.q).multiply(restBellQuat.clone().slerp(bellTargetQ, engage));

  head.p.copy(restHeadPos).applyQuaternion(neck.q).add(neck.p);

  const targetHeadRelQ = q(
    mix(0.341, 0.137, comb) - 0.118 * lift - 0.052 * turnArc,
    mix(-1.26, -1.38, comb) + 0.022 * lift,
    mix(0.04, 0.03, comb) - 0.012 * lift,
  );
  const headRelQ = restHeadQuat.clone().slerp(targetHeadRelQ, engage);
  headRelQ.multiply(q(0.048 * afterglow, 0, 0.04 * afterglow));
  head.q.copy(neck.q).multiply(headRelQ).normalize();

  // --- Facial expression: leading gaze, soft eyes, natural ears & whiskers ---
  const glanceLead = pulse(f, 0, 17);
  const glanceReturn = pulse(f, 122, 141);
  const gazeX = -0.042 * glanceLead - (0.016 + 0.01 * comb) * engage + 0.012 * glanceReturn;
  const gazeY = -0.036 * glanceLead - (0.024 - 0.008 * comb) * engage + 0.008 * glanceReturn;

  const groomLids = (0.76 + 0.14 * contact) * span(f, 14, 28, 105, 118);
  const happyBlink = 0.94 * span(f, 109.5, 119.5, 126, 138);

  const smile = cat.mouth.morphTargetInfluences;
  const contentSmile = Math.min(1, 0.4 * engage + 0.82 * afterglow + 0.32 * sighExhale);
  smile[0] = mix(smile[0], 0.9, contentSmile);

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const fi = f - 0.85 * i;

    const close = clamp01(Math.max(groomLids, happyBlink * (1 - 0.03 * i)));
    lids(cat, i, close, gazeX, gazeY);
    cat.gaze[i].clampLength(0, 0.068);

    const listen = pulse(fi, 1, 16);
    const strokeTrack = (0.03 * contact + 0.016 * comb) * engage;
    const relax = 0.105 * engage + strokeTrack + 0.095 * afterglow;
    const flick =
      i === 0
        ? 0.12 * pulse(f, 120, 129) - 0.032 * pulse(f, 128, 136)
        : 0.058 * pulse(f, 123, 133);

    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(
        q(
          -0.52 * relax - 0.8 * flick + 0.042 * listen,
          s * (0.38 * relax - 0.06 * listen) - (i === 0 ? 0.72 * flick : -0.36 * flick),
          -s * (0.78 * relax + 0.75 * flick - 0.038 * listen),
        ),
      );

    const drawBack = (0.058 + 0.042 * contact) * engage;
    const fan = 0.035 * listen + 0.048 * afterglow;
    for (const [j, w] of cat.whiskers[i].entries()) {
      const k = 1 - 0.2 * j;
      w.quaternion.multiply(q(0, s * (drawBack - fan) * k, s * (0.032 * fan - 0.045 * engage)));
    }
  }

  preenTail(tail, t);

  syncBones(cat);
  return tongue;
}
