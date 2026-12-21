import { pose, syncBones, solveJoint, tailCount, tailLength, upperLength, foreLength } from './motion.js';
import { v, q, pi, tau, rad, curve, mix } from './shape.js';

export const desktopWalkClips = ['rise', 'stand', 'start', 'walk', 'stop', 'sit', 'stretch'];

// Match the orthographic camera. The resident supplies horizontal travel,
// while the skeleton moves relative to that same ground-space path.
const STRIDE_PT = 16;
export const desktopWalkStride = STRIDE_PT / (18 * Math.sin(63 * rad));
const HALF_SWING = 0.2;
const HEAD_YAW = -0.54;
const PAW_Y = 0.1173;

const { sin, cos, max, min, floor, sqrt, asin } = Math;
const clamp01 = (t) => max(0, min(1, t));
const wrap01 = (t) => ((t % 1) + 1) % 1;
const pulse = (a, b, t) => sin(pi * curve(a, b, t));
const span = (a, b, c, d, t) => curve(a, b, t) * (1 - curve(c, d, t));
const forward = v(0, 0, 1);
const toward = (a, b) => q().setFromUnitVectors(forward, v().subVectors(b, a).normalize());

function blend(bone, p, r, weight) {
  bone.p.lerp(p, weight);
  bone.q.slerp(r, weight);
}

// One stride to accelerate, two at cruising speed, one to brake. Integrating
// smoothstep gives half a stride of travel at either end. Keep the same
// distance law as the scheduler, including the first and last paw plants.
const ramp = (u) => u ** 3 * (1 - 0.5 * u);
const distance = (phase) => {
  if (phase <= 1) return ramp(phase);
  if (phase >= 3) return 3 - ramp(4 - phase);
  return phase - 0.5;
};

const pawZBase = (front) => (front ? 0.598 : -0.36);
const pawXBase = (s, front) => s * (front ? 0.316 : 0.329);
const pawLiftHeight = (front) => (front ? 0.139 : 0.112);

function seatedTarget(s, front) {
  return {
    p: v(s * (front ? 0.353 : 0.403), PAW_Y, front ? 0.579 : 0.096),
    yaw: s * (front ? 0.062 : 0.046),
    pitch: 0,
    lift: 0,
  };
}

function standTarget(s, front) {
  return {
    p: v(pawXBase(s, front), PAW_Y, pawZBase(front)),
    yaw: s * 0.043,
    pitch: 0,
    lift: 0,
  };
}

// Each hind paw follows the forepaw on its side into the vacated footprint.
// The first and last partial steps shorten instead of marching in place.
function stepTarget(phase, s, front) {
  const offset = (front ? 0.5 : 0.29) + (s > 0 ? 0.5 : 0);
  const mid = floor(phase - offset + 0.5) + offset;
  const from = max(0, min(3, mid - 1));
  const to = max(0, min(3, mid));
  const swing = clamp01((phase - mid + HALF_SWING) / (2 * HALF_SWING));
  // Clear the toes of the forepaw before the hind paw swings through.
  const time = swing + (front ? 0.15 : -0.15) * swing * (1 - swing);
  const u = curve(0, 1, time);
  const lift = sin(pi * time) ** 1.6 * sqrt(to - from);
  const z = mix(from, to, u) - distance(phase);
  return {
    p: v(
      pawXBase(s, front) + s * 0.006 * lift,
      PAW_Y + (front ? 0.142 : 0.126) * lift,
      pawZBase(front) + desktopWalkStride * z,
    ),
    yaw: s * (0.043 + 0.035 * lift),
    pitch: lift * (0.18 - 0.424 * time),
    lift,
  };
}

function stepTransition(from, to, a, b, t, liftHeight, s, front) {
  const u = curve(a, b, t);
  const lift = sin(pi * u);
  const scale = liftHeight / pawLiftHeight(front);
  const p = from.p.clone().lerp(to.p, u);
  p.y += liftHeight * lift;
  p.x += s * 0.025 * scale * lift;
  return {
    p,
    yaw: mix(from.yaw, to.yaw, u),
    pitch: scale * lift * (0.19 - 0.41 * u),
    lift,
  };
}

// Follow the rib cage as the shoulder glides forward over the wrist.
function foreleg(leg, target, rise, sway, bob, step = 0) {
  const { s, shoulder, elbow, wrist, paw } = leg;
  const { p, yaw, pitch, lift } = target;
  paw.p.copy(p);
  paw.q.copy(q(pitch, yaw, 0));
  wrist.p.copy(p).add(v(0, 0.0397, -0.099).applyQuaternion(q(pitch, yaw - s * 0.062)));
  const sh = shoulder.p;
  // Take weight on the planted shoulder and glide the other over the rib cage.
  const load = 0.044 * step + mix(0.036, -0.008, step) * lift + s * sway * mix(-0.24, 0.2, step);
  sh.lerp(v(0.251 * s + sway, 0.915 + bob + load, 0.422 + 0.064 * step), rise);
  sh.z += rise * (0.32 - 0.17 * step) * (wrist.p.z - sh.z);
  const back = step * curve(0.55, 0.18, wrist.p.z);
  sh.z += 0.034 * back + 0.05 * step * lift;
  sh.y += 0.021 * back;
  const d = wrist.p.clone().sub(sh);
  const behind = v(s * (0.254 - 0.125 * step) * rise, -d.z, d.y);
  solveJoint(elbow.p, sh, wrist.p, upperLength, foreLength, behind);
  const aim = elbow.p.clone().sub(sh).normalize();
  const swing = q()
    .setFromUnitVectors(v(0, -1, 0), aim)
    .multiply(q(pi / 2));
  shoulder.q.copy(toward(sh, elbow.p)).slerp(swing, rise);
  elbow.q.copy(toward(elbow.p, wrist.p));
  wrist.q.copy(elbow.q);
}

// Lift the thigh clear of the stepping paw without rolling the hip with every toe movement.
function hindleg(leg, target, rise, sway, bob, step = 0) {
  const { s, haunch, knee, hock, foot } = leg;
  const { p, yaw, pitch, lift } = target;
  const reach = p.z + 0.36;
  const hip = v(
    0.282 * s + sway,
    0.755 + 0.1 * step + bob + mix(0.041, 0.02, step) * lift,
    -0.453 - 0.087 * step + mix(0.28, 0.086, step) * reach,
  );
  blend(haunch, hip, q(-0.18 - (0.68 - 0.38 * step) * reach, 0.08 * s, 0.066 * s), rise);
  const angle = 1.13 - mix(0.74, 1.4, step) * reach - mix(0.26, -0.06, step) * lift;
  const folded = hock.p.clone().sub(foot.p);
  const length = mix(folded.length(), 0.49, rise);
  const heel = v(0, sin(angle), -cos(angle)).applyQuaternion(q(0, yaw));
  hock.p.copy(folded.normalize().lerp(heel, rise)).setLength(length).add(p);
  if (step > 0) {
    // Transport the standing knee pole to the new hip-to-hock line. The
    // knee folds towards the chest as the toes pass under the pelvis.
    const thigh = v(s * 0.027, -0.158, 0.22);
    const neutral = standTarget(s, false);
    const axis = neutral.p
      .sub(v(0.282 * s, 0.755, -0.453))
      .addScaledVector(v(0, sin(1.13), -cos(1.13)).applyQuaternion(q(0, neutral.yaw)), 0.49);
    const shinLength = axis.distanceTo(thigh);
    const pole = thigh.clone().applyQuaternion(
      q().setFromUnitVectors(axis.normalize(), hock.p.clone().sub(hip).normalize()),
    );
    solveJoint(knee.p, hip, hock.p, thigh.length(), shinLength, pole);
  } else {
    knee.p.lerp(hip.clone().add(v(s * 0.027, -0.158, 0.22 + 0.26 * reach)), rise);
  }
  foot.p.copy(p);
  foot.q.copy(q(pitch, yaw));
  const rest = forward.clone().applyQuaternion(knee.q);
  const shin = hock.p.clone().sub(knee.p).normalize();
  knee.q.premultiply(q().setFromUnitVectors(rest, shin));
  hock.q.copy(toward(hock.p, p));
}

function applySpine(cat, rise, front, rear, bob, hipBob, breath = 0, gait = 0) {
  const { hips, lumbar, ribs, chest } = cat.joint;
  // A small counter-rotation travels from the pelvis to the chest.
  const twist = 1.45 * rear * gait;
  const slope = (hipBob - bob) * 0.65 * gait;
  const roll = 1.6 * gait - 1;
  blend(hips, v(rear, 0.925 + 0.059 * gait + hipBob, -0.501), q(-0.074 + slope, twist, rear * roll), rise);
  blend(lumbar, v(0.8 * rear, 0.969 + 0.034 * gait + 0.41 * hipBob, -0.17), q(-0.057 + slope, twist * 0.43, rear * roll), rise);
  blend(ribs, v(0.7 * front, 0.978 + 0.031 * gait + 0.64 * bob, 0.17), q(0.014 + slope, -twist * 0.43, front * roll), rise);
  blend(chest, v(front, 0.969 + 0.028 * gait + bob, 0.491), q(0.035 + slope, -twist, front * roll), rise);
  ribs.p.y += breath;
  chest.p.y += 0.9 * breath;
}

function applyPlume(tail, rise, followAt, waveAt, sway, floorGuard = false, height = 0) {
  const base = tail[0].p.lerp(v(sway, 0.923 + height, -0.872), rise);
  const p = base.clone();
  const stepLen = tailLength / tailCount;
  const tangent = v();
  for (let i = 0; i <= tailCount; i++) {
    const u = i / tailCount;
    const follow = followAt(u);
    const wave = waveAt(u);
    const pitch = 0.21 + 1.03 * curve(0, 0.53, u) + 0.093 * wave + (1.08 + 0.18 * wave) * curve(0.58, 1, u);
    const sweep = 0.19 * wave;
    const b = tail[i];
    b.q.slerp(q(-pitch, pi + sweep, 0), follow);
    tangent.copy(forward).applyQuaternion(b.q);
    if (floorGuard) {
      const floor = 0.19 - 0.063 * curve(0.25, 0.98, u);
      if (p.y + stepLen * tangent.y < floor) {
        const dy = max(-1, min(1, (floor - p.y) / stepLen));
        const yaw = Math.atan2(tangent.x, tangent.z);
        b.q.copy(q(-asin(dy), yaw, 0));
        tangent.copy(forward).applyQuaternion(b.q);
      }
    }
    b.p.copy(p);
    p.addScaledVector(tangent, stepLen);
  }
}

function applyLook(cat, rise, weight, sway, bob, nod, walkAmp, phase, earFlick = [0, 0], breath = 0) {
  const { head, neck, bell, ears } = cat.joint;
  const yaw = HEAD_YAW + walkAmp * (0.18 + 0.025 * sin(tau * phase - 0.4));
  const original = head.q.clone().invert();
  const balance = walkAmp * cos(2 * tau * phase);
  const height = 1.37 + 0.054 * walkAmp + (0.47 + 0.32 * walkAmp) * bob;
  head.p.lerp(v(sway + 0.14 * sin(yaw), height, 0.847 - 0.018 * balance), rise);
  head.p.y += 0.64 * breath - 0.08 * nod;
  head.p.z += 0.032 * nod;
  head.q.slerp(
    q(
      0.018 + 0.031 * balance + 0.13 * nod,
      yaw,
      0.018 * sin(tau * phase) * walkAmp,
    ),
    weight,
  );
  const delta = head.q.clone().multiply(original);
  const tilt = yaw * 0.75;
  blend(neck, v(sway + 0.05 * sin(yaw), 0.967 + 0.05 * walkAmp + 0.68 * bob, 0.649), q(0.307, tilt, 0), rise);
  neck.p.y += 0.64 * breath - 0.043 * nod;
  bell.p.set(0, -0.026, 0.482).applyQuaternion(neck.q).add(neck.p);
  bell.q.slerp(
    q(-0.48 + 0.31 * walkAmp + 0.084 * sin(2 * tau * phase) * walkAmp, tilt, 0.092 * sin(tau * phase - 0.8) * walkAmp),
    rise,
  );
  for (const [i, ear] of ears.entries()) {
    const s = i === 0 ? -1 : 1;
    const flick = earFlick[i];
    ear.p
      .set(s * 0.464, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    ear.q
      .premultiply(delta)
      .multiply(q(-0.115 * flick + 0.021 * bob, s * 0.096 * flick, -s * 0.093 * flick));
    cat.gaze[i].y -= weight * (0.008 + 0.021 * nod);
  }
}

function applyStand(cat, breath = 0) {
  const bob = 0.5 * breath;
  applySpine(cat, 1, 0, 0, bob, 0, breath);
  for (const leg of cat.joint.legs) {
    foreleg(leg, standTarget(leg.s, true), 1, 0, bob);
    hindleg(leg, standTarget(leg.s, false), 1, 0, 0);
  }
  applyPlume(cat.joint.tail, 1, () => 1, () => 0, 0, false);
  applyLook(cat, 1, 1, 0, bob, 0, 0, 0, [0, 0], breath);
}

// A stroke or pickup can stop the root at any stride phase. Land the
// reaching pad first and keep its partner planted until it takes the load.
// Solve these shortened steps with the same joints as the moving gait.
function plant(phase, s, front, t) {
  const pad = stepTarget(phase, s, front);
  if (!t) return pad;
  const other = stepTarget(phase, -s, front);
  const target = standTarget(s, front);
  const first = pad.lift > other.lift || (pad.lift === other.lift && (s < 0) === front);
  const u = first ? curve(0, 0.5, t) : curve(0.5, 1, t);
  const distance = Math.abs(pad.p.z - target.p.z);
  const arc = Math.min(1, 5 * distance) * sin(pi * u) * (1 - pad.lift);
  pad.p.lerp(target.p, u);
  pad.p.y += 0.078 * arc;
  pad.lift = (1 - u) * pad.lift + 0.55 * arc;
  pad.pitch = (1 - u) * pad.pitch + 0.075 * arc;
  pad.yaw = mix(pad.yaw, target.yaw, u);
  return pad;
}

function applyGait(cat, phase, settle = 0) {
  const follow = 1 - curve(0, 1, settle);
  const speed = curve(0, 1, phase) * curve(4, 3, phase) * follow;
  // Wait for the second pad to clear the thigh before lowering the elbow.
  const standTall = curve(0, 0.62, phase) * curve(4, 3.38, phase) * (1 - curve(2 / 3, 1, settle));
  const front = -0.036 * cos(tau * phase - 0.08) * speed;
  const rear = 0.032 * sin(tau * phase - 0.08) * speed;
  const bob = 0.021 * cos(2 * tau * phase - 0.38) * speed;
  const hipBob = -0.018 * cos(2 * tau * phase - 0.29) * speed;
  applySpine(cat, 1, front, rear, bob, hipBob, 0, speed);
  for (const leg of cat.joint.legs) {
    foreleg(leg, plant(phase, leg.s, true, settle), 1, front, bob, standTall);
    hindleg(leg, plant(phase, leg.s, false, settle), 1, rear, hipBob, standTall);
  }
  applyPlume(
    cat.joint.tail,
    1,
    () => 1,
    (u) => speed * (0.74 * sin(pi * (phase - 0.72 * u)) - 0.28 * sin(tau * (phase - 0.29 * u))),
    rear,
    false,
    cat.joint.hips.p.y - 0.925,
  );
  applyLook(cat, 1, 1, front * 0.55, bob, 0, speed, phase);
}

// Twelve entry phases per stride, each with seven intermediate samples.
// The exact first and last frames already exist in the gait and stand.
export const plantSamples = 7;
const strideSamples = 12 * plantSamples;
export const plants = { plantStart: strideSamples, plantWalk: 2 * strideSamples, plantStop: strideSamples };

export function desktopPlant(cat, id, i) {
  const start = id === 'plantStart' ? 0 : id === 'plantWalk' ? 1 : 3;
  const phase = start + (floor(i / plantSamples) + 0.5) / 12;
  const t = (1 + i % plantSamples) / (plantSamples + 1);
  pose(cat, 0);
  applyGait(cat, phase, t);
  syncBones(cat);
  return curve(0, 0.5, min(phase, 4 - phase)) * (1 - curve(0, 1, t));
}

function applyRise(cat, t) {
  if (t === 0) return;
  const r = curve(0.06, 0.92, t);
  const weight = curve(0.04, 0.86, t);
  const nod = 0.65 * pulse(0.04, 0.58, t);
  const swayF = -0.025 * pulse(0.08, 0.34, t) + 0.025 * pulse(0.66, 0.92, t);
  const swayR = 0.032 * pulse(0.26, 0.58, t) - 0.032 * pulse(0.56, 0.88, t);
  applySpine(cat, r, swayF, swayR, 0, 0);
  for (const leg of cat.joint.legs) {
    const s = leg.s;
    const fWin = s > 0 ? [0.1, 0.32] : [0.68, 0.9];
    const hWin = s < 0 ? [0.28, 0.56] : [0.58, 0.86];
    foreleg(
      leg,
      stepTransition(seatedTarget(s, true), standTarget(s, true), fWin[0], fWin[1], t, 0.055, s, true),
      r,
      swayF,
      0,
    );
    hindleg(
      leg,
      stepTransition(seatedTarget(s, false), standTarget(s, false), hWin[0], hWin[1], t, 0.112, s, false),
      r,
      swayR,
      0,
    );
  }
  applyPlume(
    cat.joint.tail,
    r,
    (u) => curve(0.1 + 0.18 * u, 0.72 + 0.24 * u, t),
    () => 0,
    swayR,
    true,
  );
  const flick = [0.5 * pulse(0.06, 0.38, t), 0.5 * pulse(0.14, 0.46, t)];
  applyLook(cat, r, weight, swayF, 0, nod, 0, 0, flick);
}

function applySit(cat, t) {
  if (t === 1) return;
  const r = 1 - curve(0.14, 0.94, t);
  const weight = 1 - curve(0.12, 0.94, t);
  const nod = 0.58 * pulse(0.28, 0.88, t);
  const swayF = 0.025 * pulse(0.04, 0.3, t) - 0.025 * pulse(0.62, 0.9, t);
  const swayR = -0.032 * pulse(0.12, 0.46, t) + 0.032 * pulse(0.44, 0.78, t);
  applySpine(cat, r, swayF, swayR, 0, 0);
  for (const leg of cat.joint.legs) {
    const s = leg.s;
    const fWin = s < 0 ? [0.06, 0.28] : [0.64, 0.88];
    const hWin = s > 0 ? [0.14, 0.44] : [0.46, 0.76];
    foreleg(
      leg,
      stepTransition(standTarget(s, true), seatedTarget(s, true), fWin[0], fWin[1], t, 0.055, s, true),
      r,
      swayF,
      0,
    );
    hindleg(
      leg,
      stepTransition(standTarget(s, false), seatedTarget(s, false), hWin[0], hWin[1], t, 0.112, s, false),
      r,
      swayR,
      0,
    );
  }
  applyPlume(
    cat.joint.tail,
    r,
    (u) => 1 - curve(0.08 + 0.16 * u, 0.74 + 0.22 * u, t),
    () => 0,
    swayR,
    true,
  );
  const flick = [0.45 * pulse(0.52, 0.86, t), 0.45 * pulse(0.6, 0.92, t)];
  applyLook(cat, r, weight, swayF, 0, nod, 0, 0, flick);
}

// Bow stretch starting from and returning smoothly to stand, preserving
// stretch.js's silhouette, alternating paw reach, high tail and happy face.
function applyStretch(cat, t) {
  applyStand(cat, 0);
  if (t === 0 || t === 1) return;
  const { hips, lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;
  const lower = span(0.05, 0.24, 0.76, 0.93, t);
  const hindLift = span(0.12, 0.36, 0.58, 0.85, t);
  const bow = span(0.24, 0.42, 0.58, 0.72, t);
  const press = pulse(0.32, 0.62, t);
  const lean =
    -0.04 * pulse(0.04, 0.2, t) +
    0.038 * pulse(0.17, 0.34, t) -
    0.014 * pulse(0.3, 0.46, t) +
    0.018 * pulse(0.42, 0.6, t) +
    0.036 * pulse(0.62, 0.77, t) -
    0.038 * pulse(0.73, 0.9, t);
  const breath = 0.01 * sin(tau * t) * span(0.04, 0.16, 0.84, 0.96, t);

  hips.p.add(v(0.18 * lean, 0.135 * hindLift + 0.035 * press, 0.01 * hindLift - 0.032 * press));
  hips.q.copy(q(-0.074 + 0.38 * hindLift + 0.05 * press, 0, -0.18 * lean));
  lumbar.p.add(
    v(0.36 * lean, -0.075 * lower - 0.03 * bow + 0.015 * hindLift + breath, -0.02 * bow - 0.02 * press),
  );
  lumbar.q.copy(q(-0.057 + 0.42 * lower + 0.28 * hindLift + 0.06 * press, 0, -0.32 * lean));
  ribs.p.add(
    v(0.72 * lean, -0.2 * lower - 0.14 * bow - 0.026 * press + breath, -0.03 * bow - 0.018 * press),
  );
  ribs.q.copy(q(0.014 + 0.34 * lower + 0.22 * bow, 0, -0.61 * lean));
  chest.p.add(
    v(lean, -0.24 * lower - 0.2 * bow - 0.03 * press + breath, -0.04 * bow - 0.028 * press),
  );
  chest.q.copy(q(0.035 + 0.18 * lower + 0.1 * bow, 0, -0.88 * lean));

  for (const leg of legs) {
    const { s, shoulder, elbow, wrist, paw, haunch, knee, hock, foot } = leg;
    const near = s < 0;
    const [a, b, c, d] = near ? [0.2, 0.34, 0.64, 0.78] : [0.05, 0.19, 0.79, 0.93];
    const reach = span(a, b, c, d, t);
    const lift = pulse(a, b, t) + pulse(c, d, t);
    const pitch = lift * (0.22 - 0.37 * reach);
    const yaw = s * (0.043 + 0.055 * reach);
    paw.p.add(
      v(
        s * ((near ? 0.042 : 0.024) * reach + 0.036 * lift),
        0.12 * lift,
        (near ? 0.72 : 0.7) * reach,
      ),
    );
    paw.q.copy(q(pitch, yaw, 0));
    wrist.p.copy(paw.p).add(v(0, 0.0397, -0.099).applyQuaternion(q(pitch, yaw - s * 0.062)));
    const sh = shoulder.p;
    sh.x += lean + s * (0.048 * lower + 0.019 * lift);
    sh.y += -0.23 * lower - 0.16 * bow - 0.02 * press - 0.25 * s * lean;
    sh.z += 0.13 * reach - (near ? 0.1 : 0.13) * bow - 0.025 * press;
    const delta = wrist.p.clone().sub(sh);
    const behind = v(s * (0.254 + 0.09 * lift), -delta.z, delta.y);
    solveJoint(elbow.p, sh, wrist.p, upperLength, foreLength, behind);
    const aim = elbow.p.clone().sub(sh).normalize();
    shoulder.q
      .setFromUnitVectors(v(0, -1, 0), aim)
      .multiply(q(pi / 2));
    elbow.q.copy(toward(elbow.p, wrist.p));
    wrist.q.copy(elbow.q);

    // Hind paws stay firmly planted at stand; haunches rise and heels open cleanly.
    const restShin = forward.clone().applyQuaternion(knee.q);
    haunch.p.add(v(0.18 * lean, 0.155 * hindLift + 0.032 * press, -0.02 * hindLift - 0.025 * press));
    haunch.q.copy(q(-0.18 - 0.25 * hindLift - 0.05 * press, 0.08 * s, 0.066 * s));
    knee.p.copy(haunch.p).add(v(s * 0.027, -0.158 + 0.04 * hindLift, 0.22 - 0.03 * hindLift));
    const angle = 1.13 + 0.32 * hindLift + 0.05 * press;
    hock.p
      .set(0, sin(angle), -cos(angle))
      .applyQuaternion(q(0, s * 0.043))
      .multiplyScalar(0.49)
      .add(foot.p);
    knee.q.premultiply(q().setFromUnitVectors(restShin, hock.p.clone().sub(knee.p).normalize()));
    hock.q.copy(toward(hock.p, foot.p));
  }

  // Tail lifts high in counterbalance and returns smoothly to stand plume.
  const tailBase = tail[0].p
    .clone()
    .add(v(0.05 * hindLift + 0.18 * lean, 0.125 * hindLift + 0.035 * press, -0.035 * hindLift - 0.032 * press));
  const tp = tailBase.clone();
  const stepLen = tailLength / tailCount;
  for (let i = 0; i <= tailCount; i++) {
    const u = i / tailCount;
    const tu = t - 0.075 * u;
    const liftT = span(0.14, 0.4, 0.6, 0.88, tu);
    const curl = pulse(0.28, 0.49, tu) - 0.72 * pulse(0.46, 0.67, tu);
    const standPitch = 0.21 + 1.03 * curve(0, 0.53, u) + 1.08 * curve(0.58, 1, u);
    const stretchPitch = 0.12 + 1.06 * curve(0, 0.6, u) + (0.97 + 0.37 * curl) * curve(0.56, 1, u);
    const pitch = mix(standPitch, stretchPitch, liftT);
    const sweep = liftT * (0.28 + 0.18 * sin(tau * (tu * 2 - 0.26 * u)));
    const b = tail[i];
    b.q.copy(q(-pitch, pi + sweep, 0));
    b.p.copy(tp);
    tp.addScaledVector(forward.clone().applyQuaternion(b.q), stepLen);
  }

  // Head, neck, bell, ears, eyes and happy stretch expression.
  const inv = head.q.clone().invert();
  const look = span(0.03, 0.18, 0.68, 0.92, t);
  const nod = pulse(0.05, 0.28, t);
  const liftH = pulse(0.56, 0.8, t);
  const nuzzle = pulse(0.36, 0.62, t);
  const settle = pulse(0.82, 0.96, t);
  head.p.add(
    v(
      0.67 * lean + 0.025 * lower,
      breath - 0.24 * lower - 0.25 * bow - 0.045 * press - 0.045 * nod + 0.05 * liftH - 0.025 * settle,
      0.08 * lower + 0.07 * bow - 0.03 * press + 0.03 * nod + 0.03 * liftH,
    ),
  );
  head.q.slerp(
    q(
      0.047 + 0.15 * nod + 0.08 * press - 0.19 * liftH,
      HEAD_YAW + 0.06 + 0.09 * nod - 0.1 * bow + 0.08 * nuzzle - 0.1 * liftH,
      -0.03 - 0.05 * press + 0.08 * nuzzle - 0.42 * lean + 0.11 * liftH,
    ),
    look,
  );
  head.q.multiply(q(0.05 * settle, -0.03 * settle, 0.04 * settle));
  neck.p.add(v(0.8 * lean, breath - 0.2 * lower - 0.14 * bow - 0.019 * press, 0.04 * lower + 0.02 * bow));
  neck.q.multiply(q(0.18 * lower + 0.3 * bow, 0, -0.35 * lean));
  const slide = 0.48 * span(0.06, 0.22, 0.78, 0.92, t) - 0.06 * bow;
  bell.p
    .set(0.482 * sin(slide), -0.026, 0.482 * cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q.multiply(q(0.1 * bow - 0.07 * liftH + 0.04 * settle, slide, -0.7 * lean));

  const relax = span(0.2, 0.38, 0.62, 0.84, t);
  const headDelta = head.q.clone().multiply(inv);
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] += (0.99 - smile[0]) * relax;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const tu = t - 0.0025 * i;
    const flick = pulse(0.66 + 0.035 * i, 0.72 + 0.035 * i, t) - 0.38 * pulse(0.7 + 0.035 * i, 0.76 + 0.035 * i, t);
    const ease = relax + 1.1 * flick;
    ear.p
      .set(0.464 * s, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    ear.q.premultiply(headDelta).multiply(q(-0.105 * ease, s * 0.098 * ease, -s * 0.119 * ease));
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * 0.042 * look * (1 - 0.24 * j), s * (0.034 * liftH - 0.04 * relax)));
    }
    const close =
      0.35 * pulse(0.09, 0.24, tu) + span(0.24, 0.37, 0.62, 0.75, tu) + span(0.82, 0.86, 0.87, 0.93, tu);
    cat.gaze[i].x += 0.024 * nod - 0.021 * liftH;
    cat.gaze[i].y += 0.015 * liftH - 0.027 * nod;
    cat.gaze[i].multiplyScalar(1 - close);
    for (const eye of cat.eyes[i]) {
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
  }
}

export function desktopWalk(cat, id, t) {
  if (!Number.isFinite(t)) throw new RangeError('Expected finite normalized time t, got ' + t);
  pose(cat, 0);
  if (id === 'rise') {
    const u = clamp01(t);
    if (!u) return;
    applyRise(cat, u);
  } else if (id === 'stand') {
    const u = clamp01(t);
    const breath = 0.01 * 0.5 * (1 - cos(tau * u));
    applyStand(cat, breath);
  } else if (id === 'start') {
    applyGait(cat, clamp01(t));
  } else if (id === 'walk') {
    applyGait(cat, 1 + 2 * wrap01(t));
  } else if (id === 'stop') {
    applyGait(cat, 3 + clamp01(t));
  } else if (id === 'sit') {
    const u = clamp01(t);
    if (u === 1) return;
    applySit(cat, u);
  } else if (id === 'stretch') {
    applyStretch(cat, clamp01(t));
  } else {
    throw new RangeError('Unknown desktop walk clip: ' + id);
  }
  syncBones(cat);
}
