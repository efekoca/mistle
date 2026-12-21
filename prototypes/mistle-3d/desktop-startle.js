import { lids } from './affection.js';
import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mix, q, tau, v } from './shape.js';

const forward = v(0, 0, 1);
const clamp01 = (t) => (t <= 0 ? 0 : t >= 1 ? 1 : t);
const span = (t, a, b, c, d) => curve(a, b, t) * (1 - curve(c, d, t));

// Keep both front wrists and paws fixed on the floor while the shoulders
// follow the recoiling and settling chest in the seated elbow bend plane.
function braceForeleg({ shoulder, elbow, wrist }, dy, dz) {
  shoulder.p.y += dy;
  shoulder.p.z += dz;
  const reach = wrist.p.clone().sub(shoulder.p);
  const length = reach.length();
  const along = (upperLength ** 2 - foreLength ** 2 + length ** 2) / (2 * length);
  const bend = Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2));
  const back = v(0, -reach.z, reach.y).normalize();
  elbow.p
    .copy(shoulder.p)
    .addScaledVector(reach, along / length)
    .addScaledVector(back, bend);
  shoulder.q.setFromUnitVectors(forward, reach.subVectors(elbow.p, shoulder.p).normalize());
  elbow.q.setFromUnitVectors(forward, reach.subVectors(wrist.p, elbow.p).normalize());
  wrist.q.copy(elbow.q);
}

// Keep the grounded base rings on the floor and send a delayed startle wave
// out to the plume tip, preserving exact segment lengths along the chain.
function reactTail(tail, t, reduced) {
  const step = tailLength / tailCount;
  const tangent = v();
  for (let i = 6; i <= tailCount; i++) {
    const u = i / tailCount;
    const bone = tail[i];
    const bend = curve(0.31, 0.84, u);
    const tip = curve(0.52, 1, u);
    if (reduced) {
      const tt = t - 0.11 * (u - 0.3);
      const flare = 0.82 * span(tt, 0.05, 0.28, 0.44, 0.86) + 0.18 * span(tt, 0.1, 0.33, 0.33, 0.66);
      const yaw = (0.075 * bend + 0.065 * tip) * flare;
      const pitch = (0.1 * bend + 0.075 * tip) * flare;
      bone.q.premultiply(q(0, yaw)).multiply(q(pitch));
    } else {
      const tt = t - 0.13 * (u - 0.3);
      const flare = 0.84 * span(tt, 0.04, 0.22, 0.38, 0.7) + 0.16 * span(tt, 0.08, 0.26, 0.26, 0.52);
      const whip =
        span(tt, 0.07, 0.23, 0.23, 0.42) -
        0.5 * span(tt, 0.33, 0.48, 0.48, 0.68) +
        0.18 * span(tt, 0.58, 0.7, 0.7, 0.87);
      const yaw = 0.16 * bend * flare + 0.17 * tip * whip;
      const pitch = 0.18 * bend * flare + (0.17 * bend + 0.19 * tip) * whip;
      bone.q.premultiply(q(0, yaw)).multiply(q(pitch));
    }
    if (i < tailCount) {
      tangent.copy(forward).applyQuaternion(bone.q);
      tail[i + 1].p.copy(bone.p).addScaledVector(tangent, step);
    }
  }
}

// 920 ms normal startle: crisp reflex flinch and alert recoil toward the
// approaching snowball, soft settle, delayed airplane ears and bristled tail,
// brief calming blink, and smooth return to canonical sit.
function applyNormal(cat, t) {
  const { lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;

  const flinch = span(t, 0, 0.085, 0.085, 0.2);
  const recoil = 0.86 * span(t, 0.03, 0.17, 0.46, 0.88) + 0.14 * span(t, 0.05, 0.2, 0.2, 0.46);
  const spring = span(t, 0.06, 0.195, 0.195, 0.34);
  const settle = span(t, 0.26, 0.37, 0.37, 0.57);
  const relief = span(t, 0.64, 0.78, 0.78, 0.98);

  const alert = span(t, 0.015, 0.155, 0.56, 0.92);
  const chinLift = span(t, 0.05, 0.175, 0.175, 0.35);
  const peerDown = span(t, 0.22, 0.35, 0.53, 0.86);

  lumbar.p.y += -0.014 * flinch + 0.011 * spring - 0.016 * settle - 0.006 * recoil;
  lumbar.p.z += -0.028 * recoil - 0.01 * spring;
  lumbar.q.multiply(q(0.05 * flinch - 0.06 * recoil - 0.035 * spring + 0.04 * settle));

  ribs.p.y += -0.028 * flinch + 0.018 * spring - 0.032 * settle - 0.01 * recoil + 0.004 * relief;
  ribs.p.z += -0.06 * recoil - 0.02 * spring;
  ribs.q.multiply(q(0.085 * flinch - 0.095 * recoil - 0.055 * spring + 0.068 * settle));

  const chestDy = -0.04 * flinch + 0.022 * spring - 0.045 * settle - 0.014 * recoil + 0.007 * relief;
  const chestDz = -0.088 * recoil - 0.026 * spring;
  chest.p.y += chestDy;
  chest.p.z += chestDz;
  chest.q.multiply(q(0.11 * flinch - 0.12 * recoil - 0.068 * spring + 0.088 * settle));

  const shDy = -0.036 * flinch + 0.014 * spring - 0.042 * settle - 0.012 * recoil + 0.005 * relief;
  const shDz = -0.072 * recoil - 0.02 * spring;
  for (const leg of legs) braceForeleg(leg, shDy, shDz);

  const headYaw = 0.23 * alert + 0.035 * peerDown;
  const headPitch = 0.055 * flinch - 0.105 * chinLift + 0.125 * peerDown + 0.04 * settle;
  const headRoll = 0.125 * recoil + 0.055 * spring - 0.035 * settle;

  head.p.x += -0.02 * recoil;
  head.p.y += -0.04 * flinch + 0.034 * spring - 0.048 * settle - 0.008 * recoil + 0.008 * relief;
  head.p.z += -0.105 * recoil - 0.028 * spring + 0.014 * peerDown;
  head.q.premultiply(q(0, headYaw)).multiply(q(headPitch, 0, headRoll));

  // Keep the neck centered beneath the skull and share most of the head roll
  // so the collar band moves cleanly with the cheek without pinching it.
  neck.p.x += -0.017 * recoil;
  neck.p.y += -0.048 * flinch + 0.024 * spring - 0.056 * settle - 0.016 * recoil - 0.012 * peerDown + 0.006 * relief;
  neck.p.z += -0.098 * recoil - 0.025 * spring + 0.008 * peerDown;
  neck.q
    .premultiply(q(0, 0.18 * headYaw))
    .multiply(q(0.14 * headPitch, 0, 0.84 * headRoll));

  // Keep the bail threaded to the collar and swing the bell outward away from the bib.
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  const bellOut =
    0.2 * span(t, 0.06, 0.19, 0.19, 0.34) +
    0.16 * span(t, 0.27, 0.38, 0.38, 0.56) +
    0.045 * span(t, 0.48, 0.58, 0.58, 0.76);
  const bellSwing =
    0.18 * Math.sin(tau * 2.1 * Math.max(0, t - 0.05)) * span(t, 0.05, 0.16, 0.32, 0.72);
  bell.q.copy(neck.q).multiply(bell.quaternion).multiply(q(-bellOut, 0, bellSwing));

  const baseSmile = cat.mouth.morphTargetInfluences[0];
  const startledMouth = span(t, 0.02, 0.12, 0.56, 0.78);
  const reliefSmile = 0.12 * span(t, 0.7, 0.81, 0.83, 0.97);
  cat.mouth.morphTargetInfluences[0] = Math.min(1, mix(baseSmile, 0, startledMouth) + reliefSmile);

  const gazeWatch = span(t, 0.01, 0.09, 0.56, 0.9);
  const gazeX = 0.036 * gazeWatch + 0.01 * span(t, 0.03, 0.14, 0.14, 0.29);
  const gazeY =
    0.013 * span(t, 0.02, 0.1, 0.1, 0.22) - 0.025 * span(t, 0.12, 0.28, 0.54, 0.86);

  const whiskerFlare = span(t, 0.02, 0.13, 0.44, 0.84);
  const whiskerSnap = span(t, 0.05, 0.16, 0.16, 0.3);

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const te = t - 0.045 - 0.014 * i;
    const rake = span(te, 0.04, 0.18, 0.41, 0.65) + 0.2 * span(te, 0.08, 0.2, 0.2, 0.34);
    const perk = 0.135 * span(te, 0.52, 0.67, 0.7, 0.9);
    const flick =
      i === 0
        ? 0.105 * (span(t, 0.73, 0.79, 0.79, 0.86) - 0.36 * span(t, 0.83, 0.88, 0.88, 0.96))
        : 0;
    const fold = 0.3 * rake - perk + flick;

    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-fold, s * 0.92 * fold, -s * 0.95 * fold));

    for (const [j, w] of cat.whiskers[i].entries()) {
      const fan = (0.082 * whiskerFlare + 0.042 * whiskerSnap) * (1 - 0.18 * j);
      const lift = 0.05 * whiskerFlare - 0.032 * settle;
      w.quaternion.multiply(q(0, s * fan, s * lift));
    }

    const tb = t - 0.008 * i;
    const close = span(tb, 0.61, 0.69, 0.72, 0.83);
    lids(cat, i, close, gazeX, gazeY);
    cat.gaze[i].clampLength(0, 0.071);
  }

  reactTail(tail, t, false);
}

// 760 ms reduced-motion startle: gentle seated alert lean, soft delayed ears
// and tail, and calm eyes without abrupt gaze snaps or full blink flashes.
function applyReduced(cat, t) {
  const { lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;

  const alert = 0.86 * span(t, 0, 0.2, 0.5, 0.95) + 0.14 * span(t, 0.05, 0.25, 0.25, 0.62);
  const recoil = 0.82 * span(t, 0.02, 0.24, 0.44, 0.92) + 0.18 * span(t, 0.06, 0.28, 0.28, 0.62);
  const glanceDown = span(t, 0.14, 0.35, 0.54, 0.92);

  lumbar.p.y += 0.003 * recoil;
  lumbar.p.z += -0.011 * recoil;
  lumbar.q.multiply(q(-0.02 * recoil));

  ribs.p.y += 0.006 * recoil;
  ribs.p.z += -0.022 * recoil;
  ribs.q.multiply(q(-0.032 * recoil));

  chest.p.y += 0.008 * recoil;
  chest.p.z += -0.034 * recoil;
  chest.q.multiply(q(-0.045 * recoil));

  for (const leg of legs) braceForeleg(leg, 0.005 * recoil, -0.028 * recoil);

  const headYaw = 0.095 * alert;
  const headPitch = -0.024 * recoil + 0.048 * glanceDown;
  const headRoll = 0.042 * recoil;

  head.p.x += -0.007 * recoil;
  head.p.y += 0.012 * recoil;
  head.p.z += -0.038 * recoil + 0.005 * glanceDown;
  head.q.premultiply(q(0, headYaw)).multiply(q(headPitch, 0, headRoll));

  neck.p.x += -0.006 * recoil;
  neck.p.y += 0.008 * recoil - 0.004 * glanceDown;
  neck.p.z += -0.035 * recoil + 0.003 * glanceDown;
  neck.q
    .premultiply(q(0, 0.18 * headYaw))
    .multiply(q(0.14 * headPitch, 0, 0.84 * headRoll));

  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(bell.quaternion).multiply(q(-0.035 * recoil, 0, 0.015 * recoil));

  const baseSmile = cat.mouth.morphTargetInfluences[0];
  cat.mouth.morphTargetInfluences[0] = mix(baseSmile, 0.13, 0.75 * alert);

  const gazeX = 0.015 * alert;
  const gazeY = -0.01 * glanceDown;

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const te = t - 0.055 - 0.012 * i;
    const fold = 0.105 * (0.82 * span(te, 0.04, 0.26, 0.44, 0.88) + 0.18 * span(te, 0.08, 0.3, 0.3, 0.64));

    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-fold, s * 0.9 * fold, -s * 0.9 * fold));

    for (const [j, w] of cat.whiskers[i].entries()) {
      const fan = 0.025 * alert * (1 - 0.18 * j);
      w.quaternion.multiply(q(0, s * fan, s * 0.016 * alert));
    }

    // Soft calming lid ease during recovery (stays in drowsy range, no blink flash).
    const close = 0.34 * span(t - 0.01 * i, 0.5, 0.72, 0.76, 0.96);
    lids(cat, i, close, gazeX, gazeY);
    cat.gaze[i].clampLength(0, 0.071);
  }

  reactTail(tail, t, true);
}

export function desktopStartle(cat, u, reduced = false) {
  if (!Number.isFinite(u)) throw new RangeError('Expected finite normalized time u, got ' + u);
  pose(cat, 0);
  const t = clamp01(u);
  if (t <= 0 || t >= 1) return;
  if (reduced) applyReduced(cat, t);
  else applyNormal(cat, t);
  syncBones(cat);
}
