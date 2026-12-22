// Offline MCAT3D11 writer. The 25 floats are independent of the pixel codec.
// Each payload names a track-local key (itself for an independent frame),
// then four interleaved prefix streams. Deltas never refer to another delta.
import { inflateRawSync } from 'node:zlib';
import { fallTracks } from './desktop-fall.js';
import { width, height, tracks } from './desktop.js';

export const groupSize = 5;
export const gestures = ['wash', 'scratch', 'preen', 'watch'];

export function trackHeader(id, count) {
  if (Buffer.byteLength(id) > 12 || !Number.isInteger(count) || count < 1 || count > 256)
    throw Error('Invalid desktop track ' + id);
  const header = Buffer.alloc(16);
  header.write(id);
  header.writeUInt32LE(count, 12);
  return header;
}

// Preserve the original P3 values, snow, depth cut and metadata bit-for-bit.
// Reusing the already premultiplied pixels avoids a second colour conversion.
export function* frames09(data) {
  if (!data.subarray(0, 8).equals(Buffer.from('MCAT3D09'))) throw Error('Expected MCAT3D09');
  let offset = 8;
  for (const [id, count] of Object.entries(tracks)) {
    if (gestures.includes(id) || Object.hasOwn(fallTracks, id)) continue;
    if (!data.subarray(offset, offset + 16).equals(trackHeader(id, count)))
      throw Error('Unexpected base track at ' + id);
    offset += 16;
    const length = width * height * (id === 'cradle' ? 12 : 8);
    for (let i = 0; i < count; i++) {
      const metadata = data.subarray(offset, offset + 100);
      const size = data.readUInt32LE(offset + 100);
      offset += 104;
      const stream = data.subarray(offset, offset + size);
      const { buffer: pixels, engine } = inflateRawSync(stream, { maxOutputLength: length, info: true });
      if (pixels.length !== length || engine.bytesWritten !== size)
        throw Error('Bad base frame at ' + id + '/' + i);
      yield { metadata, pixels };
      offset += size;
    }
  }
  if (offset !== data.length) throw Error('Trailing MCAT3D09 data');
}

// The frame codec is unchanged. Append new tracks without even repacking
// the old deltas, after checking the complete base directory.
export function tracks10(data) {
  if (data.toString('ascii', 0, 8) !== 'MCAT3D10') throw Error('Expected MCAT3D10');
  let offset = 8;
  for (const [id, count] of Object.entries(tracks)) {
    if (Object.hasOwn(fallTracks, id)) continue;
    if (!data.subarray(offset, offset + 16).equals(trackHeader(id, count)))
      throw Error('Unexpected base track at ' + id);
    offset += 16;
    for (let i = 0; i < count; i++) offset += 104 + data.readUInt32LE(offset + 100);
  }
  if (offset !== data.length) throw Error('Invalid MCAT3D10 length');
  return data.subarray(8);
}

// Fixed canonical Huffman codes for the distribution of signed residuals.
// Symbols 0..255 are zigzag literals, 256..318 are runs of 2..64 zeroes.
// Each row lists [first symbol, last symbol, bit length] in canonical order.
const ranges = [
  [1, 2, 3], [0, 0, 4], [3, 4, 4], [5, 6, 5], [256, 257, 5],
  [7, 12, 6], [13, 20, 7], [21, 38, 8], [258, 261, 8], [39, 60, 9],
  [61, 100, 10], [262, 269, 10], [101, 255, 11], [270, 318, 11],
];
export const codes = new Uint16Array(319);
export const lengths = new Uint8Array(319);
let next = 0;
for (const [first, last, width] of ranges) {
  for (let i = first; i <= last; i++) {
    // Stream bits are read low bit first.
    for (let b = 0; b < width; b++) codes[i] |= ((next >> (10 - b)) & 1) << b;
    lengths[i] = width;
    next += 1 << (11 - width);
  }
}

export function adler32(stream) {
  let a = 1, b = 0;
  for (let i = 0; i < stream.length; i++) {
    a += stream[i];
    b += a;
  }
  return ((b % 65521) * 65536 + a % 65521) >>> 0;
}

// Separate consecutive symbols so the player can do four independent
// lookups at once. Three trailing zero bytes allow a final 32-bit read.
function encode(data) {
  const lanes = Array.from({ length: 4 }, () => Buffer.alloc(Math.ceil(data.length * 11 / 32) + 5));
  const bits = [0, 0, 0, 0], used = [0, 0, 0, 0], sizes = [0, 0, 0, 0];
  let lane = 0;
  for (let i = 0; i < data.length;) {
    const v = data.readInt8(i++);
    let symbol = (v << 1) ^ (v >> 31);
    if (v === 0 && data[i] === 0) {
      const start = i;
      while (i - start < 63 && data[i] === 0) i++;
      symbol = 255 + i - start;
    }
    bits[lane] |= codes[symbol] << used[lane];
    used[lane] += lengths[symbol];
    while (used[lane] >= 8) {
      lanes[lane][sizes[lane]++] = bits[lane];
      bits[lane] >>>= 8;
      used[lane] -= 8;
    }
    lane = (lane + 1) & 3;
  }
  const header = Buffer.alloc(17);
  header.writeUInt32LE(data.length, 1);
  for (let i = 0; i < 4; i++) {
    if (used[i]) lanes[i][sizes[i]++] = bits[i];
    lanes[i] = lanes[i].subarray(0, sizes[i] + 3);
    if (i < 3) header.writeUInt32LE(lanes[i].length, 5 + 4 * i);
  }
  return Buffer.concat([header, ...lanes]);
}

function compress(pixels, key) {
  // One span per scanline across the two or three texture planes. Omitted
  // pixels are transparent on a key, or identical to the key on a delta.
  const stride = width * 4;
  const spans = Buffer.alloc(pixels.length / stride * 2);
  const same = (i) => pixels.readUInt32LE(i) === (key?.readUInt32LE(i) ?? 0);
  let count = 0;
  for (let row = 0, s = 0; row < pixels.length; row += stride, s += 2) {
    let x = 0, end = width;
    while (x < end && same(row + x * 4)) x++;
    while (end > x && same(row + (end - 1) * 4)) end--;
    if (x === end) continue;
    spans[s] = x;
    spans[s + 1] = end - x;
    count += end - x;
  }

  // Predict from the left on keys and from the same texel on deltas.
  // Store B-G, G, R-G and A in separate runs, all arithmetic modulo 256.
  const data = Buffer.allocUnsafe(spans.length + count * 4);
  spans.copy(data);
  let at = spans.length;
  const predictor = key ?? pixels;
  for (let row = 0, s = 0; s < spans.length; row += stride, s += 2) {
    const start = row + 4 * spans[s], end = start + 4 * spans[s + 1];
    for (let i = start; i < end; i += 4) {
      const prev = key ? i : i - 4;
      const reset = !key && i === start;
      const g = pixels[i + 1] - (reset ? 0 : predictor[prev + 1]);
      data[at] = pixels[i] - (reset ? 0 : predictor[prev]) - g;
      data[at + count] = g;
      data[at + 2 * count] = pixels[i + 2] - (reset ? 0 : predictor[prev + 2]) - g;
      data[at + 3 * count] = pixels[i + 3] - (reset ? 0 : predictor[prev + 3]);
      at++;
    }
  }
  return encode(data);
}

export function encodeGroup(frames, first) {
  const mid = Math.floor(frames.length / 2);
  return frames.flatMap(({ metadata, pixels }, i) => {
    let stream = compress(pixels);
    let reference = i;
    if (i !== mid) {
      const delta = compress(pixels, frames[mid].pixels);
      // A cold seek needs a second decode. Skip marginal savings.
      if (delta.length < stream.length * 0.9) {
        stream = delta;
        reference = mid;
      }
    }
    stream[0] = first + reference;
    const header = Buffer.alloc(104);
    metadata.copy(header);
    header.writeUInt32LE(stream.length + 4, 100);
    const check = Buffer.alloc(4);
    check.writeUInt32LE(adler32(stream));
    return [header, stream, check];
  });
}
