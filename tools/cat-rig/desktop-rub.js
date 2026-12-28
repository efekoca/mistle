// Kiri meets a snowman, sniffs it, closes her eyes in a smile and rubs a cheek
// up along the snow once with her tail straight up, then looks up at its face.
import { desktopWalk } from './desktop-walk.js';
import { syncBones } from './motion.js';
import { dress, film, look } from './pose-film.js';
import { bridge, snapshot } from './pose-bridge.js';
import { curve, mix, pi, q } from './shape.js';

const length = 8800;
// Slow enough for thirty pictures a second.
export const rubTracks = { rub: 265 };

const { sin } = Math;
const pair = (paw, other = {}) => [paw, Object.assign([...paw], other)];

// Positive tuck pulls the elbow inward under the ribcage when crouched.
const foreAt = (tuck) => pair([0.316, 0, 0.598, 0, tuck]);
const hindAt = (heel) => pair([0.329, 0, -0.36, 0, heel]);

// Chest and shoulders lead every weight shift. They are still while the head sniffs.
const chestTrack = film([
  [0, { chest: [0.969, 0.491, 0.035], arch: 0.014, fore: foreAt(0), bell: [0, 0] }],
  [850, { chest: [0.95, 0.57, 0.066], arch: 0.018, fore: foreAt(0.2), bell: [0.04, 0.01] }],
  [1950, { chest: [0.95, 0.57, 0.066], arch: 0.018, fore: foreAt(0.2), bell: [0.04, 0.01] }],
  // The weight goes into the cheek, then up along the snow with it.
  [2900, { chest: [0.93, 0.635, 0.075], arch: 0.026, fore: foreAt(0.22), bell: [0.05, -0.04] }],
  [4700, { chest: [1.02, 0.735, -0.03], arch: 0.06, fore: foreAt(0.02), bell: [-0.05, 0.05] }],
  [5250, { chest: [1.02, 0.735, -0.03], arch: 0.06, fore: foreAt(0.02), bell: [-0.04, 0.04] }],
  // Back over the paws, upright while looking up at the snowman's face.
  [6700, { chest: [0.992, 0.482, -0.03], arch: 0.01, fore: foreAt(0), bell: [-0.03, -0.01] }],
  [7500, { chest: [0.99, 0.484, -0.026], arch: 0.01, fore: foreAt(0), bell: [-0.02, 0] }],
  [length, { chest: [0.969, 0.491, 0.035], arch: 0.014, fore: foreAt(0), bell: [0, 0] }],
]);

// Hips and hind legs follow the chest a fifth of a second later and push it up.
const hipTrack = film([
  [0, { hip: [0.925, -0.501, -0.074], hind: hindAt(1.13) }],
  [1000, { hip: [0.935, -0.42, 0.012], hind: hindAt(1.18) }],
  [2150, { hip: [0.935, -0.42, 0.012], hind: hindAt(1.18) }],
  [3100, { hip: [0.93, -0.36, 0.03], hind: hindAt(1.2) }],
  [4900, { hip: [0.995, -0.265, -0.026], hind: hindAt(1.3) }],
  [5450, { hip: [0.995, -0.265, -0.026], hind: hindAt(1.3) }],
  [6900, { hip: [0.93, -0.495, -0.07], hind: hindAt(1.135) }],
  [7650, { hip: [0.928, -0.498, -0.072], hind: hindAt(1.132) }],
  [length, { hip: [0.925, -0.501, -0.074], hind: hindAt(1.13) }],
]);

const headTrack = film([
  [0, { head: [-0.072, 0.401, 0.356], look: look(0.018, -0.54, 0) }],
  // The neck reaches forward, the nose stops one or two points before the snow.
  [880, { head: [-0.04, 0.29, 0.45], look: look(0.05, -0.08, 0.01) }],
  [1950, { head: [-0.04, 0.292, 0.448], look: look(0.046, -0.1, 0.014) }],
  // The head turns until the cheek lies in the snow, well clear of the back.
  [2900, { head: [0.03, 0.31, 0.45], look: look(0.06, -0.86, 0.09) }],
  // One slow way up the ball: the cheek, then the temple.
  [4700, { head: [0.07, 0.43, 0.45], look: look(-0.02, -0.9, -0.2) }],
  [5250, { head: [0.075, 0.432, 0.455], look: look(0, -0.88, -0.21) }],
  // Off the snow without a hurry, then the chin up to the snowman's face.
  [6000, { head: [-0.02, 0.43, 0.38], look: look(-0.06, -0.6, -0.04) }],
  [6850, { head: [-0.066, 0.45, 0.33], look: look(-0.4, -0.4, 0.06) }],
  [7500, { head: [-0.068, 0.447, 0.334], look: look(-0.385, -0.42, 0.07) }],
  [length, { head: [-0.072, 0.401, 0.356], look: look(0.018, -0.54, 0) }],
]);

// The tail rises straight up with a soft curve at the tip, after the hips.
const tailTrack = film([
  [0, { tail: [0.21, 0.68, 1.23, 1.63, 2.32, 0, 0, 0] }],
  [1080, { tail: [0.44, 0.9, 1.32, 1.62, 2.15, 0.02, 0.03, 0.03] }],
  [2000, { tail: [0.68, 1.12, 1.46, 1.68, 2.1, 0.03, 0.04, 0.04] }],
  [3300, { tail: [0.92, 1.4, 1.57, 1.76, 2.26, 0.04, 0.06, 0.04] }],
  [5000, { tail: [1.0, 1.47, 1.6, 1.8, 2.32, 0.08, 0.1, 0.06] }],
  [6900, { tail: [0.86, 1.32, 1.54, 1.74, 2.24, 0.02, 0.03, 0.04] }],
  [length, { tail: [0.21, 0.68, 1.23, 1.63, 2.32, 0, 0, 0] }],
]);

// The lids close and open within half a second, so they never linger half shut.
const faceTrack = film([
  [0, { squint: 0, eyes: [0, 0], happy: 0, perk: 0, earGive: 0 }],
  [880, { squint: 0, eyes: [0.024, -0.008], happy: 0.18, perk: 0.09, earGive: 0 }],
  [1950, { squint: 0, eyes: [0.022, -0.006], happy: 0.28, perk: 0.08, earGive: 0 }],
  [2250, { squint: 0, eyes: [0.015, -0.004], happy: 0.45, perk: 0.04, earGive: 0 }],
  [2750, { squint: 1, eyes: [0, 0], happy: 1, perk: -0.05, earGive: 0 }],
  [4700, { squint: 1, eyes: [0, 0], happy: 1, perk: -0.06, earGive: 0.08 }],
  [5350, { squint: 1, eyes: [0, 0], happy: 1, perk: -0.06, earGive: 0.08 }],
  // Eyes open softly once the head has pulled clear of the snow.
  [5900, { squint: 0, eyes: [0.02, 0.02], happy: 0.8, perk: 0.05, earGive: 0 }],
  [6850, { squint: 0, eyes: [0.02, 0.032], happy: 0.7, perk: 0.08, earGive: 0 }],
  [7500, { squint: 0, eyes: [0.016, 0.028], happy: 0.65, perk: 0.06, earGive: 0 }],
  [length, { squint: 0, eyes: [0, 0], happy: 0, perk: 0, earGive: 0 }],
]);

// Two soft sniffs, with the head alone.
const sniffs = [[990, 0.7], [1470, 0.55]], sniff = 440;
const sniffNod = (ms) =>
  sniffs.reduce((s, [at, amp]) => s + (ms > at && ms < at + sniff ? amp * sin((pi * (ms - at)) / sniff) ** 2 : 0), 0);

export function desktopRub(cat, u) {
  const ms = u * length;
  desktopWalk(cat, 'stand', 0);
  if (u <= 0 || u >= 1) return;
  const start = snapshot(cat);
  const { chest, arch, fore, bell } = chestTrack(ms);
  const { hip, hind } = hipTrack(ms);
  const { head, look: gaze } = headTrack(ms);
  const { tail } = tailTrack(ms);
  const { squint, eyes, happy, perk, earGive } = faceTrack(ms);

  const n = sniffNod(ms);
  const headPos = [head[0], head[1] + 0.015 * n, head[2] + 0.066 * n];
  const noseUp = look(-0.025 * n, 0, 0);
  const headLook = gaze.map((x, i) => x + (noseUp[i] - (i === 3 ? 1 : 0)));

  dress(cat, {
    hip, chest, arch,
    fore, hind,
    head: headPos, look: headLook,
    fright: 0, flutter: 0, squint, eyes,
    bell,
    tail,
  });

  // Warm smile, soft ears and relaxed whiskers matching petLean's expression.
  cat.mouth.morphTargetInfluences[0] = mix(cat.mouth.morphTargetInfluences[0], 1, happy);
  for (const [i, ear] of cat.joint.ears.entries()) {
    const s = i ? 1 : -1;
    const relax = -perk + (i === 1 ? earGive : 0);
    ear.q.multiply(q(-relax, s * relax, -s * relax));
    const fan = 0.065 * happy;
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * fan * (1 - 0.23 * j), s * 0.55 * fan));
    }
  }
  syncBones(cat);
  bridge(cat, start, curve(0, 500, ms) * curve(length, length - 600, ms));
}
