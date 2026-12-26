import { v, q, curve, mix, rad, pi, tau } from './shape.js';

export const frames = 520,
  fps = 60,
  tailCount = 20,
  tailLength = 1.795;
export const upperLength = 0.415,
  foreLength = 0.465;
export const phases = [
  [0, 'Seated'],
  [27, 'Lowering'],
  [96, 'Resting'],
  [129, 'Lying down'],
  [194, 'Asleep'],
  [416, 'Waking'],
  [498, 'Seated'],
];
const pulse = (f, start, end) => Math.sin(pi * curve(start, end, f));
const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const axes = (bone, p, r) => {
  bone.p.copy(p);
  bone.q.copy(r);
};
const axisZ = v(0, 0, 1);
const toward = (a, b) => q().setFromUnitVectors(axisZ, v().subVectors(b, a).normalize());

// Put a two-link joint on the circle about the line between its endpoints.
// Project the bend direction into this plane, including during weight shifts.
export function solveJoint(joint, from, to, upper, lower, pole) {
  const axis = to.clone().sub(from);
  const length = axis.length();
  axis.divideScalar(length);
  const along = (upper ** 2 + length ** 2 - lower ** 2) / (2 * length);
  pole.addScaledVector(axis, -axis.dot(pole)).normalize();
  joint
    .copy(from)
    .addScaledVector(axis, along)
    .addScaledVector(pole, Math.sqrt(upper ** 2 - along ** 2));
}

// Keep at least one front paw planted. The second reach finishes
// before the chin arrives and the first return follows the head lift.
const nearSteps = [53, 79, 150, 174, 425, 451];
const farSteps = [32, 52, 125, 148, 453, 478];
function foreleg(leg, f, low, rest, breath, lean) {
  const { s, shoulder, elbow, wrist, paw } = leg;
  const near = s < 0;
  const [a, b, c, d, e, g] = near ? nearSteps : farSteps;
  const plant = 1 - curve(e, g, f);
  const footZ =
    0.48 + plant * (curve(a, b, f) * (near ? 0.412 : 0.334) + curve(c, d, f) * (near ? 0.215 : 0.277));
  const lift = 0.089 * pulse(f, a, b) + 0.047 * pulse(f, c, d) + 0.104 * pulse(f, e, g);
  const x = s * (0.353 - (near ? 0.096 : 0.005) * curve(c, d, f) * plant);
  const pitch = 0.19 * pulse(f, a, b) - 0.2 * pulse(f, e, g);
  // The scapula lowers with the ribs. Release the loaded shoulder
  // as the paw returns so the two-link chain can fold without locking.
  const sink = 0.068 * span(f, 71, 102, 416, 444) + 0.021 * rest;
  const sh = v(
    s * (0.221 + 0.027 * low) + lean,
    0.976 - 0.26 * low - 0.023 * rest + 0.005 * breath - sink - s * lean * 0.23,
    0.526 - 0.071 * low + 0.065 * rest,
  );
  const w = v(x, 0.157 + lift, footZ);
  // Two-link analytic IK. The wrist tracks a planted target independently
  // and the elbow bends toward the haunches.
  const delta = w.clone().sub(sh);
  const length = delta.length();
  const along = (upperLength ** 2 - foreLength ** 2 + length ** 2) / (2 * length);
  const bend = Math.sqrt(Math.max(0, upperLength ** 2 - along ** 2));
  const behind = v(0, -delta.z, delta.y).normalize();
  const joint = sh
    .clone()
    .addScaledVector(delta, along / length)
    .addScaledVector(behind, bend);
  axes(shoulder, sh, toward(sh, joint));
  axes(elbow, joint, toward(joint, w));
  axes(wrist, w, elbow.q);
  axes(paw, v(x, 0.1173 + lift, footZ + 0.099 + 0.022 * curve(c, d, f) * plant), q(pitch, s * 0.062, 0));
}

function rearLeg({ s, haunch, knee, hock, foot }, low, rest, breath) {
  const drop = 0.013 * low + 0.004 * rest;
  const hip = v(0.342 * s + 0.04 * s * low, 0.544 - drop + 0.005 * breath, -0.306 - 0.052 * low);
  const k = hip.clone().add(v(s * 0.022, -0.174, 0.249));
  const heel = v(0.383 * s, 0.191, -0.472);
  const toe = v(0.403 * s, 0.1173, 0.096);
  axes(haunch, hip, q(-0.21 + 0.31 * low, 0.124 * s, 0.115 * s));
  axes(knee, k, toward(k, heel));
  axes(hock, heel, toward(heel, toe));
  axes(foot, toe, q(0, 0.046 * s, 0));
}

function tailFK(tail, f, low, rest, breath, sleeping) {
  const step = tailLength / tailCount;
  const p = v(-0.081, 0.337 + 0.034 * low + 0.004 * breath * (1 - sleeping), -0.754 - 0.103 * low);
  const tangent = v();
  for (let i = 0; i <= tailCount; i++) {
    const u = i / tailCount;
    const trail = span(f, 38 + 18 * u, 94 + 34 * u, 422 + 12 * u, 481 + 21 * u);
    // Let one small curl travel to the tip instead of swinging the
    // whole plume while the head is resting on the paws.
    const phase = f - 5 * u;
    const twitch = pulse(phase, 309, 333) - 0.2 * pulse(phase, 331, 352);
    const lift = pulse(f, 412 + 7 * u, 454 + 11 * u);
    const tip = curve(0.54, 1, u);
    const bob = (1 - sleeping) * Math.sin(tau * ((3 * f) / frames - 0.31 * u));
    const pitchSit =
      -32 + 39 * curve(0.008, 0.32, u) + 99 * curve(0.239, 0.783, u) + 26 * curve(0.71, 1, u);
    const pitchFlat = -34 + 34 * curve(0.0, 0.451, u) + (26 - 13 * rest) * curve(0.694, 0.982, u);
    const yaw = mix(-33 + 14 * u, -63 + 81 * curve(0.05, 0.97, u), trail);
    const swing = tip * (6 * bob + 13 * lift + 7 * twitch);
    const pitch = mix(pitchSit, pitchFlat, trail) + tip * (3 * bob + 9 * twitch + 13 * lift);
    const r = q(-pitch * rad, pi - (yaw + swing) * rad, 0);
    tangent.set(0, 0, 1).applyQuaternion(r);
    // The capsule chain has constant segment length. Deflect the
    // tangent along the support plane before a ring penetrates it.
    const floor = 0.19 - 0.063 * curve(0.25, 0.98, u);
    if (p.y + step * tangent.y < floor) {
      const dy = Math.max(-1, Math.min(1, (floor - p.y) / step));
      r.copy(q(-Math.asin(dy), pi - (yaw + swing) * rad, 0));
      tangent.set(0, 0, 1).applyQuaternion(r);
    }
    axes(tail[i], p, r);
    p.addScaledVector(tangent, step);
  }
}

export function pose(cat, frame) {
  const f = ((frame % frames) + frames) % frames;
  const { hips, lumbar, ribs, chest, neck, head, ears, bell, legs, tail } = cat.joint;
  const low = span(f, 31, 98, 441, 495);
  const rest = span(f, 129, 194, 419, 455);
  const hipsLow = span(f, 44, 106, 445, 492);
  const sleeping = span(f, 171, 194, 415, 442);
  // Three quiet breaths per loop. A shorter rise and a longer release
  // keep the rib cage moving while the sleeping head remains supported.
  const respiratoryPhase = (3 * tau * f) / frames;
  const breath = 0.15 + 0.675 * Math.sin(respiratoryPhase + 0.188 * Math.sin(respiratoryPhase));
  // Move over the supporting leg before the other foot leaves the floor.
  const lean =
    -0.035 * pulse(f, 23, 53) +
    0.034 * pulse(f, 46, 84) -
    0.014 * pulse(f, 117, 150) +
    0.016 * pulse(f, 144, 176) +
    0.032 * pulse(f, 416, 453) -
    0.034 * pulse(f, 448, 486);
  const bend = pulse(f, 35, 76) - 0.71 * pulse(f, 443, 481);
  const up = pulse(f, 421, 470);
  axes(
    hips,
    v(0, 0.619 - 0.068 * hipsLow + 0.007 * breath, -0.425 - 0.109 * hipsLow),
    q(-0.26 + 0.215 * hipsLow),
  );
  axes(
    lumbar,
    v(0.28 * lean, 0.766 - 0.201 * hipsLow + 0.015 * breath, -0.111 - 0.068 * hipsLow),
    q(-0.511 + 0.494 * hipsLow, 0, -0.18 * lean),
  );
  axes(
    ribs,
    v(0.72 * lean, 0.928 - 0.37 * low - 0.011 * rest + 0.02 * breath, 0.153 + 0.031 * low),
    q(-0.715 + 0.779 * low, 0, -0.61 * lean),
  );
  axes(
    chest,
    v(lean, 1.083 - 0.454 * low - 0.052 * rest + 0.016 * breath, 0.312 + 0.252 * low),
    q(-0.958 + 1.091 * low, 0, -0.88 * lean),
  );
  for (const leg of legs) {
    foreleg(leg, f, low, rest, breath, lean);
    rearLeg(leg, hipsLow, rest, breath);
  }
  tailFK(tail, f, low, rest, breath, sleeping);
  const nod = span(f, 36, 96, 431, 488);
  const chin = span(f, 134, 193, 418, 448);
  const settle = 0.036 * pulse(f, 85, 107) + 0.027 * pulse(f, 477, 503);
  const headY = 1.488 - 0.36 * nod - 0.408 * chin + 0.01 * breath * (1 - sleeping) - settle + 0.055 * up;
  const attention = Math.sin(((tau * f) / frames) * 2) * (1 - sleeping);
  const peek = pulse(f, 484, 524) + pulse(f, -36, 4);
  const drift = pulse(f, 12, 71) - 0.64 * pulse(f, 96, 167);
  const yaw =
    -0.753 + 0.044 * bend + 0.012 * rest + 0.046 * attention - 0.093 * up - 0.082 * peek - 0.102 * drift;
  const pitch = -0.075 + 0.11 * nod + 0.026 * chin + 0.054 * bend - 0.086 * up - 0.045 * peek;
  const roll =
    0.046 + 0.045 * attention - 0.09 * low - 0.115 * chin + 0.053 * up + 0.049 * peek - 0.037 * drift;
  const headZ = 0.612 + 0.266 * nod + 0.191 * chin + 0.036 * bend;
  axes(head, v(-0.085 + 0.65 * lean, headY, headZ), q(pitch, yaw, roll));
  axes(
    neck,
    v(-0.01 + 0.8 * lean, headY - 0.427 + 0.328 * chin - 0.045 * up, 0.481 + 0.203 * nod + 0.016 * rest),
    q(0.177 + 0.222 * low + 0.462 * rest, -0.547 + 0.068 * bend, 0.029 * attention - 0.26 * lean),
  );
  // The collar rolls as the chin descends, bringing the bail into
  // the space between the forepaws. Keep the pendant free of the bib.
  const slide = span(f, 27, 88, 450, 495);
  const loopRadius = 0.482 - 0.012 * rest;
  const phi = 0.526 * slide - 0.055 * rest + 0.039 * pulse(f, 153, 194);
  const bellPoint = v(loopRadius * Math.sin(phi), -0.026, loopRadius * Math.cos(phi))
    .applyQuaternion(neck.q)
    .add(neck.p);
  axes(
    bell,
    bellPoint,
    q(-0.434 + 0.084 * bend + 0.12 * rest, -0.493 + 0.48 * slide, 0.04 * bend + 0.026 * attention),
  );
  const look = pulse(f, 4, 46) - 0.67 * pulse(f, 87, 141) - 0.74 * pulse(f, 427, 466);
  cat.mouth.morphTargetInfluences[0] = Math.min(
    1,
    0.18 + 0.43 * pulse(f, 17, 53) + 0.73 * sleeping + 0.46 * peek,
  );
  for (let i = 0; i < 2; i++) {
    const sign = i === 0 ? -1 : 1;
    const flick =
      i === 0
        ? pulse(f, 268, 281) - 0.43 * pulse(f, 278, 293) - 0.28 * pulse(f, 477, 510)
        : pulse(f, 402, 418) - 0.4 * pulse(f, 415, 428) + 0.27 * pulse(f, 9, 33);
    // A small independent turn, with less tilt than a full ear flick.
    const listen = (0.52 * peek + 0.47 * Math.abs(look)) * (1 - sleeping);
    const r = q(
      -0.045 - 0.137 * sleeping - 0.126 * flick + 0.045 * listen,
      sign * (0.176 - 0.078 * listen + 0.092 * flick) + 0.025 * look,
      -sign * (0.044 + 0.073 * rest + 0.108 * flick - 0.043 * listen),
    );
    for (const [index, whisker] of cat.whiskers[i].entries()) {
      const forward = (0.039 * listen + 0.021 * pulse(f, 432, 472)) * (1 - 0.23 * index);
      const lift = 0.022 * listen - 0.045 * sleeping;
      whisker.rotation.set(0, -sign * forward, sign * lift, 'YXZ');
    }
    const p = v(sign * 0.464, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    axes(ears[i], p, head.q.clone().multiply(r));
    // A quick blink, then a smaller half blink before the long, relaxed
    // narrowing. The chin settles only once both eyes have closed.
    const t = f - i * 0.75;
    const blink = span(t, 21, 29, 31, 42);
    const half = 0.328 * pulse(t, 54, 80);
    const tired = 0.452 * span(t, 76, 101, 187, 201) + 0.094 * pulse(t, 97, 148);
    const sleep = span(t, 155, 186, 416, 436);
    const wake = 0.532 * span(t, 399, 413, 441, 488) - 0.073 * pulse(t, 433, 460);
    const close = mix(blink + half + tired + wake, 1, sleep);
    cat.gaze[i].set(
      (0.009 * sign - 0.038 * look + 0.021 * peek) * (1 - close),
      (0.016 * peek - 0.024 * look) * (1 - close),
    );
    for (const eye of cat.eyes[i]) {
      // Overlap the influences so the lids glide through the middle
      // pose without halting there or exceeding the weight budget.
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
      eye.position.set(
        0.006 * (drift - 0.52 * peek - 0.44 * up) * (1 - close),
        0.005 * (peek + up - 0.73 * drift) * (1 - close),
        0,
      );
    }
  }
  syncBones(cat);
}

// All clips solve in model space and finish with the same parent-relative pose.
// A bone of another size leaves the ones on it as they are.
export function syncBones(cat, sizes = new Map()) {
  for (const b of cat.bones) {
    const size = sizes.get(b) ?? 1, base = sizes.get(b.parent) ?? 1;
    b.scale.setScalar(size / base);
    if (!b.parent.isBone) {
      b.position.copy(b.p);
      b.quaternion.copy(b.q);
    } else {
      const inv = b.parent.q.clone().invert();
      b.position.subVectors(b.p, b.parent.p).applyQuaternion(inv).divideScalar(base);
      b.quaternion.multiplyQuaternions(inv, b.q).normalize();
    }
  }
  cat.root.updateMatrixWorld(true);
  cat.rig.update();
}
