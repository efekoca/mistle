import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, mix, pi, q, v } from './shape.js';

export const shakeFrames = 144;

const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const forward = v(0, 0, 1);
const across = v(0.72, 0, 0.69);

// Signed turns of the crown. Wind up on one side, shake through centre,
// then let the last two reversals take progressively longer.
const turns = [
  [8, 0],
  [23, 0.44],
  [34, -1],
  [46, 0.87],
  [57, -0.69],
  [69, 0.48],
  [82, -0.27],
  [96, 0.08],
  [108, 0],
];

function wave(f) {
  if (f <= turns[0][0]) return 0;
  for (let i = 1; i < turns.length; i++) {
    const [b, end] = turns[i];
    if (f > b) continue;
    const [a, start] = turns[i - 1];
    return mix(start, end, 0.5 - 0.5 * Math.cos((pi * (f - a)) / (b - a)));
  }
  return 0;
}

// Keep the wrist and pad fixed. The elbow folds back as weight arrives
// over that shoulder, with the same bend plane as the seated pose.
function brace({ s, shoulder, elbow, wrist }, bank, drop) {
  shoulder.p.addScaledVector(across, 0.042 * bank);
  shoulder.p.y -= 0.8 * drop + s * 0.023 * bank;
  shoulder.p.z -= s * 0.012 * bank;
  const reach = wrist.p.clone().sub(shoulder.p);
  const length = reach.length();
  const along = (upperLength ** 2 - foreLength ** 2 + length ** 2) / (2 * length);
  const back = v(0, -reach.z, reach.y).normalize();
  elbow.p
    .copy(shoulder.p)
    .addScaledVector(reach, along / length)
    .addScaledVector(back, Math.sqrt(upperLength ** 2 - along ** 2));
  shoulder.q.setFromUnitVectors(forward, reach.subVectors(elbow.p, shoulder.p).normalize());
  elbow.q.setFromUnitVectors(forward, reach.subVectors(wrist.p, elbow.p).normalize());
  wrist.q.copy(elbow.q);
}

function followTail(tail, f) {
  // Leave the grounded rings in place. Relax the curl slightly before
  // the ripple arrives, then let the free tip curl back after the ears.
  const tangent = v();
  for (let i = 6; i <= tailCount; i++) {
    const u = i / tailCount;
    const t = f - 12 * u;
    const trail = wave(t - 6);
    const tip = curve(0.52, 1, u);
    const bend = curve(0.28, 0.8, u);
    const curl = 0.16 * span(t, 4, 23, 25, 56) - 0.14 * span(t, 68, 93, 96, 125);
    const bone = tail[i];
    bone.q.premultiply(q(0, 0.19 * bend * trail)).multiply(q(tip * curl + 0.096 * bend * trail));
    if (i < tailCount) {
      tangent.copy(forward).applyQuaternion(bone.q);
      tail[i + 1].p.copy(bone.p).addScaledVector(tangent, tailLength / tailCount);
    }
  }
}

function expression(cat, f, tuck, lift, turn) {
  const { head, ears } = cat.joint;
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 0.97, span(f, 12, 32, 101, 131));
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = f - 0.7 * i;
    const close = span(t, 8, 21, 89, 111);
    cat.gaze[i].x -= 0.016 * lift;
    cat.gaze[i].y += 0.019 * lift - 0.019 * tuck;
    cat.gaze[i].multiplyScalar(1 - close);
    for (const eye of cat.eyes[i]) {
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
      eye.position.multiplyScalar(1 - close);
    }

    // Fold both ears before the first toss. The tips drag through each
    // turn and the nearer ear gives one last flick as the eyes reopen.
    const drag = wave(t - 2.5) - turn;
    const flick = i ? 0 : span(f, 91, 99, 100, 112) - 0.33 * span(f, 106, 113, 114, 124);
    const fold = 0.185 * span(t, 7, 24, 65, 93) + 0.112 * flick;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-fold - s * 0.08 * drag, s * 0.75 * fold + 0.14 * drag, -s * fold - 0.22 * drag));
    for (const [j, whisker] of cat.whiskers[i].entries()) {
      const lag = wave(t - 2 - j) - turn;
      const fan = (0.07 * close + 0.032 * lift) * (1 - j * 0.21);
      const rise = s * (0.034 * lift - 0.04 * tuck);
      whisker.quaternion.multiply(q(0, 0.14 * lag - s * fan, rise - 0.2 * lag));
    }
  }
}

export function shakePose(cat, frame) {
  const f = ((frame % shakeFrames) + shakeFrames) % shakeFrames;
  pose(cat, 0);
  if (f <= 5 || f >= 138) return;

  const { lumbar, ribs, chest, neck, head, bell, legs, tail } = cat.joint;
  const tuck = span(f, 5, 22, 24, 36);
  const braceDown = span(f, 13, 28, 68, 98);
  const lift = span(f, 77, 99, 102, 133);
  const drop = 0.037 * tuck + 0.026 * braceDown - 0.009 * lift;
  const turn = wave(f);
  const lean = wave(f - 1.6);
  const throat = wave(f - 2.7);
  const bank = wave(f - 4);
  const ribTurn = wave(f - 6);
  const back = wave(f - 8);

  lumbar.p.add(v(0.016 * back, -0.24 * drop, 0));
  lumbar.q.multiply(q(0.21 * drop, 0.024 * back, -0.062 * back));
  ribs.p.add(v(0.032 * ribTurn, -0.58 * drop, 0.013 * ribTurn));
  ribs.q.multiply(q(0.52 * drop, 0.043 * ribTurn, -0.1 * ribTurn));
  chest.p.addScaledVector(across, 0.05 * bank);
  chest.p.y -= drop;
  chest.q.multiply(q(0.68 * drop, 0.064 * bank, -0.128 * bank));
  for (const leg of legs) brace(leg, bank, drop);

  head.p.addScaledVector(across, 0.073 * lean);
  head.p.y += 0.032 * turn ** 2 - 0.077 * tuck - 0.014 * braceDown + 0.035 * lift;
  head.p.z += 0.025 * tuck;
  const yaw = 0.292 * turn - 0.118 * span(f, 10, 32, 87, 136);
  const pitch = 0.147 * tuck + 0.036 * braceDown - 0.047 * lift - 0.041 * turn ** 2;
  const roll = -0.345 * lean + 0.093 * lift;
  head.q.premultiply(q(0, yaw)).multiply(q(pitch, 0, roll));
  // Carry part of the roll into the collar before the shoulders catch
  // up, leaving the lowered cheek room above the strap.
  neck.p.addScaledVector(across, 0.058 * throat);
  neck.p.y -= drop + 0.026 * tuck + 0.025 * braceDown + 0.007 * lift;
  neck.q
    .premultiply(q(0, 0.104 * throat))
    .multiply(q(0.076 * tuck + 0.018 * braceDown, 0, -0.102 * throat - 0.086 * lean));

  // Pose the bail in the moving collar's frame so its pivot stays threaded.
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q
    .copy(neck.q)
    .multiply(bell.quaternion)
    .multiply(q(-0.058 * braceDown, 0, 0.264 * wave(f - 7)));
  expression(cat, f, tuck, lift, turn);
  followTail(tail, f);
  syncBones(cat);
}
