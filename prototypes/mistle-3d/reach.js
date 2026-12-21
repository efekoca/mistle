import { curve, mix, pi, q, tau, v } from './shape.js';
import { foreLength, fps, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';

export const touchFrame = 202;
export const thawFrame = 228;
export const meltFrame = thawFrame + 3 * fps;
export const soakFrame = meltFrame + 53;
export const reachFrames = soakFrame + 52;

const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const pulse = (f, a, b) => Math.sin(pi * curve(a, b, f));
const garden = { target: v(-0.46, 0.843, 1.518), height: 3.2, gust: 0, tip: 0 };
// The fixed, almost horizontal desktop camera sees less of the top of
// the paw. Catch lower and a little farther out, clear of the whiskers.
export const desktopReach = { target: v(-0.33, 0.68, 1.55), height: 2.73, gust: 0.215, tip: 0.068 };
export const catchRotation = q(-0.14, 0.174, 0.108);
// At this section the middle toe rises 0.120 above the pad centre.
// Leave the lower branches of the crystal nestled in its fur.
export const crystalOffset = v(0, 0.16345, 0.124);

function drift(f, origin, landing, { height, gust }) {
  const left = touchFrame - f;
  const t = f / touchFrame;
  // Integrate a smoothstep in velocity. The flake keeps falling at
  // normal speed until the last four frames next to the fur.
  const brake = 4;
  const u = left / brake;
  const fall = left < brake ? brake * u ** 3 * (1 - 0.5 * u) : left - brake / 2;
  const sway = 0.041 * Math.sin(3 * tau * t) * Math.sin(pi * t);
  const y = mix(landing.y, height, fall / (touchFrame - brake / 2)) + sway;
  const x = -0.52 - 0.15 * Math.sin(1.6 * tau * t) - 0.063 * Math.sin(2.2 * tau * t);
  const z = 1.96 + 0.286 * Math.sin(1.62 * tau * t + 0.15) + 0.123 * curve(95, 145, f)
    + gust * curve(28, 95, f);
  const settle = curve(146 + 32 * gust, touchFrame, f);
  const point = v(mix(x, landing.x, settle), y, mix(z, landing.z, settle));
  if (origin && f < 122) {
    // Join the ordinary current above the face. A low tap first
    // catches a small updraft. Both paths agree before the paw lifts.
    const follow = curve(0, 108, f);
    point.x = mix(origin.x, point.x, follow);
    point.z = mix(origin.z, point.z, follow);
    const eddy = Math.max(0, 2.78 - origin.y) * curve(0, 38, f);
    point.y = mix(origin.y + eddy - 0.0038 * f, y, curve(0, 122, f));
  }
  return point;
}

function liftPaw({ paw, wrist }, f, raised) {
  // A folded wrist leads the reach. The toes finish opening after the
  // elbow slows down, then tuck under again on the way back to the snow.
  const lift = span(f, 123, touchFrame, meltFrame + 19, meltFrame + 80);
  const reach = span(f, 132, 195, meltFrame + 26, meltFrame + 73);
  const fold = pulse(f, 124, 193) + 0.91 * pulse(f, meltFrame + 24, meltFrame + 75);
  // A flake weighs very little. Let the paw check itself a beat after
  // contact, then pull it inward in an arc, led by the elbow.
  const feel = pulse(f, touchFrame + 5, 227);
  // Ease the paw away from the nose as she watches the tips recede.
  // The last turn of the wrist follows the water down the toe.
  const draw = span(f, 215, 267, meltFrame - 1, meltFrame + 67) - 0.23 * pulse(f, 269, meltFrame);
  const curl = span(f, 223, 252, 268, meltFrame + 25);
  const tip = span(f, 214, 247, 251, 321) + 0.51 * pulse(f, 321, meltFrame + 6);
  const offset = wrist.p.clone().sub(paw.p).applyQuaternion(paw.q.clone().invert());

  paw.p.x = mix(paw.p.x, raised.x, reach) - 0.139 * fold + 0.016 * curl - 0.022 * feel;
  paw.p.y = mix(paw.p.y, raised.y, lift) - 0.009 * feel + 0.046 * tip + 0.016 * draw;
  paw.p.z = mix(paw.p.z, raised.z, reach) - 0.12 * draw - 0.009 * feel;
  paw.q
    .slerp(catchRotation, reach)
    .multiply(
      q(
        0.49 * fold - 0.079 * curl + 0.073 * feel + 0.115 * pulse(f, meltFrame - 16, meltFrame + 52),
        -0.116 * fold + 0.083 * draw,
        0.104 * fold + 0.173 * tip - 0.043 * feel,
      ),
    );
  wrist.p.copy(paw.p).add(offset.applyQuaternion(paw.q));
}

// The elbow stays on the circle defined by both link lengths. Open it
// out to the side to clear the bell while the wrist passes the bib.
function solve({ shoulder, elbow, wrist }, open) {
  const upper = v(0, 0, 1).applyQuaternion(shoulder.q);
  const lower = v(0, 0, 1).applyQuaternion(elbow.q);
  const axis = wrist.p.clone().sub(shoulder.p);
  const distance = axis.length();
  axis.divideScalar(distance);
  const along = (upperLength ** 2 + distance ** 2 - foreLength ** 2) / (2 * distance);
  const bend = v(0, -axis.z, axis.y).normalize().applyAxisAngle(axis, -open);
  elbow.p
    .copy(shoulder.p)
    .addScaledVector(axis, along)
    .addScaledVector(bend, Math.sqrt(upperLength ** 2 - along ** 2));
  shoulder.q.premultiply(q().setFromUnitVectors(upper, elbow.p.clone().sub(shoulder.p).normalize()));
  elbow.q.premultiply(q().setFromUnitVectors(lower, wrist.p.clone().sub(elbow.p).normalize()));
  wrist.q.copy(elbow.q);
}

function balance(cat, f, breath, target) {
  const { lumbar, ribs, chest, legs, neck, bell, tail } = cat.joint;
  const load = span(f, 93, 138, meltFrame + 69, meltFrame + 99);
  const dip = pulse(f, 98, 149) + 0.62 * pulse(f, meltFrame + 49, meltFrame + 96);
  const reach = span(f, 127, 189, meltFrame + 21, meltFrame + 76);
  const lean = 0.064 * load + 0.021 * dip;
  const rise = 0.027 * reach - 0.035 * dip;
  lumbar.p.add(v(0.32 * lean, 0.008 * breath, 0.009 * reach));
  ribs.p.add(v(0.69 * lean, 0.014 * breath + 0.48 * rise, 0.026 * reach));
  ribs.q.multiply(q(-0.038 * reach, 0, -0.56 * lean));
  chest.p.add(v(lean, rise + 0.01 * breath, 0.042 * reach));
  chest.q.multiply(q(-0.063 * reach, 0.082 * reach, -0.92 * lean));
  for (const leg of legs) {
    const near = leg.s < 0;
    leg.shoulder.p.add(v(lean, 0.005 * breath - 0.027 * dip - 0.27 * leg.s * lean, 0.023 * reach));
    if (near) {
      leg.shoulder.p.add(v(-0.108 * reach, -0.187 * reach, 0.076 * reach));
      liftPaw(leg, f, target);
    }
    solve(leg, near ? 0.49 * span(f, 117, 163, meltFrame + 32, meltFrame + 82) : 0);
  }

  neck.p.add(v(0.8 * lean, 0.65 * rise + 0.007 * breath, 0.024 * reach));
  neck.q.multiply(q(0.131 * reach, 0.092 * load, -0.46 * lean));
  const slide = 0.259 * span(f, 104, 158, meltFrame + 45, meltFrame + 95);
  bell.p.copy(bell.position).applyQuaternion(q(0, slide)).applyQuaternion(neck.q).add(neck.p);
  bell.q.multiply(q(-0.038 * dip, slide, -0.52 * lean));

  for (let i = 7; i <= tailCount; i++) {
    const u = i / tailCount;
    const t = f - 13 * u;
    const curl =
      pulse(t, 44, 122) -
      0.37 * pulse(t, 123, 194) +
      0.63 * pulse(t, 240, 338) -
      0.32 * pulse(t, meltFrame - 51, meltFrame + 41);
    const tip = curve(0.36, 1, u) * curl;
    const b = tail[i];
    b.q.premultiply(q(0, 0.154 * tip)).multiply(q(-0.131 * tip));
    if (i < tailCount)
      tail[i + 1].p
        .set(0, 0, tailLength / tailCount)
        .applyQuaternion(b.q)
        .add(b.p);
  }
}

function watch(cat, f, point, breath, landing, tip) {
  const { head, ears } = cat.joint;
  const notice = span(f, 9, 46, meltFrame + 31, meltFrame + 101);
  const up = pulse(f, 11, 112);
  const load = span(f, 95, 152, meltFrame + 51, meltFrame + 98);
  const inspect = span(f, thawFrame, 262, 269, 328) + 0.57 * pulse(f, 328, meltFrame + 16);
  const sniff = pulse(f, 247, 267) + 0.36 * pulse(f, 268, 282);
  const tilt = span(f, 183, 224, 231, 268) + 0.44 * pulse(f, 277, 371);
  const relax = span(f, meltFrame - 8, meltFrame + 17, meltFrame + 30, meltFrame + 83);
  head.p.add(
    v(
      0.06 * load - 0.067 * inspect - 0.022 * tilt,
      0.008 * breath + 0.042 * up + 0.061 * load - (0.029 - 0.36 * tip) * inspect - 0.009 * sniff + 0.009 * tilt,
      -0.034 * up + 0.032 * load + 0.031 * inspect + 0.016 * sniff - 0.019 * tilt,
    ),
  );
  const target = point
    .clone()
    .lerp(landing, curve(meltFrame + 12, meltFrame + 51, f))
    .sub(head.p);
  target.y += tip * span(f, 140, touchFrame, thawFrame, meltFrame);
  const { x, y, z } = target;
  // Keep a comfortable range of neck motion even for taps far to one side.
  const yaw = Math.max(-1.355, 0.62 * Math.atan2(x, z) - 0.3 + 0.032 * tilt);
  const pitch =
    Math.max(-0.79, -0.69 * Math.atan2(y, Math.hypot(x, z))) +
    0.055 * tilt +
    0.029 * inspect +
    0.017 * sniff -
    0.067 * relax;
  const roll =
    -0.036 * up + 0.104 * pulse(f, 64, 127) + 0.118 * load + 0.128 * tilt - 0.042 * inspect - 0.11 * relax;
  head.q.slerp(q(pitch, yaw, roll), notice);
  // The irises move first and keep following the remaining angle in
  // the turning head's local frame. Ease the gaze off the empty paw.
  target.normalize().applyQuaternion(head.q.clone().invert());
  const glance = span(f, 2, 15, meltFrame + 15, meltFrame + 63);
  const near = span(f, 137, 194, meltFrame - 1, meltFrame + 40);
  const narrow = 0.14 * inspect + 0.04 * sniff + 0.081 * tilt;
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] = mix(smile[0], 0.29 + 0.41 * inspect + 0.57 * relax, notice);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const listen = span(f - 6 * i, 16, 41, 251, meltFrame + 20);
    const twitch = i === 0 ? pulse(f, 211, 224) - 0.34 * pulse(f, 224, 242) : 0;
    const turn = 0.074 * listen + 0.051 * pulse(f - 9 * i, 28, 58) - 0.084 * relax - 0.086 * twitch;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(0.65 * turn, -s * turn, 0.72 * s * turn));
    const fan = 0.049 * listen + 0.034 * inspect + 0.071 * sniff;
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * fan * (1 - 0.23 * j), s * (0.47 * fan - 0.019 * relax)));
    }
    const t = f - meltFrame - i * 0.65;
    const close = mix(narrow, 1, span(t, 1, 11, 14, 31));
    const shut = curve(0.47, 1, close);
    const gaze = cat.gaze[i];
    gaze.x += glance * (0.047 * Math.tanh(4 * target.x) + 0.01 * near - s * (0.012 * load + 0.009 * near));
    gaze.y += glance * (0.049 * Math.tanh(4 * target.y) - 0.028 * near);
    gaze.multiplyScalar(1 - close).clampLength(0, 0.071);
    for (const eye of cat.eyes[i]) {
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
      eye.position.multiplyScalar(1 - close);
    }
  }
}

export function reachPose(cat, frame, origin = null, path = garden) {
  const { target, tip } = path;
  const landing = crystalOffset.clone().applyQuaternion(catchRotation).add(target);
  const f = Math.max(0, Math.min(reachFrames - 1, frame));
  pose(cat, 0);
  const active = f > 0 && f < reachFrames - 1;
  const breath = Math.sin((tau * f) / (3.24 * fps)) * span(f, 0, 23, reachFrames - 28, reachFrames - 1);
  if (active) balance(cat, f, breath, target);
  const paw = cat.joint.legs.find((leg) => leg.s < 0).paw;
  const point = f < touchFrame ? drift(f, origin, landing, path) : crystalOffset.clone().applyQuaternion(paw.q).add(paw.p);
  if (active) {
    watch(cat, f, point, breath, landing, tip);
    syncBones(cat);
  }
  return point.applyMatrix4(cat.root.matrixWorld);
}
