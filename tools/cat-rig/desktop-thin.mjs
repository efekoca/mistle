// The triangles for a machine without a graphics card: about one in five of them, over the same points. There, every
// triangle takes time, however small it is.
import { MeshoptSimplifier } from 'meshoptimizer/simplifier';

await MeshoptSimplifier.ready;

// How far the surface may come to lie elsewhere, in units of the model. A skin bends, and that shows more of it.
const reach = 0.003, bending = 0.0015;
// How far off a point looks when what it holds is off by one: a turned normal and a dye.
const turned = 0.05, dyed = 0.12;
// The simplifier takes no more numbers for a point.
const most = 32;
// Where a skin bends the most. Judged at rest alone, the tail and the legs lose their shape in these.
const bent = [['rest', 0], ['curl', 0.5], ['hang', 0], ['climb', 0.5], ['sleep', 0.5], ['wash', 0.5], ['walk', 0.3], ['alight', 0.5]];

const cross = ([a, b, c], [x, y, z]) => [b * z - c * y, c * x - a * z, a * y - b * x];
const turn = ([x, y, z, w], v) => {
  const t = cross([x, y, z], v).map((n) => 2 * n), u = cross([x, y, z], t);
  return v.map((n, k) => n + w * t[k] + u[k]);
};

// Where the points of a skin go, for the bones as `row` has them: a place and a turn for each, then how large the first
// four are. `along` tells how far along each bone its skin was measured.
function posed({ pos, bones, weights }, row, along) {
  const out = new Float32Array(pos.length);
  for (let i = 0; i < bones.length; i++) {
    const b = bones[i], p = 3 * (i >> 2);
    if (!weights[i]) continue;
    const size = b < 4 ? row[7 * along.length + b] : 1;
    const v = turn(row.slice(7 * b + 3, 7 * b + 7), [pos[p], pos[p + 1], pos[p + 2] - along[b]].map((n) => n * size));
    for (let c = 0; c < 3; c++) out[p + c] += weights[i] * (row[7 * b + c] + v[c]);
  }
  return out;
}

// A cuff is a square grid that the shader bends along its lines. Its triangles stay on them and take steps of two.
function stride({ pos, index }, step = 2) {
  const grid = Math.sqrt(pos.length / 3), kept = [];
  for (let i = 0; i < index.length; i += 3) {
    const at = [0, 1, 2].map((k) => index[i + k]).map((v) => [v % grid, Math.floor(v / grid)]);
    const from = [0, 1].map((k) => Math.min(...at.map((p) => p[k])));
    if (from.some((n) => n % step)) continue;
    for (const [x, y] of at.map((p) => p.map((n, k) => from[k] + step * (n - from[k])))) kept.push(y * grid + x);
  }
  return Uint32Array.from(kept);
}

export function thin(part, cuff, recorded, along) {
  if (cuff) return stride(part);
  const { pos, nor, uv, ink, index, shapes } = part, n = pos.length / 3;
  const extent = Math.max(...[0, 1, 2].map((k) => {
    const line = Array.from({ length: n }, (_, i) => pos[3 * i + k]);
    return Math.max(...line) - Math.min(...line);
  }));
  const columns = [];
  const hold = (data, size, weight) => { for (let k = 0; k < size; k++) columns.push({ at: (i) => data[size * i + k], weight }); };
  hold(nor, 3, turned);
  if (part.map) hold(uv, 2, 3 * extent);
  if (ink.some((v) => v)) hold(ink, 4, dyed);
  if (part.skinned) for (const [id, t] of bent) {
    const { frames } = recorded.find((track) => track.id === id);
    hold(posed(part, frames[Math.round(t * (frames.length - 1))].row, along), 3, 1);
  }
  for (const [moved] of shapes) hold(moved, 3, 1);
  columns.length = Math.min(columns.length, most);
  // Behind the open mouth lies the fur, closer than the surface may move. It stays as it is where a yawn moves it.
  const still = part.name === 'Ginger' ? Array.from({ length: n }, (_, i) => Math.hypot(...[0, 1, 2].map((k) => shapes[0][0][3 * i + k])) > reach) : null;
  const held = Float32Array.from({ length: n * columns.length }, (_, i) => columns[i % columns.length].at(Math.floor(i / columns.length)));
  // Both sides of a seam are at the same place but for the last digits. To the simplifier those would be two borders,
  // and the seam would open.
  const places = Float32Array.from(pos, (v) => Math.round(v * 1e4) / 1e4 + 0);
  const [kept] = MeshoptSimplifier.simplifyWithAttributes(Uint32Array.from(index), places, 3, held, columns.length,
    columns.map(({ weight }) => weight / extent), still && Uint8Array.from(still), 0, (part.skinned ? bending : reach) / extent,
    // The two shells of an ear meet at their rims, and each is thinned on its own.
    ['LockBorder']);
  return kept;
}
