// Reads a packed cat on its own, so that nothing is taken over from the packer.
import assert from 'node:assert/strict';
import { inflateSync } from 'node:zlib';
import { adler32, codes, lengths } from '../desktop-codec.mjs';
import { width } from '../desktop.js';

const symbols = new Int16Array(2048).fill(-1);
for (let i = 0; i < codes.length; i++) {
  for (let j = codes[i]; j < symbols.length; j += 1 << lengths[i]) {
    assert.equal(symbols[j], -1, 'ambiguous prefix');
    symbols[j] = i;
  }
}

export function decode(stream, length, base) {
  const body = stream.subarray(0, -4);
  assert.equal(adler32(body), stream.readUInt32LE(body.length), 'damaged frame');
  const size = body.readUInt32LE(1);
  const table = length / (width * 2);
  assert(size >= table && size <= length + table && (size - table) % 4 === 0);
  const raw = Buffer.alloc(size);
  let start = 17;
  const lanes = Array.from({ length: 4 }, (_, i) => {
    const end = i === 3 ? body.length : start + body.readUInt32LE(5 + 4 * i);
    assert(end <= body.length && end >= start + 3);
    const bytes = body.subarray(start, end);
    start = end;
    return { bytes, bit: 0 };
  });
  for (let i = 0, j = 0; i < size; j++) {
    const lane = lanes[j % 4];
    const bits = lane.bytes.readUInt32LE(lane.bit >> 3) >>> (lane.bit & 7);
    const symbol = symbols[bits & 2047];
    assert(symbol >= 0);
    lane.bit += lengths[symbol];
    if (symbol < 256) raw[i++] = (symbol >> 1) ^ -(symbol & 1);
    else i += symbol - 254;
    assert(i <= size);
  }
  for (const { bytes, bit } of lanes) assert.equal(Math.ceil(bit / 8) + 3, bytes.length);
  const frame = base ? Buffer.from(base) : Buffer.alloc(length);
  const n = (size - table) / 4;
  let at = table;
  for (let row = 0; row < table / 2; row++) {
    const left = raw[2 * row], count = raw[2 * row + 1];
    assert(left + count <= width);
    for (let x = left; x < left + count; x++, at++) {
      const dst = 4 * (row * width + x);
      const green = raw[at + n];
      for (let c = 0; c < 4; c++) {
        const predict = base ? base[dst + c] : x === left ? 0 : frame[dst + c - 4];
        frame[dst + c] = predict + raw[at + c * n] + (c === 0 || c === 2 ? green : 0);
      }
    }
  }
  assert.equal(at, table + n);
  return frame;
}

const floats = (bytes) => new Float32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));

// Sixteen-bit numbers that were stored in columns, each as the difference from the one before.
function columns(bytes, stride, count) {
  const rows = Array.from({ length: count }, () => new Int16Array(stride)), high = stride * count;
  for (let c = 0, at = 0; c < stride; c++) for (let i = 0, last = 0; i < count; i++, at++) {
    const z = bytes[at] | (bytes[high + at] << 8);
    last += z & 1 ? -(z + 1) / 2 : z / 2;
    rows[i][c] = last;
  }
  return rows;
}

// Every track with its frames: what the app knows of the picture, the numbers that move the model and the cover of snow.
export function read(data) {
  assert.equal(data.toString('ascii', 0, 8), 'MCAT3D21');
  let offset = 8;
  const section = () => {
    const [packed, size] = [data.readUInt32LE(offset), data.readUInt32LE(offset + 4)];
    const bytes = inflateSync(data.subarray(offset + 8, offset + 8 + packed));
    assert.equal(bytes.length, size);
    offset += 8 + packed;
    return bytes;
  };
  const list = section(), tracks = [];
  for (let i = 0; i < list.length; i += 16)
    tracks.push({ id: list.toString('ascii', i, i + 12).replace(/\0+$/, ''), count: list.readUInt32LE(i + 12) });
  const frames = tracks.reduce((n, t) => n + t.count, 0);
  const known = floats(section());
  assert.equal(known.length % frames, 0);
  const numbers = known.length / frames;
  const [solid, edges] = [section(), section()];
  const scaling = section();
  const [common, ...extra] = [0, 4, 8, 12].map((i) => scaling.readUInt32LE(i));
  const scales = floats(scaling.subarray(16));
  const motion = section();
  for (let i = 0; i < 5; i++) section(); // The skeleton, the parts, their points, triangles and shapes.
  const paints = section();
  for (let i = 0; i < 8; i++) {
    const at = (i >> 1) * (paints.length / 4) + 8 * (i % 2);
    assert.equal(section().length, 3 * paints.readUInt32LE(at) * paints.readUInt32LE(at + 4), 'pigment');
  }
  const sizes = section();

  let skip = 0;
  const part = (stride, count) => columns(motion.subarray(skip, (skip += 2 * stride * count)), stride, count);
  const moved = tracks.map(({ count }) => part(common, count));
  const own = new Map(['wash', 'scratch', 'flake'].map((id, i) => [id, part(extra[i], tracks.find((t) => t.id === id).count)]));
  assert.equal(skip, motion.length);
  let n = 0, row = 0;
  for (const [i, track] of tracks.entries()) {
    track.frames = moved[i].map((rows, k) => {
      const length = sizes.readUInt32LE(4 * n), stream = data.subarray(offset, offset + length);
      offset += length;
      const runs = [];
      for (let y = 0; y < edges.length / frames / 4; y++) runs.push(solid.subarray(row + 1, (row += 1 + solid[row])));
      const frame = {
        values: Array.from(known.subarray(n * numbers, (n + 1) * numbers)),
        edges: edges.subarray((n * edges.length) / frames, ((n + 1) * edges.length) / frames),
        // For each row of points: where the solid runs begin and end.
        solid: runs, row: rows, extra: own.get(track.id)?.[k], stream,
      };
      n++;
      return frame;
    });
  }
  return { data, offset, tracks, scales: scales.subarray(0, common) };
}
