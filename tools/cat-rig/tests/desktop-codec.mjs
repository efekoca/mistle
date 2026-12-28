import assert from 'node:assert/strict';
import { encodeGroup, recorded, trackHeader } from '../desktop-codec.mjs';
import { height, width } from '../desktop.js';

const frame = { metadata: Buffer.alloc(100), pixels: Buffer.alloc(width * height * 8) };
const track = Buffer.concat([trackHeader('rest', 1), ...encodeGroup([frame], 0)]);
const coat = Buffer.concat([Buffer.from('MCAT3D19'), track]);
assert.deepEqual(recorded(coat).get('rest'), { count: 1, bytes: track });
assert.throws(() => recorded(coat.subarray(0, -1)), /Truncated frame/);
