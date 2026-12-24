import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { encodeGroup, groupSize, recorded, trackHeader } from './desktop-codec.mjs';
import { withCanvas } from './runtime.mjs';
import { coats } from './coats.js';
import { floor, height, tracks, width } from './desktop.js';
import { fallTracks } from './desktop-fall.js';
import { fleeTracks } from './desktop-flee.js';
import { wallTracks } from './desktop-wall.js';
import { desktopSnow } from './desktop-snow.js';

// WebGL returns premultiplied sRGB. Convert once, in linear light, to the
// agent's premultiplied Display P3 BGRA8 surface. Both spaces use D65 and
// the same transfer curve. Avoid introducing colour into transparent fringes.
const linear = Float32Array.from({ length: 65536 }, (_, i) => {
  const x = Math.min(1, (i & 255) / ((i >> 8) || 1));
  return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
});
const encode = Float32Array.from({ length: 65536 }, (_, i) => {
  const x = i / 65535;
  return x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
});
function p3(rgba, result) {
  for (let i = 0; i < rgba.length; i += 4) {
    const a = rgba[i + 3];
    if (a === 0) continue;
    const offset = a << 8;
    const r = linear[offset + rgba[i]], g = linear[offset + rgba[i + 1]], b = linear[offset + rgba[i + 2]];
    const channel = (n) => Math.round(encode[Math.min(65535, Math.round(n * 65535))] * a);
    result[i] = channel(0.01708263 * r + 0.07239744 * g + 0.91051993 * b);
    result[i + 1] = channel(0.0331942 * r + 0.9668058 * g);
    result[i + 2] = channel(0.82246197 * r + 0.17753803 * g);
    result[i + 3] = a;
  }
}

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

function packFrame([payload, a, b, c, d, weights, head, chest, hips, play, front, silhouette], label, id) {
  const rgba = Buffer.from(payload, 'base64');
  const fur = silhouette ? Buffer.from(silhouette, 'base64') : rgba;
  if (rgba.length !== width * height * 4) throw Error('Truncated ' + label);
  const metadata = [a, b, c, d, weights, head, chest, hips].flat();
  const reaching = Object.hasOwn(fallTracks, id);
  const load = weights.reduce((sum, w) => sum + w, 0);
  const flying = reaching || Object.hasOwn({ ...fleeTracks, ...wallTracks }, id) && load === 0;
  if (!metadata.every(Number.isFinite) || Math.abs(load - (flying ? 0 : 1)) > 1e-5)
    throw Error('Invalid contacts at ' + label);
  const fit = [fitRegion(fur, head, 24, 18), fitRegion(fur, chest, 14, 14), fitRegion(fur, hips, 16, 14)];
  if (Math.min(...fit) < 0.5) throw Error('Missed silhouette at ' + label);
  metadata.push(...fit, ...play);
  // The second plane holds the coverage thresholds, so
  // snow can gather and melt even while the animation is on a single frame.
  const pixels = Buffer.alloc(rgba.length * (front ? 3 : 2));
  if (front) {
    // Only the small region around the live ball needs to occlude it.
    const cut = Buffer.from(front, 'base64');
    if (cut.length !== rgba.length) throw Error('Truncated depth cut ' + label);
    const cx = width / 2 + play[2] * 2, cy = floor + play[3] * 2;
    for (let j = 0; j < cut.length; j += 4) {
      if (!cut[j + 3]) continue;
      const dx = (j / 4) % width + 0.5 - cx, dy = Math.floor(j / 4 / width) + 0.5 - cy;
      if (dx * dx + dy * dy > 28 ** 2) cut[j + 3] = 0;
    }
    p3(cut, pixels.subarray(2 * rgba.length));
  }
  p3(rgba, pixels);
  const pixel = ([x, y]) => [width / 2 + x * 2, floor + y * 2];
  pixels.set(desktopSnow(fur, width, height, {
    head: pixel(head), chest: pixel(chest), hips: pixel(hips),
  }), rgba.length);
  if (reaching) {
    const snow = pixels.subarray(rgba.length);
    for (let i = 0; i < snow.length; i += 4) {
      if (fur[i + 3] < 128) snow.writeUInt32LE(0, i);
    }
  }
  for (let i = 3; i < pixels.length; i += 4) {
    if (pixels[i] < 8) continue;
    const x = (i >> 2) % width, y = Math.floor(i / 4 / width) % height;
    if (x < 2 || x >= width - 2 || y < 2 || y >= height - 2)
      throw Error('Clipped ' + label + ' at ' + [x, y]);
  }
  const info = Buffer.alloc(100);
  metadata.forEach((n, i) => info.writeFloatLE(n, i * 4));
  return { metadata: info, pixels };
}

const dest = resolve(process.argv[2] ?? '../../assets/art/cat-3d');
// MISTLE_BASE names a folder of rendered coats to take unchanged tracks from. MISTLE_RENDER lists the ones to redo.
const { MISTLE_BASE: base, MISTLE_RENDER: redo = '', MISTLE_COAT: only } = process.env;
if (only && !Object.hasOwn(coats, only)) throw Error('Unknown coat ' + only);
const stale = redo.split(',').filter(Boolean);
if (!stale.every((id) => Object.hasOwn(tracks, id))) throw Error('Unknown track in ' + redo);
await mkdir(dest, { recursive: true });
for (const coat of Object.keys(coats)) {
  if (only && only !== coat) continue;
  const parts = [Buffer.from('MCAT3D14')];
  const ready = base ? recorded(await readFile(resolve(base, coat + '.mcat'))) : new Map();
  for (const id of stale) ready.delete(id);
  await withCanvas(async (page, load) => {
    await load(`
      import {desktopCapture} from './desktop.js';
      window.capture = desktopCapture(document.querySelector('canvas'),${JSON.stringify(coat)});
    `);
    for (const [id, count] of Object.entries(tracks)) {
      if (ready.get(id)?.count === count) {
        parts.push(ready.get(id).bytes);
        continue;
      }
      parts.push(trackHeader(id, count));
      for (let start = 0; start < count; start += groupSize) {
        const group = [];
        for (let i = start; i < Math.min(count, start + groupSize); i++) {
          const frame = await page.evaluate(([id, i]) => window.capture(id, i), [id, i]);
          group.push(packFrame(frame, coat + '/' + id + '/' + i, id));
        }
        parts.push(...encodeGroup(group, start));
      }
      console.log(coat, id, count);
    }
  });
  const file = resolve(dest, coat + '.mcat');
  const data = Buffer.concat(parts);
  if (data.length > 64 * 1024 * 1024) throw Error('Oversized coat ' + coat);
  await writeFile(file + '.tmp', data);
  await rename(file + '.tmp', file);
  console.log(coat, data.length, 'bytes');
}
process.exit();
