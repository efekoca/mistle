import { curve, mix, q, rad, tau, v } from './shape.js';
import { pose, syncBones, tailCount, tailLength } from './motion.js';

const right = v(Math.cos(-63 * rad), 0, -Math.sin(-63 * rad));
const span = (t, a, b, c, d) => curve(a, b, t) * (1 - curve(c, d, t));

// The first few rings rest on the floor. Pass the curl down the free
// length, rebuilding each link from the preceding tangent.
function curlTail(tail, time, idle, pet) {
  const tangent = v();
  for (let i = 6; i <= tailCount; i++) {
    const u = i / tailCount;
    const t = time - 0.52 * u;
    const wave = idle * (0.1 * Math.sin(1.53 * t) + 0.047 * Math.sin(2.39 * t));
    const beat = t % 9.7;
    const flick = idle * (span(beat, 3.6, 4, 4.04, 4.6) - 0.34 * span(beat, 4.42, 4.91, 5, 5.77));
    const bend = curve(0.3, 0.86, u);
    const tip = curve(0.61, 1, u);
    const swing = bend * wave + tip * (0.23 * flick + 0.13 * pet);
    const curl = bend * (wave - 0.092 * pet) - tip * (0.19 * flick + 0.15 * pet);
    const b = tail[i];
    b.q.premultiply(q(0, swing)).multiply(q(curl));
    if (i < tailCount) {
      tangent.set(0, 0, 1).applyQuaternion(b.q);
      tail[i + 1].p.copy(b.p).addScaledVector(tangent, tailLength / tailCount);
    }
  }
}

function blink(time) {
  const t = time % 15.8;
  return (
    span(t, 2.42, 2.54, 2.58, 2.79) +
    span(t, 6.83, 7.04, 7.14, 7.52) +
    0.3 * span(t, 7.63, 7.76, 7.78, 7.98) +
    span(t, 12.35, 12.46, 12.49, 12.68)
  );
}

export function lids(cat, i, close, x, y) {
  const shut = curve(0.47, 1, close);
  cat.gaze[i].x += x;
  cat.gaze[i].y += y;
  cat.gaze[i].multiplyScalar(1 - close);
  for (const eye of cat.eyes[i]) {
    eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
    eye.morphTargetInfluences[1] = shut;
    eye.position.multiplyScalar(1 - close);
  }
}

function sleepingSigh(cat, time, pet, side) {
  const { lumbar, ribs, chest, ears } = cat.joint;
  // Leave the jaw, neck and both supporting sleeves exactly as posed.
  const sigh = pet * (1 + 0.26 * Math.sin(time * 2.2));
  lumbar.p.y += 0.006 * sigh;
  ribs.p.y += 0.011 * sigh;
  chest.p.y += 0.004 * sigh;
  cat.mouth.morphTargetInfluences[0] = mix(cat.mouth.morphTargetInfluences[0], 1, pet);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const soften = sigh * (0.72 + 0.28 * s * side);
    ear.q.multiply(q(-0.043 * soften, 0.033 * s * soften, -0.058 * s * soften));
    for (const w of cat.whiskers[i]) w.quaternion.multiply(q(0, 0, -s * 0.027 * soften));
  }
}

// A small change of direction first moves the irises. The head takes up
// more of the travel at the edges, without storing the previous sample.
const eyesFirst = (x) => x * (1.7 - 0.7 * Math.abs(x));
const follow = (x) => x * (0.38 + 0.62 * Math.abs(x));

export function affectionPose(
  cat,
  {
    time = 0,
    aimX = 0,
    aimY = 0,
    eyeX = aimX,
    eyeY = aimY,
    pet = 0,
    side = 0,
    asleep = false,
    reduced = false,
  } = {},
) {
  pose(cat, asleep ? 232 : 0);
  const t = reduced ? 0 : time;
  const motion = reduced ? 0.16 : 1;
  if (asleep) {
    if (!pet) return;
    sleepingSigh(cat, t, pet * motion, side);
    syncBones(cat);
    return;
  }
  if (!t && !aimX && !aimY && !eyeX && !eyeY && !pet) return;
  const { lumbar, ribs, chest, neck, head, ears, bell, tail } = cat.joint;
  const idle = curve(0, 0.85, t);
  const phase = (tau * t) / 3.12 + 0.24 * Math.sin(0.84 * t);
  const breath = idle * Math.sin(phase + 0.21 * Math.sin(phase));
  const sway = idle * Math.sin(1.18 * t + 0.38 * Math.sin(1.72 * t));
  const stroke = motion * pet;
  const press = stroke * (1 + 0.13 * Math.sin(3.66 * t));
  const watch = 1 - curve(0, 0.86, pet);
  const glance = watch * idle * (1 - Math.min(1, Math.hypot(aimX, aimY)));
  const beat = t % 11.4;
  const peek = glance * span(beat, 4.61, 4.73, 5.73, 5.95);
  const tilt = glance * span(beat, 4.74, 5.24, 5.89, 6.65);
  const x = motion * watch * follow(aimX);
  const y = motion * watch * follow(aimY);
  const lean = 0.032 * x + 0.087 * press * side + 0.006 * sway;
  lumbar.p.y += 0.009 * breath;
  ribs.p.y += 0.015 * breath;
  ribs.p.addScaledVector(right, 0.17 * lean);
  chest.p.y += 0.012 * breath + 0.009 * stroke;
  chest.p.addScaledVector(right, 0.28 * lean);

  // Lift the muzzle into the hand, rolling toward the stroked cheek.
  // At the default three-quarter view the face has more room to turn left.
  const yaw = 0.383 * x - 0.138 * x * x + 0.013 * sway - 0.059 * tilt + (0.048 * side - 0.071) * press;
  const pitch = -0.211 * y - 0.143 * press - 0.009 * breath - 0.027 * tilt;
  const roll = -0.055 * x + 0.02 * sway + 0.066 * tilt - (0.19 * side + 0.033) * press;
  head.p.addScaledVector(right, lean);
  head.p.y += 0.008 * breath + 0.024 * y + 0.038 * press;
  head.q.premultiply(q(0, yaw)).multiply(q(pitch, 0, roll));
  neck.p.addScaledVector(right, 0.49 * lean);
  neck.p.y += 0.009 * breath + 0.014 * press;
  neck.q.premultiply(q(0, 0.16 * yaw)).multiply(q(0.12 * pitch, 0, 0.18 * roll));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q.multiply(q(0.009 * breath, 0.14 * yaw, -0.12 * roll));
  curlTail(tail, t, idle, stroke);

  const content = curve(0, 0.91, pet);
  const gaze = watch * (reduced ? 0.5 : 1);
  const gazeX = 0.043 * gaze * eyesFirst(eyeX) - 0.026 * peek;
  const gazeY = 0.038 * gaze * eyesFirst(eyeY) + 0.013 * peek;
  cat.mouth.morphTargetInfluences[0] = mix(cat.mouth.morphTargetInfluences[0], 1, content);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const f = (t - i * 4.86) % 10.3;
    const flick = watch * (span(f, 1.43, 1.56, 1.58, 1.78) - 0.34 * span(f, 1.74, 1.89, 1.91, 2.17));
    const soften = press * (0.76 + 0.24 * side * s);
    const listen = 0.035 * s * x + 0.024 * y + 0.012 * breath + 0.024 * peek;
    const relax = 0.15 * soften + 0.103 * flick - listen;
    // pose() left the exact head-local socket and orientation on each ear.
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-relax, s * relax, -s * relax));
    const fan = 0.012 * breath + 0.02 * y + 0.083 * soften + 0.016 * peek;
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * fan * (1 - 0.23 * j), s * (0.61 * fan + 0.012 * s * x)));
    }
    const close = mix(blink(t - 0.011 * i), 1, content);
    lids(cat, i, close, gazeX, gazeY);
  }
  syncBones(cat);
}
