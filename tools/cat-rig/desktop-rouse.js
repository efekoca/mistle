// Asleep or in a loaf at the noise of the snowplow: the head comes up to look at it, then the paws
// gather under the body and the head turns to the way out, into the coil that every run starts from.
import { asleepAt, curlPose } from './curl-pose.js';
import { coil } from './desktop-flee.js';
import { syncBones } from './motion.js';
import { bridge, snapshot } from './pose-bridge.js';
import { dress, film } from './pose-film.js';
import { curve, mix, q, v } from './shape.js';

const loafAt = 110;
// Milliseconds. The ears hear it first, then the lids open and the head comes up. From there it goes its own
// way: where it is, its [pitch, yaw, roll], how far the pupils have wandered and how startled the face is.
const ready = { at: [-0.06, 1.013, 0.863], turn: [0, -0.42, 0.04], prick: 0, back: 1, eyes: [0, 0], fright: 1 };
const takes = {
  jolt: {
    length: 1000, az: -98, lids: 1, hears: 20, opens: [130, 240], rises: [110, 330], coils: [640, 1000],
    curl: (t) => mix(asleepAt, 150, curve(500, 900, t)),
    head: film([
      [330, { at: [-0.35, 1.17, 0.55], turn: [-0.1, -2.26, 0.02], prick: 1, back: 0, eyes: [-0.03, 0], fright: 0.6 }],
      [430, { at: [-0.33, 1.19, 0.55], turn: [-0.07, -2.3, 0] }],
      [560, { at: [-0.32, 1.185, 0.555], turn: [-0.06, -2.3, 0], eyes: [-0.035, 0] }],
      [940, { ...ready, turn: [0, -0.46, 0.04] }],
      [1000, ready],
    ]),
  },
  perk: {
    length: 650, az: -63, lids: 0.395, hears: 0, opens: [40, 130], rises: [40, 220], coils: [310, 650],
    curl: (t) => mix(loafAt, 90, curve(260, 600, t)),
    head: film([
      [220, { at: [-0.15, 1.26, 0.7], turn: [-0.08, -1.62, 0.02], prick: 1, back: 0, eyes: [-0.035, 0], fright: 0.6 }],
      [310, { at: [-0.15, 1.265, 0.7], turn: [-0.06, -1.66, 0.02] }],
      [610, { ...ready, turn: [0, -0.46, 0.04] }],
      [650, ready],
    ]),
  },
};

function lift(cat, t, { lids, hears, opens, rises, head: way }) {
  const { head, neck, ears, bell, chest } = cat.joint;
  const { at, turn, prick, back, eyes, fright } = way(t), up = curve(...rises, t);
  const local = [...ears, bell].map((b) => (b === bell ? neck : head).q.clone().invert().multiply(b.q));
  const hung = bell.p.clone().sub(neck.p).applyQuaternion(neck.q.clone().invert());
  const p = v(...at), r = q(...turn);
  // The collar hangs between the skull and the sternum and follows the head by two thirds.
  neck.p.lerp(v(mix(chest.p.x, p.x, 0.5), p.y - 0.36, mix(chest.p.z, p.z, 0.5)), up);
  neck.q.slerp(chest.q.clone().multiply(q(0.36)).slerp(r.clone().multiply(q(0.45)), 0.68), up);
  head.p.lerp(p, up);
  head.q.slerp(r, up);
  // The curl has pushed the bell aside along the collar. It slides back to the front.
  const aside = Math.atan2(hung.x, hung.z) * (1 - up);
  bell.p.set(0.482 * Math.sin(aside), -0.026, 0.482 * Math.cos(aside)).applyQuaternion(neck.q).add(neck.p);
  bell.q.copy(neck.q).multiply(local[2].slerp(q(-0.62), up));
  const close = lids * (1 - curve(...opens, t)), shut = curve(0.47, 1, close);
  const scared = fright * up;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1, fold = 0.33 * back - 0.135 * prick;
    // The ear on the side of the noise turns first.
    const heard = curve(hears + 35 * i, hears + 110 + 35 * i, t);
    ear.p.set(s * 0.464, 0.276, -0.092).applyQuaternion(head.q).add(head.p);
    ear.q.copy(head.q).multiply(local[i].slerp(q(-0.045 - fold, s * (0.176 + 0.92 * fold), -s * (0.044 + 0.95 * fold)), heard));
    for (const [j, w] of cat.whiskers[i].entries()) w.quaternion.multiply(q(0, s * 0.11 * scared * (1 - 0.18 * j), s * 0.03 * scared));
    for (const eye of cat.eyes[i]) {
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
    cat.gaze[i].set(0.009 * s + 0.012 * scared + eyes[0] * up, 0.004 * scared + eyes[1] * up).multiplyScalar(1 - close).clampLength(0, 0.071);
  }
  cat.mouth.morphTargetInfluences[0] *= 1 - scared;
}

export const rouseTracks = { jolt: 61, perk: 40 };

/** Poses the cat. `fold` is how far it is still curled up, for the shadows of the cheek and the tail. */
export function desktopRouse(cat, id, u) {
  const take = takes[id], { coils: [from, to] } = take, t = u * take.length, f = take.curl(t);
  // The breath stops where the noise found it.
  curlPose(cat, f, { nesting: 1 - curve(from, to - 40, t), restTime: 192 + (id === 'jolt' ? asleepAt - f : 0) });
  if (t) {
    lift(cat, t, take);
    syncBones(cat);
  }
  if (t > from) {
    const start = snapshot(cat);
    dress(cat, coil);
    bridge(cat, start, curve(from, to, t));
  }
  return { az: mix(take.az, -63, curve(480, 960, t)), fold: f };
}
