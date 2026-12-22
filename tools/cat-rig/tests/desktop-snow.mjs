import assert from 'node:assert/strict';
import * as T from 'three';
import { desktopSnow } from '../desktop-snow.js';
import { createKitten } from '../model.js';
import { pose } from '../motion.js';
import { walkPose } from '../walk.js';
import { curlPose } from '../curl-pose.js';
import { stretchPose } from '../stretch.js';
import { preen } from '../life-preen.js';
import { rad } from '../shape.js';

const PX_PER_UNIT = 36;
const W = 576;
const H = 160;

// Exact JS mirror of cat_vs front curve and cat_snow in shaders/visitor.wgsl.
function evalCatSnowSample(mb, mg, mr, ma, front, edge) {
  if (ma <= 0) return null;
  const t = front * (1 + edge);
  const a = Math.max(0, Math.min(ma, (t * ma - mr) / edge));
  const cy = Math.max(0, Math.min(ma, (t * ma - mg) / edge));
  if (a <= 1e-4) return null;
  const shade = Math.max(a - cy, (ma - mb) * 4.8 * a);
  const r = a - 0.4 * shade;
  const g = a - 0.22 * shade;
  const b = a - 0.04 * shade;
  assert(
    r >= -1e-5 && g >= -1e-5 && b >= -1e-5 && r <= a + 1e-5 && g <= a + 1e-5 && b <= a + 1e-5,
    `cat_snow out-of-range premultiplied RGB=(${r},${g},${b}) a=${a}`,
  );
  return { r, g, b, a };
}

function evalCatSnow(bgra, amount, pixel = 1.0) {
  if (amount <= 0) {
    return { pixels: 0, solid: 0, bright: 0, shaded: 0, alphaSum: 0 };
  }
  const front = 0.25 * Math.min(1, 8 * amount) + amount * (0.48 + 0.27 * amount);
  const edge = Math.min(0.18, pixel * (0.35 / 3));
  let pixels = 0;
  let solid = 0;
  let bright = 0;
  let shaded = 0;
  let alphaSum = 0;
  for (let i = 0; i < bgra.length; i += 4) {
    const ma = bgra[i + 3] / 255;
    if (ma === 0) continue;
    const out = evalCatSnowSample(bgra[i] / 255, bgra[i + 1] / 255, bgra[i + 2] / 255, ma, front, edge);
    if (!out) continue;
    pixels++;
    alphaSum += out.a;
    if (out.a >= 0.99) solid++;
    if (out.a >= 0.95 && out.r > 0.94 && out.g > 0.95 && out.b > 0.97) bright++;
    if (out.a >= 0.5 && out.b > out.g && out.g > out.r && out.b - out.r > 0.08 * out.a) shaded++;
  }
  return { pixels, solid, bright, shaded, alphaSum };
}

// Verify 1x bilinear box filtering (tree_sample) over premultiplied BGRA8 mask stays valid and monotonic.
function evalCatSnowBilinear1x(bgra, width, height, amount) {
  const front = 0.25 * Math.min(1, 8 * amount) + amount * (0.48 + 0.27 * amount);
  const edge = Math.min(0.18, 2.0 * (0.35 / 3));
  let alphaSum = 0;
  const inv = 1 / (4 * 255);
  for (let y = 0; y < height - 1; y += 2) {
    for (let x = 0; x < width - 1; x += 2) {
      const i00 = (y * width + x) * 4;
      const i10 = i00 + 4;
      const i01 = i00 + width * 4;
      const i11 = i01 + 4;
      const ma = (bgra[i00 + 3] + bgra[i10 + 3] + bgra[i01 + 3] + bgra[i11 + 3]) * inv;
      if (ma === 0) continue;
      const mb = (bgra[i00] + bgra[i10] + bgra[i01] + bgra[i11]) * inv;
      const mg = (bgra[i00 + 1] + bgra[i10 + 1] + bgra[i01 + 1] + bgra[i11 + 1]) * inv;
      const mr = (bgra[i00 + 2] + bgra[i10 + 2] + bgra[i01 + 2] + bgra[i11 + 2]) * inv;
      const out = evalCatSnowSample(mb, mg, mr, ma, front, edge);
      if (out) alphaSum += out.a;
    }
  }
  return alphaSum;
}

function assertPremultipliedAndCleanBorders(mask, width, height, label) {
  assert(mask instanceof Uint8Array, `${label}: expected Uint8Array`);
  assert.equal(mask.length, width * height * 4, `${label}: wrong byte length`);
  let translucent = 0;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4;
      const b = mask[o];
      const g = mask[o + 1];
      const r = mask[o + 2];
      const a = mask[o + 3];
      if (y === 0 || y === height - 1 || x === 0 || x === width - 1) {
        assert.equal(a, 0, `${label}: border pixel (${x},${y}) must be transparent`);
      }
      if (a === 0) {
        assert.equal(b | g | r, 0, `${label}: non-zero color on transparent pixel (${x},${y})`);
      } else {
        assert(b <= a && g <= a && r <= a, `${label}: premultiplied violation at (${x},${y}): ${[b, g, r, a]}`);
        if (a < 255) translucent++;
      }
    }
  }
  return translucent;
}

// Synthetic anti-aliased cat silhouette for pure geometry, shift, mirror, and edge-case tests.
function makeSyntheticCat(width, height, { shiftX = 0, shiftY = 0, mirror = false, whiskers = true, topLine = false } = {}) {
  const rgba = new Uint8Array(width * height * 4);
  const cx0 = width * 0.5;
  const mx = (x) => (mirror ? width - x : x);
  const head = [mx(cx0 + 18) + shiftX, 74 + shiftY];
  const chest = [mx(cx0 + 8) + shiftX, 90 + shiftY];
  const hips = [mx(cx0 - 26) + shiftX, 96 + shiftY];

  const dir = mirror ? -1 : 1;
  const earL = [head[0] - 16 * dir, head[1] - 21];
  const earR = [head[0] + 15 * dir, head[1] - 22];

  function triDist(px, py, ax, ay, bx, by, cx, cy) {
    const inside =
      (bx - ax) * (py - ay) - (by - ay) * (px - ax) >= 0 &&
      (cx - bx) * (py - by) - (cy - by) * (px - bx) >= 0 &&
      (ax - cx) * (py - cy) - (ay - cy) * (px - cx) >= 0;
    const insideFlip =
      (bx - ax) * (py - ay) - (by - ay) * (px - ax) <= 0 &&
      (cx - bx) * (py - by) - (cy - by) * (px - bx) <= 0 &&
      (ax - cx) * (py - cy) - (ay - cy) * (px - cx) <= 0;
    if (inside || insideFlip) return -2;
    const seg = (x1, y1, x2, y2) => {
      const dx = x2 - x1;
      const dy = y2 - y1;
      const t = Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / (dx * dx + dy * dy)));
      return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
    };
    return Math.min(seg(ax, ay, bx, by), seg(bx, by, cx, cy), seg(cx, cy, ax, ay));
  }

  for (let y = 0; y < height; y++) {
    const py = y + 0.5;
    for (let x = 0; x < width; x++) {
      const px = x + 0.5;
      // Skull dome (Rx=20, Ry=16.6)
      const hd = (Math.hypot((px - head[0]) / 20, (py - head[1]) / 16.6) - 1) * 16.6;
      // Body capsule along hips -> chest with radius 18.5 px
      const sdx = chest[0] - hips[0];
      const sdy = chest[1] - hips[1];
      const st = Math.max(0, Math.min(1, ((px - hips[0]) * sdx + (py - hips[1]) * sdy) / (sdx * sdx + sdy * sdy)));
      const bd = Math.hypot(px - (hips[0] + st * sdx), py - (hips[1] + st * sdy)) - 18.5;
      // Two ears rising above the skull
      const e1 = triDist(px, py, earL[0], earL[1], head[0] - 21 * dir, head[1] - 8, head[0] - 9 * dir, head[1] - 13);
      const e2 = triDist(px, py, earR[0], earR[1], head[0] + 8 * dir, head[1] - 13, head[0] + 20 * dir, head[1] - 8);
      let d = Math.min(hd, bd, e1, e2);
      // Optional thin 1-px whiskers protruding above/beside cheeks
      if (whiskers && Math.abs(py - (head[1] + 2)) < 0.45 && Math.abs(px - head[0]) > 18 && Math.abs(px - head[0]) < 34) {
        d = Math.min(d, -0.5);
      }
      let a = Math.max(0, Math.min(1, 0.5 - d));
      if (topLine && y === 0) a = 1;
      const ai = Math.round(a * 255);
      if (ai > 0) {
        const o = (y * width + x) * 4;
        rgba[o] = Math.round(235 * (ai / 255));
        rgba[o + 1] = Math.round(135 * (ai / 255));
        rgba[o + 2] = Math.round(58 * (ai / 255));
        rgba[o + 3] = ai;
      }
    }
  }
  return { rgba, joints: { head, chest, hips } };
}

function snowStats(mask, width, height, joints) {
  let sum = 0;
  let crownSum = 0;
  let crownX = 0;
  let crownY = 0;
  let backSum = 0;
  let backX = 0;
  let backY = 0;
  let maxThick = 0;
  const [hx, hy] = joints.head;
  for (let x = 0; x < width; x++) {
    let col = 0;
    for (let y = 0; y < height; y++) {
      const a = mask[(y * width + x) * 4 + 3] / 255;
      if (a <= 0) continue;
      col++;
      sum += a;
      if (Math.abs(x + 0.5 - hx) < 16 && y + 0.5 < hy - 8) {
        crownSum += a;
        crownX += (x + 0.5) * a;
        crownY += (y + 0.5) * a;
      } else {
        backSum += a;
        backX += (x + 0.5) * a;
        backY += (y + 0.5) * a;
      }
    }
    if (col > maxThick) maxThick = col;
  }
  return {
    sum,
    maxThick,
    crownSum,
    crownCenter: crownSum > 0 ? [crownX / crownSum, crownY / crownSum] : null,
    backSum,
    backCenter: backSum > 0 ? [backX / backSum, backY / backSum] : null,
  };
}

// 1. Input validation & trivial edge cases
{
  const j = { head: [50, 50], chest: [40, 60], hips: [20, 65] };
  assert.throws(() => desktopSnow(null, 16, 16, j), TypeError);
  assert.throws(() => desktopSnow(new Uint8Array(16 * 16 * 4), 0, 16, j), RangeError);
  assert.throws(() => desktopSnow(new Uint8Array(16 * 16 * 4), 16.5, 16, j), RangeError);
  assert.throws(() => desktopSnow(new Uint8Array(10), 16, 16, j), RangeError);
  assert.throws(() => desktopSnow(new Uint8Array(16 * 16 * 4), 16, 16, null), TypeError);
  assert.throws(
    () => desktopSnow(new Uint8Array(16 * 16 * 4), 16, 16, { head: [NaN, 1], chest: [1, 1], hips: [1, 1] }),
    TypeError,
  );

  // Tiny image returns all-zero mask cleanly
  const tiny = desktopSnow(new Uint8Array(2 * 2 * 4).fill(255), 2, 2, j);
  assert.equal(tiny.length, 16);
  assert(tiny.every((v) => v === 0));

  // Empty transparent image returns all-zero mask
  const empty = desktopSnow(new Uint8Array(160 * 120 * 4), 160, 120, j);
  assert(empty.every((v) => v === 0));

  // Solid full-frame opaque image produces ZERO snow (no line across top of image!)
  const solid = new Uint8Array(160 * 120 * 4).fill(255);
  const solidMask = desktopSnow(solid, 160, 120, { head: [90, 60], chest: [80, 75], hips: [50, 80] });
  assert(solidMask.every((v) => v === 0), 'solid full-frame image must never get a top-edge snow line');
}

// 2. Synthetic cat: determinism, immutability, typed-array joints, top-line immunity, coat independence, mirror, sub-pixel shift
{
  const { rgba, joints } = makeSyntheticCat(240, 140);
  const rgbaBefore = rgba.slice();
  const m1 = desktopSnow(rgba, 240, 140, joints);
  const m2 = desktopSnow(rgba, 240, 140, {
    head: new Float32Array(joints.head),
    chest: new Float32Array(joints.chest),
    hips: new Float32Array(joints.hips),
  });
  assert.deepEqual(rgba, rgbaBefore, 'input rgba must not be mutated');
  assert.deepEqual(m1, m2, 'mask must be deterministic and accept typed-array joints');
  const translucent = assertPremultipliedAndCleanBorders(m1, 240, 140, 'synthetic');
  assert(translucent > 20, 'expected soft anti-aliased edge pixels');

  // Coat independence: recoloring RGB while preserving premultiplied alpha yields identical mask
  const whiteCoat = rgba.slice();
  for (let i = 0; i < whiteCoat.length; i += 4) {
    const a = whiteCoat[i + 3];
    whiteCoat[i] = a;
    whiteCoat[i + 1] = a;
    whiteCoat[i + 2] = a;
  }
  assert.deepEqual(desktopSnow(whiteCoat, 240, 140, joints), m1, 'mask must be coat-independent');

  // Stray opaque top-row line at y = 0 must produce zero snow at y = 0 and preserve real cat snow
  const withTopLine = makeSyntheticCat(240, 140, { topLine: true });
  const mTopLine = desktopSnow(withTopLine.rgba, 240, 140, withTopLine.joints);
  assertPremultipliedAndCleanBorders(mTopLine, 240, 140, 'topLine');
  assert.deepEqual(mTopLine, m1, 'stray 1-px top line must be ignored without altering cat snow');

  // Cat pushed up to clip y = 0: never emit a line along y = 0
  const clipped = makeSyntheticCat(240, 140, { shiftY: -62 });
  const mClipped = desktopSnow(clipped.rgba, 240, 140, clipped.joints);
  assertPremultipliedAndCleanBorders(mClipped, 240, 140, 'clippedTop');

  // Horizontal mirror symmetry on the back contour
  const mirrored = makeSyntheticCat(240, 140, { mirror: true });
  const mMirror = desktopSnow(mirrored.rgba, 240, 140, mirrored.joints);
  assertPremultipliedAndCleanBorders(mMirror, 240, 140, 'mirrored');
  const sBase = snowStats(m1, 240, 140, joints);
  const sMir = snowStats(mMirror, 240, 140, mirrored.joints);
  assert(sBase.crownSum > 35 && sBase.backSum > 45, 'synthetic cat needs both crown and back snow');
  assert(Math.abs(sBase.backSum - sMir.backSum) / sBase.backSum < 0.02, 'back snow must mirror cleanly');

  // Sub-pixel translation invariance (flicker-free check)
  for (const dx of [0.25, 0.5, 0.75, 1.0]) {
    const shifted = makeSyntheticCat(240, 140, { shiftX: dx, shiftY: dx * 0.5 });
    const ms = desktopSnow(shifted.rgba, 240, 140, shifted.joints);
    assertPremultipliedAndCleanBorders(ms, 240, 140, `shift-${dx}`);
    const ss = snowStats(ms, 240, 140, shifted.joints);
    const relDiff = Math.abs(ss.sum - sBase.sum) / sBase.sum;
    assert(relDiff < 0.025, `sub-pixel shift ${dx} changed mass by ${(relDiff * 100).toFixed(2)}%`);
    assert(
      Math.abs(ss.crownCenter[0] - sBase.crownCenter[0] - dx) < 0.35 &&
        Math.abs(ss.crownCenter[1] - sBase.crownCenter[1] - dx * 0.5) < 0.35,
      `crown centroid drifted on shift ${dx}`,
    );
    assert(
      Math.abs(ss.backCenter[0] - sBase.backCenter[0] - dx) < 0.35 &&
        Math.abs(ss.backCenter[1] - sBase.backCenter[1] - dx * 0.5) < 0.35,
      `back centroid drifted on shift ${dx}`,
    );
  }
}

// 3. Real 3D Mistle cat silhouettes across key poses at 36 px/model unit
const cat = createKitten();
const meshes = [];
cat.root.traverse((o) => {
  if (o.isMesh) meshes.push(o);
});
const tmpVec = new T.Vector3();

function rasterizeMistle(poseFn, frame, az = -63, el = 1.5) {
  poseFn(cat, frame);
  const cam = new T.OrthographicCamera(
    -W / (2 * PX_PER_UNIT),
    W / (2 * PX_PER_UNIT),
    H / (2 * PX_PER_UNIT),
    -H / (2 * PX_PER_UNIT),
    0.05,
    40,
  );
  const target = new T.Vector3(0, (144 - H / 2) / (PX_PER_UNIT * Math.cos(el * rad)), 0);
  cam.position
    .set(Math.sin(az * rad) * Math.cos(el * rad), Math.sin(el * rad), Math.cos(az * rad) * Math.cos(el * rad))
    .multiplyScalar(12)
    .add(target);
  cam.lookAt(target);
  cam.updateMatrixWorld(true);
  cam.updateProjectionMatrix();

  const toPx = (vec) => {
    const p = vec.clone().project(cam);
    return [(p.x * 0.5 + 0.5) * W, (0.5 - p.y * 0.5) * H];
  };

  const sw = W * 2;
  const sh = H * 2;
  const cov = new Uint8Array(sw * sh);
  const eyeMask = new Uint8Array(W * H);
  const earMask = new Uint8Array(W * H);
  const tailMask = new Uint8Array(W * H);

  for (const m of meshes) {
    const pos = m.geometry.attributes.position;
    const idx = m.geometry.index;
    const count = idx ? idx.count : pos.count;
    const isEye = m.name.startsWith('Eye');
    const isEar = m.parent?.name === 'EarR' || m.parent?.name === 'EarL';
    const isTail = m.name === 'Plume';

    const vx = new Float32Array(pos.count);
    const vy = new Float32Array(pos.count);
    for (let j = 0; j < pos.count; j++) {
      m.getVertexPosition(j, tmpVec).applyMatrix4(m.matrixWorld);
      const [x, y] = toPx(tmpVec);
      vx[j] = x * 2;
      vy[j] = y * 2;
    }

    for (let t = 0; t < count; t += 3) {
      const i0 = idx ? idx.getX(t) : t;
      const i1 = idx ? idx.getX(t + 1) : t + 1;
      const i2 = idx ? idx.getX(t + 2) : t + 2;
      const x0 = vx[i0],
        y0 = vy[i0];
      const x1 = vx[i1],
        y1 = vy[i1];
      const x2 = vx[i2],
        y2 = vy[i2];
      const area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
      if (Math.abs(area) < 1e-4) continue;
      const sign = area > 0 ? 1 : -1;
      const minX = Math.max(0, Math.floor(Math.min(x0, x1, x2)));
      const maxX = Math.min(sw - 1, Math.ceil(Math.max(x0, x1, x2)));
      const minY = Math.max(0, Math.floor(Math.min(y0, y1, y2)));
      const maxY = Math.min(sh - 1, Math.ceil(Math.max(y0, y1, y2)));
      for (let sy = minY; sy <= maxY; sy++) {
        const cy = sy + 0.5;
        for (let sx = minX; sx <= maxX; sx++) {
          const cx = sx + 0.5;
          if (((x1 - x0) * (cy - y0) - (y1 - y0) * (cx - x0)) * sign < 0) continue;
          if (((x2 - x1) * (cy - y1) - (y2 - y1) * (cx - x1)) * sign < 0) continue;
          if (((x0 - x2) * (cy - y2) - (y0 - y2) * (cx - x2)) * sign < 0) continue;
          cov[sy * sw + sx] = 1;
          const ox = sx >> 1;
          const oy = sy >> 1;
          if (isEye) eyeMask[oy * W + ox] = 1;
          if (isEar) earMask[oy * W + ox] = 1;
          if (isTail) tailMask[oy * W + ox] = 1;
        }
      }
    }
  }

  const rgba = new Uint8Array(W * H * 4);
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const c =
        cov[y * 2 * sw + x * 2] +
        cov[y * 2 * sw + x * 2 + 1] +
        cov[(y * 2 + 1) * sw + x * 2] +
        cov[(y * 2 + 1) * sw + x * 2 + 1];
      if (!c) continue;
      const a = Math.round((c / 4) * 255);
      const o = (y * W + x) * 4;
      rgba[o] = Math.round((240 * a) / 255);
      rgba[o + 1] = Math.round((138 * a) / 255);
      rgba[o + 2] = Math.round((56 * a) / 255);
      rgba[o + 3] = a;
    }
  }
  const joints = {
    head: toPx(cat.joint.head.p),
    chest: toPx(cat.joint.chest.p),
    hips: toPx(cat.joint.hips.p),
  };
  return { rgba, joints, eyeMask, earMask, tailMask };
}

const poseCases = [
  { name: 'rest-sit', fn: pose, f: 0, az: -63, expectBack: true },
  { name: 'rest-lower', fn: pose, f: 66, az: -63, expectBack: true },
  { name: 'rest-loaf', fn: pose, f: 109, az: -63, expectBack: true },
  { name: 'rest-sleep', fn: pose, f: 232, az: -63, expectBack: true },
  { name: 'walk-right', fn: walkPose, f: 90, az: -63, expectBack: true },
  { name: 'walk-left', fn: walkPose, f: 300, az: -63, expectBack: true },
  { name: 'curl', fn: curlPose, f: 260, az: -63, expectBack: true },
  { name: 'stretch', fn: stretchPose, f: 180, az: -63, expectBack: true },
  { name: 'front', fn: pose, f: 0, az: 0, expectBack: false },
];

for (const tc of poseCases) {
  const { rgba, joints, eyeMask, earMask, tailMask } = rasterizeMistle(tc.fn, tc.f, tc.az);
  const mask = desktopSnow(rgba, W, H, joints);
  const translucent = assertPremultipliedAndCleanBorders(mask, W, H, tc.name);
  assert(translucent > 15, `${tc.name}: expected anti-aliased edge pixels`);

  const stats = snowStats(mask, W, H, joints);
  assert(stats.crownSum > 30, `${tc.name}: missing crown snow (${stats.crownSum})`);
  if (tc.expectBack) {
    assert(stats.backSum > 8, `${tc.name}: missing back snow (${stats.backSum})`);
  } else {
    assert.equal(stats.backSum, 0, `${tc.name}: hidden front-view back must have zero back snow`);
  }
  assert(stats.maxThick <= 6, `${tc.name}: snow band too thick (${stats.maxThick} px)`);

  let eyeHits = 0;
  let tailHits = 0;
  let solidEarTipHits = 0;
  let minSnowX = W;
  let maxSnowX = -1;
  const [hx, hy] = joints.head;
  for (let y = 0; y < H; y++) {
    for (let x = 0; x < W; x++) {
      const a = mask[(y * W + x) * 4 + 3];
      if (a === 0) continue;
      if (x < minSnowX) minSnowX = x;
      if (x > maxSnowX) maxSnowX = x;
      if (eyeMask[y * W + x]) eyeHits++;
      if (tailMask[y * W + x]) tailHits++;
      if (earMask[y * W + x] && y + 0.5 < hy - 18.5 && a >= 128) solidEarTipHits++;
      if (Math.abs(x + 0.5 - hx) < 16 && y + 0.5 < hy - 4) {
        assert(y + 0.5 <= hy - 9.0, `${tc.name}: crown snow encroached near eyes at (${x},${y})`);
      }
    }
  }
  assert.equal(eyeHits, 0, `${tc.name}: snow covered eyes (${eyeHits} px)`);
  assert.equal(tailHits, 0, `${tc.name}: snow spilled onto tail (${tailHits} px)`);
  assert.equal(solidEarTipHits, 0, `${tc.name}: solid snow climbed onto ear tips (${solidEarTipHits} px)`);
  assert(maxSnowX - minSnowX < 100, `${tc.name}: snow span unexpectedly wide (${maxSnowX - minSnowX} px)`);

  // Verify crown and back are separate clusters (ear separates them, no continuous line over entire cat)
  if (tc.expectBack && stats.crownCenter && stats.backCenter) {
    const lo = Math.ceil(Math.min(stats.crownCenter[0], stats.backCenter[0]));
    const hi = Math.floor(Math.max(stats.crownCenter[0], stats.backCenter[0]));
    let gapCols = 0;
    for (let x = lo; x <= hi; x++) {
      let colHas = false;
      for (let y = 0; y < H; y++) {
        if (mask[(y * W + x) * 4 + 3] > 0) {
          colHas = true;
          break;
        }
      }
      if (!colHas) gapCols++;
    }
    assert(gapCols >= 4, `${tc.name}: expected clean ear separation between crown and back (gap=${gapCols})`);
  }

  // Verify gradual accumulation through Metal cat_snow math across 1x, 2x, and 3x filter widths
  for (const [scaleName, pixel] of [
    ['1x', 2.0],
    ['2x', 1.0],
    ['3x', 2 / 3],
  ]) {
    assert.equal(evalCatSnow(mask, 0, pixel).pixels, 0);
    const levels = [0.0625, 0.125, 0.25, 0.5, 0.75, 1.0];
    let prevAlpha = 0;
    for (const amt of levels) {
      const res = evalCatSnow(mask, amt, pixel);
      assert(
        res.alphaSum > prevAlpha,
        `${tc.name} ${scaleName} dusting=${amt}: non-monotonic coverage (${res.alphaSum} <= ${prevAlpha})`,
      );
      if (amt === 0.125 && scaleName === '2x') {
        assert(res.solid >= 4 && res.bright >= 2, `${tc.name}: early dusting lacks solid bright grains`);
      }
      if (amt === 1.0 && scaleName === '2x') {
        assert(res.bright >= 15 && res.shaded >= 10, `${tc.name}: full dusting needs bright crests and shaded bases`);
      }
      prevAlpha = res.alphaSum;
    }
  }
  let prevBilinear = 0;
  for (const amt of [0.125, 0.35, 0.7, 1.0]) {
    const bSum = evalCatSnowBilinear1x(mask, W, H, amt);
    assert(bSum > prevBilinear, `${tc.name} 1x-bilinear dusting=${amt}: non-monotonic (${bSum} <= ${prevBilinear})`);
    prevBilinear = bSum;
  }
}

// 4. Consecutive 60 fps temporal smoothness (zero flicker across breathing and posture transitions)
for (const [label, f0, f1, maxPct, maxHeadDrift] of [
  ['rest-sit', 0, 24, 0.025, 0.6],
  ['rest-sleep-breathing', 200, 240, 0.005, 0.2],
  ['rest-lowering', 55, 95, 0.035, 0.7],
]) {
  let prevStats = null;
  let prevHead = null;
  let worstPct = 0;
  let worstDrift = 0;
  for (let f = f0; f <= f1; f++) {
    const { rgba, joints } = rasterizeMistle(pose, f);
    const mask = desktopSnow(rgba, W, H, joints);
    const st = snowStats(mask, W, H, joints);
    if (prevStats) {
      const pct = Math.abs(st.sum - prevStats.sum) / Math.max(1, prevStats.sum);
      if (pct > worstPct) worstPct = pct;
      assert(pct <= maxPct, `${label} f=${f}: frame mass jump ${(pct * 100).toFixed(2)}% > ${(maxPct * 100).toFixed(2)}%`);
      const dCx = st.crownCenter[0] - prevStats.crownCenter[0] - (joints.head[0] - prevHead[0]);
      const dCy = st.crownCenter[1] - prevStats.crownCenter[1] - (joints.head[1] - prevHead[1]);
      const drift = Math.hypot(dCx, dCy);
      if (drift > worstDrift) worstDrift = drift;
      assert(drift <= maxHeadDrift, `${label} f=${f}: crown centroid jitter ${drift.toFixed(2)} px`);
    }
    prevStats = st;
    prevHead = joints.head;
  }
  console.log(
    `smooth ${label}: maxDelta=${(worstPct * 100).toFixed(2)}%, maxCrownDrift=${worstDrift.toFixed(3)} px`,
  );
}

// 5. Central-ear crossing stability during shoulder preen (no left/right anchor ping-pong)
{
  const preenPose = (c, f) => preen(c, f / 144);
  let worstL1 = 0;
  let worstMassPct = 0;
  for (const [f0, f1] of [
    [26, 33],
    [53, 57],
    [90, 96],
    [108, 116],
  ]) {
    let prevMask = null;
    let prevCrown = 0;
    for (let f = f0; f <= f1; f++) {
      const { rgba, joints, eyeMask, earMask, tailMask } = rasterizeMistle(preenPose, f, -63, 2);
      const mask = desktopSnow(rgba, W, H, joints);
      assertPremultipliedAndCleanBorders(mask, W, H, `preen-${f}`);
      const [, hy] = joints.head;
      for (let y = 0; y < H; y++) {
        for (let x = 0; x < W; x++) {
          const a = mask[(y * W + x) * 4 + 3];
          if (!a) continue;
          assert.equal(eyeMask[y * W + x], 0, `preen-${f}: snow covered eyes`);
          assert.equal(tailMask[y * W + x], 0, `preen-${f}: snow spilled onto tail`);
          assert(!(earMask[y * W + x] && y + 0.5 < hy - 18.5 && a >= 128), `preen-${f}: snow on ear tip`);
        }
      }
      const st = snowStats(mask, W, H, joints);
      assert(st.crownSum > 15, `preen-${f}: crown snow vanished (${st.crownSum.toFixed(1)})`);
      if (prevMask) {
        let l1 = 0;
        for (let j = 0; j < mask.length; j++) l1 += Math.abs(mask[j] - prevMask[j]);
        if (l1 > worstL1) worstL1 = l1;
        assert(l1 < 15000, `preen-${f}: snow L1 jump ${l1} >= 15000`);
        const pct = Math.abs(st.crownSum - prevCrown) / Math.max(1, prevCrown);
        if (pct > worstMassPct) worstMassPct = pct;
        assert(pct < 0.35, `preen-${f}: crown snow mass jumped ${(pct * 100).toFixed(1)}%`);
      }
      prevMask = mask;
      prevCrown = st.crownSum;
    }
  }
  console.log(`smooth preen-ear-sweep: maxL1=${worstL1}, maxCrownDelta=${(worstMassPct * 100).toFixed(2)}%`);
}

console.log('desktop-snow tests passed');
