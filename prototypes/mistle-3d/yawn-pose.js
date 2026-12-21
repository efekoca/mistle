import { lids } from './affection.js';
import { fps, pose, syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, q, rad, v } from './shape.js';

export const yawnFrames = 126;
const span = (t, a, b, c, d) => curve(a, b, t) * (1 - curve(c, d, t));

// Keep the base on the floor. The curl reaches the tip just after
// the chin peaks, and unwinds last as the kitten lets its breath out.
function curlTail(tail, time, scale) {
  const tangent = v();
  for (let i = 6; i <= tailCount; i++) {
    const u = i / tailCount;
    const t = time - 0.19 * u;
    const curl = scale * span(t, 0.22, 0.91, 1.08, 1.91);
    const bend = curve(0.3, 0.81, u);
    const tip = curve(0.62, 1, u);
    const bone = tail[i];
    bone.q.premultiply(q(0, -0.046 * bend * curl)).multiply(q(-(0.09 * bend + 0.055 * tip) * curl));
    if (i < tailCount) {
      tangent.set(0, 0, 1).applyQuaternion(bone.q);
      tail[i + 1].p.copy(bone.p).addScaledVector(tangent, tailLength / tailCount);
    }
  }
}

function soften(cat, time, calm, dip, lift, sigh) {
  const { head, ears } = cat.joint;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = time - 0.012 * i;
    // Narrow into the existing drowsy shape, then keep the eyes softly
    // shut through the release. The gaze returns with the last bit of lift.
    const close = 0.43 * span(t, 0, 0.25, 1.84, 2.08) + 0.57 * span(t, 0.19, 0.65, 1.73, 1.98);
    lids(cat, i, close, -0.014 * (dip + lift), 0.01 * lift - 0.023 * dip);

    const relax = 0.18 * span(t, 0.02, 0.24, 1.73, 2.05) + 0.82 * span(t, 0.23, 0.75, 1.42, 1.84);
    const fold = (i ? 13 : 16) * rad * (1 - 0.35 * calm) * relax;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-0.26 * fold, s * 0.24 * fold, -s * fold));
    for (const [j, whisker] of cat.whiskers[i].entries()) {
      const fan = (0.069 * lift + 0.025 * sigh) * (1 - 0.22 * j);
      const rise = 0.037 * lift - 0.026 * dip - 0.03 * sigh;
      whisker.quaternion.multiply(q(0, -s * fan, s * rise));
    }
  }
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 0.64, span(time, 1.77, 1.9, 1.9, 2.1));
}

function breathe(cat, t, calm) {
  const { lumbar, ribs, chest, neck, head, bell, tail } = cat.joint;
  const scale = mix(1, 7 / 12, calm);
  const dip = scale * span(t, 0, 0.22, 0.22, 0.51);
  const sigh = scale * span(t, 1.51, 1.8, 1.8, 2.1);
  // The ribs lead the chin. Leave the haunches and both sleeves planted
  // as the chest rises between the shoulders and rocks back a little.
  const inhale = 0.7 * span(t, 0.14, 0.72, 1.29, 1.79) + 0.3 * span(t, 0.22, 0.87, 0.87, 1.74);
  const breath = scale * inhale - 0.36 * dip - 0.23 * (1 - calm) * sigh;
  lumbar.p.y += 0.009 * breath;
  ribs.p.add(v(0, 0.023 * breath, -0.009 * breath));
  ribs.q.multiply(q(-2 * rad * breath));
  chest.p.add(v(0, 0.033 * breath, -0.023 * breath));
  chest.q.multiply(q(-4 * rad * breath));

  // A quick lift eases into the last few degrees. Let a little air out
  // across the crest so neither head nor jaw freezes at full extension.
  const lift = scale * (0.82 * span(t, 0.21, 0.68, 1.39, 1.8) + 0.18 * span(t, 0.33, 0.92, 0.92, 1.75));
  const turn = scale * span(t, 0.08, 0.85, 1.36, 2.05);
  const nod = 3 * dip - 12 * lift + 2 * (1 - calm) * sigh;
  head.p.add(v(-0.012 * turn, 0.035 * breath - 0.0028 * nod, -0.028 * breath + 0.003 * nod));
  const tilt = 0.04 * turn - 0.033 * dip - 0.038 * (1 - calm) * sigh;
  head.q.premultiply(q(0, -8 * rad * turn)).multiply(q(rad * nod, 0, tilt));
  neck.p.add(v(-0.006 * turn, 0.027 * breath, -0.027 * breath));
  const pitch = -4 * rad * breath * (1 - calm);
  neck.q.premultiply(q(0, -0.032 * turn)).multiply(q(pitch));

  // The bail follows the strap exactly. Only the hanging weight lags,
  // with no change to its world orientation in reduced motion.
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  const swing = (1 - calm) * (span(t, 0.29, 1.02, 1.02, 1.49) - 0.68 * span(t, 1.49, 1.86, 1.86, 2.1));
  bell.q.multiply(q(pitch - 0.028 * Math.abs(swing), 0, 0.064 * swing));
  curlTail(tail, t, 1 - 0.65 * calm);
  soften(cat, t, calm, dip, lift, sigh);
}

export function yawnPose(cat, frame, calm = 0) {
  pose(cat, 0);
  const f = Math.max(0, Math.min(yawnFrames, frame));
  const t = f / fps;
  // Preserve the seated pose exactly at both ends, including the ear sockets.
  if (f > 0 && f < yawnFrames) breathe(cat, t, calm);
  const open = 0.7 * curve(0.24, 0.73, t) + 0.3 * curve(0.39, 0.92, t);
  const release = 0.17 * curve(0.92, 1.56, t) + 0.83 * curve(1.3, 1.77, t);
  syncBones(cat);
  return (1 - 0.15 * calm) * open * (1 - release);
}
