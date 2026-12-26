// Kiri purrs. The app plays these along with the breaths in the recording: petted in its seat, two
// breaths a loop, and curled up asleep, one breath that begins and ends with empty lungs.
import { affectionPose } from './affection.js';
import { asleepAt, curlPose } from './curl-pose.js';
import { fill } from './desktop-idle.js';
import { syncBones, tailCount, tailLength } from './motion.js';
import { curve, pi, q, v } from './shape.js';

export const purrTracks = { purr: 73, purrAsleep: 41 };

// The lungs of a loop: this share of a breath goes in, the rest out.
export const inhale = 0.4375;
export const lungs = (u) => (u < inhale ? 0.5 - 0.5 * Math.cos((pi * u) / inhale) : 0.5 + 0.5 * Math.cos((pi * (u - inhale)) / (1 - inhale)));

// A purr takes two breaths in the time of a plain one, so a deeper one would heave. It rises as
// far, and the whole trunk swells with it instead of the shoulders alone.
const seated = { hips: 0.015, lumbar: 0.045, ribs: 0.045, chest: 0.04 };
const curled = { hips: 0.03, lumbar: 0.022, ribs: 0.02 };

function swell(cat, sizes, air) {
  syncBones(cat, new Map(Object.entries(sizes).map(([name, size]) => [cat.joint[name], 1 + size * air])));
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
    b.q.premultiply(q(0, 0.29 * bend * tip)).multiply(q(-0.17 * bend * tip));
    if (i < tailCount) tail[i + 1].p.copy(b.p).add(link.set(0, 0, tailLength / tailCount).applyQuaternion(b.q));
  }
}

function petted(cat, u) {
  affectionPose(cat, { pet: 1, side: -0.4 });
  // It pushes the crown up into the hand with one breath and leans its cheek with the next one.
  const first = u < 0.5;
  const air = lungs((2 * u) % 1);
  fill(cat, 2 * air);
  nod(cat, (first ? -0.026 : -0.012) * air, (first ? 0.014 : 0.046) * air);
  sway(cat.joint.tail, first ? air : -air);
  swell(cat, seated, air);
}

function asleep(cat, u) {
  const air = lungs(u);
  curlPose(cat, asleepAt, { nesting: true, restTime: 281 + 192 * u });
  // The belly stays on the ground.
  cat.joint.hips.p.y += 0.008 * air;
  swell(cat, curled, air);
}

export function desktopPurr(cat, id, u) {
  (id === 'purr' ? petted : asleep)(cat, u);
}
