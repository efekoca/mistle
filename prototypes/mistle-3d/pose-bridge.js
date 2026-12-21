// Hand one pose over to the next without stretching the tail or the neck.
import { syncBones, tailCount, tailLength } from './motion.js';
import { mix } from './shape.js';

export function snapshot(cat) {
  return {
    bones: cat.bones.map((b) => [b.p.clone(), b.q.clone()]),
    gaze: cat.gaze.map((g) => g.clone()),
    smile: cat.mouth.morphTargetInfluences[0],
    lids: cat.eyes.flat().map((eye) => [...eye.morphTargetInfluences]),
    whiskers: cat.whiskers.flat().map((w) => w.quaternion.clone()),
  };
}

// Bridge the same swat from sitting or stalking. Keep each tail link
// connected and rotate the ears and pendant about their own parents.
export function bridge(cat, source, t) {
  if (!source || t >= 1) return;
  const { head, neck, ears, bell, tail } = cat.joint;
  const local = [...ears, bell].map((b) => {
    const parent = b === bell ? neck : head;
    return b.p.clone().sub(parent.p).applyQuaternion(parent.q.clone().invert());
  });
  cat.bones.forEach((b, i) => {
    const [p, q] = source.bones[i];
    b.p.lerp(p, 1 - t);
    b.q.slerp(q, 1 - t);
  });
  [...ears, bell].forEach((b, i) => {
    const parent = b === bell ? neck : head;
    const [origin, turn] = source.bones[cat.bones.indexOf(parent)];
    const offset = source.bones[cat.bones.indexOf(b)][0].clone().sub(origin).applyQuaternion(turn.clone().invert());
    b.p.copy(offset.lerp(local[i], t)).applyQuaternion(parent.q).add(parent.p);
  });
  for (let i = 1; i <= tailCount; i++) {
    const prev = tail[i - 1];
    tail[i].p.set(0, 0, tailLength / tailCount).applyQuaternion(prev.q).add(prev.p);
  }
  cat.gaze.forEach((g, i) => g.lerp(source.gaze[i], 1 - t));
  const face = cat.mouth.morphTargetInfluences;
  face[0] = mix(source.smile, face[0], t);
  cat.eyes.flat().forEach((eye, i) => {
    const weights = eye.morphTargetInfluences;
    for (let j = 0; j < weights.length; j++) weights[j] = mix(source.lids[i][j], weights[j], t);
  });
  cat.whiskers.flat().forEach((w, i) => w.quaternion.slerp(source.whiskers[i], 1 - t));
  syncBones(cat);
}
