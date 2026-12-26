// Kiri purrs. The app plays these along with the breaths in the recording: petted in its seat, two
// breaths a loop, and asleep, where a pose is how full the lungs are.
import { affectionPose } from './affection.js';
import { asleepAt, curlPose } from './curl-pose.js';
import { syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

export const purrTracks = { purr: 73, purrAsleep: 41 };

// The lungs of a loop: this share of a breath goes in, the rest out.
export const inhale = 0.4375;
export const lungs = (u) => (u < inhale ? 0.5 - 0.5 * Math.cos((pi * u) / inhale) : 0.5 + 0.5 * Math.cos((pi * (u - inhale)) / (1 - inhale)));

// Asleep the breath is this many times deeper than without a purr. It ends as empty as that. The
// belly takes the rest of it, so that the cheek stays on the paw and both ears in sight.
const deeper = 2.9;

function swell(cat, more) {
  const { hips, lumbar, ribs, chest, legs } = cat.joint;
  hips.p.y += 0.02 * more;
  lumbar.p.y += 0.032 * more;
  ribs.p.y += 0.007 * more;
  chest.p.y -= 0.004 * more;
  legs[0].haunch.p.y += 0.014 * more;
}

function fill(cat, air) {
  const { hips, lumbar, ribs, chest, neck, bell, head, ears, legs } = cat.joint;
  hips.p.y += 0.02 * air;
  lumbar.p.y += 0.07 * air;
  lumbar.p.z -= 0.024 * air;
  ribs.p.y += 0.112 * air;
  chest.p.y += 0.092 * air;
  chest.p.z += 0.038 * air;
  for (const { shoulder } of legs) shoulder.p.y += 0.03 * air;
  for (const b of [neck, bell, head, ...ears]) {
    b.p.y += 0.074 * air;
    b.p.z += 0.021 * air;
  }
}

// Turn the head on the neck and keep the ears in their sockets.
function nod(cat, pitch, roll) {
  const { head, ears } = cat.joint;
  const before = head.q.clone().invert();
  head.q.multiply(q(pitch, 0, roll));
  const delta = head.q.clone().multiply(before);
  for (const ear of ears) {
    ear.p.sub(head.p).applyQuaternion(delta).add(head.p);
    ear.q.premultiply(delta);
  }
}

function sway(tail, bend) {
  const first = 8;
  const link = v();
  for (let i = first; i <= tailCount; i++) {
    const tip = curve(0, 1, (i - first) / (tailCount - first));
    const b = tail[i];
    b.q.premultiply(q(0, 0.34 * bend * tip)).multiply(q(-0.2 * bend * tip));
    if (i < tailCount) tail[i + 1].p.copy(b.p).add(link.set(0, 0, tailLength / tailCount).applyQuaternion(b.q));
  }
}

function petted(cat, u) {
  affectionPose(cat, { pet: 1, side: -0.4 });
  const breath = (2 * u) % 1, first = u < 0.5;
  const air = lungs(breath);
  // It pushes the crown up into the hand with one breath and leans its cheek with the next one.
  fill(cat, air);
  nod(cat, (first ? -0.08 : -0.04) * air, (first ? 0.036 : 0.106) * air);
  sway(cat.joint.tail, Math.sin(tau * u));
  for (const [i, whiskers] of cat.whiskers.entries())
    for (const w of whiskers) w.quaternion.multiply(q(0, 0, (i ? 0.05 : -0.05) * air));
}

export function desktopPurr(cat, id, u) {
  if (id === 'purr') petted(cat, u);
  else {
    const air = mix(-1, 2 * deeper - 1, u);
    curlPose(cat, asleepAt, { nesting: true, lungs: Math.min(1, air) });
    swell(cat, Math.max(0, air - 1));
  }
  syncBones(cat);
}
