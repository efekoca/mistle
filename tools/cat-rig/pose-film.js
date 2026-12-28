// Poses in numbers: blended, key-framed, then solved on the joints.
import * as T from 'three';
import { lids } from './affection.js';
import { bend } from './desktop-turn.js';
import { desktopWalk } from './desktop-walk.js';
import { foreLength, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mix, pi, q, v } from './shape.js';

const forward = v(0, 0, 1);
const { cos, sin, max, min } = Math;
const padY = 0.1173;

// A pose in numbers, so that poses blend before the joints are solved. Paws are near, then far.
//   hip, chest  [height, along, pitch], pitch positive with the nose down
//   fore        [side, lift, along, toes, tuck of the elbow], toes positive when they point down
//   hind        [side, lift, along, toes, heel]
//   head        [side, up, along] from the chest, look its turn, eyes how far the pupils have wandered
//   sway        how far the hips are to one side
//   tail        pitch at five points along the plume, then its sweep at three
export const blend = (a, b, t) =>
  typeof a === 'number' ? mix(a, b, t)
    : Array.isArray(a) ? a.map((n, i) => blend(n, b[i], t))
      : Object.fromEntries(Object.keys(a).map((k) => [k, blend(a[k], b[k], t)]));
export const look = (...angles) => q(...angles).toArray();

const along = (samples, u) => {
  const x = u * (samples.length - 1), i = min(samples.length - 2, Math.floor(x));
  const at = (j) => samples[max(0, min(samples.length - 1, j))];
  const t = x - i, [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
  return b + 0.5 * t * (c - a + t * (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a)));
};

function limit(from, to, length) {
  const d = to.clone().sub(from);
  const over = d.length() / length;
  return over > 1 ? from.clone().addScaledVector(d, 1 / over) : to;
}

function place(bone, p, r) {
  bone.p.copy(p);
  bone.q.copy(r);
}

export function dress(cat, pose) {
  desktopWalk(cat, 'stand', 0);
  const { hips, lumbar, ribs, chest, neck, head, bell, legs, tail } = cat.joint;
  const [hipY, hipZ, hipPitch] = pose.hip;
  const [chestY, chestZ, chestPitch] = pose.chest;
  const pitch = -Math.atan2(chestY - hipY, chestZ - hipZ);
  const up = v(0, 1, 0).applyQuaternion(q(pitch));
  const at = (t, lift) => v((pose.sway ?? 0) * (1 - t), mix(hipY, chestY, t), mix(hipZ, chestZ, t)).addScaledVector(up, lift);
  place(hips, at(0, 0), q(hipPitch));
  place(lumbar, at(1 / 3, pose.arch), q(mix(pitch, hipPitch, 0.37)));
  place(ribs, at(2 / 3, pose.arch), q(mix(pitch, chestPitch, 0.4)));
  place(chest, at(1, 0), q(chestPitch));

  for (const [i, { s, shoulder, elbow, wrist, paw, haunch, knee, hock, foot }] of legs.entries()) {
    const [x, y, z, toes, tuck] = pose.fore[i];
    const trunk = q(mix(pitch, chestPitch, 0.3));
    paw.p.set(s * x, padY + y, z);
    paw.q.copy(q(toes, s * 0.04));
    const glide = 0.16 * (z - chestZ + 0.12);
    const base = v(s * 0.235, -0.055, -0.07 + glide).applyQuaternion(trunk).add(chest.p);
    const target = v(0, 0.0397, -0.099).applyQuaternion(paw.q).add(paw.p);
    const end = limit(base, target, 0.985 * (upperLength + foreLength));
    paw.p.add(end).sub(target);
    bend(shoulder, elbow, wrist, base, end, -s * tuck);
    wrist.q.copy(elbow.q);

    const [hx, hy, hz, hindToes, heelAngle] = pose.hind[i];
    foot.p.set(s * hx, padY + hy, hz);
    foot.q.copy(q(hindToes, s * 0.05));
    const hip = v(s * 0.275, -0.045, 0.02).applyQuaternion(q(hipPitch)).add(hips.p);
    const heel = v(0, sin(heelAngle), -cos(heelAngle)).multiplyScalar(0.47).add(foot.p);
    const thigh = knee.p.distanceTo(haunch.p), shin = hock.p.distanceTo(knee.p);
    const hockP = limit(hip, heel, 0.97 * (thigh + shin));
    foot.p.add(hockP).sub(heel);
    bend(haunch, knee, hock, hip, hockP);
    hock.q.setFromUnitVectors(forward, foot.p.clone().sub(hockP).normalize());
  }

  const before = head.q.clone().invert();
  const lean = q(0.4 * chestPitch);
  const turn = new T.Quaternion(...pose.look).normalize();
  place(head, v(...pose.head).applyQuaternion(lean).add(chest.p), turn);
  // The collar follows the head by two thirds, between the skull and the sternum.
  place(neck, v(0.35 * pose.head[0], pose.head[1] - 0.36, 0.5 * pose.head[2]).applyQuaternion(lean).add(chest.p),
    q(0.47 + 0.4 * chestPitch).slerp(turn.clone().multiply(q(0.45)), 0.68));
  face(cat, turn.clone().multiply(before), pose);
  bell.p.set(0, -0.026, 0.482).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(q(-0.62 + pose.bell[0], 0, pose.bell[1]));

  const root = v(0, 0.01, -0.36).applyQuaternion(hips.q).add(hips.p);
  for (const [i, b] of tail.entries()) {
    const u = i / tailCount;
    b.q.copy(q(-along(pose.tail.slice(0, 5), u), pi + along(pose.tail.slice(5), u)));
    b.p.copy(root);
    root.addScaledVector(forward.clone().applyQuaternion(b.q), tailLength / tailCount);
  }
  syncBones(cat);
}

// Ears back, eyes wide, no smile.
function face(cat, turn, { fright, flutter, squint = 0, eyes = [0, 0] }) {
  const { head, ears } = cat.joint;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const fold = 0.33 * fright + flutter;
    ear.p.set(s * 0.464, 0.276, -0.092).applyQuaternion(head.q).add(head.p);
    ear.q.premultiply(turn).multiply(q(-fold, s * 0.92 * fold, -s * 0.95 * fold));
    for (const [j, w] of cat.whiskers[i].entries()) w.quaternion.multiply(q(0, s * 0.11 * fright * (1 - 0.18 * j), s * 0.03 * fright));
    lids(cat, i, squint, 0.012 * fright + eyes[0], 0.004 * fright + eyes[1]);
    cat.gaze[i].clampLength(0, 0.071);
  }
  cat.mouth.morphTargetInfluences[0] *= 1 - fright;
}

// A cubic between two states of motion.
export function hermite(a, va, b, vb, t) {
  const t2 = t * t, t3 = t2 * t;
  return (2 * t3 - 3 * t2 + 1) * a + (t3 - 2 * t2 + t) * va + (3 * t2 - 2 * t3) * b + (t3 - t2) * vb;
}

// Monotone cubics through a list of [time, changed parts] keys. A planted paw stays planted between equal keys.
export function film(keys) {
  const poses = [];
  for (const [time, change] of keys) poses.push([time, { ...poses.at(-1)?.[1], ...change }]);
  const sample = (values, t) => {
    if (typeof values[0] !== 'number')
      return Array.isArray(values[0])
        ? values[0].map((_, i) => sample(values.map((v) => v[i]), t))
        : Object.fromEntries(Object.keys(values[0]).map((k) => [k, sample(values.map((v) => v[k]), t)]));
    const times = poses.map(([time]) => time);
    const last = times.length - 1;
    if (t <= times[0]) return values[0];
    if (t >= times[last]) return values[last];
    const i = times.findLastIndex((time) => time <= t);
    const slope = (j) => (values[j + 1] - values[j]) / (times[j + 1] - times[j]);
    const tangent = (j) => {
      if (!j || j === last) return 0;
      const [a, b] = [slope(j - 1), slope(j)];
      return a * b <= 0 ? 0 : (2 * a * b) / (a + b);
    };
    const h = times[i + 1] - times[i];
    return hermite(values[i], h * tangent(i), values[i + 1], h * tangent(i + 1), (t - times[i]) / h);
  };
  return (t) => sample(poses.map(([, pose]) => pose), t);
}
