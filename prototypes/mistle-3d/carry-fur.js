import { Color, Float32BufferAttribute, Mesh } from 'three';
import { curve, mix, rad, surface, tau, v } from './shape.js';

// The bare soles, painted in paw coordinates before the heel folds.
const toeBeans = `
  if(beans>0. && sole.y<-.04){
    vec2 p=vec2(abs(sole.x),sole.z);
    float pad=min(length((p-vec2(.033,-.063))/vec2(.054,.059)),
                  length((p-vec2(0.,-.022))/vec2(.066,.061)));
    float inner=length((p-vec2(.036,.123))/vec2(.027,.046));
    float outer=length((p-vec2(.1,.075))/vec2(.025,.041));
    float d=min(pad,min(inner,outer));
    float feather=max(.053,fwidth(d));
    float tint=1.-smoothstep(1.-feather,1.+feather,d);
    vec3 pink=mix(vec3(.98,.37,.39),vec3(.8,.142,.2),smoothstep(.22,1.,d));
    pink*=mix(1.,.54,coatTone.x);
    diffuseColor.rgb=mix(diffuseColor.rgb,pink,beans*tint);
  }
`;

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
  const beans = { value: 0 };
  material.onBeforeCompile = (shader, renderer) => {
    shin.onBeforeCompile.call(material, shader, renderer);
    shader.uniforms.beans = beans;
    shader.vertexShader = 'attribute vec3 pawRest; varying vec3 sole;\n'
      + shader.vertexShader.replace('#include <begin_vertex>', '#include <begin_vertex>\nsole=pawRest;');
    shader.fragmentShader = 'uniform float beans; varying vec3 sole;\n'
      + shader.fragmentShader.replace('#include <color_fragment>', '#include <color_fragment>\n' + toeBeans);
  };
  material.customProgramCacheKey = () => shin.customProgramCacheKey() + '-beans';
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
  const sole = position.clone();
  for (let i = 0; i < sole.count; i++) sole.setZ(i, sole.getZ(i) - foot.position.z);
  geometry.setAttribute('pawRest', sole);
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
  return (height, id, grounded, soles) => {
    beans.value = soles;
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
  return (white = 0) => {
    for (const { shoulder, elbow, s, sleeve, rest } of sleeves) {
      shoulder.getWorldPosition(a);
      elbow.getWorldPosition(b).sub(a).normalize();
      const ahead = Math.atan2(b.z, -b.y) / rad;
      const aside = Math.asin(b.x * s) / rad;
      const { y, z } = chest.worldToLocal(a);
      const reach = Math.max(white, curve(0, 35, ahead + 1.2 * Math.max(0, aside - 12)) * curve(0.1, 0.18, Math.max(0, z) - y));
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
  // One height for both legs, or a pair.
  return (height = 0, grounded = false, soles = 0) => {
    for (const [i, update] of cuffs.entries()) update(height[i] ?? height, cat.coat, grounded, soles);
  };
}
