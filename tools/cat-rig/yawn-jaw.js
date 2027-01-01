import { Color, Float32BufferAttribute, MeshBasicMaterial } from 'three';
import { faceZ } from './kitten.js';
import { curve, mesh, mix, pi, surface, v } from './shape.js';

// Work in head coordinates. Weight the lower muzzle toward a hinge
// behind the whisker pads. The upper lip, nose and eye sockets stay put.
function openJaw(p, amount) {
  const { x, y, z } = p;
  if (y >= -0.212 || z <= 0.11 || Math.abs(x) >= 0.46) return p;
  const weight = curve(0.46, 0.118, Math.abs(x)) * curve(0.11, 0.413, z) * amount;
  const hinge = weight * curve(-0.218, -0.338, y);
  const well = curve(0.146, 0.049, Math.abs(x)) * curve(-0.212, -0.278, y) * curve(-0.35, -0.28, y);
  const s = Math.sin(0.29),
    c = Math.cos(0.29);
  p.y += hinge * ((c - 1) * (y + 0.17) - s * (z - 0.172));
  p.z += hinge * (s * (y + 0.17) + (c - 1) * (z - 0.172)) - 0.082 * well * weight;
  return p;
}

function chin(head) {
  const g = head.geometry;
  const { position, normal } = g.attributes;
  const jaw = position.clone(),
    point = v();
  for (let i = 0; i < jaw.count; i++) {
    openJaw(point.fromBufferAttribute(position, i), 1);
    jaw.setXYZ(i, point.x, point.y, point.z);
  }
  const deformed = g.clone();
  deformed.setAttribute('position', jaw);
  deformed.computeVertexNormals();
  const normals = deformed.attributes.normal;
  // Retain the art-directed cheek and ear normals away from the hinge.
  for (let i = 0; i < jaw.count; i++) {
    if (position.getZ(i) === jaw.getZ(i)) normals.setXYZ(i, normal.getX(i), normal.getY(i), normal.getZ(i));
  }
  jaw.name = 'Yawn';
  g.morphAttributes.position = [jaw];
  g.morphAttributes.normal = [normals];
  head.updateMorphTargets();
}

// Across the original double arc, from the lower lip to the upper lip.
// Both surfaces use the same jaw map as the head. The recess behind the
// lip gives the tongue room to curl forward when seen from the side.
function rim(s, amount) {
  const d = Math.abs(s);
  const unfurl = curve(0, 0.49, amount);
  const x = s * (0.125 + 0.014 * unfurl);
  const rest = -0.193 - 0.032 * Math.sin(pi * d ** 1.06) - 0.004 * d ** 3;
  const top = mix(rest, -0.188 - 0.046 * d ** 3.5, unfurl);
  const bottom = mix(rest, -0.234, unfurl) - 0.105 * amount * Math.sqrt(Math.max(0, 1 - d ** 2.28));
  return { x, top, bottom };
}

function cavity(s, t, amount) {
  const { x, top, bottom } = rim(s, amount);
  const y = mix(bottom, top, t);
  const p = openJaw(v(x, y, faceZ(x, y)), amount);
  // Keep the first sliver behind the smile while the lips still meet.
  p.z += mix(0.003, 0.0115, curve(0, 0.51, amount));
  return p;
}

function tongue(s, t, amount) {
  const arch = Math.sqrt(Math.max(0, 1 - s * s));
  const spread = curve(0.08, 0.67, amount);
  const x = s * (0.66 + 0.118 * spread) * curve(0.125, 0.5, amount);
  const from = 0.087 - 0.035 * s * s,
    to = from + (0.198 + 0.133 * spread) * arch;
  const center = Math.exp(-((s / 0.088) ** 2));
  const h = (mix(from, to, t) - 0.017 * center * t * t) * curve(0.125, 0.45, amount);
  const p = cavity(x, h, amount);
  p.z += amount * (0.006 + 0.045 * arch * (0.58 + 0.42 * Math.sin(pi * t)) - 0.004 * center * t);
  return p;
}

// Sample the curved transition once. Only two neighbouring weights need
// to change while playing or scrubbing, including on the small desktop.
const intervals = 8;
function sheet(head, name, profile, rows) {
  const shape = (u, t, w) => profile(2 * u - 1, t, w);
  const g = surface(56, rows, (u, t) => shape(u, t, 0).toArray());
  const { position, uv } = g.attributes;
  g.setAttribute('color', new Float32BufferAttribute(new Float32Array(3 * position.count), 3));
  g.morphAttributes.position = Array.from({ length: intervals }, (_, k) => {
    const a = position.clone();
    for (let i = 0; i < a.count; i++) {
      const p = shape(uv.getX(i), uv.getY(i), (k + 1) / intervals);
      a.setXYZ(i, p.x, p.y, p.z);
    }
    return a;
  });
  const obj = mesh(head, name, g, new MeshBasicMaterial({ vertexColors: true }));
  obj.castShadow = obj.receiveShadow = obj.visible = false;
  return obj;
}

// How much of the lips' own colour the rim of the throat takes.
export const lipCover = (s, t) => Math.max(curve(0.77, 0.99, Math.abs(s)), curve(0.75, 0.99, t), curve(0.115, 0, t));

function tint(obj, fn) {
  const { uv, color } = obj.geometry.attributes;
  const c = new Color();
  for (let i = 0; i < uv.count; i++) {
    fn(c, 2 * uv.getX(i) - 1, uv.getY(i));
    color.setXYZ(i, c.r, c.g, c.b);
  }
  color.needsUpdate = true;
}

// Use the upward arcs of the original happy face, leaving the sleepy
// blink untouched. Both the edge and the covered iris follow the socket.
function happyEyes(eyes) {
  for (const pair of eyes)
    for (const eye of pair) {
      const { geometry: g } = eye;
      const target = g.morphAttributes.position[1].clone();
      target.name = 'Content';
      for (let i = 0; i < target.count; i++) {
        const u = 2 * g.attributes.uv.getX(i) - 1;
        const x = target.getX(i),
          y = target.getY(i);
        const lift = y + 0.121 - 0.181 * u * u;
        target.setXYZ(i, x, lift, target.getZ(i) + faceZ(x, lift) - faceZ(x, y));
      }
      g.morphAttributes.position.push(target);
      eye.updateMorphTargets();
    }
}

function upperLip(mouth) {
  const { geometry: g } = mouth;
  const target = g.attributes.position.clone();
  target.name = 'Yawn';
  for (let i = 0; i < target.count; i++) {
    const u = 2 * g.attributes.uv.getX(i) - 1,
      t = 2 * g.attributes.uv.getY(i) - 1;
    const { x, top } = rim(u, 1);
    const y = top + 0.009 * t * Math.sqrt(1 - u ** 8);
    target.setXYZ(i, x, y, faceZ(x, y) + 0.005);
  }
  g.morphAttributes.position.push(target);
  const smile = mouth.morphTargetInfluences[0];
  mouth.updateMorphTargets();
  mouth.morphTargetInfluences[0] = smile;
}
export function yawnJaw(cat) {
  const { head } = cat.joint;
  const fur = head.getObjectByName('Ginger');
  chin(fur);
  upperLip(cat.mouth);
  happyEyes(cat.eyes);
  const throat = sheet(head, 'Yawn', cavity, 32),
    pink = sheet(head, 'Tongue', tongue, 18);
  const rose = new Color(0xff9da4),
    groove = new Color(0xc94667);
  tint(pink, (c, s, t) => {
    c.set(0xdb5573).lerp(rose, 0.22 + 0.74 * Math.sqrt(1 - s * s) * curve(0, 0.91, t));
    c.lerp(groove, 0.26 * Math.exp(-((s / 0.094) ** 2)) * t);
  });
  let coat;
  return (amount = 0, frame = 0) => {
    fur.morphTargetInfluences[0] = amount;
    const open = curve(0, 0.49, amount);
    const lip = cat.mouth.morphTargetInfluences;
    lip[0] *= 1 - open;
    lip[1] = open;
    const happy = curve(8, 31, frame) * curve(125, 110, frame);
    for (const pair of cat.eyes)
      for (const eye of pair) {
        const w = eye.morphTargetInfluences;
        w[2] = w[1] * happy;
        w[1] -= w[2];
      }
    if (coat !== cat.coat) {
      const inner = new Color(0x351525),
        base = new Color(0x923551);
      tint(throat, (c, s, t) => {
        c.copy(base).lerp(inner, curve(0.02, 0.78, t));
        c.lerp(cat.mouth.material.color, lipCover(s, t));
      });
      coat = cat.coat;
    }
    const f = amount * intervals;
    for (const part of [throat, pink]) {
      part.visible = amount > 0 && (part === throat || amount > 0.125);
      const weights = part.morphTargetInfluences;
      for (let k = 0; k < intervals; k++) weights[k] = Math.max(0, 1 - Math.abs(f - (k + 1)));
    }
  };
}
