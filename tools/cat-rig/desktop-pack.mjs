// Packs the cat into one file: the model, what moves it in each of the 8,769 frames, the pigment of the four coats and
// what the app has to know of every picture without drawing it.
import { mkdir, rename, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { deflateSync } from 'node:zlib';
import { encodeGroup, groupSize } from './desktop-codec.mjs';
import { crest, edges, solidRuns } from './desktop-outline.js';
import { withCanvas } from './runtime.mjs';
import { flightTracks, floor, height, tracks, width } from './desktop.js';
import { fallTracks } from './desktop-fall.js';
import { desktopSnow } from './desktop-snow.js';
import { thin } from './desktop-thin.mjs';

const coats = ['ginger', 'grey', 'black', 'white'];
const workers = 4;

// Inscribe each pick region in the opaque silhouette. Measure to the closest
// edge of a pixel, so the ellipse remains safe between discrete sample rays.
function fitRegion(rgba, [x, y], rx, ry) {
  const cx = width / 2 + Math.fround(x) * 2, cy = floor + Math.fround(y) * 2;
  let squared = 1;
  for (let j = Math.floor(cy - ry); j <= cy + ry; j++) {
    for (let i = Math.floor(cx - rx); i <= cx + rx; i++) {
      if (i >= 0 && i < width && j >= 0 && j < height && rgba[(j * width + i) * 4 + 3] >= 192) continue;
      const dx = Math.max(i - cx, cx - i - 1, 0) / rx;
      const dy = Math.max(j - cy, cy - j - 1, 0) / ry;
      squared = Math.min(squared, dx * dx + dy * dy);
    }
  }
  return Math.floor(Math.sqrt(squared) * 100) / 100;
}

function look([payload, a, b, c, d, weights, head, chest, hips, play, , silhouette], label, id) {
  const rgba = Buffer.from(payload, 'base64');
  const fur = silhouette ? Buffer.from(silhouette, 'base64') : rgba;
  if (rgba.length !== width * height * 4) throw Error('Truncated ' + label);
  const metadata = [a, b, c, d, weights, head, chest, hips].flat();
  const reaching = Object.hasOwn(fallTracks, id);
  const load = weights.reduce((sum, w) => sum + w, 0);
  const flying = reaching || Object.hasOwn(flightTracks, id) && load === 0;
  if (!metadata.every(Number.isFinite) || Math.abs(load - (flying ? 0 : 1)) > 1e-5)
    throw Error('Invalid contacts at ' + label);
  const fit = [fitRegion(fur, head, 24, 18), fitRegion(fur, chest, 14, 14), fitRegion(fur, hips, 16, 14)];
  if (Math.min(...fit) < 0.5) throw Error('Missed silhouette at ' + label);
  for (let i = 3; i < rgba.length; i += 4) {
    if (rgba[i] < 8) continue;
    const x = (i >> 2) % width, y = Math.floor(i / 4 / width);
    if (x < 2 || x >= width - 2 || y < 2 || y >= height - 2) throw Error('Clipped ' + label + ' at ' + [x, y]);
  }
  // The coverage thresholds, so that snow can gather and melt even while the animation is on a single frame.
  const pixel = ([x, y]) => [width / 2 + x * 2, floor + y * 2];
  const snow = Buffer.from(desktopSnow(fur, width, height, { head: pixel(head), chest: pixel(chest), hips: pixel(hips) }));
  if (reaching) for (let i = 0; i < snow.length; i += 4) if (fur[i + 3] < 128) snow.writeUInt32LE(0, i);
  return { metadata: [...metadata, ...fit, ...play, ...crest(rgba)], runs: solidRuns(rgba), edges: edges(rgba), snow };
}

// Everything that happens in one track.
async function record(page, id, count) {
  const frames = [];
  for (let start = 0; start < count; start += 8) {
    const some = await page.evaluate(([id, from, to]) => {
      const all = [];
      for (let i = from; i < to; i++) all.push(window.rig.take(id, i));
      return all;
    }, [id, start, Math.min(count, start + 8)]);
    for (const { pictures, row, flake } of some)
      frames.push({ ...look(pictures, id + '/' + frames.length, id), row: flake ? [...row, ...flake] : row });
  }
  const snow = [];
  for (let start = 0; start < count;) {
    const end = Math.min(count, start + groupSize, start + 256 - start % 256);
    snow.push(...encodeGroup(frames.slice(start, end).map((f) => f.snow), start));
    start = end;
  }
  return { id, frames, snow };
}

const open = (page, load, coat) => load(`
  import { modelStage, paint, shapeUp } from './desktop-model.js';
  const pack = (v) => ArrayBuffer.isView(v) ? { type: v.constructor.name, base64: btoa(Array.from(new Uint8Array(v.buffer, v.byteOffset, v.byteLength), (b) => String.fromCharCode(b)).join('')) } : v;
  const deep = (v) => ArrayBuffer.isView(v) || v === null || typeof v !== 'object' ? pack(v) : Array.isArray(v) ? v.map(deep) : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, deep(x)]));
  window.rig = modelStage(document.querySelector('canvas'), ${JSON.stringify(coat)});
  window.shapeUp = () => deep(shapeUp(window.rig));
  window.paint = () => deep(paint(window.rig));
`);
const arrays = { Float32Array, Uint8Array, Uint16Array, Uint32Array };
function unpack(v) {
  if (v === null || typeof v !== 'object') return v;
  if (v.base64 !== undefined) { const b = Buffer.from(v.base64, 'base64'); return new arrays[v.type](b.buffer.slice(b.byteOffset, b.byteOffset + b.length)); }
  return Array.isArray(v) ? v.map(unpack) : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, unpack(x)]));
}

async function measure() {
  // The longest tracks first, each to the worker that is free.
  const queue = Object.entries(tracks).sort(([, a], [, b]) => b - a), done = new Map();
  await Promise.all(Array.from({ length: workers }, () => withCanvas(async (page, load) => {
    await open(page, load, 'ginger');
    while (queue.length) {
      const [id, count] = queue.shift();
      done.set(id, await record(page, id, count));
    }
  })));
  return Object.keys(tracks).map((id) => done.get(id));
}
const ask = async (coat, what) => {
  let answer;
  await withCanvas(async (page, load) => {
    await open(page, load, coat);
    answer = unpack(await page.evaluate((what) => window[what](), what));
  });
  return answer;
};

// Sixteen-bit numbers in columns, each as the difference from the one before, low bytes first. Deflate likes that.
export function columns(rows, stride) {
  const count = rows.length / stride, bytes = Buffer.alloc(rows.length * 2);
  for (let c = 0, at = 0; c < stride; c++) for (let i = 0, last = 0; i < count; i++, at++) {
    const n = rows[i * stride + c] & 65535, d = (n - last) & 65535, z = d < 32768 ? 2 * d : 131071 - 2 * d;
    bytes[at] = z & 255;
    bytes[rows.length + at] = z >> 8;
    last = n;
  }
  return bytes;
}
const halves = (() => {
  const f = new Float32Array(1), u = new Uint32Array(f.buffer);
  return (n) => {
    f[0] = n;
    const sign = (u[0] >>> 16) & 0x8000, e = ((u[0] >>> 23) & 255) - 112, m = u[0] & 0x7fffff;
    if (e <= 0) return e < -10 ? sign : sign | Math.round(((m | 0x800000) >> (1 - e)) / 8192);
    return sign | Math.min(0x7bff, (e << 10) + Math.round(m / 8192));
  };
})();
const snorm = (n) => Math.round(Math.max(-1, Math.min(1, n)) * 32767) & 65535;
function octahedral([x, y, z]) {
  const n = Math.abs(x) + Math.abs(y) + Math.abs(z) || 1;
  const [a, b] = [x / n, y / n];
  return z >= 0 ? [a, b] : [(1 - Math.abs(b)) * (a < 0 ? -1 : 1), (1 - Math.abs(a)) * (b < 0 ? -1 : 1)];
}

function geometry(parts, lighter) {
  const vertices = [], indices = [], shapes = [], table = [];
  for (const [p, part] of parts.entries()) {
    const n = part.pos.length / 3, low = [0, 1, 2].map((k) => Infinity), high = [0, 1, 2].map((k) => -Infinity);
    for (let i = 0; i < part.pos.length; i++) { low[i % 3] = Math.min(low[i % 3], part.pos[i]); high[i % 3] = Math.max(high[i % 3], part.pos[i]); }
    const size = low.map((l, k) => high[k] - l || 1);
    table.push({ ...part, low, size, first: vertices.length / 14, count: n, start: indices.length, length: part.index.length, shapesAt: shapes.length / 10 });
    for (let i = 0; i < n; i++) {
      const at = [0, 1, 2].map((k) => Math.round((65535 * (part.pos[3 * i + k] - low[k])) / size[k]));
      const nor = octahedral([0, 1, 2].map((k) => part.nor[3 * i + k])).map(snorm);
      const uv = [0, 1].map((k) => Math.round(65535 * Math.max(0, Math.min(1, part.uv[2 * i + k]))));
      const bones = part.skinned ? [0, 1, 2, 3].map((k) => part.bones[4 * i + k]) : [part.bone, 0, 0, 0];
      const w = part.skinned ? [0, 1, 2].map((k) => Math.round(1023 * part.weights[4 * i + k])) : [1023, 0, 0];
      // The fourth bone takes what is left. Without one, nothing may be, and never less than nothing.
      const left = 1023 - w[0] - w[1] - w[2];
      if (!part.skinned || part.weights[4 * i + 3] === 0 || left < 0) w[w.indexOf(Math.max(...w))] += left;
      const held = w[0] | (w[1] << 10) | (w[2] << 20), ink = [0, 1, 2, 3].map((k) => Math.round(255 * Math.max(0, Math.min(1, part.ink[4 * i + k]))));
      vertices.push(...at, p, ...nor, ...uv, bones[0] | (bones[1] << 8), bones[2] | (bones[3] << 8), held & 65535, held >>> 16, ink[0] | (ink[1] << 8), ink[2] | (ink[3] << 8));
    }
    for (const i of part.index) indices.push(i);
    for (const [pos, nor, ink] of part.shapes) for (let i = 0; i < n; i++)
      shapes.push(...[0, 1, 2].map((k) => halves(pos[3 * i + k])), halves(ink[3 * i] ?? 0), ...[0, 1, 2].map((k) => halves(nor[3 * i + k])), halves(ink[3 * i + 1] ?? 0), halves(ink[3 * i + 2] ?? 0), 0);
  }
  for (const [p, kept] of lighter.entries()) {
    table[p].light = [indices.length, kept.length];
    for (const i of kept) indices.push(i);
  }
  return { vertices, indices, shapes, table };
}

// The pigment: what each colour adds to the mean of the pixels to its left and above it.
function pigment({ width: w, height: h, pixels }) {
  const out = Buffer.alloc(w * h * 3);
  for (let c = 0, at = 0; c < 3; c++) for (let y = 0; y < h; y++) for (let x = 0; x < w; x++, at++) {
    const value = (x, y) => (x < 0 || y < 0 ? 0 : pixels[3 * (y * w + x) + c] - (c === 1 ? 0 : pixels[3 * (y * w + x) + 1]));
    const d = (value(x, y) - ((value(x - 1, y) + value(x, y - 1)) >> 1)) & 255;
    out[at] = d < 128 ? 2 * d : 511 - 2 * d;
  }
  return out;
}

const u32 = (...n) => { const b = Buffer.alloc(4 * n.length); n.forEach((v, i) => b.writeUInt32LE(v, 4 * i)); return b; };
const f32 = (n) => Buffer.from(Float32Array.from(n).buffer);
function section(data) {
  const packed = deflateSync(data, { level: 9 });
  return Buffer.concat([u32(packed.length, data.length), packed]);
}

const dest = resolve(process.argv[2] ?? '../../assets/art/cat-3d');
await mkdir(dest, { recursive: true });
const [recorded, model, ...paints] = await Promise.all([measure(), ask('dyes', 'shapeUp'), ...coats.map((coat) => ask(coat, 'paint'))]);

// The bath and the scratching hold how far each of their own shapes goes.
for (const { id, frames } of recorded) for (const [i, f] of frames.entries()) {
  if (id === 'wash') f.row.push(...model.rows.SleeveR[i]);
  if (id === 'scratch') f.row.push(model.rows.scratching[i], ...model.rows.folded[i], ...model.rows.ThighR[i]);
}
// A turn and its opposite are the same rotation. Keep to the one that is closer to the frame before.
const quats = [...Array.from({ length: model.bones.length }, (_, i) => 7 * i + 3)];
for (const { frames } of recorded) for (let i = 1; i < frames.length; i++) for (const q of quats) {
  const [a, b] = [frames[i - 1].row, frames[i].row];
  if (a[q] * b[q] + a[q + 1] * b[q + 1] + a[q + 2] * b[q + 2] + a[q + 3] * b[q + 3] < 0) for (let k = 0; k < 4; k++) b[q + k] *= -1;
}
for (const { id, frames } of recorded) for (const [i, { row }] of frames.entries())
  if (!row.every(Number.isFinite)) throw Error('Number ' + row.findIndex((n) => !Number.isFinite(n)) + ' is missing at ' + id + '/' + i);
const common = recorded[0].frames[0].row.length, scales = [], motion = [], lengths = [];
for (const list of [recorded, ...['wash', 'scratch', 'flake'].map((id) => recorded.filter((t) => t.id === id))]) {
  const from = list === recorded ? 0 : common, to = list === recorded ? common : list[0].frames[0].row.length;
  const most = new Array(to - from).fill(0);
  for (const { frames } of list) for (const { row } of frames) for (let c = from; c < to; c++) most[c - from] = Math.max(most[c - from], Math.abs(row[c]));
  scales.push(...most.map((n) => n / 32767));
  lengths.push(to - from);
  for (const { frames } of list) motion.push(columns(frames.flatMap(({ row }) => row.slice(from, to).map((n, c) => (most[c] ? Math.round((n / most[c]) * 32767) : 0))), to - from));
}
const { vertices, indices, shapes, table } = geometry(model.parts, model.parts.map((part) => thin(part, part.kind & 16, recorded, model.bones)));
const names = (text, size) => { const b = Buffer.alloc(size); b.write(text); return b; };
const all = (key) => recorded.flatMap(({ frames }) => frames.map((f) => f[key]));
const snow = recorded.flatMap((t) => t.snow);
const { places } = paints[0];
const file = Buffer.concat([
  Buffer.from('MCAT3D21'),
  section(Buffer.concat(recorded.flatMap(({ id, frames }) => [names(id, 12), u32(frames.length)]))),
  section(f32(all('metadata').flat())),
  section(Buffer.from(all('runs').flat())),
  section(Buffer.from(all('edges').flat())),
  section(Buffer.concat([u32(...lengths), f32(scales)])),
  section(Buffer.concat(motion)),
  section(Buffer.concat([u32(model.damp), f32([...model.wet, ...model.bones, ...model.pivots.flat()])])),
  section(Buffer.concat(table.flatMap((p) => [names(p.name, 16), u32(p.first, p.count, p.start, p.length, ...p.light, p.shapesAt, p.shapes.length, p.kind),
    f32([p.roughness, p.metalness, ...p.emissive, ...p.socket, ...p.low, ...p.size]), f32(p.map ? places[p.map] : [0, 0, 0, 0])]))),
  section(columns(vertices, 14)),
  section(columns(indices, 3)),
  section(columns(shapes, 10)),
  section(Buffer.concat(paints.flatMap((c) => [u32(...c.maps.flatMap((m) => [m.width, m.height])), f32([...c.colors.flat(), ...c.dyes.flat()])]))),
  ...paints.flatMap((c) => c.maps.map((m) => section(pigment(m)))),
  section(u32(...snow.map((s) => s.length))),
  ...snow,
]);
const path = resolve(dest, 'kiri.mcat');
await writeFile(path + '.tmp', file);
await rename(path + '.tmp', path);
console.log('kiri.mcat', file.length, 'bytes,', vertices.length / 14, 'vertices,', indices.length / 3, 'triangles,', shapes.length / 10, 'shape points, pigment', paints[0].maps.map((m) => m.width + ' by ' + m.height).join(' and '));
process.exit();
