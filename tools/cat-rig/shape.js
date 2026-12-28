import * as T from 'three';

export const pi = Math.PI,
  tau = 2 * pi,
  rad = pi / 180;
export const v = (x = 0, y = 0, z = 0) => new T.Vector3(x, y, z);
export const q = (x = 0, y = 0, z = 0) => new T.Quaternion().setFromEuler(new T.Euler(x, y, z, 'YXZ'));
export const mix = (a, b, t) => a + (b - a) * t;
export const curve = (a, b, x) => {
  const u = Math.max(0, Math.min(1, (x - a) / (b - a)));
  return u * u * (3 - 2 * u);
};
export const ink = (color, roughness = 0.82, metalness = 0) =>
  new T.MeshStandardMaterial({ color, roughness, metalness });
export const matte = (color) => new T.MeshBasicMaterial({ color });
export function add(parent, obj, name, x = 0, y = 0, z = 0) {
  obj.name = name;
  obj.position.set(x, y, z);
  parent.add(obj);
  return obj;
}
// At a collapsed UV pole the last copy of a vertex can have no
// incident area. Borrow the neighbouring normal for valid glTF normals.
function repairPoles(g) {
  const n = g.attributes.normal;
  for (let i = 0; i < n.count; i++) {
    if (n.getX(i) || n.getY(i) || n.getZ(i)) continue;
    const j = i === 0 ? 1 : i - 1;
    n.setXYZ(i, n.getX(j), n.getY(j), n.getZ(j));
  }
}
export function mesh(parent, name, g, m, ...xyz) {
  repairPoles(g);
  const model = add(parent, new T.Mesh(g, m), name, ...xyz);
  model.castShadow = model.receiveShadow = true;
  return model;
}
export function oval(parent, name, m, pos, r, modify, segments = 40) {
  const g = new T.SphereGeometry(1, segments, segments / 2);
  const a = g.attributes.position;
  for (let i = 0; i < a.count; i++) {
    const p = v().fromBufferAttribute(a, i);
    if (modify) modify(p);
    a.setXYZ(i, p.x * r[0], p.y * r[1], p.z * r[2]);
  }
  g.computeVertexNormals();
  return mesh(parent, name, g, m, ...pos);
}
export function line(parent, name, m, points, r, n = 20) {
  const path = new T.CatmullRomCurve3(points.map((p) => v(...p)));
  return mesh(parent, name, new T.TubeGeometry(path, n, r, 10, false), m);
}
export function torus(parent, name, m, c, r, tube) {
  return mesh(parent, name, new T.TorusGeometry(r, tube, 12, 48), m, ...c);
}

// Use the same parameterisation for the skin, its pigment and its closed-lid targets.
export function surface(w, h, fn, flip = false, wrap = false) {
  const pos = [],
    uv = [],
    index = [];
  for (let j = 0; j <= h; j++)
    for (let i = 0; i <= w; i++) {
      const u = i / w,
        t = j / h;
      pos.push(...fn(u, t));
      uv.push(u, t);
      if (i < w && j < h) {
        const a = j * (w + 1) + i,
          b = a + 1,
          c = a + w + 1,
          d = c + 1;
        if (flip) index.push(a, c, b, b, c, d);
        else index.push(a, b, c, b, d, c);
      }
    }
  const g = new T.BufferGeometry();
  g.setAttribute('position', new T.Float32BufferAttribute(pos, 3));
  g.setAttribute('uv', new T.Float32BufferAttribute(uv, 2));
  g.setIndex(index);
  g.computeVertexNormals();
  if (wrap) {
    const n = g.attributes.normal;
    for (let j = 0; j <= h; j++) {
      const i = j * (w + 1),
        s = v()
          .fromBufferAttribute(n, i)
          .add(v().fromBufferAttribute(n, i + w))
          .normalize();
      n.setXYZ(i, ...s);
      n.setXYZ(i + w, ...s);
    }
  }
  return g;
}
export function shade(a, b, t) {
  return [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)];
}
export function paint(name, w, h, fn, unlit = false) {
  const data = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = (x + w * y) * 4;
      const c = fn((x + 0.5) / w, (y + 0.5) / h);
      data[i] = c[0];
      data[i + 1] = c[1];
      data[i + 2] = c[2];
      data[i + 3] = 255;
    }
  const map = new T.DataTexture(new Uint8Array(data.buffer), w, h);
  map.name = name;
  map.colorSpace = T.SRGBColorSpace;
  map.magFilter = T.LinearFilter;
  map.minFilter = T.LinearMipmapLinearFilter;
  map.generateMipmaps = true;
  map.anisotropy = 4;
  map.needsUpdate = true;
  const m = unlit ? matte(0xffffff) : ink(0xffffff, 0.93);
  m.map = map;
  m.name = name;
  return m;
}

// Continuous cubic weights across each joint keep the UVs and the
// fur attached while the bones rotate.
function between(sections, z) {
  let j = 0;
  while (j < sections.length - 2 && z > sections[j + 1].z) j++;
  const a = sections[j],
    b = sections[j + 1];
  const t = T.MathUtils.clamp((z - a.z) / (b.z - a.z), 0, 1);
  const f = mix(t, t * t * (3 - 2 * t), 0.23);
  return [[a.id, 1 - f], [b.id, f]];
}
// A thick body bends without a corner over any joint when it follows
// all of them, the near ones most.
export function among(sections, z) {
  const near = sections.map((s) => Math.exp(-0.5 * ((z - s.z) / 0.25) ** 2));
  const sum = near.reduce((a, b) => a + b);
  return sections.map((s, i) => [s.id, near[i] / sum]);
}

// Rest sections are perpendicular to +Z.
export function skin(root, rig, name, material, sections, g, follow = between) {
  const ids = [],
    weights = [];
  const pos = g.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const joints = follow(sections, pos.getZ(i));
    for (let k = 0; k < 4; k++) {
      const [id, weight] = joints[k] ?? [0, 0];
      ids.push(id);
      weights.push(weight);
    }
  }
  g.setAttribute('skinIndex', new T.Uint16BufferAttribute(ids, 4));
  g.setAttribute('skinWeight', new T.Float32BufferAttribute(weights, 4));
  const obj = add(root, new T.SkinnedMesh(g, material), name);
  obj.castShadow = obj.receiveShadow = true;
  obj.frustumCulled = false;
  obj.bind(rig, new T.Matrix4());
  return obj;
}
