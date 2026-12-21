import { foreLength, pose, solveJoint, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { resetLeg, scratchLeg } from './life-scratch-leg.js';
import { lids } from './affection.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

// Desktop seated ear-scratch: 4.4 s (133 frames at 30 fps), u in [0, 1].
// Pure function of u: begins at pose(cat, 0) and finishes with syncBones(cat).
export const scratchDuration = 4.4;
export const scratchFrames = 133;

const { sin, max, min, asin, atan2 } = Math;
const forward = v(0, 0, 1);
const clamp01 = (t) => (t <= 0 ? 0 : t >= 1 ? 1 : t);
const span = (u, a, b, c, d) => curve(a, b, u) * (1 - curve(c, d, u));
const pulse = (u, a, b) => sin(pi * curve(a, b, u));

export function resetScratch(cat) {
  resetLeg(cat);
  const near = cat?.joint?.legs?.[0];
  if (!near) return;
  near.hock.getObjectByName('Heel' + near.suffix)?.scale.setScalar(1);
  near.foot.getObjectByName('RearBoot' + near.suffix)?.scale.setScalar(1);
}

// The four intervening lifts and the last release are also exit points.
// Change the attack and travel between them without moving those poses.
const strokes = [
  // start, lowest point, release, reach, toe flex, lateral sweep
  [39, 43.5, 49, 0.81, 0.18, 0.000],
  [49, 53.2, 59, 0.98, 0.26, 0.002],
  [59, 63.8, 69, 1.00, 0.29, 0.000],
  [69, 73.3, 80, 0.93, 0.24, -0.002],
  [80, 85.5, 91, 0.72, 0.15, 0.001],
];

function scratchRhythm(f) {
  const stroke = strokes.find(([a, , b]) => f > a && f < b);
  if (!stroke) return { down: 0, out: 0, earPush: 0, curl: 0, sweep: 0 };
  const [a, low, b, amp, flex, lateral] = stroke;
  const travel = span(f, a, low, low, b);
  const down = amp * travel;
  return {
    down,
    out: pulse(f, low, b),
    earPush: amp * span(f, a + 0.9, low + 0.55, low + 0.55, b),
    curl: flex * travel,
    sweep: lateral * travel,
  };
}

// Keep both planted forepaws and wrists locked while shoulders follow balance.
function braceForeleg({ s, shoulder, elbow, wrist }, lean, chestDy, chestDz, swayRoll) {
  const prevAxis = wrist.p.clone().sub(shoulder.p);
  const prevUpper = elbow.p.clone().sub(shoulder.p);
  const prevFore = wrist.p.clone().sub(elbow.p).normalize();
  const prevPole = prevUpper
    .clone()
    .addScaledVector(prevAxis, -prevUpper.dot(prevAxis) / prevAxis.lengthSq())
    .normalize();
  prevAxis.normalize();
  prevUpper.normalize();

  shoulder.p.x += lean;
  shoulder.p.y += chestDy - 0.24 * s * lean - 0.08 * s * swayRoll;
  shoulder.p.z += chestDz;

  const reach = wrist.p.clone().sub(shoulder.p);
  const axis = reach.clone().normalize();
  const pole = prevPole.clone().applyQuaternion(q().setFromUnitVectors(prevAxis, axis));
  solveJoint(elbow.p, shoulder.p, wrist.p, upperLength, foreLength, pole);
  shoulder.q.premultiply(q().setFromUnitVectors(prevUpper, elbow.p.clone().sub(shoulder.p).normalize()));
  elbow.q.premultiply(q().setFromUnitVectors(prevFore, wrist.p.clone().sub(elbow.p).normalize()));
  wrist.q.copy(elbow.q);
}

// Keep far hind foot and hock planted while the far stifle solves rigid IK.
function braceFarHind({ haunch, knee, hock }, hipDx, hipDy, hipDz, hipRoll) {
  const thigh = knee.p.clone().sub(haunch.p);
  const shin = hock.p.clone().sub(knee.p);
  const axis = hock.p.clone().sub(haunch.p).normalize();
  const thighLen = thigh.length();
  const shinLen = shin.length();

  haunch.p.add(v(hipDx, hipDy, hipDz));
  haunch.q.premultiply(q(0, 0, hipRoll));

  const nextAxis = hock.p.clone().sub(haunch.p).normalize();
  const pole = thigh.clone().applyQuaternion(q().setFromUnitVectors(axis, nextAxis));
  solveJoint(knee.p, haunch.p, hock.p, thighLen, shinLen, pole);
  knee.q.premultiply(q().setFromUnitVectors(shin.normalize(), hock.p.clone().sub(knee.p).normalize()));
}

// Lead with the toes, then turn the hock up alongside the haunch. Keep the
// seated sole planted through the weight shift on both ends of the clip.
function nearHind(cat, leg, f, ear, rhythm, hipShift) {
  const { haunch, knee, hock, foot } = leg;
  const thigh = knee.p.clone().sub(haunch.p);
  const shin = hock.p.clone().sub(knee.p);
  const metatarsus = foot.p.clone().sub(hock.p);
  // Overlap the end of each arc with the moving ear by less than a frame.
  // The world-space toe height peaks at samples 39 and 91.
  const lift = span(f, 13, 39.5, 90.7, 118);
  const open = span(f, 13, 28, 103, 118);
  const fold = span(f, 18, 37, 93, 113);
  const { down, out, curl, sweep } = rhythm;

  // The stripe roots stay with the pelvis while the upper leg folds.
  haunch.p.add(hipShift).add(v(-0.122 * open, 0.100 * lift - 0.018 * down, 0.009 * lift));
  haunch.q.premultiply(q(-0.414 * open + 0.044 * down, -0.09 * open, 0.045 * open));

  // In the ear frame the toes brush the broad, lower rim. Let the pad
  // roll away from the fur on the upstroke, then flex for the next pass.
  const target = v(
    -0.339 - 0.048 * down + sweep,
    0.093 - 0.136 * down,
    0.216 - 0.028 * down - 0.123 * down * down + 0.064 * out,
  ).applyQuaternion(ear.q).add(ear.p);

  // Swing wide of the supporting paw and cheek. Work back from the pad
  // along a rigid metatarsus, keeping the stifle pointed forward.
  const spread = open - fold;
  foot.p.lerp(target, lift);
  foot.p.x -= 0.442 * spread + 0.053 * (pulse(f, 23, 36) + pulse(f, 94, 107));
  foot.p.z += 0.238 * spread * span(f, 14, 24, 107, 117);
  const dir = metatarsus.clone().normalize();
  dir.lerp(v(-0.437 + 0.17 * down, 0.921 - 0.120 * down, 0.291 + 0.062 * down), lift);
  dir.x -= 0.307 * spread;
  dir.y += 0.19 * spread;
  dir.normalize();
  hock.p.copy(foot.p).addScaledVector(dir, -metatarsus.length());
  hock.q.copy(q().setFromUnitVectors(forward, dir));
  foot.q.slerp(q(-1.02 + curl - 0.035 * out, 0.25 - 0.18 * down, 0.18), fold);

  solveJoint(knee.p, haunch.p, hock.p, thigh.length(), shin.length(), thigh);
  scratchLeg(cat, leg, span(f, 14, 23, 108, 117), down);
  const next = hock.p.clone().sub(knee.p).normalize();
  knee.q.premultiply(q().setFromUnitVectors(shin.normalize(), next));
}

// Keep tail root anchored to pelvis, guard floor plane, and sway plume softly.
function balanceTail(tail, u, hipShift, rhythm) {
  const step = tailLength / tailCount;
  const p = tail[0].p.clone().add(v(hipShift.x * 0.92, hipShift.y * 0.8, hipShift.z * 0.85));
  const tangent = v();
  const { down } = rhythm;

  const fade = curve(1, 0.92, u);
  for (let i = 0; i <= tailCount; i++) {
    const frac = i / tailCount;
    const t = u - 0.06 * frac;
    const hold = span(t, 0.07, 0.27, 0.70, 0.90) * fade;
    const tip = curve(0.35, 1, frac);
    const bend = curve(0.2, 0.8, frac);
    const sway = sin(tau * 1.35 * max(0, t - 0.1) - 2.1 * frac);
    const settleCurl = pulse(t, 0.73, 0.91) * fade;

    const yaw = hold * (0.18 * bend + 0.14 * tip * sway) - 0.10 * tip * settleCurl;
    const pitch = hold * (-0.09 * bend + 0.08 * tip * sway + 0.025 * tip * down) + 0.13 * tip * settleCurl;

    const b = tail[i];
    if (i >= 4) b.q.premultiply(q(0, yaw)).multiply(q(pitch));
    else b.q.premultiply(q(0, 0.2 * hold * frac));

    tangent.copy(forward).applyQuaternion(b.q);
    const floor = 0.19 - 0.063 * curve(0.25, 0.98, frac);
    if (p.y + step * tangent.y < floor) {
      const dy = max(-1, min(1, (floor - p.y) / step));
      b.q.copy(q(-asin(dy), atan2(tangent.x, tangent.z), 0));
      tangent.copy(forward).applyQuaternion(b.q);
    }
    b.p.copy(p);
    p.addScaledVector(tangent, step);
  }
}

export function scratch(cat, u) {
  if (!Number.isFinite(u)) throw new RangeError('Expected finite normalized time u, got ' + u);
  pose(cat, 0);
  resetScratch(cat);
  const t = clamp01(u);
  if (t <= 0 || t >= 1) return;

  const { hips, lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;
  const frame = t * (scratchFrames - 1);
  const rhythm = scratchRhythm(frame);
  const { earPush } = rhythm;

  const shift = span(t, 0.025, 0.175, 0.81, 0.97);
  const brace = span(t, 0.085, 0.265, 0.72, 0.905);
  const headLean = span(t, 0.045, 0.235, 0.74, 0.955);
  const bliss = span(t, 0.24, 0.37, 0.66, 0.83);
  const breath = sin(tau * 1.5 * t) * span(t, 0, 0.12, 0.88, 1);

  const leanX = 0.058 * shift + 0.012 * brace;
  const hipRoll = -0.055 * shift - 0.025 * brace;
  const hipShift = v(0.75 * leanX, -0.01 * brace + 0.004 * breath, -0.018 * brace);

  hips.p.add(hipShift);
  hips.q.premultiply(q(0.03 * brace, -0.045 * shift, hipRoll));

  lumbar.p.add(v(0.85 * leanX, -0.014 * brace + 0.007 * breath, -0.014 * brace));
  lumbar.q.premultiply(q(0.04 * brace, -0.03 * shift, -0.05 * shift));

  const ribsDy = -0.02 * brace + 0.01 * breath;
  ribs.p.add(v(0.95 * leanX, ribsDy, -0.01 * brace));
  ribs.q.premultiply(q(0.045 * brace, 0.02 * shift, -0.045 * shift));

  const chestDy = -0.025 * brace + 0.008 * breath;
  const chestDz = -0.012 * brace;
  chest.p.add(v(leanX, chestDy, chestDz));
  chest.q.premultiply(q(0.05 * brace, 0.055 * shift, -0.04 * shift));

  for (const leg of legs) braceForeleg(leg, leanX, chestDy, chestDz, -0.04 * shift);
  braceFarHind(legs[1], hipShift.x * 0.65, hipShift.y * 0.5, hipShift.z * 0.5, hipRoll * 0.5);

  // Steady head tilt toward EarR; neck shares most roll to clear the collar.
  const headRoll = 0.29 * headLean + 0.032 * bliss + 0.021 * earPush;
  const headPitch = 0.014 * headLean + 0.010 * bliss + 0.011 * earPush;
  const headYaw = 0.105 * headLean + 0.024 * bliss;

  neck.p.add(v(leanX * 0.88 - 0.018 * headLean, chestDy - 0.034 * headLean, chestDz - 0.014 * headLean));
  neck.q
    .premultiply(q(0, 0.52 * headYaw))
    .multiply(q(0.42 * headPitch, 0, 0.86 * headRoll));

  head.p.add(
    v(
      leanX * 0.78 - 0.044 * headLean + 0.006 * earPush,
      chestDy - 0.026 * headLean - 0.005 * bliss - 0.008 * earPush,
      chestDz - 0.026 * headLean,
    ),
  );
  head.q.premultiply(q(0, headYaw)).multiply(q(headPitch, 0, headRoll));

  const slide = -0.11 * headLean;
  bell.p
    .copy(bell.position)
    .applyQuaternion(q(0, slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q
    .copy(neck.q)
    .multiply(bell.quaternion)
    .multiply(q(-0.045 * headLean, slide, -0.15 * headRoll));

  // Near ear: pre-tickle twitch, coupled stroke deflection, post-scratch flick.
  const preTwitch = pulse(t, 0.02, 0.068) - 0.38 * pulse(t, 0.058, 0.105);
  const postFlick =
    pulse(t, 0.735, 0.778) - 0.46 * pulse(t, 0.768, 0.815) + 0.18 * pulse(t, 0.808, 0.848);

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    let foldX = -0.055 * headLean - 0.045 * bliss;
    let foldY = s * (0.038 * headLean + 0.028 * bliss);
    let foldZ = -s * (0.065 * headLean + 0.045 * bliss);
    if (i === 0) {
      const push = 0.28 * earPush + 0.06 * bliss;
      foldX += -0.14 * preTwitch - 0.21 * postFlick - 0.18 * push;
      foldY += -0.16 * preTwitch - 0.21 * postFlick - 0.18 * push;
      foldZ += 0.20 * preTwitch + 0.28 * postFlick + 0.44 * push;
    }
    ear.q.copy(head.q).multiply(ear.quaternion).multiply(q(foldX, foldY, foldZ));

    const relax = 0.055 * headLean + 0.038 * bliss + (i === 0 ? 0.032 * earPush : 0);
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * relax * (1 - 0.22 * j), -s * (0.042 * headLean + 0.028 * bliss)));
    }
  }

  // Softened eyes during the scratch and a calm settling blink on return.
  const soften = 0.62 * span(t, 0.12, 0.30, 0.68, 0.84) + 0.15 * bliss;
  for (let i = 0; i < 2; i++) {
    const ti = t - 0.004 * i;
    const blink = span(ti, 0.86, 0.892, 0.906, 0.948);
    const cozy = i === 0 ? 0.06 * bliss : 0;
    const close = min(1, mix(min(0.84, soften + cozy), 1, blink));
    lids(cat, i, close, -0.012 * headLean, -0.014 * headLean);
    cat.gaze[i].clampLength(0, 0.071);
  }

  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 0.92, 0.75 * headLean + 0.25 * bliss);

  nearHind(cat, legs[0], frame, ears[0], rhythm, hipShift);
  balanceTail(tail, t, hipShift, rhythm);
  syncBones(cat);
}
