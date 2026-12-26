import { pose, syncBones, tailLength, tailCount } from './motion.js';
import { fitCoat } from './curl-coat.js';
import { foreleg } from './play.js';
import { curve, mix, pi, q, tau, v } from './shape.js';

export const curlFrames = 840;
export const asleepAt = 282;
export const wakeAt = 576;
const step = tailLength / tailCount;
const forward = v(0, 0, 1);
const pulse = (t, a, b) => Math.sin(pi * curve(a, b, t));
const span = (t, a, b, c, d) => curve(a, b, t) * curve(d, c, t);
const set = (bone, p, r, w) => {
  bone.p.lerp(p, w);
  bone.q.slerp(r, w);
};

function spine(cat, f, breath, round = span(f, 179, 251, 637, 710)) {
  const { hips, lumbar, ribs, chest } = cat.joint;
  const down = span(f, 32, 107, 726, 802);
  const shift =
    -0.032 * pulse(f, 23, 64) +
    0.043 * pulse(f, 54, 99) +
    0.031 * pulse(f, 712, 755) -
    0.032 * pulse(f, 748, 789);
  set(hips, v(0, 0.562 + 0.008 * breath, -0.53), q(-0.086), down);
  set(lumbar, v(0, 0.612 + 0.016 * breath, -0.181), q(-0.047), down);
  set(ribs, v(0, 0.629 + 0.019 * breath, 0.168), q(0.08), down);
  set(chest, v(0, 0.595 + 0.013 * breath, 0.531), q(0.16), down);
  hips.p.x += shift * 0.22;
  lumbar.p.x += shift * 0.5;
  ribs.p.x += shift * 0.83;
  chest.p.x += shift;
  set(hips, v(0.004, 0.56 + 0.004 * breath, -0.499), q(-0.1, 0.67, 0.16), round);
  set(lumbar, v(0.154, 0.612 + 0.019 * breath, -0.185), q(-0.069, 0.255, 0.239), round);
  set(ribs, v(0.159, 0.62 + 0.024 * breath, 0.167), q(0.067, -0.277, 0.23), round);
  set(chest, v(0.014, 0.583 + 0.009 * breath, 0.48), q(0.182, -0.714, 0.19), round);
  return { shift, down, round };
}

function hind(leg, f, down, round) {
  const { s, haunch, knee, hock, foot } = leg;
  const near = s < 0;
  const thigh = knee.p.clone().sub(haunch.p);
  const shinAxis = hock.p.clone().sub(knee.p);
  const shin = shinAxis.length();
  const axis = hock.p.clone().sub(haunch.p).normalize();
  const toe = foot.p.clone().sub(hock.p);
  const yaw = (s < 0 ? 0.413 : 0.59) * round;
  haunch.p.lerp(v(s * 0.348, 0.534, -0.46), down);
  haunch.p.lerp(s < 0 ? v(-0.268, 0.542, -0.36) : v(0.312, 0.532, -0.616), round);
  haunch.q.copy(q(-0.21 + 0.295 * down, 0.124 * s + yaw, 0.115 * s + 0.074 * round));
  // Set the near paw alongside the flank, with room for the far one
  // to step underneath. Only one hind foot leaves the ground at a time.
  const stepBack = near ? span(f, 29, 51, 780, 806) : span(f, 7, 29, 754, 780);
  hock.p.lerp(near ? v(-0.38, 0.191, -0.598) : v(0.375, 0.191, -0.642), stepBack);
  hock.p.y += 0.041 * Math.sin(pi * stepBack);
  const tuck = span(f, 190, 227, 641, 676);
  if (!near) {
    hock.p.lerp(v(0.096, 0.191, -0.689), tuck);
    hock.p.y += 0.062 * (pulse(f, 190, 227) + pulse(f, 641, 676));
  }
  const swivel = q(0, near ? -0.029 * stepBack : -0.222 * stepBack + 0.33 * tuck);
  toe.applyQuaternion(swivel);
  foot.p.copy(hock.p).add(toe);
  foot.q.premultiply(swivel);
  if (near) {
    // The planted toes bear the turn. Roll the hock about that fixed pad
    // instead of dragging the pad up through the belly with the pelvis.
    const pivot = span(f, 152, 212, 645, 714);
    toe.applyQuaternion(q(0.044 * Math.sin(pi * pivot), -0.185 * pivot));
    hock.p.copy(foot.p).sub(toe);
  }
  // Carry the seated bend plane with the hip-to-hock axis. Solve the
  // intersection of the two joint spheres so neither link stretches.
  const toward = hock.p.clone().sub(haunch.p);
  const reach = toward.length();
  toward.normalize();
  const along = (thigh.lengthSq() + reach * reach - shin * shin) / (2 * reach);
  const height = Math.sqrt(thigh.lengthSq() - along * along);
  const bend = thigh
    .addScaledVector(axis, -axis.dot(thigh))
    .normalize()
    .applyQuaternion(q().setFromUnitVectors(axis, toward))
    .applyAxisAngle(toward, -yaw * 0.65);
  knee.p.copy(haunch.p).addScaledVector(toward, along).addScaledVector(bend, height);
  // Transport the resting orientation to avoid a roll at the -Z pole.
  knee.q.premultiply(q().setFromUnitVectors(shinAxis.normalize(), hock.p.clone().sub(knee.p).normalize()));
  hock.q.copy(q().setFromUnitVectors(forward, toe.normalize()));
}

function mitten(leg, f, a, breath, twitch) {
  const { s, shoulder, paw } = leg;
  const { down, round, shift } = a;
  const near = s < 0;
  const [on, land, release, off] = near ? [60, 94, 710, 746] : [28, 59, 751, 782];
  // Clear the near paw before the far paw crosses the centre line.
  const [out, plant, rise, back] = near ? [175, 208, 670, 704] : [211, 244, 635, 667];
  const fold = span(f, on, land, release, off);
  const turn = span(f, out, plant, rise, back);
  const lift =
    0.115 * (pulse(f, on, land) + pulse(f, release, off)) +
    0.105 * (pulse(f, out, plant) + pulse(f, rise, back));
  const tuck = near ? turn : round;
  const sh = shoulder.p.clone().lerp(v(s * 0.239, 0.533 + 0.006 * breath, 0.534), down);
  sh.x += shift;
  sh.lerp(near ? v(-0.13, 0.5, 0.3) : v(0.227, 0.507, 0.505), tuck);
  const target = paw.p.clone().lerp(v(s * 0.233, 0.1173, near ? 0.71 : 0.723), fold);
  target.lerp(near ? v(-0.766, 0.1173, 0.344) : v(-0.461, 0.1173, 0.796), turn);
  target.y += lift + (near ? 0 : 0.032 * Math.abs(twitch));
  const yaw = mix(mix(s * 0.062, -s * 0.483, fold), near ? -1.677 : -1.358, turn);
  const hand = q(-0.81 * lift - (near ? 0 : 0.139 * twitch), yaw);
  foreleg(leg, sh, [target, hand], -s * (0.016 * down - (near ? 0.57 : 0.093) * tuck));
}

function tailPose(tail, f, a, calm) {
  const { down, round } = a;
  const p = tail[0].p
    .clone()
    .add(v(-0.015, 0.008, 0.091))
    .lerp(v(-0.098, 0.367, -0.796), down)
    .lerp(v(-0.233, 0.558, -0.769), round);
  for (const [i, b] of tail.entries()) {
    const u = i / tailCount;
    // Curl progressively from root to tip, keeping each link rigid.
    const low = span(f, 35 + 19 * u, 103 + 27 * u, 698 + 16 * u, 783 + 22 * u);
    const close = span(f, 156 + 31 * u, 229 + 33 * u, 600 + 19 * u, 679 + 26 * u);
    const tip = curve(0.48, 1, u);
    const flick =
      (pulse(f - 12 * u, 102, 155) -
        0.39 * pulse(f - 12 * u, 141, 181) +
        0.62 * pulse(f - 11 * u, 604, 645)) *
      (1 - calm);
    const lay = 1.104 + 1.703 * curve(0.03, 0.93, u) - 0.16 * tip * flick;
    // Leave the pelvis rearward, then wrap around the outside of the knee.
    const sweep =
      1.58 +
      1.648 * curve(-0.02, 0.882, u) -
      0.446 * curve(0.213, 0, u) -
      0.098 * pulse(f, 150, 243) * curve(0.69, 0.15, u);
    const pitch = 0.626 - 0.578 * curve(0.01, 0.372, u) - tip * (0.039 + 0.13 * flick);
    const drape = 0.56 - 0.555 * curve(0.03, 0.681, u) - 0.108 * tip;
    b.q.slerp(q(mix(pitch, drape, close), pi + mix(lay, sweep, close)), low);
    const dir = forward.clone().applyQuaternion(b.q);
    // Redirect the next tangent at the snow plane rather than clipping its end.
    const floor = 0.19 - 0.063 * curve(0.25, 0.98, u);
    if (p.y + dir.y * step < floor) {
      const dy = Math.min(1, (floor - p.y) / step);
      b.q.copy(q(-Math.asin(dy), Math.atan2(dir.x, dir.z)));
      dir.copy(forward).applyQuaternion(b.q);
    }
    b.p.copy(p);
    p.addScaledVector(dir, step);
  }
}

function nestle(cat, f, a, breath, twitch, pet, calm) {
  const { head, neck, ears, bell } = cat.joint;
  // Take the vertical motion from the chest. Only the turn of the
  // head trails the collar, so the throat stays tucked on the way up.
  const { shift, down: low } = a;
  const dip = pulse(f, 76, 111);
  const turn = span(f, 177, 261, 627, 714);
  const curl = span(f, 183, 267, 620, 707);
  const rest = span(f, 239, 279, 606, 645);
  const peek = pulse(f, 675, 751);
  const lean = pulse(f, 147, 224);
  const sniff = pulse(f, 198, 242);
  const sleepTilt = 0.3 * curl;
  set(head, v(-0.09, 1.06 + 0.009 * breath, 0.784), q(0.011, -0.87, -0.03), low);
  head.p.x += shift;
  const nod = pulse(f, 0, 66) - 0.25 * pulse(f, 753, 838);
  head.q.multiply(q(0.094 * nod, -0.062 * nod, 0.054 * nod));
  head.p.y -= 0.022 * dip * (1 - calm) + 0.026 * nod;
  head.p.y += 0.014 * peek;
  head.p.lerp(v(-0.664, 0.824, 0.526), curl);
  head.p.y += 0.024 * sniff - 0.027 * rest + 0.004 * pet;
  head.q.slerp(q(0.204, -2.098, sleepTilt), turn);
  head.q.multiply(q(0.121 * lean - 0.055 * peek, -0.091 * lean, 0.09 * peek + 0.018 * pet));
  set(neck, v(-0.028, 0.696, 0.654), q(0.36, -0.577, 0.02), low);
  neck.p.x += 0.7 * shift;
  // Lift the collar just enough for the returning right foreleg.
  const lift = span(f, 718, 746, 766, 792);
  neck.p.y += 0.024 * lift;
  neck.p.z += 0.01 * lift;
  set(neck, v(-0.17, 0.671, 0.408), q(0.777, -1.12, 0.204), turn);
  const slide = 0.38 * low + 0.86 * turn;
  const bail = 0.482 + 0.006 * turn;
  bell.p
    .set(bail * Math.sin(slide), -0.026, bail * Math.cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q.slerp(q(-0.464, 0.024, 0.068), low).slerp(q(-0.463, 0.42, -0.065), turn);
  const blink = span(f, 21, 29, 32, 45) + span(f, 110, 128, 138, 164) + span(f, 718, 730, 734, 758);
  const tired = 0.395 * span(f, 63, 104, 689, 737);
  const asleep = span(f, 199, 249, 604, 668);
  cat.mouth.morphTargetInfluences[0] = mix(
    cat.mouth.morphTargetInfluences[0],
    0.895 + 0.1 * pet,
    Math.max(low, blink),
  );
  const look = span(f, 134, 193, 216, 254);
  const alert = span(f, 0, 37, 779, 839);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const listen = pulse(f - i * 4, 62, 94) + 0.93 * pulse(f - i * 7, 579, 612);
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(
        q(
          -0.138 * curl - 0.095 * listen - 0.16 * twitch * (i ? 1 : 0.1),
          -s * 0.087 * low,
          -s * (0.126 * turn + 0.071 * listen + 0.115 * twitch),
        ),
      );
    const close = mix(Math.max(tired, blink), 1, asleep);
    const shut = curve(0.47, 1, close);
    for (const eye of cat.eyes[i]) {
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
    cat.gaze[i].lerp(
      { x: (0.009 * s - 0.05 * look) * (1 - close), y: (-0.01 - 0.05 * look) * (1 - close) },
      alert,
    );
  }
}

export function curlPose(cat, f, { calm = 0, pet = 0, restTime = 0, nesting = false, dreamTime, lungs } = {}) {
  const fit = fitCoat(cat, (turn) => {
    spine(cat, 128, 0, turn);
    syncBones(cat);
  });
  pose(cat, 0);
  // Shorter inspiration, longer expiration. The cheek stays on the paw.
  const phase = ((f + restTime + 13) % 192) / 192;
  const breath = lungs ??
    (phase < 0.4375 ? -Math.cos((pi * phase) / 0.4375) : Math.cos((pi * (phase - 0.4375)) / 0.5625)) *
      (1 - 0.48 * calm) +
    0.59 * pet;
  const dream = dreamTime ?? f + (restTime % 1020);
  const twitch =
    (pulse(dream, 388, 399) - 0.37 * pulse(dream, 397, 407) + 0.49 * pulse(dream, 405, 419)) * (1 - calm);
  const a = spine(cat, f, breath);
  // The film starts in its tailored seated pose. In the garden keep the
  // existing haunches until the spine actually begins to descend. A
  // fractional nesting eases the pelt in after a pose that has no folds.
  fit(a.down, a.round, nesting === false ? 1 : a.down * nesting);
  for (const leg of cat.joint.legs) {
    hind(leg, f, a.down, a.round);
    mitten(leg, f, a, breath, twitch);
  }
  tailPose(cat.joint.tail, f, a, calm);
  nestle(cat, f, a, breath, twitch, pet, calm);
  syncBones(cat);
}
