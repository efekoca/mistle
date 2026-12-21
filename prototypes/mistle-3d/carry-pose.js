import { foreLength, pose, syncBones, tailCount, tailLength, upperLength } from './motion.js';
import { curve, pi, q, v } from './shape.js';
import { lids } from './affection.js';

const forward = v(0, 0, 1);

function front({ s, shoulder, elbow, wrist, paw }, height, hang, swing, brace, press, wave) {
  const reach = wrist.p.clone().sub(shoulder.p);
  shoulder.p.add(v(s * 0.025 * hang, height - 0.115 * press, 0.026 * press));
  if (height) {
    // Swing about the shoulder. The toes curl independently of the
    // forearm, keeping the seated offset in the paw's local frame.
    reach
      .lerp(v(0.104 * s, -0.854 + 0.008 * s, 0.062 + 0.039 * s + 0.053 * brace), hang)
      .applyQuaternion(q(swing + 0.026 * wave));
    const curl = q(hang * (1.16 - 0.09 * s - 0.73 * brace) + swing + 0.057 * wave);
    paw.p.sub(wrist.p).applyQuaternion(curl);
    paw.q.premultiply(curl);
    wrist.p.copy(shoulder.p).add(reach);
    paw.p.add(wrist.p);
  } else {
    // Absorb the landing with a bent elbow over a planted wrist.
    reach.subVectors(wrist.p, shoulder.p);
  }
  const length = reach.length();
  const along = (upperLength ** 2 + length ** 2 - foreLength ** 2) / (2 * length);
  const back = v(0, -reach.z, reach.y).normalize();
  elbow.p
    .copy(shoulder.p)
    .addScaledVector(reach, along / length)
    .addScaledVector(back, Math.sqrt(upperLength ** 2 - along ** 2));
  shoulder.q.setFromUnitVectors(forward, reach.subVectors(elbow.p, shoulder.p).normalize());
  elbow.q.setFromUnitVectors(forward, reach.subVectors(wrist.p, elbow.p).normalize());
  wrist.q.copy(elbow.q);
}

function hind({ s, haunch, knee, hock, foot }, lift, hang, swing, brace, wave) {
  // Unfold the heel last, once there is room above the snow. Reuse the
  // seated parent-relative offsets all the way out to the boot.
  haunch.p.add(v(-0.028 * s * hang, lift, -0.04 * hang));
  haunch.q.premultiply(q(0.074 * hang + 0.32 * swing));
  knee.p.copy(knee.position).applyQuaternion(haunch.q).add(haunch.p);
  knee.q.premultiply(q(-0.115 * hang + 0.48 * swing));
  hock.p.copy(hock.position).applyQuaternion(knee.q).add(knee.p);
  hock.q.premultiply(q(hang * (1.05 - 0.071 * s - 0.32 * brace) + swing + 0.037 * wave));
  foot.p.copy(foot.position).applyQuaternion(hock.q).add(hock.p);
  foot.q.premultiply(q(hang * (0.98 - 0.074 * s - 0.67 * brace) + swing + 0.064 * wave));
}

function plume(tail, height, hang, swing, press, time, motion) {
  const p = tail[0].p.clone().add(v(0, height + 0.18 * hang, -0.047 * hang));
  const tangent = v();
  for (const [i, bone] of tail.entries()) {
    const u = i / tailCount;
    const tip = curve(0.5, 1, u);
    const wave = motion * Math.sin(3.1 * time - 3.6 * u);
    // Drop the middle of the plume but retain a hook at the end.
    // The rising part of the hook bends back into the trailing arc.
    const dip = 0.58 + 0.58 * curve(0, 0.35, u) - 2.95 * curve(0.35, 0.99, u);
    bone.q
      .slerp(q(dip + 0.18 * tip * wave, pi + 0.35 + 0.095 * wave), hang)
      .premultiply(q(swing * (0.58 - 1.24 * curve(0.39, 0.86, u)) - 0.17 * press * tip));
    bone.p.copy(p);
    p.addScaledVector(tangent.copy(forward).applyQuaternion(bone.q), tailLength / tailCount);
  }
}

function face(cat, height, hang, swing, brace, press, time, motion) {
  const { head, ears, neck, bell } = cat.joint;
  const look = hang * motion * Math.sin(2.4 * time);
  const tilt = hang * (0.12 + 0.081 * motion - 0.085 * brace) + 0.037 * look;
  head.p.add(v(-0.024 * hang, height - 0.132 * press + 0.009 * look, 0.04 * press + 0.022 * hang));
  head.q.multiply(q(0.115 * hang + 0.102 * brace + 0.092 * press, -0.184 * hang + 0.048 * look, tilt));
  neck.p.add(v(-0.014 * hang, height - 0.122 * press, 0.039 * press));
  neck.q.multiply(q(0.077 * press + 0.056 * brace, -0.078 * hang, 0.23 * tilt));
  bell.p.copy(bell.position).applyQuaternion(neck.q).add(neck.p);
  bell.q
    .copy(neck.q)
    .multiply(bell.quaternion)
    .multiply(q(-0.125 * hang - 0.095 * press))
    .premultiply(q(0.64 * swing));

  cat.mouth.morphTargetInfluences[0] += 0.18 * hang + 0.38 * press;
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const perk = (0.074 + 0.021 * s) * hang + 0.022 * look - 0.15 * press;
    ear.p.copy(ear.position).applyQuaternion(head.q).add(head.p);
    ear.q
      .copy(head.q)
      .multiply(ear.quaternion)
      .multiply(q(perk, -s * perk, s * perk));
    for (const [j, w] of cat.whiskers[i].entries()) {
      const fan = (0.059 * hang + 0.036 * press) * (1 - 0.22 * j);
      w.quaternion.multiply(q(0, -s * fan, s * (0.024 * hang - 0.057 * press)));
    }
    const beat = (time - i * 0.011) % 5.37;
    const close = motion * hang * curve(1.68, 1.84, beat) * curve(2.14, 1.9, beat);
    lids(
      cat,
      i,
      close + 0.28 * press,
      0.058 * swing - 0.011 * look,
      0.024 * hang - 0.056 * brace - 0.013 * press,
    );
  }
}

export function carryPose(
  cat,
  {
    height = 0,
    swing = 0,
    compression = 0,
    time = 0,
    falling = 0,
    reduced = false,
    motion = reduced ? 0 : 1,
  } = {},
) {
  pose(cat, 0);
  const press = height ? 0 : compression;
  if (!height && !press) return;
  const { hips, lumbar, ribs, chest, legs, tail } = cat.joint;
  const hang = curve(0, 0.72, height);
  const trail = curve(0, 0.94, height);
  const lift = height + 0.14 * hang;
  const brace = falling * hang;
  const lag = swing * (0.2 + 0.8 * motion) * (1 - 0.56 * brace);

  hips.p.add(v(0, lift, -0.04 * trail));
  hips.q.multiply(q(0.13 * trail));
  lumbar.p.y += height + 0.084 * trail - 0.033 * press;
  lumbar.q.multiply(q(0.14 * trail + 0.052 * press));
  ribs.p.y += height + 0.031 * hang - 0.079 * press;
  ribs.q.multiply(q(0.12 * hang + 0.12 * press));
  chest.p.add(v(0, height - 0.115 * press, 0.034 * press));
  chest.q.multiply(q(0.089 * hang + 0.19 * press));
  for (const leg of legs) {
    const wave = motion * Math.sin(3.7 * time - 0.55 * leg.s);
    front(leg, height, hang, lag * hang, brace, press, wave * hang);
    if (height) hind(leg, lift, trail, lag * trail, brace, wave * trail);
  }
  plume(tail, height, trail, lag * trail, press, time, motion);
  face(cat, height, hang, lag * hang, brace, press, time, motion);
  syncBones(cat);
}
