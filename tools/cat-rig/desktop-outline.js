// What the app has to know of each picture without drawing it: where the cat can be touched, how far down it
// reaches and where it stands in the snow.
import { floor, height, width } from './desktop.js';

const alpha = (rgba, x, y) => rgba[4 * (y * width + x) + 3];
// The shadow on the floor is black. Even the black coat has coloured soles.
const fur = (rgba, x, y) => { const i = 4 * (y * width + x); return rgba[i] | rgba[i + 1] | rgba[i + 2]; };

// For each row of points: the number of edges, then where the solid runs begin and end.
export function solidRuns(rgba) {
  const bytes = [];
  const solid = (x, y) => alpha(rgba, x, y) >= 192;
  for (let y = 0; y < height; y += 2) {
    const row = [];
    let inside = false;
    for (let x = 0; x < width; x += 2) {
      const on = solid(x, y) && solid(x + 1, y) && solid(x, y + 1) && solid(x + 1, y + 1);
      if (on !== inside) row.push(x / 2);
      inside = on;
    }
    if (inside) row.push(width / 2);
    bytes.push(row.length, ...row);
  }
  return bytes;
}

// For each row of pixels: where the fur begins and ends.
export function edges(rgba) {
  const bytes = [];
  for (let y = 0; y < height; y++) {
    let left = 0, right = 0;
    for (let x = 0; x < width; x++) {
      if (alpha(rgba, x, y) < 128 || !fur(rgba, x, y)) continue;
      if (!right) left = x;
      right = x + 1;
    }
    bytes.push(left, right);
  }
  return bytes;
}

// Up to four runs of fur next to the floor: left and right in pixels and how high they end, in points. Snow may hide
// a hollow only right under a planted paw or the body.
export function crest(rgba) {
  function scan(top, bottom, skip) {
    const low = new Uint8Array(width), most = new Uint8Array(width), runs = [];
    for (let y = top; y < bottom; y++) for (let x = 0; x < width; x++) {
      if (skip?.[x] || !fur(rgba, x, y)) continue;
      most[x] = Math.max(most[x], alpha(rgba, x, y));
      if (alpha(rgba, x, y) >= 64) low[x] = y;
    }
    for (let i = 0; i < width; i++) {
      if (!low[i]) continue;
      let j = i, deepest = 0;
      for (; j < width && low[j]; j++) deepest = Math.max(deepest, low[j]);
      const left = i ? i - 0.5 + (64 - most[i - 1]) / Math.max(1, most[i] - most[i - 1]) : 0;
      const right = j < width ? j - 0.5 + (most[j - 1] - 64) / Math.max(1, most[j - 1] - most[j]) : width;
      runs.push([left, right, Math.max(0, floor - deepest - 1) / 2]);
      i = j;
    }
    return { low, runs };
  }
  function merge(runs, limit) {
    while (runs.length > limit) {
      let k = 0;
      for (let i = 1; i < runs.length - 1; i++) if (runs[i + 1][0] - runs[i][1] < runs[k + 1][0] - runs[k][1]) k = i;
      const [a, b] = runs.splice(k, 2);
      runs.splice(k, 0, [a[0], b[1], Math.min(a[2], b[2])]);
    }
    return runs;
  }
  const { low, runs } = scan(floor - 7, floor + 4);
  merge(runs, 4);
  if (runs.length < 4) runs.push(...merge(scan(floor - 15, floor - 7, low).runs, 4 - runs.length));
  return Array.from({ length: 4 }, (_, i) => runs[i] ?? [0, 0, 0]).flat();
}
