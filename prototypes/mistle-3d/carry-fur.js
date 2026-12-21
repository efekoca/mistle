import { Color, Float32BufferAttribute, Mesh } from 'three';
import { curve, mix, rad, surface, tau, v } from './shape.js';

// The folded heel and the hind paw normally overlap under the thigh.
// When they unfold, dress both bones in one surface. It expands from
// inside the two resting volumes and rolls around the toes as one piece.
function cuff({ hock, foot, suffix }) {
  const heel = hock.getObjectByName('Heel' + suffix);
  const pad = foot.getObjectByName('RearBoot' + suffix);
  const shin = heel.material,
    toes = pad.material;
  const material = shin.clone();
  material.color.setScalar(1);
  material.vertexColors = true;
  material.onBeforeCompile = shin.onBeforeCompile;
  material.customProgramCacheKey = shin.customProgramCacheKey;
  const geometry = surface(
    56,
    56,
    (u, t) => {
      const a = tau * u,
        z = mix(-0.065, foot.position.z, Math.min(1, t / 0.75));
      const roll = Math.max(0, t - 0.75) * tau;
      const x = Math.sin(a) * Math.cos(roll);
      const y = Math.cos(a) * Math.cos(roll);
      const tip = Math.sin(roll);
      const heel = Math.sqrt(1 - curve(0.153, -0.065, z) ** 2);
      const ankle = curve(0.17, 0.37, z);
      const paw = curve(0.37, foot.position.z, z);
      const rx = (0.183 - 0.031 * ankle + 0.034 * paw) * heel;
      const ry = (0.16 - 0.026 * ankle + 0.009 * paw) * heel;
      const valley = 0.047 * Math.exp(-(((Math.abs(x) - 0.324) / 0.069) ** 2));
      return [x * rx * (1 + 0.13 * tip), y * ry, z + 0.234 * (tip - valley * curve(0.43, 0.98, tip))];
    },
    true,
    true,
  );
  const { position, uv } = geometry.attributes;
  const colors = new Float32BufferAttribute(new Float32Array(position.count * 3), 3);
  geometry.setAttribute('color', colors);
  const mesh = new Mesh(geometry, material);
  mesh.name = 'Cuff' + suffix;
  mesh.castShadow = mesh.receiveShadow = true;
  mesh.visible = false;
  hock.add(mesh);
  const rest = position.clone(),
    p = v(),
    q = v(),
    up = v(),
    color = new Color();
  let coat;
  return (height, id, grounded) => {
    const weight = curve(0.012, 0.16, height);
    if (!weight && !mesh.visible) return;
    // Tuck the inner volumes away as the sleeve takes over. The heel
    // otherwise cuts through the ankle as the toes pivot for landing.
    const tuck = curve(0.35, 0.8, weight);
    heel.scale.setScalar(1 - (grounded ? 0.61 * curve(0.37, 0.95, weight) : 0.35 * tuck));
    // Its tip would poke through the front of the ankle as the foot pivots.
    heel.scale.z *= 1 - 0.5 * curve(0, 0.12, weight);
    pad.scale.setScalar(1 - 0.12 * tuck);
    mesh.visible = weight > 0;
    if (!mesh.visible) return;
    // With a planted paw, compress the sole against the snow in heel
    // coordinates. The pad unrolls as it leaves the ground.
    if (grounded) up.set(0, 1, 0).applyQuaternion(hock.q.clone().invert());
    const floor = Math.max(0, foot.p.y - 0.1173) * 0.46 - hock.p.y;
    for (let i = 0; i < rest.count; i++) {
      p.fromBufferAttribute(rest, i);
      const z = p.z;
      if (id !== coat) {
        const edge = z - 0.022 * Math.cos(uv.getX(i) * tau);
        color.copy(shin.color).lerp(toes.color, curve(0.292, 0.352, edge));
        colors.setXYZ(i, color.r, color.g, color.b);
      }
      const width = 0.65 + 0.35 * curve(0.12, 0.5, weight);
      p.x *= width;
      p.y *= width;
      if (z > foot.position.z) p.z = mix(foot.position.z, z, width);
      q.copy(p).sub(foot.position).applyQuaternion(foot.quaternion).add(foot.position);
      p.lerp(q, curve(0.28, 0.525, z));
      if (grounded) p.addScaledVector(up, Math.max(0, floor - p.dot(up)));
      position.setXYZ(i, p.x, p.y, p.z);
    }
    if (coat !== id) colors.needsUpdate = true;
    coat = id;
    position.needsUpdate = true;
    geometry.computeVertexNormals();
  };
}

// A lowered foreleg starts in the ginger of the shoulder. Once it slides down
// the chest to reach out it lies on the white bib, so the white runs to its top.
export function armholes(cat) {
  const { chest } = cat.joint;
  const sleeves = cat.joint.legs.map(({ shoulder, elbow, s, suffix }) => {
    const sleeve = cat.root.getObjectByName('Sleeve' + suffix);
    return { shoulder, elbow, s, sleeve, rest: sleeve.geometry.attributes.uv.clone() };
  });
  const a = v(),
    b = v();
  return () => {
    for (const { shoulder, elbow, s, sleeve, rest } of sleeves) {
      shoulder.getWorldPosition(a);
      elbow.getWorldPosition(b).sub(a).normalize();
      const ahead = Math.atan2(b.z, -b.y) / rad;
      const aside = Math.asin(b.x * s) / rad;
      const { y, z } = chest.worldToLocal(a);
      const reach = curve(0, 35, ahead + 1.2 * Math.max(0, aside - 12)) * curve(0.1, 0.18, Math.max(0, z) - y);
      // Washing wears its own copy of the sleeve.
      const { uv } = sleeve.geometry.attributes;
      if (reach === (uv.reach ?? 0)) continue;
      uv.reach = reach;
      for (let i = 0; i < uv.count; i++) {
        const t = rest.getY(i);
        uv.setY(i, t + 0.34 * reach * curve(0.75, 0, t));
      }
      uv.needsUpdate = true;
    }
  };
}

export function stockings(cat) {
  const cuffs = cat.joint.legs.map(cuff);
  return (height = 0, grounded = false) => {
    for (const update of cuffs) update(height, cat.coat, grounded);
  };
}
