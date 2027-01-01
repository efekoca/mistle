import assert from 'node:assert/strict';
import { encodeGroup, groupSize } from '../desktop-codec.mjs';
import { height, width } from '../desktop.js';
import { decode } from './mcat.mjs';

// A patch that grows a little from frame to frame, as snow does.
const frames = Array.from({ length: groupSize }, (_, n) => {
  const cover = Buffer.alloc(width * height * 4);
  for (let y = 40; y < 60 + n; y++) for (let x = 70; x < 120; x++) cover.writeUInt32LE((x * 2654435761 + y * 40503) >>> 0, 4 * (y * width + x));
  return cover;
});
const mid = Math.floor(groupSize / 2), streams = encodeGroup(frames, 0);
const key = decode(streams[mid], width * height * 4);
for (const [i, stream] of streams.entries()) {
  const base = stream[0] === i ? undefined : (assert.equal(stream[0], mid), key);
  assert(decode(stream, width * height * 4, base).equals(frames[i]), 'frame ' + i);
}
assert(streams.some((s, i) => s[0] !== i), 'no frame is stored as a difference');
streams[mid][20] ^= 1;
assert.throws(() => decode(streams[mid], width * height * 4), /damaged frame/);
