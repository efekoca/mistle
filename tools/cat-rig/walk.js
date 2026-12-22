import { pose, syncBones, tailCount, tailLength, upperLength, foreLength } from './motion.js';
import { v, q, pi, tau, curve, mix } from './shape.js';

export const walkFrames = 600;
export const walkPhases = [
  [0, 'Seated'],
  [30, 'Rising'],
  [80, 'Walking'],
  [146, 'Turning'],
  [263, 'Walking back'],
  [374, 'Returning'],
  [511, 'Sitting'],
  [576, 'Seated'],
];

const { sin, cos } = Math;
const pulse = (a, b, t) => sin(pi * curve(a, b, t));
const span = (a, b, c, d, t) => curve(a, b, t) * (1 - curve(c, d, t));
const forward = v(0, 0, 1);
const toward = (a, b) => q().setFromUnitVectors(forward, v().subVectors(b, a).normalize());
function blend(bone, p, r, weight) {
  bone.p.lerp(p, weight);
  bone.q.slerp(r, weight);
}

// Measure both the path and the contacts in strides. Integrate a smooth
// ramp in speed over the first and last stride, with no drift while seated.
function ramp(t, width) {
  if (t >= width) return t;
  const u = Math.max(0, (t + width) / (2 * width));
  return width * u ** 3 * (2 - u);
}
const distance = (t) => ramp(t, 0.5) - ramp(t - 12, 0.5);
const stride = 0.9;
const radius = (3 * stride) / pi;
const circuit = { bearing: 0.39, offset: 0.95 };

// Two straights and two semicircles. Round the heading at the joins so
// the shoulders can enter a bend while the pelvis is still on the straight.
function heading(t, { offset, bearing }) {
  const u = t + offset;
  const corner = (s) => ramp(s, 0.55) - ramp(s - 3, 0.55);
  return bearing * curve(0, 1, Math.min(t, 12 - t)) - (pi / 3) * (corner(u - 3) + corner(u - 9));
}

function path(t, route) {
  const { offset, bearing } = route;
  const s = distance(t);
  const side = (s + offset) % 12 < 6 ? 1 : -1;
  const u = (s + offset) % 6;
  const a = (pi / 3) * Math.max(0, u - 3);
  const z =
    side * (stride * Math.min(u, 3) + radius * sin(a)) + (side < 0 ? 3 * stride : 0) - stride * offset;
  const x = radius * (side * cos(a) - 1);
  const yaw = heading(s, route);
  return {
    p: v(x * cos(bearing) + z * sin(bearing), 0, z * cos(bearing) - x * sin(bearing)),
    yaw,
    turn: heading(s + 0.4, route) - heading(s - 0.4, route),
  };
}

// Each touchdown samples the route once, at the middle of the upcoming
// stance. The entire sole, including its heading, stays fixed in world space.
function plant(t, s, front, route) {
  if (t <= 0 || t >= 12) {
    return {
      p: v(s * (front ? 0.353 : 0.403), 0.1173, front ? 0.579 : 0.096),
      yaw: (t <= 0 ? 0 : -tau) + s * (front ? 0.062 : 0.046),
    };
  }
  const { p, yaw, turn } = path(t, route);
  const z = front ? 0.598 : -0.36 + 0.105 * curve(11, 11.28, t);
  p.add(v(s * (front ? 0.316 : 0.329) + 0.14 * turn, 0.1173, z).applyQuaternion(q(0, yaw)));
  return { p, yaw: yaw + z * turn + s * 0.043 };
}

const swing = 0.465;
const halfStance = (1 - swing) / 2;

function step(t, body, s, front, route, settle) {
  // Same-side hind paw leads the forepaw by a sixth of a stride.
  // The first push uses the folded hind legs already under the body.
  const start = (front ? -0.2 : 0.64) + (s > 0 ? 0.5 : 0);
  // Give the last forepaw time to make room for the folding hind feet.
  // Complete the current forestep just before a rest. Delay the next
  // hind lift until departure. The four world-space targets stay fixed.
  const clock = front ? t + settle : t - settle - 0.21 * curve(11.12, 11.84, t);
  const n = Math.max(0, Math.floor(clock - start));
  const liftOff = start + n;
  const u = liftOff - halfStance >= 12 ? 0 : curve(0, swing, clock - liftOff);
  const from = plant(n === 0 ? 0 : liftOff - halfStance, s, front, route);
  const to = plant(liftOff + 1 - halfStance, s, front, route);
  const lift = sin(pi * u);
  const p = from.p.lerp(to.p, u).sub(body.p).applyQuaternion(q(0, -body.yaw));
  p.y += (front ? 0.139 : 0.112) * lift;
  p.x += (s * 0.025 - 0.113 * body.turn) * lift;
  const pitch = lift * (0.19 - 0.41 * u);
  const yaw = mix(from.yaw, to.yaw, u) - body.yaw;
  return { p, yaw, pitch, lift };
}

function foreleg(leg, target, rise, sway, turn, bob) {
  const { s, shoulder, elbow, wrist, paw } = leg;
  const { p, yaw, pitch, lift } = target;
  paw.p.copy(p);
  paw.q.copy(q(pitch, yaw, 0));
  wrist.p.copy(p).add(v(0, 0.0397, -0.099).applyQuaternion(q(pitch, yaw - s * 0.062)));
  // Slide the scapula along the ribcage with the reach. The remaining
  // distance is solved with fixed-length upper and lower arm segments.
  const sh = shoulder.p;
  sh.lerp(
    v(
      0.251 * s + sway + 0.12 * turn,
      0.915 + bob + 0.036 * lift - s * sway * 0.24,
      0.422 - 0.073 * turn * s,
    ),
    rise,
  );
  sh.z += rise * 0.32 * (wrist.p.z - sh.z);
  const d = wrist.p.clone().sub(sh);
  const length = d.length();
  const along = (upperLength ** 2 - foreLength ** 2 + length ** 2) / (2 * length);
  const bend = Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2));
  // The elbow clears the ribcage as the scapula rolls out. Reject the
  // component along the wrist axis to preserve both segment lengths.
  const behind = v(s * 0.254 * rise, -d.z, d.y);
  behind.addScaledVector(d, -behind.dot(d) / d.lengthSq()).normalize();
  elbow.p
    .copy(sh)
    .addScaledVector(d, along / length)
    .addScaledVector(behind, bend);
  // Transport the down-facing shoulder to the solved direction. Using
  // the spine axis for this rotation twists the sleeve on the inside turn.
  const aim = elbow.p.clone().sub(sh).normalize();
  const swing = q()
    .setFromUnitVectors(v(0, -1, 0), aim)
    .multiply(q(pi / 2));
  shoulder.q.copy(toward(sh, elbow.p)).slerp(swing, rise);
  elbow.q.copy(toward(elbow.p, wrist.p));
  wrist.q.copy(elbow.q);
}

function hindleg(leg, target, rise, sway, turn, bob) {
  const { s, haunch, knee, hock, foot } = leg;
  const { p, yaw, pitch, lift } = target;
  const reach = p.z + 0.36;
  const hip = v(
    0.282 * s + sway + 0.101 * turn,
    0.755 + bob + 0.041 * lift,
    -0.453 + 0.28 * reach + s * 0.093 * turn,
  );
  blend(haunch, hip, q(-0.18 - 0.68 * reach, -0.38 * turn + 0.08 * s, 0.066 * s), rise);
  knee.p.lerp(hip.clone().add(v(s * 0.027, -0.158, 0.22 + 0.26 * reach)), rise);
  const angle = 1.13 - 0.74 * reach - 0.26 * lift;
  // Fold about the toes. Interpolating heel positions directly would
  // shorten the foot and push the heel mesh below the floor as we sit.
  const folded = hock.p.clone().sub(foot.p);
  const length = mix(folded.length(), 0.49, rise);
  const heel = v(0, sin(angle), -cos(angle)).applyQuaternion(q(0, yaw));
  hock.p.copy(folded.normalize().lerp(heel, rise)).setLength(length).add(p);
  foot.p.copy(p);
  foot.q.copy(q(pitch, yaw));
  // The shin points nearly along -Z. Rotate from its seated direction
  // to keep a consistent roll even when it passes directly behind the joint.
  const rest = forward.clone().applyQuaternion(knee.q);
  const shin = hock.p.clone().sub(knee.p).normalize();
  knee.q.premultiply(q().setFromUnitVectors(rest, shin));
  hock.q.copy(toward(hock.p, p));
}

function plume(tail, f, t, rise, sway, turn) {
  const base = tail[0].p.lerp(v(sway + 0.125 * turn, 0.923, -0.872), rise);
  const p = base.clone();
  for (let i = 0; i <= tailCount; i++) {
    const u = i / tailCount;
    const follow = span(34 + 24 * u, 90 + 27 * u, 498 + 15 * u, 564 + 27 * u, f);
    const wave = sin(pi * (t - 0.67 * u));
    const pitch = 0.21 + 1.03 * curve(0, 0.53, u) + (1.08 + 0.14 * wave) * curve(0.58, 1, u);
    const sweep = 0.19 * wave + 0.38 * turn + 0.18 * sin(0.39 * t - 2 * u);
    const b = tail[i];
    b.q.slerp(q(-pitch, pi + sweep, 0), follow);
    b.p.copy(p);
    p.addScaledVector(forward.clone().applyQuaternion(b.q), tailLength / tailCount);
  }
}

function look(cat, f, t, rise, turn, sway, bob, route) {
  const { head, neck, bell, ears } = cat.joint;
  const glance = span(3.27, 5.53, 7.14, 8.72, t);
  const lead = heading(distance(t + 0.72), route) - heading(distance(t), route);
  const headingYaw = -0.54 + 1.29 * glance + (0.48 + 0.47 * glance) * lead + 0.09 * sin(t * 2.16);
  const yaw = route.look?.(t, headingYaw) ?? headingYaw;
  const nod = pulse(21, 73, f) + 0.78 * pulse(510, 562, f);
  const weight = span(10, 62, 500, 578, f);
  const original = head.q.clone().invert();
  head.p.lerp(v(sway + 0.21 * turn + 0.14 * sin(yaw), 1.37 + 0.47 * bob, 0.847), rise);
  head.p.y -= 0.08 * nod;
  head.p.z += 0.032 * nod;
  head.q.slerp(
    q(0.018 + 0.021 * cos(2 * tau * t) + 0.13 * nod, yaw, 0.031 * sin(tau * t) - 0.068 * turn),
    weight,
  );
  const delta = head.q.clone().multiply(original);
  const tilt = yaw * 0.75;
  blend(
    neck,
    v(sway + 0.161 * turn + 0.05 * sin(yaw), 0.967 + 0.68 * bob, 0.649),
    q(0.307, tilt, -0.04 * turn),
    rise,
  );
  neck.p.y -= 0.043 * nod;
  bell.p.set(0, -0.026, 0.482).applyQuaternion(neck.q).add(neck.p);
  bell.q.slerp(q(-0.48 + 0.053 * sin(2 * tau * t), tilt, 0.092 * sin(tau * t - 0.8)), rise);
  for (const [i, ear] of ears.entries()) {
    const s = i === 0 ? -1 : 1;
    const flick = pulse(7 + 9 * i, 29 + 9 * i, f) + pulse(538 + 17 * i, 564 + 17 * i, f);
    ear.p
      .set(s * 0.464, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    ear.q
      .premultiply(delta)
      .multiply(q(-0.115 * flick + 0.021 * bob, s * 0.096 * flick, -s * 0.093 * flick));
    const time = f - i * 0.7;
    const close =
      span(24, 31, 33, 43, time) + span(286, 292, 294, 305, time) + span(538, 548, 551, 565, time);
    for (const eye of cat.eyes[i]) {
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
    cat.gaze[i].x += weight * (0.033 * lead + 0.016 * glance);
    cat.gaze[i].y -= weight * (0.008 + 0.021 * nod);
    cat.gaze[i].multiplyScalar(1 - close);
  }
}

// Ease the cadence a little around each bend without changing contacts.
export function stridePhase(f) {
  const beat = (f - 68) / 38;
  return beat + 0.104 * (sin((pi / 3) * (beat - 0.5)) + 0.5);
}

export function walkPose(cat, frame, route = circuit, settle = 0) {
  const f = ((frame % walkFrames) + walkFrames) % walkFrames;
  pose(cat, 0);
  if (!f) return;
  const { hips, lumbar, ribs, chest, legs, tail, neck, head } = cat.joint;
  // Continue breathing through the seam, returning exactly to the idle pose.
  const breath = 0.012 * sin((4 * tau * f) / walkFrames);
  ribs.p.y += breath;
  chest.p.y += 0.9 * breath;
  neck.p.y += 0.64 * breath;
  head.p.y += 0.64 * breath;
  const t = stridePhase(f);
  const body = path(t, route);
  const { turn } = body;
  const rise = span(29, 85, 510, 575, f);
  const walk = span(49, 86, 518, 545, f);
  const front = 0.039 * cos(tau * t) * walk;
  const rear = 0.036 * cos(tau * (t + 0.15)) * walk;
  const bob = 0.024 * cos(2 * tau * t - 0.48) * walk;
  const hipBob = 0.021 * cos(2 * tau * t + 1.45) * walk;
  blend(hips, v(rear + 0.104 * turn, 0.925 + hipBob, -0.501), q(-0.074, -0.45 * turn, -rear), rise);
  blend(lumbar, v(0.8 * rear, 0.969 + 0.41 * hipBob, -0.17), q(-0.057, -0.147 * turn, -rear), rise);
  blend(ribs, v(0.7 * front, 0.978 + 0.64 * bob, 0.17), q(0.014, 0.154 * turn, -front), rise);
  blend(chest, v(front + 0.094 * turn, 0.969 + bob, 0.491), q(0.035, 0.46 * turn, -front), rise);
  for (const leg of legs) {
    foreleg(leg, step(t, body, leg.s, true, route, settle), rise, front, turn, bob);
    hindleg(leg, step(t, body, leg.s, false, route, settle), rise, rear, turn, hipBob);
  }
  plume(tail, f, t, rise, rear, turn);
  look(cat, f, t, rise, turn, front, bob, route);
  const rotation = q(0, body.yaw);
  for (const b of cat.bones) {
    b.p.applyQuaternion(rotation).add(body.p);
    b.q.premultiply(rotation);
  }
  syncBones(cat);
}
