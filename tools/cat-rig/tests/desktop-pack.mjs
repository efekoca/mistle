import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { adler32, codes, lengths } from '../desktop-codec.mjs';
import { fallTracks } from '../desktop-fall.js';
import { coats } from '../coats.js';
import { flightTracks, floor, height, tracks, width } from '../desktop.js';
import { reactions } from '../desktop-idle.js';
import { analyzeSwings } from './motion-swings.mjs';

const dir = process.argv[2] ?? process.env.MISTLE_CAT_CAPTURES ?? fileURLToPath(new URL('../../../assets/art/cat-3d/', import.meta.url));
const gestureCounts = [['wash', 229], ['scratch', 133], ['preen', 145], ['watch', 157]];
const gestures = gestureCounts.map(([id]) => id);
const chains = [
  'rest shy stand',
  'stand rub stand',
  'stand peer hop settle rest hopOut stand',
  ...gestures.map((id) => 'rest ' + id + ' rest'),
  'rest rest loaf curl sleep dream sleep sleep wake rest yawn rise stand stretch stand start walk walk stop sit rest',
  'rest flake rest', 'rest flakeLift', 'lift hang hang lower', 'land stand', 'rest front frontBlink',
  'absorb stand cushion stand', 'softLand stand', 'scoop extend hang', 'lower extend', 'unclasp rest',
  'stand turn', 'stand turnOut', 'rest sitTurn', 'rest sitTurnOut',
  'rest stalk ready spring miss rest swat rest flinch rest quietFlinch rest',
  'stand standStalk lowSwat rest', 'stalk lowSwat', 'standStalk ready', 'spring cradle follow rest',
  'alarm spin', 'alarm bolt', 'alarmStand bolt', 'sleep jolt spin', 'loaf perk bolt', 'jolt burst dash', 'dash dash leap climb climb settleOut clingOut clingOut passIn slideIn alight',
  'climb settleIn clingIn clingIn passOut slideOut alight', 'settleOut passIn', 'settleIn passOut', 'clingOut slideOut', 'clingIn slideIn',
  'alightOut stand',
];
const turnBases = {
  turn: 'stand', turnOut: 'stand', sitTurn: 'rest', sitTurnOut: 'rest', front: 'rest',
};
const turnSwaps = [['turn', 'turnOut'], ['sitTurn', 'sitTurnOut'], ['spin', 'spinOut'], ['alight', 'alightOut', 0]];

// Decode independently of the packer's grouping and prediction choices.
const symbols = new Int16Array(2048).fill(-1);
for (let i = 0; i < codes.length; i++) {
  for (let j = codes[i]; j < symbols.length; j += 1 << lengths[i]) {
    assert.equal(symbols[j], -1, 'ambiguous prefix');
    symbols[j] = i;
  }
}

function decode(stream, length, base) {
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

function checkBlink(frames, label) {
  const closed = frames[(frames.length - 1) / 2];
  assert(!closed.equals(frames[0]), label + ' missing closure');
  for (const fps of [15, 20, 30, 60]) {
    const step = 1000 / fps;
    for (const duration of [150, 180]) {
      for (let offset = 0; offset < step; offset++) {
        let seen = false;
        for (let ms = offset; ms < duration; ms += step) {
          const index = Math.round((frames.length - 1) * ms / duration);
          if (closed.equals(frames[index])) seen = true;
        }
        assert(seen, [label, fps, duration, offset].join(' '));
      }
    }
  }
}

function checkTurnSteps(samples, label) {
  const loaded = [false, false, false, false];
  const unloaded = [false, false, false, false];
  for (let i = 0; i < samples.length; i++) {
    const values = samples[i];
    let support = 0;
    for (let k = 0; k < 4; k++) {
      const weight = values[8 + k];
      assert(weight >= 0, label + ' negative weight');
      if (weight > 0) {
        loaded[k] = true;
        support++;
        if (i > 0 && samples[i - 1][8 + k] > 0) {
          const drift = Math.abs(values[k * 2] - samples[i - 1][k * 2]);
          assert(drift < 0.02, [label, 'paw', k, 'frame', i, 'drift', drift].join(' '));
        }
      } else {
        unloaded[k] = true;
      }
    }
    assert(support >= 2, [label, 'frame', i, 'support', support].join(' '));
  }
  for (let k = 0; k < 4; k++) {
    assert(loaded[k] && unloaded[k], [label, 'paw', k, 'must load and unload'].join(' '));
  }
}

function checkTurnSwap(first, second, label) {
  let diff = 0, tone = 0, visible = 0;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const a = (y * width + x) * 4;
      const b = (y * width + (width - 1 - x)) * 4;
      if (!first[a + 3] && !second[b + 3]) continue;
      visible++;
      for (let c = 0; c < 4; c++) diff += Math.abs(first[a + c] - second[b + c]);
      tone += first[a] + first[a + 1] + first[a + 2] - second[b] - second[b + 1] - second[b + 2];
    }
  }
  assert(visible > 0, label + ' empty swap frame');
  const mean = diff / (visible * 4);
  const shift = Math.abs(tone) / (visible * 3);
  // Eyes stay open in the air, so their highlights change sides. Off the wall only one of the cheeks shows.
  const [far, off] = label.includes('alight') ? [8.5, 3] : [label.includes('spin') ? 7 : 6, 2];
  assert(mean < far && shift < off, [label, 'mirror', mean.toFixed(2), shift.toFixed(2)].join(' '));
}

function checkWashTempo(samples, label) {
  assert.equal(samples.length, 229, label + ' expected 229 samples (7.6 s at 30 fps)');
  let liftStart = -1, liftEnd = -1, maxPawStep = 0, maxHeadStep = 0;
  for (let i = 0; i < samples.length; i++) {
    const values = samples[i];
    for (let k = 1; k < 4; k++) {
      assert(values[8 + k] > 0, [label, 'support paw', k, 'frame', i].join(' '));
      const drift = Math.hypot(values[k * 2] - samples[0][k * 2], values[k * 2 + 1] - samples[0][k * 2 + 1]);
      assert(drift < 0.02, [label, 'support paw', k, 'frame', i, 'drift', drift.toFixed(4)].join(' '));
    }
    if (values[8] === 0) {
      assert(liftEnd === -1 || liftEnd === i - 1, [label, 'multiple lift spans at frame', i].join(' '));
      if (liftStart === -1) liftStart = i;
      liftEnd = i;
    }
    if (i > 0) {
      const prev = samples[i - 1];
      maxPawStep = Math.max(maxPawStep, Math.hypot(values[0] - prev[0], values[1] - prev[1]));
      maxHeadStep = Math.max(maxHeadStep, Math.hypot(values[12] - prev[12], values[13] - prev[13]));
    }
  }
  assert(liftStart > 0 && liftEnd < samples.length - 1, label + ' lift must stay inside neutral endpoints');
  assert(liftEnd - liftStart >= 187, [label, 'lifted span too fast', liftEnd - liftStart].join(' '));
  assert(
    maxPawStep < 1.35 && maxHeadStep < 0.35,
    [label, 'rushed step', maxPawStep.toFixed(3), maxHeadStep.toFixed(3)].join(' '),
  );

  // Track the washing paw vertically relative to the head to isolate both wipes.
  const relY = samples.map((v) => v[1] - v[13]);
  const { turns } = analyzeSwings(relY, 2);
  // Screen Y grows downwards, so the temples are the two minima.
  assert.deepEqual(turns.map((t) => t.kind), ['trough', 'peak', 'trough'], label + ' expected two temple-to-cheek passes');
  const [apex1, trough1, apex2] = turns.map((t) => t.tick);
  const sweep2End = relY.findIndex((y, i) => i > apex2 && y >= relY[trough1] - 0.05);
  assert(
    liftStart < apex1 && apex1 < trough1 && trough1 < apex2 && apex2 < sweep2End && sweep2End < liftEnd,
    [label, 'phase order', liftStart, apex1, trough1, apex2, sweep2End, liftEnd].join(' '),
  );
  assert(Math.abs(relY[apex1] - relY[apex2]) < 0.5, [label, 'temple apex mismatch', relY[apex1], relY[apex2]].join(' '));

  let lickHold = 0;
  for (let i = liftStart + 1; i < apex1; i++) {
    const step = Math.hypot(samples[i][0] - samples[i - 1][0], samples[i][1] - samples[i - 1][1]);
    if (samples[0][1] - samples[i][1] > 10 && step < 0.02) lickHold++;
  }
  assert(lickHold >= 48, [label, 'muzzle lick hold too fast', lickHold].join(' '));

  const sweep1 = trough1 - apex1;
  const returnArc = apex2 - trough1;
  const sweep2 = sweep2End - apex2;
  const wipeSpan = sweep2End - apex1;
  const lowering = liftEnd - sweep2End;
  assert(
    sweep1 >= 26 && returnArc >= 22 && sweep2 >= 26 && wipeSpan >= 77 && lowering >= 20,
    [label, 'rushed wash tempo', sweep1, returnArc, sweep2, wipeSpan, lowering].join(' '),
  );

  let maxDownStep = 0, downDist = 0, downFrames = 0;
  for (const [a, b] of [[apex1, trough1], [apex2, sweep2End]]) {
    for (let i = a + 1; i <= b; i++) {
      const step = Math.hypot(samples[i][0] - samples[i - 1][0], samples[i][1] - samples[i - 1][1]);
      maxDownStep = Math.max(maxDownStep, step);
      downDist += step;
      downFrames++;
    }
  }
  const meanDownStep = downDist / downFrames;
  assert(
    maxDownStep < 1 && meanDownStep < 0.65,
    [label, 'wipe speed too high', maxDownStep.toFixed(3), meanDownStep.toFixed(3)].join(' '),
  );

  const headY = samples.map((v) => v[13]);
  assert(
    headY[trough1] > headY[apex1] + 0.3 &&
      headY[apex2] < headY[trough1] - 0.3 &&
      headY[sweep2End] > headY[apex2] + 0.3,
    [label, 'head follow during wipe', headY[apex1], headY[trough1], headY[apex2], headY[sweep2End]].join(' '),
  );
  const wipeHeadY = headY.slice(apex1, sweep2End + 1);
  const headYield = Math.max(...wipeHeadY) - Math.min(...wipeHeadY);
  assert(headYield < 3, [label, 'excessive head bob during wipe', headYield.toFixed(3)].join(' '));
}

function checkPlantedSupport(samples, label) {
  for (let i = 0; i < samples.length; i++) {
    const values = samples[i];
    for (let k = 0; k < 4; k++) {
      assert(
        values[8 + k] > 0 && Math.abs(values[8 + k] - samples[0][8 + k]) < 0.02,
        [label, 'support weight', k, 'frame', i, values[8 + k].toFixed(4)].join(' '),
      );
      const drift = Math.hypot(values[k * 2] - samples[0][k * 2], values[k * 2 + 1] - samples[0][k * 2 + 1]);
      assert(drift < 0.02, [label, 'support paw', k, 'frame', i, 'drift', drift.toFixed(4)].join(' '));
    }
  }
}

function checkScratchRhythm(samples, label) {
  let liftStart = -1, liftEnd = -1;
  for (let i = 0; i < samples.length; i++) {
    const values = samples[i];
    // Keep the other three paws planted while only the near hind paw (index 1) lifts.
    for (const k of [0, 2, 3]) {
      assert(values[8 + k] > 0, [label, 'support paw', k, 'frame', i].join(' '));
      const drift = Math.hypot(values[k * 2] - samples[0][k * 2], values[k * 2 + 1] - samples[0][k * 2 + 1]);
      assert(drift < 0.02, [label, 'support paw', k, 'frame', i, 'drift', drift.toFixed(4)].join(' '));
    }
    if (values[9] === 0) {
      assert(liftEnd === -1 || liftEnd === i - 1, [label, 'multiple lift spans at frame', i].join(' '));
      if (liftStart === -1) liftStart = i;
      liftEnd = i;
    }
  }
  assert(liftStart > 0 && liftEnd < samples.length - 1, label + ' lift must stay inside neutral endpoints');
  const load = analyzeSwings(samples.map((v) => v[9]), 0.05);
  assert.deepEqual(load.turns.map((t) => t.kind), ['trough'], label + ' expected single hind paw lift/land');
  assert(load.ups === 1 && load.downs === 1, [label, 'hind load swings', load.ups, load.downs].join(' '));

  // Track the near hind paw vertically relative to the head (screen Y grows downwards).
  const relY = samples.map((v) => v[3] - v[13]);
  const { ups, downs, turns } = analyzeSwings(relY, 1);
  const expected = Array.from({ length: 11 }, (_, i) => (i % 2 ? 'peak' : 'trough'));
  assert.deepEqual(turns.map((t) => t.kind), expected, label + ' expected five scratch cycles');
  assert(ups === 6 && downs === 6, [label, 'scratch swing counts', ups, downs].join(' '));
  const minLift = Math.min(...turns.map((t) => relY[0] - t.value));
  assert(
    liftStart < turns[0].tick && turns.at(-1).tick < liftEnd && minLift > 12,
    [label, 'scratch cycles outside raised window', liftStart, turns[0].tick, turns.at(-1).tick, liftEnd, minLift.toFixed(1)].join(' '),
  );
}

function checkFrame(pixels, values, coat, track, index) {
  const label = [coat, track, index].join('/');
  assert.equal(pixels.length, width * height * (track === 'cradle' ? 12 : 8), label);
  const [shift, travel, x, y] = values.slice(21);
  assert(shift >= 0 && shift <= 9 && travel >= 0 && travel <= 1, label);
  if (track === 'spring' && index === 42) assert.deepEqual([travel, shift, x, y], [1, 0, 24, -8]);
  if (track === 'cradle') {
    if (index === 0) assert.deepEqual([x, y], [24, -8]);
    assert(y <= -8 && x > 0, label);
    // The ball straddles the depth cut, showing both
    // the ball and the embracing paw in the same projected circle.
    if (index === 116) {
      let front = 0, back = 0;
      for (let j = 0; j < width * height; j++) {
        if (Math.hypot(j % width - width / 2 - x * 2, Math.floor(j / width) - floor - y * 2) > 16) continue;
        if (pixels[width * height * 8 + j * 4 + 3] > 128) front++;
        else back++;
      }
      assert(front > 20 && back > 100, label + ' occlusion ' + [front, back]);
    }
  }
  if (track.endsWith('wat') && index === 24) assert(Math.hypot(x - 21, y + 7) < 0.2, label);
  assert(values.every(Number.isFinite), label);
  const weights = values.slice(8, 12);
  const reaching = Object.hasOwn(fallTracks, track);
  assert(weights.every((w) => w >= 0 && w <= 1), label);
  const load = weights.reduce((a, b) => a + b);
  const flying = reaching || Object.hasOwn(flightTracks, track) && load === 0;
  assert(Math.abs(load - (flying ? 0 : 1)) < 1e-5, label);
  for (let j = 0; j < pixels.length; j += 4) {
    const a = pixels[j + 3];
    if (reaching && j >= width * height * 4 && a > 0)
      assert(pixels[j + 3 - width * height * 4] >= 128, label + ' snow outside fur');
    if (pixels[j] > a || pixels[j + 1] > a || pixels[j + 2] > a) assert.fail(label + ' invalid alpha');
  }
  for (let k = 0; k < 3; k++) {
    const cx = width / 2 + 2 * values[12 + k * 2], cy = floor + 2 * values[13 + k * 2];
    const scale = values[18 + k];
    assert(scale >= 0.5 && scale <= 1, label);
    const [rx, ry] = [[24, 18], [14, 14], [16, 14]][k];
    // Check the interior as well as the edge in the actual packed BGRA plane.
    for (const r of [0, 0.5, 0.99999]) {
      for (let i = 0; i < 128; i++) {
        const theta = Math.PI * i / 64;
        const x = Math.floor(cx + r * scale * rx * Math.cos(theta));
        const y = Math.floor(cy + r * scale * ry * Math.sin(theta));
        assert(x >= 0 && x < width && y >= 0 && y < height, label);
        assert(pixels[(y * width + x) * 4 + 3] >= 192, label + ' pick region ' + k);
      }
    }
  }
}

assert.equal(Object.keys(tracks).length, 128);
assert.deepEqual(Object.keys(tracks).slice(81, 85), gestures);
assert.deepEqual(gestures.map((id) => [id, tracks[id]]), gestureCounts);
assert.equal(gestures.reduce((n, id) => n + tracks[id], 0), 664);
for (const coat of Object.keys(coats)) {
  const data = await readFile(resolve(dir, coat + '.mcat'));
  // The resident hides the preview if even one coat exceeds its per-file limit.
  assert(data.length <= 80 * 1024 * 1024, coat + ' exceeds the Mac preview limit');
  assert.equal(data.toString('ascii', 0, 8), 'MCAT3D18');
  let offset = 8, total = 0;
  const edges = {};
  const support = {};
  const hanging = [];
  for (const [track, count] of Object.entries(tracks)) {
    assert.equal(data.toString('ascii', offset, offset + 12).replace(/\0+$/, ''), track);
    assert.equal(data.readUInt32LE(offset + 12), count);
    offset += 16;
    edges[track] = [];
    const blink = [];
    const steps = [];
    const gestureSamples = [];
    const entries = Array.from({ length: count }, () => {
      const metadata = data.subarray(offset, offset + 100);
      const size = data.readUInt32LE(offset + 100);
      offset += 104;
      const stream = data.subarray(offset, offset + size);
      assert.equal(stream.length, size);
      offset += size;
      return { metadata, stream };
    });
    const length = width * height * (track === 'cradle' ? 12 : 8);
    let key, cached;
    for (let i = 0; i < count; i++) {
      const { metadata, stream } = entries[i];
      const values = Array.from({ length: 25 }, (_, j) => metadata.readFloatLE(j * 4));
      const reference = i - i % 256 + stream[0];
      assert(reference < count && entries[reference].stream[0] === reference % 256, 'invalid reference');
      if (key !== reference) {
        cached = decode(entries[reference].stream, length);
        key = reference;
      }
      const frame = key === i ? cached : decode(stream, length, cached);
      checkFrame(frame, values, coat, track, i);
      if (['blink', 'loafBlink', 'frontBlink'].includes(track)) blink.push(frame);
      if (turnBases[track]) {
        if (i === 0) {
          assert.deepEqual(values.slice(0, 12), support[turnBases[track]], [coat, track, 'start support'].join(' '));
        }
        steps.push(values);
      }
      if (track === 'hang') hanging.push(values);
      if (track === 'hangHalf' || track === 'hangShut') {
        assert.deepEqual(values, hanging[i], track + ' must retain sway and contacts');
      }
      if (gestures.includes(track)) {
        gestureSamples.push(values);
        // A raised paw can transfer its load to the others during grooming.
        if (i === 0 || i === count - 1) {
          const neutral = values.slice(0, 12).every((v, j) => Math.abs(v - support.rest[j]) < 1e-5);
          assert(neutral, [coat, track, i, 'rest support'].join(' '));
        }
      } else if (reactions[track]) {
        const [base] = reactions[track];
        assert.deepEqual(values.slice(0, 12), support[base], track + ' moved its support');
      } else if (i === count - 1) support[track] = values.slice(0, 12);
      if (i === 0 || i === count - 1) edges[track].push(frame.subarray(0, width * height * 8));
      total++;
    }
    if (blink.length) checkBlink(blink, coat + '/' + track);
    if (steps.length) checkTurnSteps(steps, coat + '/' + track);
    if (track === 'wash') checkWashTempo(gestureSamples, coat + '/' + track);
    else if (track === 'scratch') checkScratchRhythm(gestureSamples, coat + '/' + track);
    else if (track === 'preen' || track === 'watch') checkPlantedSupport(gestureSamples, coat + '/' + track);
  }
  assert.equal(offset, data.length);
  assert.equal(total, 8655);
  assert(edges.brace[0].subarray(0, width * height * 4).equals(
    edges.lower.at(-1).subarray(0, width * height * 4)), coat + ' airborne contact');
  for (const [a, b, start = -1] of turnSwaps) {
    checkTurnSwap(edges[a].at(-1), edges[b].at(start), [coat, a, b].join('/'));
  }
  for (const [id, [base]] of Object.entries(reactions)) {
    const excursion = id.endsWith('Left') || id.endsWith('Right');
    for (const end of excursion ? [0] : [0, 1]) {
      const ref = edges[base].at(-1);
      const change = edges[id][end].reduce((n, v, i) => n + Math.abs(v - ref[i]), 0);
      assert(change <= 4 * 255, [coat, id, end, change].join(' '));
    }
  }
  for (const s of chains) {
    const chain = s.split(' ');
    for (let n = 1; n < chain.length; n++) {
      const a = edges[chain[n - 1]].at(-1), b = edges[chain[n]][0];
      const error = a.reduce((sum, v, i) => sum + Math.abs(v - b[i]), 0);
      assert(error <= 4 * 255, [coat, chain[n - 1], chain[n], error].join(' '));
    }
  }
  console.log(coat, total, 'captures, hit regions and clip joins passed');
}
