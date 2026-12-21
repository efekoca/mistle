import { foreleg, playFrames, snowball } from './play.js';
import { syncBones, tailLength, tailCount } from './motion.js';
import { pouncePose } from './pounce-pose.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

export const holdAt = 230;
export const embrace = 240;
export const hugFrames = playFrames + embrace;
const reach = snowball.point(holdAt);
const axis = v(0, 0, 1);
// The flank that carries the roll: fuller than the thigh, whose top hides in the back.
const flank = Array.from({ length: 65 * 41 }, (_, i) => {
  const a = (tau * (i % 65)) / 64,
    y = Math.floor(i / 65) / 20 - 1,
    k = Math.sqrt(1 - y * y);
  return v(0.32 * (1 - 0.3 * curve(0.05, 1, y)) * k * Math.sin(a), 0.52 * y, 0.517 * k * Math.cos(a) - 0.037 * y);
});
const arc = (a, b, t) => Math.sin(pi * curve(a, b, t));
const span = (t, a, b, c, d) => curve(a, b, t) * curve(d, c, t);
// Stop the seated catch clock with a linear deceleration, then feed
// the same amount of time back to the release on the other side.
export function catchTime(f) {
  const t = f - holdAt;
  if (t <= -12) return f;
  if (t < 12) return holdAt - (12 - t) ** 2 / 48;
  if (t <= embrace - 12) return holdAt;
  if (t < embrace + 12) return holdAt + (t - embrace + 12) ** 2 / 48;
  return f - embrace;
}
export function hugFur(dress, f) {
  const t = f - holdAt;
  dress(0.16 * span(t, 0, 24, 212, 240), true);
}

function rhythm(t) {
  const kickA = arc(68, 100, t) + 0.81 * arc(105, 137, t);
  const kickB = 0.93 * arc(86, 119, t);
  const press = arc(104, 174, t);
  const tuck = span(t, 10, 74, 173, 233);
  const roll =
    2.53 * span(t, 14, 78, 171, 231) +
    0.135 * arc(63, 89, t) -
    0.09 * kickB +
    0.067 * arc(119, 151, t) +
    0.101 * arc(157, 187, t);
  const hip = 2.46 * span(t, 21, 82, 166, 225) + 0.13 * kickA - 0.11 * kickB + 0.085 * arc(151, 181, t);
  const turn = q(0, 0, -roll),
    rear = q(0, 0, -hip);
  const x = 0.24 * (roll + hip);
  const z = -0.13 * tuck + 0.041 * arc(129, 192, t);
  const brace = arc(26, 62, t) + arc(182, 219, t);
  return { t, kickA, kickB, press, tuck, roll, hip, turn, rear, x, z, brace };
}

function place(bone, turn, x, z) {
  bone.p.y -= 0.55;
  bone.p.applyQuaternion(turn).add(v(x, 0.55, z));
  bone.q.premultiply(turn);
}
const step = tailLength / tailCount;
function plume(tail, a, lift) {
  const { t, hip, rear, x, z, tuck } = a;
  // The saddle shortens as the hips curl in. Keep the first ring
  // under the coat while the rest of the plume trails on the ground.
  const p = tail[0].p
    .clone()
    .sub(v(0, 0.55, 0))
    .applyQuaternion(rear)
    .add(v(x, 0.55 + lift - 0.061 * tuck, z + 0.138 * tuck));
  for (const [i, b] of tail.entries()) {
    const u = i / tailCount;
    const delay = t - 11 * u;
    const uncoil = span(delay, 1, 54, 173, 229);
    const tip = curve(0.47, 1, u);
    const flick = arc(56, 92, delay) - 0.68 * arc(86, 123, delay) + 0.84 * arc(145, 189, delay);
    const angle = 0.45 + 0.37 * Math.sin(u * pi) - 0.22 * tip * flick + 0.16 * hip;
    const pitch = 0.78 - 0.82 * curve(0.16, 0.64, u) - tip * (0.25 + 0.24 * flick);
    b.q.slerp(q(pitch, pi + angle), uncoil);
    const dir = axis.clone().applyQuaternion(b.q);
    const floor = 0.19 - 0.063 * curve(0.25, 0.98, u);
    if (p.y + dir.y * step < floor) {
      const dy = Math.min(1, (floor - p.y) / step);
      b.q.copy(q(-Math.asin(dy), Math.atan2(dir.x, dir.z)));
      dir.copy(axis).applyQuaternion(b.q);
    }
    b.p.copy(p);
    p.addScaledVector(dir, step);
  }
}

function rearLeg(leg, a) {
  const { s, haunch, knee, hock, foot } = leg;
  const { t, kickA, kickB } = a;
  const flex = span(t, 41, 83, 162, 205);
  const drive = s < 0 ? kickA : kickB;
  const load = arc(9, 64, t) + arc(184, 232, t);
  const thigh = knee.p.clone().sub(haunch.p);
  const shin = hock.p.clone().sub(knee.p);
  const toe = foot.p.clone().sub(hock.p);
  haunch.p.add(v(0.034 * s * flex, -0.113 * flex - 0.038 * drive, -0.02 * flex + 0.054 * drive));
  const recoil =
    s < 0 ? arc(83, 116, t) + 0.71 * arc(121, 156, t) : arc(65, 100, t) + 0.87 * arc(102, 141, t);
  const swing = 0.305 * flex - 0.13 * drive + 0.15 * recoil;
  const bend = -0.14 * flex - 0.33 * drive + 0.41 * recoil;
  thigh.applyQuaternion(q(swing, 0.1 * s * flex));
  shin.applyQuaternion(q(bend));
  const curl =
    0.51 * flex +
    (s < 0 ? -0.045 : -0.084) * load +
    0.25 * drive +
    0.21 * recoil +
    (s > 0 ? 0.038 : 0) * a.brace;
  toe.applyQuaternion(q(curl, 0.17 * s * flex + (s < 0 ? -0.154 : 0) * load));
  knee.p.copy(haunch.p).add(thigh);
  hock.p.copy(knee.p).add(shin);
  foot.p.copy(hock.p).add(toe);
  haunch.q.premultiply(q(swing, 0, 0.09 * s * drive));
  knee.q.premultiply(q(bend));
  hock.q.copy(q().setFromUnitVectors(axis, toe.normalize()));
  foot.q.premultiply(
    q(
      0.25 * flex - 0.29 * drive - 0.18 * load + 0.32 * recoil,
      0.12 * s * flex,
      0.39 * flex + 0.106 * s * drive,
    ),
  );
  for (const b of [haunch, knee, hock, foot]) place(b, a.rear, a.x, a.z);
}

function clasp(legs, a) {
  const { t, press, kickA, kickB, tuck, turn, x, z } = a;
  const grip = span(t, 23, 75, 169, 226);
  const draw = span(t, 29, 78, 166, 219);
  const side = arc(1, 67, t) + arc(179, 240, t);
  const rock = kickA - 0.83 * kickB;
  const carry = arc(28, 78, t) + arc(165, 215, t);
  const balance = arc(8, 53, t) + arc(192, 236, t);
  const wrap = span(t, 47, 79, 166, 194);
  const ball = reach
    .clone()
    .add(
      v(
        0.092 * grip - 0.21 * side + 0.025 * rock - 0.089 * balance,
        0.071 * side - 0.62 * grip + 0.019 * press - 0.026 * rock - 0.252 * carry + 0.054 * balance,
        -1.115 * draw + 0.037 * press + 0.024 * side,
      ),
    );
  const spin = q(1.42 * grip, 0.106 * rock, -0.11 * side + 0.055 * rock);
  for (const leg of legs) {
    const { s, shoulder, elbow, wrist, paw } = leg;
    const sh = shoulder.p
      .clone()
      .add(
        v(
          0.063 * s * tuck - 0.05 * side,
          -0.238 * tuck - 0.059 * carry + 0.022 * balance,
          0.109 * side - 0.071 * tuck,
        ),
      );
    if (s > 0) sh.add(v(-0.07 * side, 0, -0.007 * side - 0.105 * balance));
    else sh.y -= 0.1 * side;
    // Rotate the mitten around the actual ball centre, then fold the
    // elbow to that contact instead of interpolating between two paws.
    const hold = spin.clone().multiply(q(0, 0, -s * 0.33 * grip));
    const hug = s > 0 ? q(0, 0.98 * wrap) : q(0.27 * wrap, 0.31 * wrap);
    hold.premultiply(turn.clone().invert().multiply(hug).multiply(turn));
    const hand = paw.p.clone().sub(reach).applyQuaternion(hold).add(ball);
    const orient = paw.q.clone().premultiply(hold);
    foreleg(leg, sh, [hand, orient], -s * (0.61 * tuck + 0.19 * side));
    for (const b of [shoulder, elbow, wrist, paw]) place(b, turn, x, z);
  }
  ball
    .sub(v(0, 0.55, 0))
    .applyQuaternion(turn)
    .add(v(x, 0.55, z));
  return { point: ball, spin: spin.premultiply(turn) };
}

function cuddle(cat, a) {
  const { head, neck, ears, bell } = cat.joint;
  const { t, press, tuck, turn, x, z } = a;
  const wave = arc(5, 68, t) + arc(166, 234, t);
  const tip = span(t, 22, 76, 165, 226);
  const snuggle = 0.65 * arc(77, 110, t) + press;
  head.p.lerp(v(-0.098, 0.32 - 0.031 * snuggle, 1.329 - 0.041 * snuggle), tip);
  head.p.add(v(-0.08 * wave, 0.177 * wave + 0.043 * arc(200, 240, t), 0.029 * wave));
  head.q.slerp(q(1.245 + 0.079 * snuggle, 0.41, -0.066 - 0.115 * snuggle), tip);
  neck.p.lerp(v(-0.039, 0.374, 0.79), tip);
  neck.q.slerp(q(1.473, -0.22, -0.106), tip);
  const clear = arc(0, 68, t) + arc(171, 240, t);
  neck.p.add(v(0, 0.148 * clear, 0).applyQuaternion(neck.q));
  const away = arc(8, 47, t) + arc(195, 234, t);
  const slide = mix(Math.atan2(bell.position.x, bell.position.z), 0.97, tuck) + 0.398 * away;
  bell.p
    .set(0.482 * Math.sin(slide), -0.026, 0.482 * Math.cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  // The loop slides along the band. Let the brass swing ahead of
  // the supporting wrist just before it starts to bear weight.
  const swing = arc(4, 30, t) + arc(212, 239, t);
  bell.q.slerp(q(-0.24, 0.77, 1.18), tuck).multiply(q(-0.22 * away - 0.5 * swing, 0.25 * away, 0.37 * away));
  for (const b of [neck, head, bell]) place(b, turn, x, z);
  const peek = span(t, 58, 91, 114, 143);
  head.q.slerp(
    q(-0.26 - 0.09 * snuggle, -1.25 - 0.22 * snuggle, -1.56 + 0.168 * press - 0.162 * peek),
    span(t, 34, 70, 176, 209),
  );
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const lag = t - 3 * i;
    const listen = arc(134, 158, lag) - 0.41 * arc(154, 168, lag);
    const flex = 0.18 * wave + 0.14 * tip - 0.16 * listen + (i ? 0.36 : 0) * span(t, 37, 59, 191, 211);
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-flex, s * flex, -s * 0.7 * flex));
    for (const eye of cat.eyes[i]) {
      const close = 1 - peek;
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
    cat.gaze[i].set((-0.019 + 0.006 * s) * peek, -0.031 * peek);
    for (const [j, whisker] of cat.whiskers[i].entries())
      whisker.quaternion.multiply(q(0, -s * 0.095 * snuggle * (1 - 0.24 * j), s * 0.065 * wave));
  }
}

export function hugPose(cat, f, center) {
  const base = catchTime(f);
  pouncePose(cat, base, center);
  const t = f - holdAt;
  if (t <= 0 || t >= embrace) return null;
  const a = rhythm(t);
  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  const { tuck, kickA, kickB, hip, roll, x, z } = a;
  const push = kickA + kickB;
  hips.p.add(v(0, -0.069 * tuck - 0.033 * push, 0.051 * tuck));
  hips.q.multiply(q(-0.173 * tuck));
  lumbar.p.add(v(0, -0.026 * tuck - 0.013 * push, 0.012 * tuck));
  ribs.p.add(v(0, -0.081 * tuck, -0.012 * tuck));
  chest.p.add(v(0, -0.215 * tuck, -0.038 * tuck));
  chest.q.multiply(q(0.245 * tuck));
  place(hips, a.rear, x, z);
  place(lumbar, q(0, 0, -mix(hip, roll, 0.32)), x, z);
  place(ribs, q(0, 0, -mix(hip, roll, 0.68)), x, z);
  place(chest, a.turn, x, z);
  for (const leg of legs) rearLeg(leg, a);
  const grasp = clasp(legs, a);
  cuddle(cat, a);
  const { haunch } = legs[1];
  const n = v(0, 1, 0).applyQuaternion(haunch.q.clone().invert());
  const hipBottom = haunch.p.y + Math.min(...flank.map((p) => n.dot(p)));
  // Tipping over the narrow top of the thigh lets the hip down a little.
  const lift = Math.max(0, 0.0045 - hipBottom - 0.03 * arc(56, 81, t) - 0.012 * arc(164, 178, t));
  // As the weight passes over the outer thigh, the back sinks into
  // the same bed of snow, shoulder first and hips a beat later.
  const settle = arc(25, 75, t) + arc(172, 217, t);
  // For a moment the lower hind foot is tucked beneath the belly.
  // Pass the spine over that foot before settling on the flank.
  lumbar.p.y += 0.094 * a.brace - 0.117 * settle;
  ribs.p.y += 0.127 * a.brace - 0.139 * settle;
  chest.p.y -= 0.096 * settle;
  for (const b of cat.bones) if (!tail.includes(b)) b.p.y += lift;
  grasp.point.y += lift;
  plume(tail, a, lift);
  syncBones(cat);
  return grasp;
}
