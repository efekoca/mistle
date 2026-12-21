import { Matrix3, Matrix4 } from 'three';
import { upperLength } from './motion.js';
import { curve, q, v } from './shape.js';

const sleeves = new WeakMap();
const forward = v(0, 0, 1);

// The stock sleeve blends the whole upper arm into the forearm. Deep
// flexion folds its middle through the ribs, leaving the shoulder stranded.
// Sweep the existing rings around a tangent arc in elbow coordinates.
function makeSleeve(cat, { shoulder, elbow, wrist, suffix }) {
  const sleeve = cat.root.getObjectByName('Sleeve' + suffix);
  const rest = sleeve.geometry;
  const bent = rest.clone();
  const { position, normal, skinIndex, skinWeight, uv } = bent.attributes;
  const bind = rest.attributes;
  let stride = 1;
  while (uv.getY(stride) === 0) stride++;
  let end = 0;
  while (end < position.count && skinIndex.getX(end) !== wrist.idIndex) end += stride;

  function bend(amount) {
    const upper = elbow.q.clone().invert().multiply(shoulder.q);
    const axis = forward.clone().applyQuaternion(upper);
    const angle = axis.angleTo(forward);
    // Wider than the thickest ring, so even the inner crease has a radius.
    const radius = 0.204;
    const cut = radius * Math.tan(angle / 2);
    const hinge = v().crossVectors(forward, axis).normalize();
    const inward = v().crossVectors(forward, hinge);
    const pivot = inward.clone().multiplyScalar(radius).addScaledVector(forward, cut);
    const twist = q().setFromAxisAngle(hinge, -angle).multiply(upper);
    const p = v(), old = v(), center = v(), inner = v(), turn = q();
    for (let start = 0; start < end; start += stride) {
      const z = bind.position.getZ(start) - upperLength;
      const t = Math.max(0, Math.min(1, (cut - z) / (2 * cut)));
      turn.setFromAxisAngle(hinge, angle * t);
      inner.copy(inward).applyQuaternion(turn);
      center.copy(pivot).addScaledVector(inner, -radius);
      if (z < -cut) center.addScaledVector(axis, z + cut);
      if (z > cut) center.addScaledVector(forward, z - cut);
      turn.multiply(q().slerp(twist, t));
      // Compress the fur only on the inside of the fold. Ease back to
      // the ordinary forearm radius before the wrist starts to turn.
      const compression = 4.6 * curve(0.3, 0.09, z);
      for (let i = start; i < start + stride; i++) {
        p.set(bind.position.getX(i), bind.position.getY(i), 0).applyQuaternion(turn);
        const fold = Math.max(0, p.dot(inner) - 0.1);
        p.addScaledVector(inner, -compression * fold * fold).add(center);
        position.setXYZ(i, p.x, p.y, p.z + upperLength);
      }
    }
    bent.computeVertexNormals();
    normal.array.set(bind.normal.array.subarray(3 * end), 3 * end);

    // Weld the UV seam, then undo each ring's linear skin transform so
    // the rig can apply its original weights. Leave wrist and toes alone.
    const rotation = new Matrix3().setFromMatrix4(new Matrix4().makeRotationFromQuaternion(upper));
    const inverse = new Matrix3();
    for (let start = 0; start < end; start += stride) {
      const last = start + stride - 1;
      p.fromBufferAttribute(normal, start).add(old.fromBufferAttribute(normal, last)).normalize();
      normal.setXYZ(start, p.x, p.y, p.z);
      normal.setXYZ(last, p.x, p.y, p.z);
      const weight = skinIndex.getX(start) === shoulder.idIndex ? skinWeight.getX(start) : 0;
      inverse.copy(rotation).multiplyScalar(weight);
      for (const j of [0, 4, 8]) inverse.elements[j] += 1 - weight;
      inverse.invert();
      for (let i = start; i <= last; i++) {
        p.fromBufferAttribute(position, i);
        p.z -= upperLength;
        p.applyMatrix3(inverse);
        p.z += upperLength;
        p.lerp(old.fromBufferAttribute(bind.position, i), 1 - amount);
        position.setXYZ(i, p.x, p.y, p.z);
        p.fromBufferAttribute(normal, i).applyMatrix3(inverse).normalize();
        p.lerp(old.fromBufferAttribute(bind.normal, i), 1 - amount).normalize();
        normal.setXYZ(i, p.x, p.y, p.z);
      }
    }
    position.needsUpdate = true;
    sleeve.geometry = bent;
  }

  function reset() {
    sleeve.geometry = rest;
  }
  return { bend, reset };
}

export function resetWash(cat) {
  sleeves.get(cat)?.reset();
}

export function washSleeve(cat, leg, amount) {
  if (!amount) return resetWash(cat);
  if (!sleeves.has(cat)) sleeves.set(cat, makeSleeve(cat, leg));
  sleeves.get(cat).bend(amount);
}
