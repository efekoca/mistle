import { lids } from './affection.js';
import { syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, q, rad, tau, v } from './shape.js';

const span = (u, a, b, c, d) => curve(a, b, u) * curve(d, c, u);
const sideView = v(Math.sin(-63 * rad), 0, Math.cos(-63 * rad));

// Move a parent without leaving its sockets behind. The bones are still
// in model space here, including the bell's offset on the lowered collar.
function tilt(bone, children, rise, pitch, yaw = 0, roll = 0) {
  const before = bone.q.clone().invert();
  bone.q.premultiply(q(0, yaw)).multiply(q(pitch, 0, roll));
  const delta = bone.q.clone().multiply(before);
  for (const child of children) {
    child.p.sub(bone.p).applyQuaternion(delta).add(bone.p);
    child.p.y += rise;
    child.q.premultiply(delta);
  }
  bone.p.y += rise;
}

function soften(cat, amount) {
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 1, amount);
  cat.joint.ears.forEach((ear, i) => {
    const s = i ? 1 : -1;
    ear.q.multiply(q(-0.07 * amount, s * 0.045 * amount, -s * 0.082 * amount));
    for (const w of cat.whiskers[i]) w.quaternion.multiply(q(0, 0, -s * 0.046 * amount));
  });
}

function closeEyes(cat, amount, base) {
  // The tucked pose already has heavy lids. Never reopen them to start a blink.
  const close = mix(base === 'loaf' ? 0.395 : 0, 1, amount);
  for (let i = 0; i < 2; i++) {
    if (base === 'loaf') cat.gaze[i].divideScalar(1 - 0.395);
    lids(cat, i, close, 0, 0);
  }
}

function blink(cat, u, base) {
  // Five consecutive closed samples cover a whole refresh even at 15 Hz.
  closeEyes(cat, span(u, 0, 0.2, 0.6, 1), base);
}

function slowBlink(cat, u, base) {
  const { head, ears } = cat.joint;
  const nod = span(u, 0.09, 0.5, 0.56, 1);
  closeEyes(cat, span(u, 0, 0.38, 0.59, 1), base);
  tilt(head, ears, -0.013 * nod, 0.057 * nod);
  soften(cat, 0.65 * nod);
}

function twitch(cat, u) {
  const flick = span(u, 0, 0.29, 0.31, 0.76) - 0.22 * span(u, 0.57, 0.77, 0.79, 1);
  cat.joint.ears[0].q.multiply(q(-0.15 * flick, -0.17 * flick, 0.18 * flick));
}

// How the body rises with the air in the lungs. A plain breath goes from -1 to 1.
export function fill(cat, air, lift = 0.009) {
  const { lumbar, ribs, chest, neck, bell, head, ears } = cat.joint;
  lumbar.p.y += 0.009 * air;
  ribs.p.y += 0.016 * air;
  chest.p.y += 0.012 * air;
  for (const b of [neck, bell, head, ...ears]) b.p.y += lift * air;
}

function breathe(cat, u, base) {
  fill(cat, Math.sin(tau * u + 0.16 * Math.sin(tau * u)), base === 'loaf' ? 0.005 : 0.009);
}

function lean(cat, u) {
  const { head, ears } = cat.joint;
  const press = span(u, 0, 0.36, 0.4, 1);
  tilt(head, ears, 0.013 * press, -0.025 * press, 0, 0.048 * press);
  soften(cat, 0.45 * press);
}

function sigh(cat, u, base, strength = 1) {
  const { lumbar, ribs, chest, head, ears, neck, bell } = cat.joint;
  const inhale = strength * span(u, 0, 0.29, 0.33, 0.83);
  const relax = strength * span(u, 0.23, 0.55, 0.66, 1);
  // The sleep loop starts near the top of a breath, so give it less rise.
  const breath = base === 'sleep' ? 0.5 * inhale - 0.89 * relax : inhale - 0.44 * relax;
  lumbar.p.y += 0.022 * breath;
  ribs.p.y += 0.042 * breath;
  chest.p.y += 0.03 * breath;
  if (base !== 'sleep') {
    const rise = 0.023 * breath;
    tilt(neck, [bell], rise * 0.7, -0.018 * breath);
    tilt(head, ears, rise, -0.064 * inhale + 0.072 * relax);
    closeEyes(cat, 0.84 * span(u, 0.18, 0.5, 0.62, 0.97), base);
  }
  // In the sleeping pose, the cheek stays on the paw through the exhale.
  soften(cat, relax);
}

// The scheduler chooses both direction and excursion. The pupils lead the
// head and settle back towards the centre as the muzzle catches up.
function glance(side) {
  return (cat, u, base) => {
    const { head, ears, neck, bell } = cat.joint;
    const turn = curve(0.14, 1, u);
    const look = curve(0, 0.42, u) - 0.39 * turn;
    const yaw = side * turn * (base === 'front' ? 0.33 : side < 0 ? 0.385 : 0.235);
    tilt(neck, [bell], 0.006 * turn, -0.012 * turn, 0.2 * yaw);
    tilt(head, ears, 0.013 * turn, -0.079 * turn, yaw, -0.055 * side * turn);
    const listening = ears[side < 0 ? 0 : 1];
    listening.q.multiply(q(0.035 * look, side * 0.108 * look));
    for (const eye of cat.gaze) {
      eye.x += side * 0.042 * look;
      eye.y += 0.019 * look;
    }
  };
}

function swish(cat, u, base, strength = 1) {
  const { tail } = cat.joint;
  const stalking = base === 'stalk';
  const first = stalking ? 13 : 7;
  for (let i = first; i < tail.length; i++) {
    const b = tail[i], next = tail[i + 1];
    const along = (i - first) / (tail.length - 1 - first);
    const t = (u - 0.15 * along) / 0.85;
    const curl = curve(-0.08, 0.76, along);
    const flick = strength * (span(t, 0, 0.32, 0.34, 0.77) - 0.3 * span(t, 0.51, 0.77, 0.8, 1));
    // An upright tip needs a bend, not just a spin about its own axis.
    const bend = stalking ? q(0.39 * curl * flick) :
      base === 'front' ? q(0, 0, 0.49 * curl * flick) :
        q().setFromAxisAngle(sideView, 0.39 * curl * flick);
    b.q.premultiply(bend);
    if (next) next.p.set(0, 0, tailLength / tailCount).applyQuaternion(b.q).add(b.p);
  }
}

const quiet = (action) => (cat, u, base) => action(cat, u, base, 0.5);

// [supporting pose, sample count, local action]. Glances are excursions
// from neutral. All the other actions start and end at their support pose.
export const reactions = {
  blink: ['rest', 11, blink], slowBlink: ['rest', 33, slowBlink],
  twitch: ['rest', 13, twitch], swish: ['rest', 37, swish],
  lookLeft: ['rest', 21, glance(-1)], lookRight: ['rest', 21, glance(1)],
  sitSigh: ['rest', 49, sigh],
  frontBlink: ['front', 11, blink], frontSlow: ['front', 33, slowBlink],
  frontTwitch: ['front', 13, twitch], frontSwish: ['front', 37, swish],
  frontLeft: ['front', 21, glance(-1)], frontRight: ['front', 21, glance(1)],
  loafBlink: ['loaf', 11, blink], loafSlow: ['loaf', 33, slowBlink],
  loafTwitch: ['loaf', 13, twitch], loafSigh: ['loaf', 49, sigh],
  sleepSigh: ['sleep', 49, sigh],
  tailTip: ['stalk', 21, swish], stalkTwitch: ['stalk', 13, twitch],
  frontRest: ['front', 33, breathe], loafRest: ['loaf', 33, breathe],
  standRest: ['stand', 33, breathe], petLean: ['pet', 23, lean],
  quietSwish: ['rest', 25, quiet(swish)], quietFront: ['front', 25, quiet(swish)],
  quietSigh: ['rest', 33, quiet(sigh)], quietLoaf: ['loaf', 33, quiet(sigh)],
  quietSleep: ['sleep', 33, quiet(sigh)],
};

export function breatheSeated(cat, u) {
  breathe(cat, u, 'rest');
  syncBones(cat);
}

export function react(cat, id, u) {
  const [base, , action] = reactions[id];
  action(cat, u, base);
  syncBones(cat);
}
