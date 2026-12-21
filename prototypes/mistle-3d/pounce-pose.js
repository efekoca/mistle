import { playPose, snowball } from './play.js';
import { syncBones, upperLength, foreLength, tailCount, tailLength } from './motion.js';
import { curve, mix, pi, q, v } from './shape.js';

const pulse = (f, a, b) => Math.sin(pi * curve(a, b, f));
const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const forward = v(0, 0, 1);
const stride = 0.81;
const point = (a, b) => q().setFromUnitVectors(forward, b.clone().sub(a).normalize());

// Integrate the push and the landing on either side of free flight.
// In the middle the spine travels at constant speed along the ball lane.
function leap(f) {
  const t = Math.min(15, Math.abs(f - 123));
  const height = 0.0045 * (t < 7 ? 105 - t * t : (7 / 8) * (15 - t) ** 2);
  const run = t < 7 ? t : 11 - (15 - t) ** 2 / 16;
  return { height, travel: 0.5 + (Math.sign(f - 123) * run) / 22 };
}

function sway(f) {
  return (
    -0.085 * pulse(f, 62, 78) +
    0.11 * pulse(f, 74, 93) -
    0.128 * pulse(f, 89, 105) +
    0.032 * pulse(f, 101, 112)
  );
}

// Intersect two rigid links in the plane of the bend.
function fold(joint, a, b, upper, lower, pole) {
  const axis = b.clone().sub(a);
  const d = axis.length();
  axis.divideScalar(d);
  const reach = (upper ** 2 + d ** 2 - lower ** 2) / (2 * d);
  pole.addScaledVector(axis, -pole.dot(axis)).normalize();
  joint
    .copy(a)
    .addScaledVector(axis, reach)
    .addScaledVector(pole, Math.sqrt(upper ** 2 - reach ** 2));
}

function front({ s, shoulder, elbow, wrist, paw }, f, low, height, dz, lean, spring) {
  const near = s < 0;
  // Draw each pad back once. The far one braces while the near
  // one stays raised to meet the original play clip's catching pose.
  const [a, b, up, down] = near ? [50, 65, 107, 138] : [34, 49, 109, 132];
  const back = span(f, a, b, up, down);
  const step = pulse(f, a, b);
  const fly = pulse(f, up, down);
  const stretch = pulse(f, up, near ? 137 : 131);
  paw.p.lerp(v(0.383 * s, 0.1173, near ? 0.19 : 0.12), back);
  paw.p.x += s * (0.046 * step + 0.084 * fly);
  paw.p.y += 0.112 * step + (near ? 0.453 : 0.47) * fly;
  paw.p.z += (near ? 0.405 : 0.205) * stretch;
  paw.q.slerp(q(0, s * 0.09), back).premultiply(q(-0.14 * step + 0.21 * fly - 0.29 * stretch));
  wrist.p.copy(paw.p).add(
    v(0, 0.0397, -0.099)
      .applyQuaternion(q(0, -s * 0.062))
      .applyQuaternion(paw.q),
  );
  const sh = shoulder.p;
  sh.lerp(v(0.297 * s, 0.583, 0.611), low);
  sh.add(v(lean + 0.022 * s * fly, height + 0.072 * spring - 0.25 * s * lean, dz + 0.076 * stretch));
  // Tuck the reaching shoulder under the collar before solving to the fixed wrist.
  if (near) sh.addScaledVector(v(0.045, -0.06, -0.02), pulse(f, 105, down));
  const d = wrist.p.clone().sub(sh);
  const open = (near ? 0.29 * curve(105, 126, f) : 0) - 0.21 * s * low;
  const pole = v(0, -d.z, d.y).applyAxisAngle(d.normalize(), -open);
  fold(elbow.p, sh, wrist.p, upperLength, foreLength, pole);
  const hanging = q()
    .setFromUnitVectors(v(0, -1, 0), elbow.p.clone().sub(sh).normalize())
    .multiply(q(pi / 2));
  shoulder.q.copy(point(sh, elbow.p)).slerp(hanging, curve(0.02, 0.31, Math.abs(open)));
  elbow.q.copy(point(elbow.p, wrist.p));
  wrist.q.copy(elbow.q);
}

function rear({ s, haunch, knee, hock, foot }, f, high, height, dz, wiggle, load) {
  const thigh = knee.p.clone().sub(haunch.p);
  const shin = hock.p.clone().sub(knee.p);
  const line = hock.p.clone().sub(haunch.p).normalize();
  const [a, b, up, down] = s < 0 ? [29, 41, 116, 136] : [17, 29, 115, 134];
  // Alternate two short steps per side. The haunch leads the pelvis
  // partway into each step, keeping the heel buried in the fur.
  const retreat = (curve(a, b, f) + curve(a + 24, b + 24, f)) / 2;
  const back = retreat - curve(up, down, f);
  const step = pulse(f, a, b) + pulse(f, a + 24, b + 24);
  const fly = pulse(f, up, down);
  const push = span(f, 109, 118, 122, down);
  // Let the toes trail the stifles as the heels unfold in flight.
  const trail = pulse(f, up, down - 1);
  const roll = 0.365 * high + 0.038 * step + 0.615 * push + 0.46 * s * wiggle + 0.275 * trail;
  // Rebuild the heel around the fixed pad, then transport the seated
  // stifle pole with the moving hip-to-heel line.
  hock.p.sub(foot.p).applyQuaternion(q(roll));
  foot.p.add(v(0.029 * s * step, 0.079 * step + 0.238 * fly, -(0.87 - 0.025 * s) * back - 0.212 * trail));
  foot.q.multiply(q(-0.14 * step + 0.78 * fly));
  hock.p.add(foot.p);
  hock.q.copy(point(hock.p, foot.p));
  haunch.p.lerp(v(0.317 * s, 0.706, -0.34), high);
  const lead = 0.67 * stride * (curve(17, 65, f) - retreat);
  haunch.p.add(v(0.71 * wiggle, height - 0.065 * load + 0.26 * s * wiggle, dz + lead - 0.068 * s * wiggle));
  const axis = hock.p.clone().sub(haunch.p).normalize();
  const pole = thigh.clone().applyQuaternion(q().setFromUnitVectors(line, axis));
  fold(knee.p, haunch.p, hock.p, thigh.length(), shin.length(), pole);
  haunch.q.premultiply(q().setFromUnitVectors(thigh.normalize(), knee.p.clone().sub(haunch.p).normalize()));
  knee.q.premultiply(q().setFromUnitVectors(shin.normalize(), hock.p.clone().sub(knee.p).normalize()));
}

function plume(tail, f, high, height, dz, wiggle, load) {
  const p = tail[0].p.clone().add(v(1.12 * wiggle, height + 0.385 * high - 0.1 * load, dz - 0.06 * high));
  for (const [i, bone] of tail.entries()) {
    const u = i / tailCount;
    const t = f - 9 * u;
    const tip = curve(0.35, 1, u);
    const sweep = 0.39 + 1.62 * sway(t) + 0.19 * pulse(t, 24, 69) - 0.22 * pulse(t, 95, 131);
    const pitch = 0.36 - 0.55 * curve(0.04, 0.66, u) - 1.25 * tip + 0.45 * tip * pulse(t, 93, 122);
    bone.q.slerp(q(pitch, pi + sweep), span(t, 21, 56, 106, 129));
    bone.p.copy(p);
    p.addScaledVector(forward.clone().applyQuaternion(bone.q), tailLength / tailCount);
  }
}

function focus(cat, f, low, height, dz, lean, spring, ball) {
  const { head, ears, neck, bell } = cat.joint;
  const notice = pulse(f, 5, 34);
  const watch = span(f, 7, 31, 123, 138);
  const aim = ball ? ball.clone() : snowball.point(f);
  head.p.lerp(v(-0.034, 1.012, 0.987), low);
  head.p.add(v(0.41 * lean, height + 0.064 * notice + 0.04 * spring, dz + 0.045 * notice));
  // A very short roll is already below the chin. Make space above the
  // bell and track the last part with the eyes as the shoulders load.
  head.p.y += 0.041 * low * curve(5.32, 2.42, aim.z) * curve(132, 108, f);
  aim.sub(head.p);
  const pitch = Math.atan2(-aim.y, aim.z);
  const nod = 0.57 * Math.tanh(1.4 * pitch) + 0.062 * low;
  head.q.slerp(q(nod, Math.atan2(aim.x, aim.z) - 0.197, -0.046 + 0.154 * notice - 0.038 * spring), watch);
  neck.p.lerp(v(-0.01, 0.689, 0.735), low);
  neck.p.add(v(lean, height + 0.022 * notice + 0.032 * spring - 0.045 * pulse(f, 100, 138), dz));
  neck.q.slerp(q(0.368, -0.326, -0.6 * lean), low);
  const slide = mix(Math.atan2(bell.position.x, bell.position.z), 0.336, low);
  bell.p
    .set(0.482 * Math.sin(slide), -0.026, 0.482 * Math.cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q.slerp(q(-0.465, 0, -0.83 * lean), low);
  bell.q.premultiply(q(0.171 * pulse(f, 106, 124) - 0.151 * pulse(f, 119, 138)));

  cat.mouth.morphTargetInfluences[0] += 0.19 * notice + 0.13 * low;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = f - 2 * i;
    const twitch = pulse(t, 2, 18) - 0.45 * pulse(t, 15, 29) + 0.41 * pulse(t, 86, 101);
    const rake = 0.117 * low + 0.17 * spring - 0.123 * twitch;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(-rake, s * rake, -s * 0.82 * rake));
    for (const [j, w] of cat.whiskers[i].entries()) {
      const fan = 0.052 * watch - 0.137 * spring;
      w.quaternion.multiply(q(0, -s * fan * (1 - 0.21 * j), s * (0.036 * notice - 0.045 * spring)));
    }
    const look = curve(2, 12, t) * (1 - curve(125, 138, f));
    const gaze = cat.gaze[i];
    gaze.x = mix(gaze.x, s * 0.009 + 0.035 + 0.017 * notice, look);
    gaze.y = mix(gaze.y, -0.012 - 0.061 * pitch, look);
    gaze.clampLength(0, 0.0715);
  }
}

export function pouncePose(cat, frame, ball) {
  const f = Math.max(0, frame);
  playPose(cat, f);
  if (!f || f >= snowball.catchAt) return;
  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  const { height, travel } = leap(f);
  const high = span(f, 18, 49, 115, 138);
  const low = span(f, 26, 64, 110, 138);
  const wiggle = sway(f);
  const bob = 0.31 * sway(f - 2);
  const load = pulse(f, 96, 118);
  const dip = 0.019 * pulse(f, 52, 73) + 0.026 * pulse(f, 95, 114);
  const spring = pulse(f, 105, 128);
  const lean = -0.049 * pulse(f, 28, 50) + 0.042 * pulse(f, 44, 67) - 0.14 * wiggle;
  const rearZ = stride * (travel - curve(17, 65, f)) - 0.06 * load + 0.19 * wiggle;
  const frontZ = stride * (travel - curve(30, 63, f)) - 0.024 * load;
  hips.p.lerp(v(0, 0.785, -0.485), high);
  hips.p.add(v(wiggle, height + bob - 0.094 * load, rearZ));
  hips.q.slerp(q(0.146, -0.91 * wiggle, 0.86 * wiggle), high);
  lumbar.p.lerp(v(0, 0.747, -0.116), low);
  lumbar.p.add(v(0.68 * wiggle, height + 0.54 * bob - 0.057 * load, mix(rearZ, frontZ, 0.36)));
  lumbar.q.slerp(q(0.169, -1.13 * wiggle, 0.38 * wiggle), low);
  ribs.p.lerp(v(0, 0.679, 0.217), low);
  ribs.p.add(v(0.24 * wiggle + 0.63 * lean, height - 0.59 * dip + 0.04 * spring, mix(rearZ, frontZ, 0.72)));
  ribs.q.slerp(q(0.206 - 0.258 * spring, -0.69 * wiggle, -0.8 * lean), low);
  chest.p.lerp(v(0, 0.614, 0.552), low);
  chest.p.add(v(lean, height - dip + 0.076 * spring, frontZ));
  chest.q.slerp(q(0.205 - 0.34 * spring, -0.24 * wiggle, -0.83 * lean), low);
  for (const leg of legs) {
    front(leg, f, low, height - dip, frontZ, lean, spring);
    rear(leg, f, high, height + bob, rearZ, wiggle, load);
  }
  plume(tail, f, high, height + bob, rearZ, wiggle, load);
  focus(cat, f, low, height - dip, frontZ, lean, spring, ball);
  syncBones(cat);
}
