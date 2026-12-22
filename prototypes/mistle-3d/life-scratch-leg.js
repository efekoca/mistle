import { Color, Float32BufferAttribute } from 'three';
import { fur } from './fluff.js';
import { coats } from './coats.js';
import { curve, mix, v } from './shape.js';

const legs = new WeakMap();

// Draw the upper part of the haunch up and forward with the knee. Keep
// the seat, the original UVs and both ends of the stripes on the same skin.
function liftThigh(rest, raised, amount) {
  const { position, normal } = raised.attributes;
  const p = v(), n = v();
  for (let i = 0; i < position.count; i++) {
    p.fromBufferAttribute(rest.attributes.position, i);
    const t = Math.min(1, Math.max(0, (p.y + 0.23) / 0.66));
    const lift = amount * t * t * (3 - 2 * t);
    const width = 1 + 0.03 * lift, depth = 1 - 0.113 * lift;
    position.setXYZ(i, p.x * width, p.y + 0.02 * lift, p.z * depth + 0.081 * lift);

    // Carry the welded normals through the same deformation, including
    // the collapsed poles where rebuilding face normals loses the seam.
    const slope = amount * 6 * t * (1 - t) / 0.66;
    n.fromBufferAttribute(rest.attributes.normal, i);
    n.x /= width;
    n.z /= depth;
    n.y -= slope * (0.03 * p.x * n.x + (0.081 - 0.113 * p.z) * n.z);
    n.y /= 1 + 0.02 * slope;
    n.normalize();
    normal.setXYZ(i, n.x, n.y, n.z);
  }
  position.needsUpdate = normal.needsUpdate = true;
}

function makeLeg(cat, { haunch, hock, foot, suffix }) {
  const thigh = haunch.getObjectByName('Thigh' + suffix);
  const heel = hock.getObjectByName('Heel' + suffix);
  const round = thigh.geometry, raised = round.clone();
  const rest = heel.geometry, folded = rest.clone();
  const { position, normal } = folded.attributes;
  const color = new Float32BufferAttribute(new Float32Array(position.count * 3), 3);
  folded.setAttribute('color', color);
  const base = heel.material;
  // Groom along the heel's long axis. Keep the fibres neutral so the
  // vertex colours still control the coat gradient at the fold.
  const neutral = [248, 248, 248];
  const blend = fur('Hock', 384, 256, () => neutral, () => 0);
  blend.vertexColors = true;
  blend.onBeforeCompile = base.onBeforeCompile;
  blend.customProgramCacheKey = base.customProgramCacheKey;
  const { flank, crest } = coats[cat.coat];
  const shade = (rgb) => new Color().fromArray(rgb).multiplyScalar(1 / 255).convertSRGBToLinear();
  blend.color.setScalar(1 / shade(neutral).r);
  const low = shade(flank), high = shade(crest);
  const pigment = new Color(), sock = foot.getObjectByName('RearBoot' + suffix).material.color;
  const p = v(), local = v(), n = v();

  // Reuse the heel ellipsoid from model.js. Broaden its buried end and
  // taper into the original sock, leaving the toe geometry entirely rigid.
  const profile = Array.from({ length: position.count }, (_, i) => {
    p.fromBufferAttribute(rest.attributes.position, i);
    const t = (p.z / 0.291 + 1) / 2;
    const z = mix(-0.171, 0.554, t);
    const radius = mix(0.21, 0.145, curve(0.01, 0.438, z));
    const cap = Math.max(0, -z / 0.171, (z - 0.416) / 0.138);
    const ring = radius * Math.sqrt(Math.max(0, 1 - cap * cap));
    const scale = ring / Math.max(1e-5, Math.hypot(p.x / 0.159, p.y / 0.139));
    const bow = Math.sin(t * Math.PI);
    const x = p.x / 0.159 * scale - 0.016 * bow + 0.043 * curve(0.30, -0.17, z);
    const y = p.y / 0.139 * scale * 1.06 + 0.040 * bow;
    return { x, y, z: z - heel.position.z, bend: 0.026 * bow };
  });

  function fold(amount, curl) {
    liftThigh(round, raised, amount);
    const inverse = haunch.q.clone().invert();
    const axis = inverse.clone().multiply(hock.q);
    const offset = hock.p.clone().sub(haunch.p).applyQuaternion(inverse);
    const restore = axis.clone().invert();
    for (let i = 0; i < position.count; i++) {
      const { x, y, z, bend } = profile[i];
      p.fromBufferAttribute(rest.attributes.position, i);
      p.lerp(local.set(x, y + bend * curl, z), amount);
      position.setXYZ(i, p.x, p.y, p.z);
    }
    folded.computeVertexNormals();

    // Estimate the corresponding thigh section in rest space. Its pigment
    // and surface normal soften the crease as the hock rolls over the flank.
    for (let i = 0; i < position.count; i++) {
      p.fromBufferAttribute(position, i).add(heel.position);
      local.copy(p).applyQuaternion(axis).add(offset);
      const lift = amount * curve(-0.23, 0.43 + 0.02 * amount, local.y);
      local.x /= 1 + 0.03 * lift;
      local.y -= 0.02 * lift;
      local.z = (local.z - 0.081 * lift) / (1 - 0.113 * lift);
      const y = local.y / 0.52;
      const z = (local.z + 0.037 * y) / 0.517;
      const depth = Math.hypot(local.x / 0.32, y, z);
      const soft = curve(1.4, 1, depth) * curve(0.36, 0.1, p.z);
      pigment.copy(low).lerp(high, curve(-0.94, 0.74, y));
      const heelTint = 0.23 + curve(0.05, 0.46, p.z) * 0.47;
      pigment.lerp(base.color, heelTint * (1 - 0.72 * soft)).lerp(base.color, 1 - amount);
      pigment.lerp(sock, amount * curve(0.292, 0.352, p.z));
      color.setXYZ(i, pigment.r, pigment.g, pigment.b);
      local.set(local.x / 0.32 ** 2, (y + 0.037 * z / 0.517) / 0.52, z / 0.517);
      local.applyQuaternion(restore).normalize();
      const underside = curve(0.22, -0.19, p.z);
      n.fromBufferAttribute(normal, i).lerp(local, amount * mix(0.63 * underside, 0.82, soft)).normalize();
      normal.setXYZ(i, n.x, n.y, n.z);
    }
    position.needsUpdate = normal.needsUpdate = color.needsUpdate = true;
    thigh.geometry = raised;
    heel.geometry = folded;
    heel.material = blend;
  }

  function reset() {
    if (heel.geometry !== folded) return;
    heel.geometry = rest;
    heel.material = base;
    thigh.geometry = round;
  }
  return { fold, reset };
}

export function resetLeg(cat) {
  legs.get(cat)?.reset();
}

export function scratchLeg(cat, leg, amount, curl) {
  if (!amount) return;
  if (!legs.has(cat)) legs.set(cat, makeLeg(cat, leg));
  legs.get(cat).fold(amount, curl);
}
