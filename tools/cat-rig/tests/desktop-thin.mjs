import assert from 'node:assert/strict';
import { thin } from '../desktop-thin.mjs';

// A ball as the model has them: its first and last columns lie on each other but for the last digits.
const columns = 96, rows = 64, pos = [], nor = [], uv = [], ink = [], index = [];
for (let y = 0; y <= rows; y++) for (let x = 0; x <= columns; x++) {
  const turn = (2 * Math.PI * x) / columns, up = (Math.PI * y) / rows;
  const at = [Math.sin(up) * Math.cos(turn), Math.cos(up), Math.sin(up) * Math.sin(turn)];
  pos.push(...at.map((n) => 0.5 * n));
  nor.push(...at);
  uv.push(x / columns, y / rows);
  ink.push(0, 0, 0, 0);
  const here = y * (columns + 1) + x, below = here + columns + 1;
  if (x === columns || y === rows) continue;
  if (y > 0) index.push(here, here + 1, below + 1);
  if (y < rows - 1) index.push(here, below + 1, below);
}
const kept = thin({ name: 'Ball', pos: Float32Array.from(pos), nor, uv, ink, index, shapes: [], map: 'sheet', skinned: false }, false, [], []);
assert(kept.length < index.length / 2, 'nothing was taken away');

// Every side of a triangle has a neighbour that runs along it the other way, or there would be a hole.
const sides = new Map(), place = (v) => pos.slice(3 * v, 3 * v + 3).map((n) => Math.round(n * 1e4) + 0).join();
for (let i = 0; i < kept.length; i += 3) for (let k = 0; k < 3; k++) {
  const [a, b] = [kept[i + k], kept[i + (k + 1) % 3]].map(place), side = a < b ? a + ' ' + b : b + ' ' + a;
  if (a !== b) sides.set(side, (sides.get(side) ?? 0) + (a < b ? 1 : -1));
}
assert.deepEqual([...sides].filter(([, n]) => n), [], 'a seam opened');
