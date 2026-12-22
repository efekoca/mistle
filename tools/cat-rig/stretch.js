import { pose, syncBones, solveJoint, upperLength, foreLength, tailLength, tailCount } from './motion.js';
import { v, q, curve, pi, tau } from './shape.js';

export const stretchFrames = 318;

const pulse = (f, a, b) => Math.sin(pi * curve(a, b, f));
const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const forward = v(0, 0, 1);
const toward = (a, b) => q().setFromUnitVectors(forward, b.clone().sub(a).normalize());

function front({ s, shoulder, elbow, wrist, paw }, f, lower, bow, press, lean) {
  const near = s < 0;
  // The far paw leads the reach. Bring the near paw home first, with
  // both pads down briefly at each transfer of weight.
  const [a, b, c, d] = near ? [61, 96, 209, 241] : [25, 58, 244, 275];
  const reach = span(f, a, b, c, d);
  const lift = pulse(f, a, b) + pulse(f, c, d);
  const pitch = lift * (0.22 - 0.37 * reach);
  paw.p.add(
    v(s * ((near ? 0.024 : -0.003) * reach + 0.038 * lift), 0.12 * lift, (near ? 0.773 : 0.712) * reach),
  );
  paw.q.copy(q(pitch, s * (0.062 + 0.041 * reach)));
  // Rotate around the pad centre, preserving the seated wrist offset.
  wrist.p.copy(paw.p).add(
    v(0, 0.0397, -0.099)
      .applyQuaternion(q(0, -s * 0.062))
      .applyQuaternion(paw.q),
  );

  // Each shoulder follows its paw forward, then draws back as the
  // second paw lands. Keep a little flex even at full extension.
  const sh = shoulder.p;
  sh.x += lean + s * (0.062 * lower + 0.019 * lift);
  sh.y += -0.288 * lower - 0.19 * bow - 0.029 * press - 0.29 * s * lean;
  sh.z += 0.117 * reach - (near ? 0.149 : 0.178) * bow - 0.039 * press;
  const delta = wrist.p.clone().sub(sh);
  const behind = v(s * (0.18 * lower + 0.09 * lift), -delta.z, delta.y);
  solveJoint(elbow.p, sh, wrist.p, upperLength, foreLength, behind);
  shoulder.q.copy(toward(sh, elbow.p));
  elbow.q.copy(toward(elbow.p, wrist.p));
  wrist.q.copy(elbow.q);
}

function hind({ s, haunch, knee, hock, foot }, rise, press, lean) {
  // Roll the heel up around the fixed toes. Transport the seated knee pole
  // with the hip-to-heel line so the stifle keeps folding forward.
  const thigh = knee.p.clone().sub(haunch.p);
  const shin = hock.p.clone().sub(knee.p);
  const axis = hock.p.clone().sub(haunch.p).normalize();
  hock.p
    .sub(foot.p)
    .applyQuaternion(q(0.611 * rise + 0.055 * press))
    .add(foot.p);
  haunch.p.add(
    v(0.18 * lean - 0.035 * s * rise, 0.343 * rise + 0.035 * press, -0.052 * rise - 0.042 * press),
  );
  const pole = thigh
    .clone()
    .applyQuaternion(q().setFromUnitVectors(axis, hock.p.clone().sub(haunch.p).normalize()));
  solveJoint(knee.p, haunch.p, hock.p, thigh.length(), shin.length(), pole);
  haunch.q.premultiply(q().setFromUnitVectors(thigh.normalize(), knee.p.clone().sub(haunch.p).normalize()));
  knee.q.premultiply(q().setFromUnitVectors(shin.normalize(), hock.p.clone().sub(knee.p).normalize()));
  hock.q.copy(toward(hock.p, foot.p));
}

function plume(tail, f, rise, press) {
  const p = tail[0].p
    .clone()
    .add(v(0.055 * rise, 0.648 * rise + 0.048 * press, -0.114 * rise - 0.042 * press));
  for (const [i, bone] of tail.entries()) {
    const u = i / tailCount;
    const t = f - 24 * u;
    const lift = span(t, 49, 128, 188, 284);
    const curl = pulse(t, 97, 157) - 0.72 * pulse(t, 151, 213);
    const pitch = 0.12 + 1.06 * curve(0, 0.6, u) + (0.97 + 0.37 * curl) * curve(0.56, 1, u);
    const sweep = 0.34 + 0.21 * Math.sin(tau * (t / 152 - 0.26 * u));
    bone.q.slerp(q(-pitch, pi + sweep), lift);
    // Let the tip anticipate the push, then curl once more as the
    // haunches settle. Rebuild positions from tangents after both turns.
    const time = f - 9 * u;
    const flick =
      0.21 * pulse(time, 3, 54) -
      0.14 * pulse(time, 47, 95) +
      0.19 * pulse(time, 248, 289) -
      0.067 * pulse(time, 285, 309);
    bone.q.multiply(q(-flick * curve(0.48, 0.96, u)));
    bone.p.copy(p);
    p.addScaledVector(forward.clone().applyQuaternion(bone.q), tailLength / tailCount);
  }
}

function face(cat, f, lower, bow, press, lean, breath) {
  const { head, neck, ears, bell } = cat.joint;
  const inv = head.q.clone().invert();
  const look = span(f, 5, 48, 211, 287);
  const nod = pulse(f, 14, 83);
  const lift = pulse(f, 178, 251);
  const nuzzle = pulse(f, 117, 193);
  const settle = pulse(f, 266, 303);
  head.p.add(
    v(
      0.67 * lean + 0.028 * lower,
      breath - 0.302 * lower - 0.288 * bow - 0.046 * press - 0.059 * nod + 0.052 * lift - 0.033 * settle,
      0.261 * lower + 0.142 * bow - 0.036 * press + 0.043 * nod + 0.041 * lift,
    ),
  );
  head.q.slerp(
    q(
      0.047 + 0.173 * nod + 0.084 * press - 0.212 * lift,
      -0.48 + 0.115 * nod - 0.124 * bow + 0.083 * nuzzle - 0.119 * lift,
      -0.034 - 0.054 * press + 0.088 * nuzzle - 0.47 * lean + 0.123 * lift,
    ),
    look,
  );
  head.q.multiply(q(0.061 * settle, -0.038 * settle, 0.046 * settle));
  neck.p.add(
    v(0.8 * lean, breath - 0.265 * lower - 0.137 * bow - 0.019 * press, 0.164 * lower + 0.045 * bow),
  );
  neck.q.multiply(q(0.197 * lower + 0.391 * bow, 0, -0.37 * lean));
  // Slide the pendant around the strap into the gap between the paws.
  const slide = 0.52 * span(f, 17, 65, 249, 292) - 0.071 * bow;
  bell.p
    .set(0.482 * Math.sin(slide), -0.026, 0.482 * Math.cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q.multiply(q(0.101 * bow - 0.075 * lift + 0.05 * settle, slide, -0.74 * lean));

  const relax = span(f, 65, 124, 192, 266);
  const delta = head.q.clone().multiply(inv);
  const smile = cat.mouth.morphTargetInfluences;
  smile[0] += (0.99 - smile[0]) * relax;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = f - 0.8 * i;
    const flick = pulse(f - 11 * i, 211, 227) - 0.38 * pulse(f - 11 * i, 224, 243);
    const ease = relax + 1.2 * flick;
    ear.p
      .set(0.464 * s, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    ear.q.premultiply(delta).multiply(q(-0.105 * ease, s * 0.098 * ease, -s * 0.119 * ease));
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.multiply(q(0, -s * 0.042 * look * (1 - 0.24 * j), s * (0.034 * lift - 0.04 * relax)));
    }
    const close = 0.36 * pulse(t, 28, 75) + span(t, 76, 117, 186, 224) + span(t, 261, 273, 276, 294);
    cat.gaze[i].x += 0.024 * nod - 0.021 * lift;
    cat.gaze[i].y += 0.015 * lift - 0.027 * nod;
    cat.gaze[i].multiplyScalar(1 - close);
    for (const eye of cat.eyes[i]) {
      const shut = curve(0.47, 1, close);
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
  }
}

export function stretchPose(cat, frame) {
  const f = ((frame % stretchFrames) + stretchFrames) % stretchFrames;
  pose(cat, 0);
  if (!f) return;
  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  const breath = 0.01 * Math.sin((2 * tau * f) / stretchFrames);
  // Start with a shallow crouch. As the heels rise, sink through the
  // shoulders and shift back for a final push before lifting the chin.
  const lower = span(f, 15, 72, 244, 294);
  const rise = span(f, 42, 120, 183, 268);
  const bow = span(f, 79, 132, 185, 222);
  const press = pulse(f, 105, 192);
  const lean =
    -0.044 * pulse(f, 13, 59) +
    0.041 * pulse(f, 52, 101) -
    0.015 * pulse(f, 90, 143) +
    0.019 * pulse(f, 124, 193) +
    0.04 * pulse(f, 200, 242) -
    0.043 * pulse(f, 235, 282);

  hips.p.add(v(0.18 * lean, 0.411 * rise + 0.05 * press, -0.028 * rise - 0.042 * press));
  hips.q.multiply(q(0.554 * rise + 0.054 * press));
  lumbar.p.add(
    v(0.36 * lean, 0.162 * rise - 0.06 * lower + 0.012 * press + breath, -0.029 * rise - 0.036 * press),
  );
  lumbar.q.multiply(q(0.501 * lower + 0.683 * rise, 0, -0.32 * lean));
  ribs.p.add(
    v(
      0.72 * lean,
      -0.17 * lower - 0.111 * bow - 0.026 * press + breath,
      0.043 * lower - 0.057 * bow - 0.018 * press,
    ),
  );
  ribs.q.multiply(q(0.798 * lower + 0.479 * bow, 0, -0.61 * lean));
  chest.p.add(
    v(
      lean,
      -0.298 * lower - 0.253 * bow - 0.03 * press + breath,
      0.223 * lower - 0.071 * bow - 0.028 * press,
    ),
  );
  chest.q.multiply(q(0.964 * lower + 0.286 * bow, 0, -0.88 * lean));
  for (const leg of legs) {
    front(leg, f, lower, bow, press, lean);
    hind(leg, rise, press, lean);
  }
  plume(tail, f, rise, press);
  face(cat, f, lower, bow, press, lean, breath);
  syncBones(cat);
}
