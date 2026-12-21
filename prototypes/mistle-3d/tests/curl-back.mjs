import assert from 'node:assert/strict';
import { Ray } from 'three';
import { createKitten } from '../model.js';
import { curlShot } from '../curl-film.js';
import { curlPose, wakeAt } from '../curl-pose.js';
import { Nester } from '../curl.js';
import { createSnowball } from '../play.js';
import { fps } from '../motion.js';
import { q, rad, v } from '../shape.js';

const cat = createKitten();
const maxDent = 0.015; // model units
const rows = [-0.12, 0, 0.12, 0.24, 0.3];
const step = 0.01,
  radius = 35,
  span = 8;
const ray = new Ray(v(), v(0, 0, -1)),
  hit = v();

const parts = ['Coat', 'ThighR', 'ThighL'].map((name) => cat.root.getObjectByName(name));
// Project the deformed triangles using the film's orthographic camera axes.
function scan(o, inverse, rows, step, radius, record) {
  if (!o.visible || !o.material.visible) return;
  const g = o.geometry,
    index = g.index?.array;
  const points = Array.from({ length: g.attributes.position.count }, (_, i) =>
    o.getVertexPosition(i, v()).applyMatrix4(o.matrixWorld).sub(cat.joint.hips.p).applyQuaternion(inverse),
  );
  const vertex = (i) => points[index ? index[i] : i];
  for (let i = 0; i < (index?.length ?? points.length); i += 3) {
    const a = vertex(i),
      b = vertex(i + 1),
      c = vertex(i + 2);
    const low = Math.min(a.y, b.y, c.y),
      high = Math.max(a.y, b.y, c.y);
    for (let j = 0; j < rows.length; j++) {
      if (rows[j] < low || rows[j] > high) continue;
      const start = Math.max(-radius, Math.ceil(Math.min(a.x, b.x, c.x) / step));
      const end = Math.min(radius, Math.floor(Math.max(a.x, b.x, c.x) / step));
      for (let x = start; x <= end; x++) {
        ray.origin.set(x * step, rows[j], 2);
        if (ray.intersectTriangle(a, b, c, false, hit)) record(j, x + radius, hit.z);
      }
    }
  }
}

// Keep only the nearest surface at each sample, even where meshes overlap.
function profiles(az, el) {
  const inverse = q(-el * rad, az * rad).invert();
  const depths = rows.map(() => new Float64Array(2 * radius + 1).fill(-Infinity));
  for (const part of parts)
    scan(part, inverse, rows, step, radius, (j, x, z) => {
      depths[j][x] = Math.max(depths[j][x], z);
    });
  return depths;
}

// A convex rump sits on or ahead of every chord. A dip behind the
// chord between samples 0.08 to either side also catches sloping seams.
const results = [];
for (const f of [0, 65, 124, 192, 219, 246, 287, 360, 535, 659, 685, 752]) {
  curlPose(cat, f);
  for (const [az, el] of [
    [-111, 20.3],
    [-148, 12],
    [-180, 12],
    [-245, 16],
  ]) {
    let worst = { dent: 0 };
    for (const [j, d] of profiles(az, el).entries()) {
      // The upper rows narrow towards the silhouette. Keep all complete
      // chords and reject holes anywhere between the two outer edges.
      const first = d.findIndex(Number.isFinite),
        last = d.findLastIndex(Number.isFinite);
      const inset = rows[j] >= 0.24 ? span : 0;
      assert(
        first >= 0 &&
          first <= inset &&
          last >= d.length - 1 - inset &&
          d.subarray(first, last + 1).every(Number.isFinite),
        `missing rump surface f=${f} az=${az} y=${rows[j]}`,
      );
      for (let i = first + span; i <= last - span; i++) {
        const dent = (d[i - span] + d[i + span]) / 2 - d[i];
        if (dent > worst.dent) worst = { dent, x: (i - radius) * step, y: rows[j] };
      }
    }
    results.push({ f, az, el, ...worst });
  }
}
const worst = results.reduce((a, b) => (a.dent > b.dent ? a : b));
console.log({ rearProfiles: results.length, worst });
assert(
  worst.dent <= maxDent,
  `rump dent ${worst.dent.toFixed(5)} exceeds ${maxDent} at f=${worst.f}, az=${worst.az}`,
);

// Integrate transverse sections in model space. A thigh inside the torso
// should count once, including during the hand-off from the garden pose.
const spacing = 0.032;
const levels = Array.from({ length: 56 }, (_, i) => (i - 21.5) * spacing);
const side = q(0, Math.PI / 2);
function torso() {
  const half = 55,
    columns = 2 * half + 1;
  const rays = Array.from({ length: levels.length * columns }, () => []);
  let left = Infinity,
    right = -Infinity,
    volume = 0;
  for (const part of parts) {
    const limits = [];
    scan(part, side, levels, spacing, half, (j, x, z) => {
      const k = j * columns + x;
      const segment = (limits[k] ??= [Infinity, -Infinity]);
      segment[0] = Math.min(segment[0], z);
      segment[1] = Math.max(segment[1], z);
      left = Math.min(left, z);
      right = Math.max(right, z);
    });
    limits.forEach((line, k) => rays[k].push(line));
  }
  for (const segments of rays) {
    let end = -Infinity;
    for (const [lo, hi] of segments.sort((a, b) => a[0] - b[0])) {
      volume += Math.max(0, hi - Math.max(lo, end));
      end = Math.max(end, hi);
    }
  }
  return { volume: volume * spacing ** 2, width: right - left };
}
const frames = [
  0, 24, 32, 48, 56, 60, 64, 67, 72, 82, 105, 132, 179, 200, 215, 234, 251, 287, 360, 455, 610, 670, 711, 751,
  765, 770, 776, 786, 802, 839,
];
for (const live of [false, true]) {
  let start,
    maxChange = 0;
  const garden = new Nester(cat, false, () => 0.47),
    ball = createSnowball();
  let clock = 0;
  if (live) {
    garden.enabled = true;
    garden.pose(cat, ball);
    assert(garden.curl());
  }
  for (const f of frames) {
    if (live) {
      while (clock < f) {
        if (clock === wakeAt) assert(garden.curl());
        garden.tick(1 / fps);
        garden.pose(cat, ball);
        clock++;
      }
    } else curlPose(cat, f);
    const sample = torso();
    start ??= sample;
    for (const key of ['width', 'volume']) {
      const change = Math.abs(sample[key] / start[key] - 1);
      assert(change < 0.045, `${key} changed by ${change} at f=${f} live=${live}`);
      maxChange = Math.max(maxChange, change);
    }
  }
  console.log({ live, samples: frames.length, maxChange });
}
const scaleAt = (f) => curlShot(f)(cat, 'rest', 1920, 1080).camera.height;
assert(scaleAt(0) / scaleAt(360) < 1.16 && scaleAt(180) / scaleAt(360) < 1.04, 'excessive push during curl');
