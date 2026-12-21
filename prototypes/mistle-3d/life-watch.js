import { lids } from './affection.js';
import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mix, pi, q, rad, tau, v } from './shape.js';

export const watchSeconds = 5.2;
export const watchFrames = 157;

const forward = v(0, 0, 1);
const sideView = v(Math.sin(-63 * rad), 0, Math.cos(-63 * rad));

const clamp01 = (t) => (t <= 0 ? 0 : t >= 1 ? 1 : t);
const span = (t, a, b, c, d) => curve(a, b, t) * (1 - curve(c, d, t));
const pulse = (t, a, b) => Math.sin(pi * curve(a, b, t));

// Rotate a model-space bone about its own origin and carry every downstream
// bone rigidly with it, preserving all inter-joint link lengths exactly.
function pivot(bone, children, pitch, yaw = 0, roll = 0, rise = 0) {
  if (!pitch && !yaw && !roll && !rise) return;
  const before = bone.q.clone().invert();
  if (yaw) bone.q.premultiply(q(0, yaw));
  if (pitch || roll) bone.q.multiply(q(pitch, 0, roll));
  const delta = bone.q.clone().multiply(before);
  for (const child of children) {
    child.p.sub(bone.p).applyQuaternion(delta).add(bone.p);
    child.p.y += rise;
    child.q.premultiply(delta);
  }
  bone.p.y += rise;
}

// Keep both front wrists and paws fixed in real seated floor contact while
// each shoulder tracks the shifting chest in the natural elbow bend plane.
function braceForeleg({ shoulder, elbow, wrist }, shTarget) {
  shoulder.p.copy(shTarget);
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

// Leave the grounded base rings undisturbed and send a quiet, intrigued
// ripple out to the upright tail tip with exact constant segment lengths.
function rippleTail(tail, t) {
  const step = tailLength / tailCount;
  const tangent = v();
  for (let i = 7; i <= tailCount; i++) {
    const along = i / tailCount;
    const u = t - 0.055 * (along - 0.35);
    const tip = curve(0.45, 1, along);
    const fineTip = curve(0.62, 1, along);
    const sway =
      0.155 * span(u, 0.25, 0.44, 0.56, 0.78) -
      0.125 * span(u, 0.5, 0.65, 0.67, 0.86) +
      0.045 * span(u, 0.72, 0.83, 0.84, 0.96);
    const flick =
      0.092 * pulse(u, 0.47, 0.66) -
      0.058 * pulse(u, 0.63, 0.81);
    const bend = q().setFromAxisAngle(sideView, tip * sway + fineTip * flick);
    const curl = tip * (0.072 * span(u, 0.28, 0.47, 0.63, 0.89) - 0.048 * pulse(u, 0.55, 0.76));
    const bone = tail[i];
    bone.q.premultiply(bend).multiply(q(curl));
    if (i < tailCount) {
      tangent.copy(forward).applyQuaternion(bone.q);
      const nextY = bone.p.y + step * tangent.y;
      const floor = 0.19 - 0.063 * curve(0.25, 0.98, along);
      if (nextY < floor) {
        const dy = Math.max(-1, Math.min(1, (floor - bone.p.y) / step));
        const clamped = v(tangent.x, dy, tangent.z).normalize();
        bone.q.premultiply(q().setFromUnitVectors(tangent, clamped));
        tangent.copy(clamped);
      }
      tail[i + 1].p.copy(bone.p).addScaledVector(tangent, step);
    }
  }
}

function applyWatch(cat, t) {
  const { lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;

  // Record rest chest, shoulder, and head orientation so scapular glide stays
  // grounded and eye gaze projects onto the exact solved 3D head basis.
  const restChestP = chest.p.clone();
  const restChestQ = chest.q.clone();
  const restHeadQ = head.q.clone();
  const restShoulders = legs.map(({ shoulder }) => shoulder.p.clone());

  // Five overlapping beats tracking one imaginary point P(t) across 5.2 s (157 frames):
  // 1. Near ear catches a soft sound and swivels forward (0.015 .. 0.11).
  // 2. Eyes glide up-left onto P1 slightly ahead of the head (0.065 .. 0.175).
  // 3. Head, neck, and chest follow P1 with soft staggered lag and a curious tilt (0.11 .. 0.435);
  //    during the fixed hold, the near ear and eyes share a small micro-focus on P1 (0.385 .. 0.515).
  // 4. The same point drifts gently across and slightly down to P2: eyes lead along
  //    the exact drift arc (0.495 .. 0.585), then head and chest follow softly to settle on P2.
  // 5. Gentle exhale, existing soft calming blink, and unhurried return to neutral (0.735 .. 0.985).
  const track = (a, d, r, drop) => (a - drop * d) * (1 - r);

  const eyeAcquire = curve(0.065, 0.175, t);
  const eyeDrift = curve(0.495, 0.585, t);
  const eyeRelease = curve(0.735, 0.805, t);

  const headAcquire = curve(0.11, 0.36, t);
  const headDrift = curve(0.545, 0.685, t);
  const headRelease = curve(0.735, 0.945, t);

  const neckAcquire = curve(0.13, 0.385, t);
  const neckDrift = curve(0.56, 0.7, t);
  const neckRelease = curve(0.745, 0.955, t);

  const spineAcquire = curve(0.155, 0.415, t);
  const spineDrift = curve(0.58, 0.72, t);
  const spineRelease = curve(0.75, 0.965, t);

  // Subtle ear/eye micro-focus during the steady hold on P1 (head stays still).
  const holdFocus = span(t, 0.4, 0.445, 0.46, 0.51);
  const holdFocusFar = span(t, 0.415, 0.46, 0.475, 0.52);

  const headYawAmt = track(headAcquire, headDrift, headRelease, 0.54);
  const headPitchAmt = track(headAcquire, headDrift, headRelease, 0.52);
  const neckYawAmt = track(neckAcquire, neckDrift, neckRelease, 0.54);
  const neckPitchAmt = track(neckAcquire, neckDrift, neckRelease, 0.52);
  const spineYawAmt = track(spineAcquire, spineDrift, spineRelease, 0.54);
  const spinePitchAmt = track(spineAcquire, spineDrift, spineRelease, 0.52);

  // One graceful curious tilt toward P1 that settles before the hold focus,
  // softens toward P2, and unwinds cleanly without opposite-side counter-tilt.
  const headTilt =
    (curve(0.22, 0.405, t) - 0.76 * curve(0.565, 0.715, t)) *
    (1 - curve(0.74, 0.935, t));

  // Calm exhale and subtle nod aligned with the closing blink.
  const spineExhale = span(t, 0.735, 0.82, 0.855, 0.975);
  const headSettleNod = span(t, 0.745, 0.815, 0.845, 0.955);

  // Quiet, continuous respiratory motion windowed smoothly to zero at both ends.
  const breathWindow = span(t, 0.04, 0.18, 0.84, 0.985);
  const breath = 0.0055 * Math.sin(tau * (1.35 * t - 0.06)) * breathWindow;

  // Articulated spine follow-through: pivot each link about its parent so
  // segment lengths stay rigid and the coat never inflates or stretches.
  const aboveLumbar = [ribs, chest, neck, bell, head, ...ears];
  const aboveRibs = [chest, neck, bell, head, ...ears];
  const aboveChest = [neck, bell, head, ...ears];
  const aboveNeck = [bell, head, ...ears];

  pivot(
    lumbar,
    aboveLumbar,
    -0.019 * spinePitchAmt + 0.005 * spineExhale,
    -0.02 * spineYawAmt,
    0,
    0.35 * breath,
  );
  pivot(
    ribs,
    aboveRibs,
    -0.033 * spinePitchAmt + 0.009 * spineExhale,
    -0.038 * spineYawAmt,
    0.01 * headTilt,
    0.65 * breath,
  );
  pivot(
    chest,
    aboveChest,
    -0.04 * spinePitchAmt + 0.01 * spineExhale,
    -0.052 * spineYawAmt,
    0.015 * headTilt,
    0.25 * breath,
  );

  // Let the scapulae glide softly with the lifted, pivoting ribcage while
  // preserving comfortable elbow bend over both planted front paws.
  const chestMove = chest.p.clone().sub(restChestP);
  const chestDeltaQ = chest.q.clone().multiply(restChestQ.invert());
  const shoulderTurn = q().slerp(chestDeltaQ, 0.36);
  for (const [k, leg] of legs.entries()) {
    const sh = restShoulders[k].clone().sub(restChestP).applyQuaternion(shoulderTurn).add(restChestP);
    sh.x += 0.55 * chestMove.x;
    sh.y += 0.25 * chestMove.y;
    sh.z += 0.55 * chestMove.z;
    braceForeleg(leg, sh);
  }

  // Keep neck pitch and roll moderate so the bib stays nestled neatly inside
  // the coat without bulging, while gliding the collar cleanly with the cheek.
  const neckYaw = -0.132 * neckYawAmt;
  const neckPitch = -0.078 * neckPitchAmt + 0.008 * spineExhale;
  const neckRoll = 0.122 * headTilt;
  pivot(neck, aboveNeck, neckPitch, neckYaw, neckRoll);

  // Keep the bell bail threaded on the moving collar while letting the
  // pendant settle subtly under gravity and outward clear of the bib.
  const bellSway =
    -0.75 * neckRoll +
    0.035 * pulse(t, 0.18, 0.44) -
    0.022 * pulse(t, 0.56, 0.78);
  const bellOut = 0.036 * spinePitchAmt + 0.018 * headTilt;
  bell.q.multiply(q(-bellOut, 0, bellSway));

  // Head completes the upward-left look onto P1, tracks softly across and down
  // to P2, then settles gently during the calming blink with zero collar roll.
  const headYaw = -0.158 * headYawAmt;
  const headPitch = -0.052 * headPitchAmt + 0.014 * headSettleNod;
  pivot(head, ears, headPitch, headYaw, 0);

  // True 3D single-point conjugate gaze: project the imaginary target direction
  // onto the actual solved head axes so both eyes lead the head slightly along
  // the exact path P1 -> P2 and stay locked on P1 even as the head tilts.
  const targetYaw = -0.55 * track(eyeAcquire, eyeDrift, headRelease, 0.54) - 0.074 * holdFocus;
  const targetPitch = -0.29 * track(eyeAcquire, eyeDrift, headRelease, 0.52) - 0.048 * holdFocus;
  const targetDir = forward
    .clone()
    .applyQuaternion(q(0, targetYaw).multiply(restHeadQ).multiply(q(targetPitch, 0, 0)));
  const headRight = v(1, 0, 0).applyQuaternion(head.q);
  const headUp = v(0, 1, 0).applyQuaternion(head.q);
  const gazeWeight = 1 - eyeRelease;
  const gazeX = 0.041 * Math.tanh(targetDir.dot(headRight) / 0.31) * gazeWeight;
  const gazeY = 0.029 * Math.tanh(targetDir.dot(headUp) / 0.24) * gazeWeight;

  // Attentive mouth slightly relaxes during focus, then softens into a small
  // content smile during the calming blink and return.
  const baseSmile = cat.mouth.morphTargetInfluences[0];
  const focus = span(t, 0.07, 0.19, 0.69, 0.79);
  const content = span(t, 0.73, 0.805, 0.855, 0.96);
  cat.mouth.morphTargetInfluences[0] = Math.min(1, mix(baseSmile, 0.13, 0.75 * focus) + 0.26 * content);

  // Asymmetric ear choreography:
  // EarR (near ear, s = -1) catches the sound first, fine-tunes during the P1
  // hold focus, then shares attention with EarL (far ear, s = +1) as P drifts to P2.
  const earRAlert = span(t, 0.015, 0.1, 0.68, 0.92);
  const earRCatch = span(t, 0.018, 0.088, 0.095, 0.23);
  const earLFollow = span(t, 0.125, 0.31, 0.7, 0.93);
  const earLDrift = span(t, 0.51, 0.615, 0.695, 0.84);
  const earRelax = span(t, 0.73, 0.795, 0.835, 0.955);

  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const perk = i === 0
      ? 0.205 * earRAlert + 0.105 * earRCatch + 0.078 * holdFocus - 0.052 * earLDrift
      : 0.102 * earLFollow + 0.045 * holdFocusFar + 0.112 * earLDrift;
    const soften = 0.068 * earRelax;

    // Positive pitch tips the pinna forward; -s * yaw swivels the cup forward;
    // +s * roll stands the ear upright against its resting outward splay.
    ear.q.multiply(
      q(
        0.82 * perk - 0.55 * soften,
        -s * (0.95 * perk - 0.5 * soften),
        s * (0.68 * perk - 0.85 * soften),
      ),
    );

    // Subtle forward whisker fan during attentive curiosity and hold focus.
    const whiskerFan =
      (0.042 * headYawAmt + 0.018 * headTilt + 0.014 * holdFocus) * (1 - 0.45 * earRelax);
    const whiskerLift = 0.022 * headPitchAmt + 0.012 * headTilt - 0.02 * earRelax;
    for (const [j, w] of cat.whiskers[i].entries()) {
      const weight = 1 - 0.22 * j;
      w.quaternion.multiply(q(0, -s * whiskerFan * weight, s * whiskerLift * weight));
    }

    // Soft calming blink during Beat 5 disengagement, with a subtle 20 ms eye stagger.
    const close = span(t - 0.004 * i, 0.745, 0.795, 0.815, 0.875);
    lids(cat, i, close, gazeX, gazeY);
  }

  rippleTail(tail, t);
}

// 5.2-second (157-frame) seated curiosity story: one ear catches a sound and
// turns forward, eyes glide up and to the side, head and chest follow with
// organic lag, Mistle tilts her head curiously and tracks an imaginary speck
// with a small second glance, then relaxes and returns gently to pose(cat, 0).
export function watch(cat, u) {
  if (!Number.isFinite(u)) throw new RangeError('Expected finite normalized time u, got ' + u);
  pose(cat, 0);
  const t = clamp01(u);
  if (t > 0 && t < 1) applyWatch(cat, t);
  syncBones(cat);
}
