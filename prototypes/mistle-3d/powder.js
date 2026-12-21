import * as T from 'three';
import { fps, pose } from './motion.js';
import { shakePose } from './shake.js';
import { curve, mix, q, tau, v } from './shape.js';

const up = v(0, 1, 0);
const right = v(0.454, 0, 0.891);
const unit = new T.Quaternion();

// Locate each seed on an actual fur vertex. The crown is parameterised
// from below, so use the top cap only. Ears and back have their own UVs.
function seed(mesh, crown, x, z) {
  const { position: pos, uv } = mesh.geometry.attributes;
  let best = Infinity,
    index;
  for (let i = crown ? Math.floor(pos.count * 0.82) : 0; i < pos.count; i++) {
    const dx = (crown ? pos.getX(i) : uv.getX(i)) - x;
    const dz = (crown ? pos.getZ(i) : uv.getY(i)) - z;
    const distance = dx * dx + dz * dz;
    if (distance < best) {
      best = distance;
      index = i;
    }
  }
  return index;
}

export function anchor({ mesh, index }, point, normal) {
  mesh.getVertexPosition(index, point);
  if (normal) {
    const attr = mesh.geometry.attributes;
    normal.fromBufferAttribute(attr.normal, index);
    if (mesh.isSkinnedMesh) {
      // Skin a point one normal away from the same deformed surface.
      // Using the bind position tilts the snow as the flanks fold.
      const targets = mesh.geometry.morphAttributes.normal;
      if (targets) {
        const base = normal.clone(),
          delta = v();
        for (const [i, target] of targets.entries()) {
          const weight = mesh.morphTargetInfluences[i];
          if (!weight) continue;
          delta.fromBufferAttribute(target, index);
          if (!mesh.geometry.morphTargetsRelative) delta.sub(base);
          normal.addScaledVector(delta, weight);
        }
      }
      normal.add(T.Mesh.prototype.getVertexPosition.call(mesh, index, v()));
      mesh.applyBoneTransform(index, normal).sub(point);
    }
    normal.transformDirection(mesh.matrixWorld);
  }
  return point.applyMatrix4(mesh.matrixWorld);
}

function seeds(cat) {
  const sites = [];
  let state = 945820;
  const random = () => (state = (Math.imul(1664525, state) + 1013904223) >>> 0) / 4294967296;
  const head = cat.root.getObjectByName('Ginger');
  const back = cat.root.getObjectByName('Coat');
  const rows = [
    // x, depth, radius, first arrival, radius of the drift
    [-0.116, 0.167, 0.085, 0.0, 0.142],
    [0.145, 0.134, 0.093, 0.064, 0.143],
    [0.019, 0.248, 0.068, 0.23, 0.112],
    [-0.311, 0.123, 0.051, 0.29, 0.11],
    [0.028, 0.01, 0.09, 0.423, 0.107],
    [0.308, 0.127, 0.057, 0.49, 0.107],
    [-0.156, -0.02, 0.068, 0.51, 0.099],
  ];
  function patch(mesh, x, z, size, start, spread, count, zone) {
    const peaks = zone === 'back' ? [35, 46, 58] : zone === 'ear' ? [30, 42, 54] : [30, 42, 53];
    for (let j = 0; j < count; j++) {
      const t = j / count;
      const d = spread * Math.sqrt(t) * (0.82 + 0.39 * random());
      const a = 2.39996 * j + start * 8 + random() * 0.58;
      const u = x + d * Math.cos(a) * (zone === 'back' ? 0.325 : zone === 'ear' ? 3.6 : 1);
      const w = zone === 'ear' ? z - d * (0.25 + 0.24 * Math.sin(a)) : z + d * Math.sin(a);
      const index = seed(mesh, zone === 'head', u, w);
      const wave = random();
      // Stagger breakaway over the first three changes in direction.
      const release = peaks[wave < 0.48 ? 0 : wave < 0.872 ? 1 : 2] + Math.floor(3 * random()) - 1;
      const radius = size * (j ? (0.63 - 0.521 * t) * (0.63 + random() * 0.7) : 0.752);
      const arrival = Math.min(0.89, start + (j ? (0.1 + 0.5 * t) * random() + 0.11 * t : 0));
      sites.push({
        mesh,
        index,
        zone,
        radius,
        release,
        arrival,
        width: 0.057 + 0.2 * radius + random() * 0.138,
        twist: q(0, tau * random()),
        slope: 0.28 + 0.19 * random(),
        drift: random() - 0.5,
        launch: random(),
        fall: random(),
        fan: random(),
      });
    }
  }
  for (const row of rows) patch(head, ...row, 29, 'head');
  for (const row of [
    [0.464, 0.298, 0.08, 0.03, 0.09],
    [0.434, 0.426, 0.074, 0.31, 0.092],
    [0.49, 0.195, 0.064, 0.5, 0.086],
  ]) {
    patch(back, ...row, 25, 'back');
  }
  cat.joint.ears.forEach((ear, i) => {
    const shell = ear.getObjectByName('Inner');
    if (i) {
      patch(shell, 0.26, 0.974, 0.028, 0.32, 0.083, 10, 'ear');
      patch(shell, 0.43, 0.992, 0.02, 0.56, 0.051, 8, 'ear');
    } else {
      patch(shell, 0.52, 0.996, 0.037, 0.16, 0.074, 10, 'ear');
      patch(shell, 0.72, 0.966, 0.03, 0.33, 0.089, 12, 'ear');
      patch(shell, 0.84, 0.932, 0.018, 0.43, 0.041, 5, 'ear');
    }
  });
  return sites;
}

// Sample the contact velocities from the rig, not the display's previous
// frame. Each interval has the same release event even at 24 or 120 Hz.
// Run once while the unposed stage is being built.
function launches(cat, sites) {
  const releases = new Map();
  for (const site of sites) {
    if (!releases.has(site.release)) releases.set(site.release, []);
    releases.get(site.release).push(site);
  }
  for (const [frame, pieces] of releases) {
    shakePose(cat, frame - 0.25);
    for (const site of pieces) site.before = anchor(site, v());
    shakePose(cat, frame + 0.25);
    for (const site of pieces) {
      site.speed = anchor(site, v())
        .sub(site.before)
        .multiplyScalar(2 * fps);
      delete site.before;
    }
    shakePose(cat, frame);
    for (const site of pieces) {
      site.normal = v();
      site.origin = anchor(site, v(), site.normal);
      const { speed, launch, drift, zone, normal } = site;
      const direction = speed.dot(right) < 0 ? -1 : 1;
      speed.multiplyScalar(zone === 'back' ? 1.04 : 0.7).clampLength(0, 3.45);
      speed.y = Math.max(-0.13, speed.y * 0.37) + 0.34 + launch * 1.18;
      speed
        .addScaledVector(normal, 0.17 + launch * 0.31)
        .addScaledVector(right, direction * (0.39 + 0.7 * site.fan))
        .addScaledVector(v(-0.891, 0, 0.454), drift * 0.97);
      site.drag = 0.66 + 2.22 * curve(0.09, 0.009, site.radius);
      site.rotation = new T.Quaternion().setFromUnitVectors(up, normal).multiply(site.twist);
    }
  }
  pose(cat, 0);
}

export function powderMesh(capacity) {
  const geometry = new T.IcosahedronGeometry(1, 1);
  const attr = geometry.attributes.position;
  const colors = [];
  const shadow = new T.Color(0x9dc2e6),
    ice = new T.Color(0xd2ecff),
    light = new T.Color(0xffffff);
  for (let i = 0; i < attr.count; i++) {
    const p = v().fromBufferAttribute(attr, i);
    const a = 1 + 0.139 * Math.sin(9 * p.x + 5 * p.y - 3 * p.z) + 0.077 * Math.sin(8 * p.z - 5 * p.y);
    const tint = shadow
      .clone()
      .lerp(ice, curve(-0.04, 0.48, p.y))
      .lerp(light, curve(0.23, 0.81, p.y));
    colors.push(...tint.toArray());
    attr.setXYZ(i, p.x * a, p.y * a, p.z * a);
  }
  geometry.setAttribute('color', new T.Float32BufferAttribute(colors, 3));
  // Fine grain is repeated in the particle's own UVs. It follows the
  // ears through a turn and mipmaps away at desktop scale.
  const map = new Uint8Array(128 * 64 * 4);
  let s = 773;
  for (let i = 0; i < map.length; i += 4) {
    s = (Math.imul(1664525, s) + 1013904223) >>> 0;
    const k = s >>> 24;
    const blue = k < 36 ? 38 : k < 117 ? 15 : 0;
    map.set([255 - blue, 255 - blue * 0.56, 255 - blue * 0.1, 255], i);
  }
  const tex = new T.DataTexture(map, 128, 64);
  tex.wrapS = T.RepeatWrapping;
  tex.magFilter = T.LinearFilter;
  tex.generateMipmaps = true;
  tex.minFilter = T.LinearMipmapLinearFilter;
  tex.needsUpdate = true;
  const mesh = new T.InstancedMesh(
    geometry,
    new T.MeshBasicMaterial({ vertexColors: true, map: tex }),
    capacity,
  );
  mesh.name = 'Snow dust';
  mesh.frustumCulled = false;
  mesh.castShadow = true;
  mesh.instanceMatrix.setUsage(T.DynamicDrawUsage);
  mesh.count = 0;
  return mesh;
}

// Constant gravity and linear air resistance. The larger pieces carry
// further. After hitting snow, the fragments settle and lose contrast.
function flight(point, site, t, chip) {
  const drag = site.drag + chip * 0.57;
  const horizon = -Math.expm1(-drag * t) / drag;
  point.copy(site.origin).addScaledVector(site.speed, horizon);
  if (chip) {
    point.addScaledVector(right, (chip === 1 ? -1 : 1) * (0.28 + 0.63 * site.fall) * horizon);
    point.y += horizon * (0.57 + site.fan * 0.84);
  }
  point.y -= (13.5 / drag) * (t - horizon);
}

// The geometry is a single instanced layer. Short grains fill the gaps
// between ridges, never covering the whole face with a translucent film.
export class Powder {
  constructor(cat) {
    this.sites = seeds(cat);
    launches(cat, this.sites);
    this.mesh = powderMesh(this.sites.length * 3);
    this.item = new T.Object3D();
  }
  add(radius, thickness, rotation) {
    if (radius < 0.0007) return;
    this.item.scale.set(radius, thickness, radius * 0.89);
    this.item.quaternion.copy(rotation);
    this.item.updateMatrix();
    this.mesh.setMatrixAt(this.mesh.count++, this.item.matrix);
  }
  update(c) {
    const { mesh, item } = this;
    const p = item.position;
    mesh.count = 0;
    const amount = c.cover;
    if (amount <= 0) return;
    const fill = 0.25 * Math.min(1, 8 * amount) + amount * (0.48 + 0.27 * amount);
    const f = c.mode === 'shake' ? c.actionFrame : -1;
    const normal = v(),
      rotation = new T.Quaternion();
    for (const site of this.sites) {
      const { arrival, width, release, radius, slope, twist } = site;
      const size = curve(arrival, arrival + width, fill);
      if (f >= release && size) {
        const t = (f - release) / fps;
        const split = curve(0, 0.114, t);
        const end = 1 - curve(0.56, 0.92 + site.fall * 0.26, t);
        const chips = radius > 0.043 ? 3 : 1;
        for (let j = 0; j < chips; j++) {
          flight(p, site, t, j);
          const land = curve(-0.21, 0.01, p.y);
          const r = radius * size * end * land * (j ? 0.2 * split : mix(1, 0.3 + 0.24 * site.fan, split));
          p.y = Math.max(r * 0.52, p.y);
          rotation.copy(site.rotation).multiply(q(t * 5, t * site.drift * 14, t * 7));
          this.add(r, r * mix(slope, 0.87, split), rotation);
        }
      } else if (size > 0) {
        anchor(site, p, normal);
        // As the ear rolls against the folded back, only the exposed
        // part of the fur can support a fresh layer of snow.
        const exposed = c.nesting ? curve(0.15, 0.55, normal.y) : 1;
        if (!exposed) continue;
        rotation.setFromUnitVectors(up, normal).multiply(twist);
        this.add(radius * size * exposed, radius * size * slope * exposed, rotation);
      } else if (c.collecting && radius > 0.026 && site.fall > 0.4) {
        // Only the last stretch of a falling grain has a predetermined
        // landing spot. Ease out the wind as it reaches the moving fur.
        const fall = 1 - (arrival - fill) / 0.04;
        if (fall <= 0) continue;
        anchor(site, p, c.nesting ? normal : undefined);
        if (c.nesting && normal.y <= 0.35) continue;
        p.y += 0.43 * (1 - fall);
        p.addScaledVector(right, (1 - fall) * site.drift * 0.31);
        const r = Math.min(0.011, radius * 0.31) * curve(0, 0.22, fall) * curve(1, 0.94, fall);
        this.add(r, 0.87 * r, unit);
      }
    }
    mesh.instanceMatrix.needsUpdate = true;
  }
}
