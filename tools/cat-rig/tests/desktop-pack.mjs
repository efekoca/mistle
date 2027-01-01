// Checks the packed cat: what the app reads of each frame, and that movements which follow one another meet.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fallTracks } from '../desktop-fall.js';
import { flightTracks, floor, height, tracks, width } from '../desktop.js';
import { reactions } from '../desktop-idle.js';
import { decode, read } from './mcat.mjs';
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

// How far apart two frames hold the model, each number in its own unit. A turn and its opposite are the same. The
// numbers after these set up the light, the camera and fur that is out of sight.
const moving = 377;
const quats = [...Array.from({ length: 46 }, (_, i) => 7 * i + 3), ...[0, 1, 2, 3].map((i) => 336 + 4 * i)];
function apart(a, b) {
  const other = Float64Array.from(b.row);
  for (const q of quats) {
    if ([0, 1, 2, 3].reduce((sum, k) => sum + a.row[q + k] * b.row[q + k], 0) < 0)
      for (let k = 0; k < 4; k++) other[q + k] *= -1;
  }
  let most = 0;
  for (let i = 0; i < moving; i++) most = Math.max(most, Math.abs(a.row[i] - other[i]) * cat.scales[i]);
  return most;
}

function checkBlink(frames, label) {
  const same = (a, b) => apart(a, b) === 0;
  const closed = frames[(frames.length - 1) / 2];
  assert(!same(closed, frames[0]), label + ' missing closure');
  for (const fps of [15, 20, 30, 60]) {
    const step = 1000 / fps;
    for (const duration of [150, 180]) {
      for (let offset = 0; offset < step; offset++) {
        let seen = false;
        for (let ms = offset; ms < duration; ms += step) {
          const index = Math.round((frames.length - 1) * ms / duration);
          if (same(closed, frames[index])) seen = true;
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

// Turned the other way, the outline is the same one in a mirror.
function checkTurnSwap({ edges: a }, { edges: b }, label) {
  let off = 0, rows = 0;
  for (let y = 0; y < height; y++) {
    const [left, right] = [a[2 * y], a[2 * y + 1]];
    if (left === right && b[2 * y] === b[2 * y + 1]) continue;
    off += Math.abs(left - (width - b[2 * y + 1])) + Math.abs(right - (width - b[2 * y]));
    rows++;
  }
  const mean = off / rows / 2;
  assert(rows > 0 && mean < 0.5, [label, 'mirror', mean.toFixed(2)].join(' '));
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

function checkFrame({ values, solid, edges }, cover, track, index) {
  const label = track + '/' + index;
  const [shift, travel, x, y] = values.slice(21);
  assert(shift >= 0 && shift <= 9 && travel >= 0 && travel <= 1, label);
  if (track === 'spring' && index === 42) assert.deepEqual([travel, shift, x, y], [1, 0, 24, -8]);
  if (track === 'cradle') {
    if (index === 0) assert.deepEqual([x, y], [24, -8]);
    assert(y <= -8 && x > 0, label);
  }
  if (track.endsWith('wat') && index === 24) assert(Math.hypot(x - 21, y + 7) < 0.2, label);
  assert(values.every(Number.isFinite), label);
  const weights = values.slice(8, 12);
  const reaching = Object.hasOwn(fallTracks, track);
  assert(weights.every((w) => w >= 0 && w <= 1), label);
  const load = weights.reduce((a, b) => a + b);
  const flying = reaching || Object.hasOwn(flightTracks, track) && load === 0;
  assert(Math.abs(load - (flying ? 0 : 1)) < 1e-5, label);
  for (let j = 0; j < cover.length; j += 4) {
    const px = (j / 4) % width, py = Math.floor(j / 4 / width), a = cover[j + 3];
    if (reaching && a > 0) assert(px >= edges[2 * py] && px < edges[2 * py + 1], label + ' snow outside fur');
    if (cover[j] > a || cover[j + 1] > a || cover[j + 2] > a) assert.fail(label + ' invalid alpha');
  }
  const inside = (row, x) => {
    for (let k = 0; k < row.length; k += 2) if (x >= row[k] && x < row[k + 1]) return true;
    return false;
  };
  for (let k = 0; k < 3; k++) {
    const cx = width / 4 + values[12 + k * 2], cy = floor / 2 + values[13 + k * 2];
    const scale = values[18 + k];
    assert(scale >= 0.5 && scale <= 1, label);
    const [rx, ry] = [[12, 9], [7, 7], [8, 7]][k];
    // The region was fitted to pixels, and a run ends at a whole point.
    for (const r of [0, 0.4, 0.8]) {
      for (let i = 0; i < 128; i++) {
        const theta = Math.PI * i / 64;
        const x = cx + r * scale * rx * Math.cos(theta), y = cy + r * scale * ry * Math.sin(theta);
        assert(inside(solid[Math.floor(y)], x), label + ' pick region ' + k);
      }
    }
  }
}

assert.equal(Object.keys(tracks).length, 130);
assert.deepEqual(Object.keys(tracks).slice(81, 85), gestures);
assert.deepEqual(gestures.map((id) => [id, tracks[id]]), gestureCounts);
assert.equal(gestures.reduce((n, id) => n + tracks[id], 0), 664);
const cat = read(await readFile(resolve(dir, 'kiri.mcat')));
assert.equal(cat.offset, cat.data.length);
assert(cat.data.length < 16 * 1024 * 1024, 'the cat has grown to ' + cat.data.length);
assert.deepEqual(cat.tracks.map(({ id, count }) => [id, count]), Object.entries(tracks));
const ends = {}, support = {}, clips = {};
let total = 0;
for (const { id, frames } of cat.tracks) {
  const samples = frames.map((f) => f.values), count = frames.length;
  clips[id] = frames;
  let key, cached;
  for (const [i, frame] of frames.entries()) {
    const reference = i - i % 256 + frame.stream[0];
    assert(reference < count && frames[reference].stream[0] === reference % 256, 'invalid reference');
    if (key !== reference) {
      cached = decode(frames[reference].stream, width * height * 4);
      key = reference;
    }
    checkFrame(frame, key === i ? cached : decode(frame.stream, width * height * 4, cached), id, i);
    total++;
  }
  const paws = (i) => samples.at(i).slice(0, 12);
  if (['blink', 'loafBlink', 'frontBlink'].includes(id)) checkBlink(frames, id);
  if (turnBases[id]) {
    assert.deepEqual(paws(0), support[turnBases[id]], id + ' start support');
    checkTurnSteps(samples, id);
  }
  if (id === 'hangHalf' || id === 'hangShut') {
    assert.deepEqual(samples, clips.hang.map((f) => f.values), id + ' must retain sway and contacts');
  }
  if (gestures.includes(id)) {
    // A raised paw can transfer its load to the others during grooming.
    for (const i of [0, -1]) {
      assert(paws(i).every((v, j) => Math.abs(v - support.rest[j]) < 1e-5), [id, i, 'rest support'].join(' '));
    }
  } else if (reactions[id]) {
    const [base] = reactions[id];
    for (let i = 0; i < count; i++) assert.deepEqual(paws(i), support[base], id + ' moved its support');
  } else support[id] = paws(-1);
  if (id === 'wash') checkWashTempo(samples, id);
  else if (id === 'scratch') checkScratchRhythm(samples, id);
  else if (id === 'preen' || id === 'watch') checkPlantedSupport(samples, id);
  ends[id] = [frames[0], frames.at(-1)];
}
assert.equal(total, 8769);
assert.equal(apart(ends.brace[0], ends.lower[1]), 0, 'airborne contact');
for (const [a, b, start = -1] of turnSwaps) checkTurnSwap(ends[a][1], ends[b].at(start), a + '/' + b);
const meet = (a, b, label) => assert(apart(a, b) < 0.001, label + ' ' + apart(a, b));
for (const [id, [base]] of Object.entries(reactions)) {
  const excursion = id.endsWith('Left') || id.endsWith('Right');
  for (const end of excursion ? [0] : [0, 1]) meet(ends[base][1], ends[id][end], base + ' and ' + id);
}
for (const s of chains) {
  const chain = s.split(' ');
  for (let n = 1; n < chain.length; n++) meet(ends[chain[n - 1]][1], ends[chain[n]][0], chain[n - 1] + ' and ' + chain[n]);
}
console.log(total, 'frames, hit regions and clip joins passed');
