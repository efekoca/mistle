// Deterministic 2x snow-accumulation mask for 3D Mistle desktop frames.
// Outputs a premultiplied BGRA8 mask, stored in the .mcat frames and read by cat_snow in
// shaders/visitor.wgsl:
//   B (p[0]) = premultiplied static light plane (1.0 on bright top, ~0.875 on shaded base)
//   G (p[1]) = premultiplied lower-facet arrival threshold (sampled 0.5 pt = 1 px below)
//   R (p[2]) = premultiplied grain arrival threshold in [0, 1]
//   A (p[3]) = painted snow-cluster silhouette alpha

const PX_PER_PT = 2;
const PX_PER_UNIT = 36;

// Crown grain clusters anchored in head-local pixels (y down, 36 px/model unit):
// [dxPx, dyFromContourPx, rxPx, ryPx, arrivalStart]
const CROWN_LOBES = [
  [-2.3, 0.95, 2.95, 1.85, 0.0],
  [4.2, 0.85, 2.75, 1.8, 0.09],
  [0.9, 1.45, 2.45, 1.7, 0.21],
  [-6.5, 1.2, 2.55, 1.65, 0.31],
  [7.6, 1.25, 2.4, 1.6, 0.42],
  [-4.1, 0.5, 2.25, 1.55, 0.52],
  [2.4, 0.45, 2.25, 1.55, 0.59],
  [-9.3, 1.5, 2.0, 1.4, 0.64],
  [10.0, 1.5, 1.95, 1.35, 0.67],
];

// Back-contour clusters anchored along the spine from hips (d = 0) toward chest (d > 0):
// [dPx, dyFromContourPx, rxPx, ryPx, arrivalStart]
const BACK_LOBES = [
  [-1.7, 0.95, 2.95, 1.8, 0.03],
  [7.8, 0.9, 2.85, 1.8, 0.13],
  [13.8, 1.0, 2.65, 1.7, 0.25],
  [-6.4, 1.3, 2.5, 1.6, 0.34],
  [3.1, 1.25, 2.55, 1.65, 0.43],
  [19.2, 1.15, 2.35, 1.55, 0.53],
  [10.6, 0.55, 2.15, 1.45, 0.6],
  [-9.6, 1.55, 1.9, 1.3, 0.64],
  [23.0, 1.35, 1.95, 1.3, 0.67],
];

function clamp(v, lo, hi) {
  return v < lo ? lo : v > hi ? hi : v;
}

function smoothstep(edge0, edge1, x) {
  const t = clamp((x - edge0) / (edge1 - edge0), 0, 1);
  return t * t * (3 - 2 * t);
}

function smin(a, b, k) {
  const h = Math.max(k - Math.abs(a - b), 0) / k;
  return Math.min(a, b) - h * h * k * 0.25;
}

function validPoint(p, name) {
  if (
    (!Array.isArray(p) && !ArrayBuffer.isView(p)) ||
    p.length < 2 ||
    !Number.isFinite(p[0]) ||
    !Number.isFinite(p[1])
  ) {
    throw new TypeError(`Invalid joint "${name}": expected [x, y] of finite numbers`);
  }
  return [Number(p[0]), Number(p[1])];
}

// Extract sub-pixel top silhouette y0[x] from the premultiplied alpha channel.
// Rejects whiskers and specks (less than 663 of 1020 alpha over four pixels, so about three solid
// ones) and columns clipped by the top edge (y = 0 opaque).
function extractTopSilhouette(rgba, width, height) {
  const topY = new Float32Array(width);
  topY.fill(Number.NaN);
  const stride = width * 4;
  const inv255 = 1 / 255;

  for (let x = 0; x < width; x++) {
    const colOff = x * 4 + 3;
    // A column solid at the top edge is clipped by the image border, not a snow-catching crest.
    if (rgba[colOff] >= 128 && rgba[stride + colOff] >= 128) continue;

    let yCore = -1;
    const yLimit = height - 3;
    for (let y = 1; y < yLimit; y++) {
      const a0 = rgba[y * stride + colOff];
      if (a0 < 128) continue;
      const a1 = rgba[(y + 1) * stride + colOff];
      if (a1 < 166) continue;
      const a2 = rgba[(y + 2) * stride + colOff];
      const a3 = rgba[(y + 3) * stride + colOff];
      if (a0 + a1 + a2 + a3 >= 663) {
        yCore = y;
        break;
      }
    }
    if (yCore < 1) continue;

    let yTop = yCore;
    const minTop = Math.max(0, yCore - 3);
    while (yTop > minTop) {
      const above = rgba[(yTop - 1) * stride + colOff];
      const curr = rgba[yTop * stride + colOff];
      if (above === 0 || above > curr + 13) break;
      yTop--;
    }

    let ySolid = yCore;
    const maxSolid = Math.min(height - 1, yCore + 2);
    while (ySolid < maxSolid && rgba[ySolid * stride + colOff] < 250) {
      ySolid++;
    }

    let sum = 0;
    for (let y = yTop; y <= ySolid; y++) {
      sum += rgba[y * stride + colOff] * inv255;
    }
    topY[x] = ySolid + 1 - sum;
  }

  // Jump-aware smoothing keeps ear/back cliffs crisp while removing sub-pixel quantization noise.
  const smoothY = new Float32Array(width);
  const slope = new Float32Array(width);
  smoothY.fill(Number.NaN);
  const weights = [0.12, 0.23, 0.3, 0.23, 0.12];

  for (let x = 0; x < width; x++) {
    const yc = topY[x];
    if (!Number.isFinite(yc)) continue;
    let num = 0;
    let den = 0;
    for (let k = -2; k <= 2; k++) {
      const nx = x + k;
      if (nx < 0 || nx >= width) continue;
      const ny = topY[nx];
      if (!Number.isFinite(ny) || Math.abs(ny - yc) > 3.5) continue;
      const w = weights[k + 2];
      num += w * ny;
      den += w;
    }
    smoothY[x] = num / den;
  }

  for (let x = 0; x < width; x++) {
    const yc = smoothY[x];
    if (!Number.isFinite(yc)) continue;
    let lx = x;
    let ly = yc;
    for (const k of [2, 1]) {
      const nx = x - k;
      if (nx >= 0 && Number.isFinite(smoothY[nx]) && Math.abs(smoothY[nx] - yc) <= 4.0) {
        lx = nx;
        ly = smoothY[nx];
        break;
      }
    }
    let rx = x;
    let ry = yc;
    for (const k of [2, 1]) {
      const nx = x + k;
      if (nx < width && Number.isFinite(smoothY[nx]) && Math.abs(smoothY[nx] - yc) <= 4.0) {
        rx = nx;
        ry = smoothY[nx];
        break;
      }
    }
    slope[x] = rx > lx ? (ry - ly) / (rx - lx) : 0;
  }

  return { topY, smoothY, slope };
}

function sampleContour(arr, width, fx) {
  const f = fx - 0.5;
  const x0 = Math.floor(f);
  const x1 = x0 + 1;
  const t = f - x0;
  const v0 = x0 >= 0 && x0 < width ? arr[x0] : Number.NaN;
  const v1 = x1 >= 0 && x1 < width ? arr[x1] : Number.NaN;
  const ok0 = Number.isFinite(v0);
  const ok1 = Number.isFinite(v1);
  if (ok0 && ok1) {
    if (Math.abs(v1 - v0) <= 4.0) return v0 + (v1 - v0) * t;
    return t < 0.5 ? v0 : v1;
  }
  return ok0 ? v0 : ok1 ? v1 : Number.NaN;
}

function sampleLinear(arr, width, fx) {
  const f = fx - 0.5;
  const x0 = Math.floor(f);
  const x1 = x0 + 1;
  const t = f - x0;
  const v0 = x0 >= 0 && x0 < width ? arr[x0] : 0;
  const v1 = x1 >= 0 && x1 < width ? arr[x1] : 0;
  return v0 + (v1 - v0) * t;
}

function inwardFeather(raw, width, taps) {
  const out = new Float32Array(width);
  const r = (taps.length - 1) >> 1;
  for (let x = 0; x < width; x++) {
    const c = raw[x];
    if (c <= 0) continue;
    let sum = 0;
    for (let k = -r; k <= r; k++) {
      const nx = x + k;
      if (nx >= 0 && nx < width) sum += raw[nx] * taps[k + r];
    }
    out[x] = Math.min(c, sum);
  }
  return out;
}

// Compute smooth per-column weight for the crown nestled between the two ears.
function buildCrownWeights(smoothY, slope, width, hx, hy) {
  const rx = 0.56 * PX_PER_UNIT;
  const ry = 0.47 * PX_PER_UNIT;
  const lift = new Float32Array(width);
  lift.fill(99);

  const xMin = Math.max(1, Math.floor(hx - rx));
  const xMax = Math.min(width - 2, Math.ceil(hx + rx));
  if (xMin > xMax) return new Float32Array(width);

  for (let x = xMin; x <= xMax; x++) {
    const y = smoothY[x];
    if (!Number.isFinite(y)) continue;
    const dx = x + 0.5 - hx;
    const u = Math.abs(dx) / rx;
    if (u >= 1) continue;
    const domeY = hy - ry * Math.sqrt(1 - u * u);
    lift[x] = domeY - y;
  }

  // Crown anchor sits at head center. When dx = 0 is clear (lift <= 1.5), a
  // monotonic outward barrier keeps snow strictly between the two ears. When an
  // ear crosses dx = 0 (lift > 1.5, e.g. shoulder preen), avoid an argmin jump
  // to one arbitrary side: sweep outward symmetrically and only raise an outer
  // ear wall after descending off the central ear into a clear crown valley.
  const anchor = clamp(Math.round(hx - 0.5), xMin, xMax);
  const earClear = new Float32Array(width);
  if (lift[anchor] <= 1.5) {
    let cur = lift[anchor] < -4.2 ? 99 : lift[anchor];
    earClear[anchor] = 1 - smoothstep(0.95, 2.55, cur);
    for (const step of [-1, 1]) {
      cur = lift[anchor] < -4.2 ? 99 : lift[anchor];
      for (let x = anchor + step; x >= xMin && x <= xMax; x += step) {
        const l = lift[x];
        cur = l < -4.2 || l > 50 ? 99 : Math.max(cur, l);
        earClear[x] = 1 - smoothstep(0.95, 2.55, cur);
      }
    }
  } else if (lift[anchor] <= 50) {
    const r0 = smoothstep(0.95, 2.55, lift[anchor]);
    earClear[anchor] = 1 - r0;
    for (const step of [-1, 1]) {
      let seenValley = 1 - r0;
      let wall = 0;
      for (let x = anchor + step; x >= xMin && x <= xMax; x += step) {
        const l = lift[x];
        if (l < -4.2 || l > 50) {
          wall = 1;
          continue;
        }
        const r = smoothstep(0.95, 2.55, l);
        earClear[x] = 1 - Math.max(r, wall);
        wall = Math.max(wall, r * seenValley);
        seenValley = Math.max(seenValley, 1 - r);
      }
    }
  }

  const raw = new Float32Array(width);
  for (let x = xMin; x <= xMax; x++) {
    const y = smoothY[x];
    if (!Number.isFinite(y)) continue;
    const dx = Math.abs(x + 0.5 - hx);
    if (earClear[x] <= 0) continue;
    const notTooLow = smoothstep(-4.2, -2.0, lift[x]);
    const aboveBrow = 1 - smoothstep(hy - 0.34 * PX_PER_UNIT, hy - 0.28 * PX_PER_UNIT, y);
    const domeSpan = 1 - smoothstep(0.34 * PX_PER_UNIT, 0.48 * PX_PER_UNIT, dx);
    const slopeOk = 1 - smoothstep(0.75, 1.35, Math.abs(slope[x]));
    raw[x] = earClear[x] * notTooLow * aboveBrow * domeSpan * slopeOk;
  }

  return inwardFeather(raw, width, [0.22, 0.56, 0.22]);
}

// Compute smooth per-column weight for the exposed back contour between hips and chest.
function buildBackWeights(smoothY, slope, width, hx, hy, cx, cy, px, py) {
  const raw = new Float32Array(width);
  const sdx = cx - px;
  const sdy = cy - py;
  const spanX = Math.abs(sdx);
  const spanWeight = smoothstep(0.16 * PX_PER_UNIT, 0.36 * PX_PER_UNIT, spanX);
  if (spanWeight <= 0) return { weights: raw, dir: 1 };

  const dir = sdx >= 0 ? 1 : -1;
  const dMin = -0.34 * PX_PER_UNIT;
  const dMax = spanX + 0.16 * PX_PER_UNIT;
  const xStart = Math.max(1, Math.floor(Math.min(px + dir * dMin, px + dir * dMax)));
  const xEnd = Math.min(width - 2, Math.ceil(Math.max(px + dir * dMin, px + dir * dMax)));

  for (let x = xStart; x <= xEnd; x++) {
    const y = smoothY[x];
    if (!Number.isFinite(y)) continue;
    const fx = x + 0.5;
    const d = (fx - px) * dir;
    const rumpFade = smoothstep(-0.34 * PX_PER_UNIT, -0.14 * PX_PER_UNIT, d);
    const chestFade = 1 - smoothstep(spanX - 0.04 * PX_PER_UNIT, spanX + 0.16 * PX_PER_UNIT, d);
    if (rumpFade <= 0 || chestFade <= 0) continue;

    const t = clamp(d / spanX, 0, 1);
    const spineY = py + t * sdy;
    const above = spineY - y;
    const heightLow = smoothstep(0.24 * PX_PER_UNIT, 0.36 * PX_PER_UNIT, above);
    const heightHigh = 1 - smoothstep(0.61 * PX_PER_UNIT, 0.7 * PX_PER_UNIT, above);
    if (heightLow <= 0 || heightHigh <= 0) continue;

    const headDist = Math.hypot(fx - hx, y - hy);
    const headClear = smoothstep(0.6 * PX_PER_UNIT, 0.74 * PX_PER_UNIT, headDist);
    const behindHead = 1 - smoothstep(-0.84 * PX_PER_UNIT, -0.64 * PX_PER_UNIT, (fx - hx) * dir);
    const slopeOk = 1 - smoothstep(0.85, 1.45, Math.abs(slope[x]));

    raw[x] = spanWeight * rumpFade * chestFade * heightLow * heightHigh * headClear * behindHead * slopeOk;
  }

  return { weights: inwardFeather(raw, width, [0.1, 0.22, 0.36, 0.22, 0.1]), dir };
}

// Soft crystalline grain arrival metric: a hexagon with gentle rounding.
function grainArrival(seeds, px, py) {
  let first = 1;
  const invPt = 1 / PX_PER_PT;
  for (let i = 0; i < seeds.length; i++) {
    const s = seeds[i];
    const dx = Math.abs(px - s.x) * invPt;
    const dy = Math.abs(py - s.y) * invPt;
    const hex = Math.max(0.87 * dx + 0.5 * dy, dy + 0.14 * dx);
    const round = Math.hypot(dx, 1.12 * dy);
    const dist = 0.62 * hex + 0.38 * round;
    const val = s.start + 0.3 * dist;
    if (val < first) first = val;
  }
  return first;
}

function buildActiveLobes(specs, anchorX, dir, smoothY, weights, width) {
  const active = [];
  const taps = [0.12, 0.22, 0.32, 0.22, 0.12];
  for (let i = 0; i < specs.length; i++) {
    const [offset, dy, rx, ry, start] = specs[i];
    const lx = anchorX + dir * offset;
    let cw = 0;
    let yNum = 0;
    let yDen = 0;
    for (let k = -2; k <= 2; k++) {
      const sx = lx + k;
      const w = sampleLinear(weights, width, sx) * taps[k + 2];
      cw += w;
      if (w > 0) {
        const sy = sampleContour(smoothY, width, sx);
        if (Number.isFinite(sy)) {
          yNum += w * sy;
          yDen += w;
        }
      }
    }
    if (cw <= 0.002 || yDen <= 0) continue;
    const cy = yNum / yDen;
    const fade = smoothstep(0.04, 0.65, cw);
    active.push({
      x: lx,
      y: cy + dy,
      dy,
      rx,
      ry,
      start: start + (1 - fade),
      sdfBias: (1 - fade) * 3.0,
    });
  }
  return active;
}

function evaluateRegion(lobes, px, py, contourY, localSlope, anchorX, colWeight) {
  if (lobes.length === 0 || colWeight <= 0 || !Number.isFinite(contourY)) {
    return null;
  }
  const slopeScale = Math.hypot(1, 0.55 * clamp(localSlope, -1.5, 1.5));
  const relY = py - contourY;
  // Subtle joint-locked micro-grain contour variation: organic without frame-to-frame shimmer.
  const localX = px - anchorX;
  const micro = 0.2 * Math.sin(1.45 * localX + 0.7) * Math.cos(1.15 * relY - 0.35);

  let d = 1e6;
  for (let i = 0; i < lobes.length; i++) {
    const l = lobes[i];
    const ex = (px - l.x) / l.rx;
    const ey = (relY - l.dy) / (l.ry * slopeScale);
    const q = Math.hypot(ex, ey);
    const di = (q - 1) * Math.min(l.rx, l.ry) + l.sdfBias + micro;
    d = i === 0 ? di : smin(d, di, 0.75);
  }
  if (d > 0.75) return null;

  const edgeCov = 1 - smoothstep(-0.5, 0.5, d);
  const alpha = edgeCov * colWeight;
  if (alpha <= 0.001) return null;

  const r = clamp(grainArrival(lobes, px, py), 0, 1);
  // G samples 0.5 pt (= 1 px at 2x) lower to produce cat_snow's lower-facet cool shading.
  const g = clamp(grainArrival(lobes, px, py + 0.5 * PX_PER_PT), 0, 1);
  // Static B plane: bright white crest (1.0) over upper snow, softening to cool icy base (0.875).
  const vShade = smoothstep(0.95 * slopeScale, 2.85 * slopeScale, relY);
  const b = 1 - 0.125 * vShade;

  return { alpha, r, g, b };
}

/**
 * Generates a lossless, deterministic premultiplied BGRA8 snow-accumulation mask
 * for a 2x top-down premultiplied RGBA8 cat frame.
 *
 * @param {Uint8Array} rgba Top-down premultiplied RGBA8 image buffer.
 * @param {number} width Image width in pixels (2 px = 1 pt, 36 px/model unit).
 * @param {number} height Image height in pixels.
 * @param {{ head: [number, number], chest: [number, number], hips: [number, number] }} joints
 *   Joint centers in pixel coordinates (y downward).
 * @returns {Uint8Array} New premultiplied BGRA8 snow mask of length width * height * 4.
 */
export function desktopSnow(rgba, width, height, joints) {
  if (!(rgba instanceof Uint8Array)) {
    throw new TypeError('rgba must be a Uint8Array');
  }
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
    throw new RangeError('width and height must be positive integers');
  }
  if (rgba.length !== width * height * 4) {
    throw new RangeError(`rgba length ${rgba.length} does not match ${width}x${height}x4`);
  }
  if (!joints || typeof joints !== 'object') {
    throw new TypeError('joints must be an object with head, chest, and hips');
  }

  const [hx, hy] = validPoint(joints.head, 'head');
  const [cx, cy] = validPoint(joints.chest, 'chest');
  const [px, py] = validPoint(joints.hips, 'hips');

  const out = new Uint8Array(width * height * 4);
  if (width < 4 || height < 6) return out;

  const { smoothY, slope } = extractTopSilhouette(rgba, width, height);
  const crownWeights = buildCrownWeights(smoothY, slope, width, hx, hy);
  const { weights: backWeights, dir } = buildBackWeights(smoothY, slope, width, hx, hy, cx, cy, px, py);

  const crownLobes = buildActiveLobes(CROWN_LOBES, hx, 1, smoothY, crownWeights, width);
  const backLobes = buildActiveLobes(BACK_LOBES, px, dir, smoothY, backWeights, width);
  if (crownLobes.length === 0 && backLobes.length === 0) return out;

  // Keep a clean 1 px transparent border around the whole texture (no top-of-image line or filter bleed).
  const stride = width * 4;
  const inv255 = 1 / 255;

  for (let x = 1; x < width - 1; x++) {
    const cw = crownWeights[x];
    const bw = backWeights[x];
    if (cw <= 0 && bw <= 0) continue;

    const contourY = smoothY[x];
    if (!Number.isFinite(contourY)) continue;
    const localSlope = slope[x];
    const fx = x + 0.5;

    const yStart = Math.max(1, Math.floor(contourY - 3.5));
    const yEnd = Math.min(height - 2, Math.ceil(contourY + 6.5));
    if (yStart > yEnd) continue;

    for (let y = yStart; y <= yEnd; y++) {
      const fy = y + 0.5;
      // Softly guard near top border so snow never forms a hard cut along y = 1.
      const topGuard = smoothstep(1.0, 2.2, fy);
      if (topGuard <= 0) continue;

      // Pixels draping deeper below the silhouette edge require actual fur support beneath them.
      let support = 1;
      if (fy > contourY + 1.2) {
        const bodyA = rgba[y * stride + x * 4 + 3] * inv255;
        support = smoothstep(0.15, 0.7, bodyA);
        if (support <= 0) continue;
      }

      let crownSample = null;
      if (cw > 0 && crownLobes.length > 0) {
        // Hard face & eye safety envelope: strictly above brow/eye sockets.
        const faceClear = 1 - smoothstep(hy - 0.3 * PX_PER_UNIT, hy - 0.25 * PX_PER_UNIT, fy);
        if (faceClear > 0) {
          crownSample = evaluateRegion(crownLobes, fx, fy, contourY, localSlope, hx, cw * faceClear);
        }
      }

      let backSample = null;
      if (bw > 0 && backLobes.length > 0) {
        const pixelHeadClear = smoothstep(0.56 * PX_PER_UNIT, 0.67 * PX_PER_UNIT, Math.hypot(fx - hx, fy - hy));
        if (pixelHeadClear > 0) {
          backSample = evaluateRegion(backLobes, fx, fy, contourY, localSlope, px, bw * pixelHeadClear);
        }
      }

      let chosen = null;
      if (crownSample && backSample) {
        const alpha = Math.max(crownSample.alpha, backSample.alpha);
        const wC = crownSample.alpha / (crownSample.alpha + backSample.alpha);
        const wB = 1 - wC;
        chosen = {
          alpha,
          r: Math.min(crownSample.r, backSample.r),
          g: Math.min(crownSample.g, backSample.g),
          b: crownSample.b * wC + backSample.b * wB,
        };
      } else {
        chosen = crownSample || backSample;
      }
      if (!chosen) continue;

      const a = Math.round(clamp(chosen.alpha * topGuard * support, 0, 1) * 255);
      if (a === 0) continue;

      const b = Math.min(a, Math.max(0, Math.round(a * chosen.b)));
      const g = Math.min(a, Math.max(0, Math.round(a * chosen.g)));
      const r = Math.min(a, Math.max(0, Math.round(a * chosen.r)));

      const off = y * stride + x * 4;
      out[off] = b;
      out[off + 1] = g;
      out[off + 2] = r;
      out[off + 3] = a;
    }
  }

  return out;
}
