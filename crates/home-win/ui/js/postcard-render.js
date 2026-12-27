/**
 * Postcard & MemoryPrint Canvas renderer matching Postcard.swift, PostcardSnow.swift,
 * PostcardObjects.swift, PostcardBall.swift, and MemorySection.swift.
 */

import {
  bytesToBase64,
  getCachedGiftsAtlas,
  getCachedSnowmanAtlas,
  loadFlakeCrystals,
  loadGiftsAtlas,
  loadImage,
  loadSnowmanAtlas,
  loadTreeAtlas,
  wallpaperPreviewUrl,
} from "./assets.js";
import {
  allocExportJobId,
  beginMp4Export,
  cancelMp4Export,
  clearMp4ExportListener,
  finishMp4Export,
  pushMp4Frame,
  pushMp4FrameSlot,
  releaseSharedBuffer,
} from "./bridge.js";
import { POSTCARD_ASPECTS, TREE_GIFT_STYLES, isNightClock, normalizeTreeGifts } from "./constants.js";
import { drawTreeDesign } from "./tree-render.js";

export const POSTCARD_DURATION = 6;
export const POSTCARD_FPS = 30;

// --- PostcardBall (PCG noise lattice matching snow.wgsl & PostcardBall.swift) ---

function smooth(x) {
  const t = Math.min(1, Math.max(0, x));
  return t * t * (3 - 2 * t);
}

function reliefScale(radius) {
  const small = Math.min(1, Math.max(0, (30 - radius) / 22));
  return 1 + 2.25 * small * small * (1 - smooth((radius - 20) / 4));
}

function pcg(value) {
  const s = (Math.imul(value >>> 0, 747796405) + 2891336453) >>> 0;
  const shift = ((s >>> 28) + 4) >>> 0;
  const w = Math.imul(((s >>> shift) ^ s) >>> 0, 277803737) >>> 0;
  return ((w >>> 22) ^ w) >>> 0;
}

function latticeNoise(x, y) {
  const i = Math.floor(x);
  const j = Math.floor(y);
  const u = smooth(x - i);
  const v = smooth(y - j);
  const row = (ry) => {
    const hash = pcg(ry >>> 0);
    const a = pcg(((i >>> 0) ^ hash) >>> 0);
    const b = pcg((((i + 1) >>> 0) ^ hash) >>> 0);
    return a + (b - a) * u;
  };
  return ((1 - v) * row(j) + v * row(j + 1)) / 4294967295 - 0.5;
}

function buildBallOutlinePath(radius, index, top) {
  const scale = reliefScale(radius);
  const seed = (radius * 0.037 + index * 0.618) % 1;
  const sx = 53.1 * seed + 7;
  const sy = 97.7 * seed + 7;
  const count = 128;
  const pts = new Array(count);
  for (let i = 0; i < count; i++) {
    const angle = (i * 2 * Math.PI) / count;
    const x = Math.cos(angle);
    const y = Math.sin(angle);
    const pack = latticeNoise(1.85 * x + sx, 1.85 * y + sy);
    const clump = latticeNoise(5 * x + sy, 5 * y + sx);
    let relief = (0.14 * pack + 0.035 * clump) * scale;
    if (index === 0 && y > 0) {
      const blend = Math.max(0.04 - Math.abs(x * x - 0.08), 0);
      const foot = Math.min(x * x, 0.08) - (blend * blend) / 0.16;
      relief += (foot - relief) * smooth((y - 0.55) / 0.45);
    } else if (y > 0 || !top) {
      relief *= smooth((1 - Math.abs(y)) / 0.2);
    }
    const r = Math.sqrt(Math.max(0.01, 1 + relief));
    pts[i] = [r * x, r * y];
  }

  const path = new Path2D();
  const mid = (a, b) => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
  const start = mid(pts[count - 1], pts[0]);
  path.moveTo(start[0], start[1]);
  for (let i = 0; i < count; i++) {
    const nextMid = mid(pts[i], pts[(i + 1) % count]);
    path.quadraticCurveTo(pts[i][0], pts[i][1], nextMid[0], nextMid[1]);
  }
  path.closePath();
  return path;
}

// --- PostcardObjects (Snow ground drifts, shadows, snowman stack) ---

function drawContactShadow(ctx, x, y, radius) {
  ctx.save();
  ctx.translate(x, y);
  ctx.scale(1, 0.14);
  const grad = ctx.createRadialGradient(0, 0, 0, 0, 0, radius * 1.4);
  grad.addColorStop(0, "rgba(23, 56, 112, 0.60)");
  grad.addColorStop(1, "rgba(23, 56, 112, 0)");
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.arc(0, 0, radius * 1.4, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

function drawSnowGround(ctx, night) {
  const crest = night ? "rgb(199, 232, 255)" : "#FFFFFF";
  const ice = night ? "rgb(99, 145, 201)" : "rgb(184, 214, 245)";

  const drift = (left, middle, right, stops) => {
    ctx.save();
    ctx.beginPath();
    ctx.moveTo(0, left);
    ctx.bezierCurveTo(260, left - 15, 440, middle, 640, middle);
    ctx.bezierCurveTo(930, middle, 1070, right - 14, 1280, right);
    ctx.lineTo(1280, 720);
    ctx.lineTo(0, 720);
    ctx.closePath();
    ctx.clip();
    const grad = ctx.createLinearGradient(640, middle - 8, 640, 733);
    stops.forEach(([pos, color]) => grad.addColorStop(pos, color));
    ctx.fillStyle = grad;
    ctx.fillRect(0, 500, 1280, 240);
    ctx.restore();
  };

  drift(614, 625, 594, [
    [0, crest],
    [0.5, ice],
    [1, ice],
  ]);
  drift(662, 642, 678, [
    [0, crest],
    [1, ice],
  ]);
}

function drawSnowBall(ctx, x, y, radius, outline) {
  ctx.save();
  ctx.translate(x, y);
  ctx.scale(radius, radius);
  ctx.clip(outline);
  const grad = ctx.createRadialGradient(-0.38, -0.5, 0.1, 0, 0, 1.07);
  grad.addColorStop(0, "#FFFFFF");
  grad.addColorStop(0.33, "rgb(242, 250, 255)");
  grad.addColorStop(0.66, "rgb(186, 214, 245)");
  grad.addColorStop(1, "rgb(133, 171, 217)");
  ctx.fillStyle = grad;
  ctx.fillRect(-1.5, -1.5, 3, 3);
  ctx.restore();
}

/**
 * Shared snowman renderer for both Postcard and MemoryPrint, matching PostcardObjects.swift.
 */
export function drawSnowmanStack(ctx, x, ground, radii, style, outfitAtlas) {
  if (!Array.isArray(radii) || radii.length < 2) return;
  const maxR = Math.max(...radii);
  const sumR = radii.reduce((a, b) => a + b, 0);
  const withOutfit = style !== "plain" && Boolean(outfitAtlas);
  const height = sumR * 2 + (withOutfit ? radii[radii.length - 1] : 0);
  const scale = Math.min((radii.length === 3 ? 228 : 184) / height, 68 / maxR);
  const balls = radii.map((r) => r * scale);

  let y = ground - balls[0];
  drawContactShadow(ctx, x, ground - 2, balls[0]);
  let bodyY = y;

  for (let i = 0; i < balls.length; i++) {
    const r = balls[i];
    if (i > 0) {
      const lower = balls[i - 1];
      bodyY = y;
      y -= lower + r - 0.15 * Math.min(lower, r);
      drawContactShadow(ctx, x, y + r, Math.min(lower, r) * 0.62);
    }
    const outline = buildBallOutlinePath(radii[i], i, i === balls.length - 1);
    drawSnowBall(ctx, x, y, r, outline);
  }

  if (!withOutfit) return;

  const h = balls[balls.length - 1];
  const b = balls[balls.length - 2];

  const drawPart = (tx, ty, tw, th, ax, ay, px, py, tilt = 0, sx = h / 20, sy = h / 20) => {
    ctx.save();
    ctx.translate(px, py);
    if (tilt !== 0) ctx.rotate((tilt * Math.PI) / 180);
    ctx.scale(sx, sy);
    ctx.drawImage(outfitAtlas, tx * 6, ty * 6, tw * 6, th * 6, -ax, -ay, tw, th);
    ctx.restore();
  };

  const drawCoal = (tileX, cx, cy, r) => {
    drawPart(tileX, 84, 5, 5, 2.5, 2.5, cx, cy, 0, r / 20, r / 20);
  };

  // Coat buttons on body ball
  drawCoal(36, x, bodyY - 0.35 * b, b);
  drawCoal(4, x, bodyY + 0.05 * b, b);
  drawCoal(20, x, bodyY + 0.45 * b, b);

  // Scarf at neck chord
  const blue = style === "beanie";
  const d = bodyY - y;
  const neck = (d * d + h * h - b * b) / (2 * d);
  const halfWidth = Math.sqrt(Math.max(0, h * h - neck * neck));
  drawPart(blue ? 76 : 4, 44, 27.5, 29, 10, 5, x, y + neck, 0, halfWidth / 8, h / 20);

  // Eyes & carrot nose
  drawCoal(4, x - 0.3 * h, y - 0.1 * h, h);
  drawCoal(20, x + 0.4 * h, y - 0.1 * h, h);
  drawPart(68, 84, 12, 5, 1, 2.5, x, y + 0.2 * h, 16);

  // Hat
  const hatY = y - 0.6 * h;
  if (blue) {
    drawPart(60, 4, 36, 31.5, 18, 28, x, hatY, 3);
  } else {
    drawPart(4, 4, 48, 30, 24, 27, x, hatY, -7);
  }
}

/**
 * Renders the MemoryPrint card artwork matching MemorySection.swift.
 */
export function renderMemoryPrint(canvas, memory) {
  const w = 96;
  const hPx = 92;
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const pixelW = Math.round(w * dpr);
  const pixelH = Math.round(hPx * dpr);
  if (canvas.width !== pixelW || canvas.height !== pixelH) {
    canvas.width = pixelW;
    canvas.height = pixelH;
  }

  const gen = (canvas._memoryRenderGen || 0) + 1;
  canvas._memoryRenderGen = gen;

  const draw = (outfitAtlas) => {
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, hPx);

    // Sky background
    if (memory.light === "evening") {
      const grad = ctx.createLinearGradient(0, 0, w, hPx);
      grad.addColorStop(0, "#493E6A");
      grad.addColorStop(0.5, "rgb(120, 92, 148)");
      grad.addColorStop(1, "#EDA989");
      ctx.fillStyle = grad;
    } else {
      const skyMap = {
        morning: ["rgb(160, 184, 218)", "rgb(122, 148, 188)"],
        day: ["rgb(84, 164, 212)", "rgb(52, 130, 182)"],
        night: ["rgb(34, 58, 98)", "rgb(18, 36, 68)"],
      };
      const [top, bot] = skyMap[memory.light] || skyMap.day;
      const grad = ctx.createLinearGradient(0, 0, 0, hPx);
      grad.addColorStop(0, top);
      grad.addColorStop(1, bot);
      ctx.fillStyle = grad;
    }
    ctx.fillRect(0, 0, w, hPx);

    // Snow hill ellipse
    const hillGrad = ctx.createLinearGradient(48, 78, 48, 88);
    hillGrad.addColorStop(0, "#FFFFFF");
    hillGrad.addColorStop(1, "#BFDFF4");
    ctx.fillStyle = hillGrad;
    ctx.beginPath();
    ctx.ellipse(48, 96, 60, 18, 0, 0, Math.PI * 2);
    ctx.fill();

    // Snowman stack
    const three = memory.balls === 3;
    const scale = three ? 0.35 : 0.43;
    ctx.save();
    ctx.translate(48, 85);
    ctx.scale(scale, scale);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    drawSnowmanStack(
      ctx,
      0,
      0,
      three ? [32, 24, 18] : [32, 24],
      memory.style || "plain",
      memory.style === "plain" ? null : outfitAtlas
    );
    ctx.restore();
  };

  if (memory.style === "plain") {
    draw(null);
  } else {
    const cachedAtlas = getCachedSnowmanAtlas();
    if (cachedAtlas) {
      draw(cachedAtlas);
    } else {
      loadSnowmanAtlas()
        .then((atlas) => {
          if (canvas._memoryRenderGen !== gen) return;
          draw(atlas);
        })
        .catch(() => {
          if (canvas._memoryRenderGen !== gen) return;
          draw(null);
        });
    }
  }
}

// --- PostcardSnow (64-bit LCG matching PostcardSnow.swift) ---

const DENSITY_COUNTS = {
  "Very light": 90,
  Light: 420,
  Moderate: 850,
  Heavy: 1650,
  "Very heavy": 3200,
};

// Wind presets matching crates/effects-core/src/lib.rs::WINDS and shaders/snow.wgsl.
const WIND_PRESETS = {
  Calm: { swirl: 0.5, drift: 2.0 },
  Breeze: { swirl: 1.5, drift: 9.0 },
  Windy: { swirl: 3.0, drift: 30.0 },
  Blizzard: { swirl: 5.0, drift: 80.0 },
};

const ALPHA_BUCKETS = 8;
const STAGE_WRAP_X = 20;
const STAGE_SPAN_X = 1280 + 2 * STAGE_WRAP_X; // 1320
const STAGE_TOP_Y = -40;
const STAGE_SPAN_Y = 800; // -40..760
const SIM_MAX_STEP_DT = 1 / 60;
const TWO_PI = Math.PI * 2;

// Curl-noise wave parameters matching shaders/snow.wgsl::swirl, with kx quantized to whole
// periods over STAGE_SPAN_X so wrapped edges meet identical wind.
const SWIRL_WAVES = [
  [0.0061, 0.0043, 0.21, 0.0, 900.0],
  [-0.0037, 0.0089, 0.13, 1.7, 700.0],
  [0.011, -0.0071, 0.33, 4.1, 300.0],
].map(([rawKx, ky, kt, kw, amp]) => {
  const periods = Math.max(1, Math.round((Math.abs(rawKx) * STAGE_SPAN_X) / TWO_PI));
  const kx = Math.sign(rawKx) * ((periods * TWO_PI) / STAGE_SPAN_X);
  return { kx, ky, kt, kw, amp };
});

function sampleSwirlX(x, y, t) {
  const wx = x + STAGE_WRAP_X;
  const w0 = SWIRL_WAVES[0];
  const w1 = SWIRL_WAVES[1];
  const w2 = SWIRL_WAVES[2];
  return (
    Math.cos(w0.kx * wx + w0.ky * y + w0.kt * t + w0.kw) * w0.amp * w0.ky +
    Math.cos(w1.kx * wx + w1.ky * y + w1.kt * t + w1.kw) * w1.amp * w1.ky +
    Math.cos(w2.kx * wx + w2.ky * y + w2.kt * t + w2.kw) * w2.amp * w2.ky
  );
}

function sampleSwirlY(x, y, t) {
  const wx = x + STAGE_WRAP_X;
  const w0 = SWIRL_WAVES[0];
  const w1 = SWIRL_WAVES[1];
  const w2 = SWIRL_WAVES[2];
  return -(
    Math.cos(w0.kx * wx + w0.ky * y + w0.kt * t + w0.kw) * w0.amp * w0.kx +
    Math.cos(w1.kx * wx + w1.ky * y + w1.kt * t + w1.kw) * w1.amp * w1.kx +
    Math.cos(w2.kx * wx + w2.ky * y + w2.kt * t + w2.kw) * w2.amp * w2.kx
  );
}

function fallSpeed(depth) {
  // Matches shaders/snow.wgsl::fall_speed(z) = mix(14.0, 46.0, z).
  return 14.0 + 32.0 * depth;
}

class PostcardSnowSimulation {
  constructor(snow) {
    this.snow = snow;
    this.nearCount = snow.near.length;
    this.farCount = snow.far.length;
    this.nearState = this.allocLayer(snow.near);
    this.farState = this.allocLayer(snow.far);

    const maxLayerCount = Math.max(this.nearCount, this.farCount);
    this.bucketCoords = Array.from(
      { length: ALPHA_BUCKETS },
      () => new Float32Array(maxLayerCount * 3)
    );
    this.bucketCounts = new Int32Array(ALPHA_BUCKETS);
    this.time = 0;
    this.reset();
  }

  allocLayer(list) {
    const n = list.length;
    return {
      x: new Float32Array(n),
      y: new Float32Array(n),
      vx: new Float32Array(n),
      vy: new Float32Array(n),
    };
  }

  reset() {
    this.time = 0;
    this.resetLayer(this.snow.far, this.farState);
    this.resetLayer(this.snow.near, this.nearState);
  }

  resetLayer(list, state) {
    const swirlStrength = this.snow.swirl;
    const drift = this.snow.drift;
    const gust = 0.6 + 0.4 * Math.sin(1.3);
    const { x, y, vx, vy } = state;

    for (let i = 0; i < list.length; i++) {
      const flake = list[i];
      const px = flake.x - STAGE_WRAP_X;
      const py = flake.start * STAGE_SPAN_Y + STAGE_TOP_Y;
      const depth = flake.depth;
      const depthWind = 0.4 + 0.6 * depth;
      const sway = Math.cos(flake.angle) * (4.0 + 8.0 * depth);
      const wx = sampleSwirlX(px, py, 0) * swirlStrength + drift * gust + sway;
      const wy = sampleSwirlY(px, py, 0) * swirlStrength;
      x[i] = px;
      y[i] = py;
      vx[i] = wx * depthWind;
      vy[i] = fallSpeed(depth) + wy * depthWind;
    }
  }

  stepLayer(list, state, t, dt, blend) {
    const swirlStrength = this.snow.swirl;
    const drift = this.snow.drift;
    const gust = 0.6 + 0.4 * Math.sin(t * 0.07 + 1.3);
    const { x, y, vx, vy } = state;

    for (let i = 0; i < list.length; i++) {
      const flake = list[i];
      const px = x[i];
      const py = y[i];
      const depth = flake.depth;
      const depthWind = 0.4 + 0.6 * depth;
      const sway = Math.cos(t * flake.swayRate + flake.angle) * (4.0 + 8.0 * depth);
      const wx = sampleSwirlX(px, py, t) * swirlStrength + drift * gust + sway;
      const wy = sampleSwirlY(px, py, t) * swirlStrength;

      const targetVx = wx * depthWind;
      const targetVy = fallSpeed(depth) + wy * depthWind;
      const nvx = vx[i] + (targetVx - vx[i]) * blend;
      const nvy = vy[i] + (targetVy - vy[i]) * blend;
      vx[i] = nvx;
      vy[i] = nvy;

      let nx = px + nvx * dt;
      let ny = py + nvy * dt;
      if (nx < -STAGE_WRAP_X || nx >= 1280 + STAGE_WRAP_X) {
        const u = nx + STAGE_WRAP_X;
        nx = u - STAGE_SPAN_X * Math.floor(u / STAGE_SPAN_X) - STAGE_WRAP_X;
      }
      if (ny < STAGE_TOP_Y || ny >= STAGE_TOP_Y + STAGE_SPAN_Y) {
        const v = ny - STAGE_TOP_Y;
        ny = v - STAGE_SPAN_Y * Math.floor(v / STAGE_SPAN_Y) + STAGE_TOP_Y;
      }
      x[i] = nx;
      y[i] = ny;
    }
  }

  advanceTo(seconds) {
    const target = Number.isFinite(seconds) && seconds > 0 ? seconds : 0;
    if (target < this.time - 1e-6) {
      this.reset();
    }
    let remaining = target - this.time;
    if (remaining <= 1e-6) return;
    // Cap large preview jumps after window hide/resume, then resync simulation clock to target.
    const capped = remaining > 0.5;
    if (capped) {
      remaining = 0.5;
    }
    let simTime = this.time;
    while (remaining > 1e-6) {
      const dt = remaining > SIM_MAX_STEP_DT ? SIM_MAX_STEP_DT : remaining;
      const blend = 1.0 - Math.exp(-3.0 * dt);
      this.stepLayer(this.snow.far, this.farState, simTime, dt, blend);
      this.stepLayer(this.snow.near, this.nearState, simTime, dt, blend);
      simTime += dt;
      remaining -= dt;
    }
    this.time = capped ? target : simTime;
  }

  draw(ctx, inFront, minX, maxX) {
    const list = inFront ? this.snow.near : this.snow.far;
    const state = inFront ? this.nearState : this.farState;
    const xs = state.x;
    const ys = state.y;
    const t = this.time;
    const bucketCoords = this.bucketCoords;
    const bucketCounts = this.bucketCounts;
    bucketCounts.fill(0);

    ctx.fillStyle = "#FFFFFF";

    for (let i = 0; i < list.length; i++) {
      const px = xs[i];
      if (px < minX || px > maxX) continue;
      const py = ys[i];
      const flake = list[i];
      const twinkle = 0.9 + 0.1 * Math.sin(t * 2.1 + flake.angle);
      const alpha = flake.alpha * twinkle;
      const s = flake.size;
      if (flake.crystal) {
        const swing = Math.sin(t * flake.swayRate + flake.angle);
        ctx.globalAlpha = alpha;
        ctx.save();
        ctx.translate(px, py);
        ctx.rotate(flake.angle + 0.25 * swing);
        ctx.scale(s, s);
        ctx.fill(flake.crystal, "evenodd");
        ctx.restore();
      } else {
        const b = Math.max(0, Math.min(7, Math.round(alpha * 7)));
        const offset = bucketCounts[b] * 3;
        const coords = bucketCoords[b];
        coords[offset] = px;
        coords[offset + 1] = py;
        coords[offset + 2] = s * 0.5;
        bucketCounts[b] = bucketCounts[b] + 1;
      }
    }

    for (let b = 0; b < ALPHA_BUCKETS; b++) {
      const count = bucketCounts[b];
      if (count === 0) continue;
      ctx.globalAlpha = b / 7;
      ctx.beginPath();
      const coords = bucketCoords[b];
      const end = count * 3;
      for (let j = 0; j < end; j += 3) {
        const cx = coords[j];
        const cy = coords[j + 1];
        const r = coords[j + 2];
        ctx.moveTo(cx + r, cy);
        ctx.arc(cx, cy, r, 0, TWO_PI);
      }
      ctx.fill();
    }

    ctx.globalAlpha = 1;
  }
}

class PostcardSnow {
  constructor(card, crystalArt) {
    const preset = WIND_PRESETS[card.wind] || WIND_PRESETS.Breeze;
    this.swirl = preset.swirl;
    this.drift = preset.drift;
    this.near = [];
    this.far = [];

    const count = DENSITY_COUNTS[card.density] ?? 420;
    const modePreset =
      crystalArt && card.mode !== "natural"
        ? crystalArt.manifest.presets.modes.find((m) => m.id === card.mode) || null
        : null;
    const sizeScale =
      crystalArt && crystalArt.manifest.presets.sizeScales
        ? crystalArt.manifest.presets.sizeScales[card.size] ?? 1.0
        : 1.0;

    let seed = 0x91c4ea39n;
    const MASK64 = 0xffffffffffffffffn;
    const MULT = 6364136223846793005n;
    const INC = 1442695040888963407n;
    const sample = () => {
      seed = (seed * MULT + INC) & MASK64;
      return Number(seed >> 32n) / 4294967296;
    };

    for (let i = 0; i < count; i++) {
      const depth = sample();
      const roll = sample();
      const variant = sample();
      let size = (1.4 + 3.0 * depth) * (0.8 + 0.45 * variant);
      let alpha = 0.28 + 0.6 * depth;
      let crystal = null;

      if (modePreset && depth > modePreset.minDepth && roll < modePreset.crystalShare) {
        const accent = depth > 0.86 && roll < modePreset.rareHeroShare;
        const range = accent ? modePreset.rareHeroSizePt : modePreset.crystalSizePt;
        size = (range[0] + (range[1] - range[0]) * depth) * sizeScale;
        const op = modePreset.crystalAlpha;
        alpha = op[0] + (op[1] - op[0]) * depth;
        const pool = accent || size >= 15.5 ? crystalArt.all : crystalArt.small;
        crystal = pool[Math.min(pool.length - 1, Math.floor(variant * pool.length))];
      }

      const angle = sample() * TWO_PI;
      const fracAngle = angle - Math.floor(angle);
      const flake = {
        x: sample() * STAGE_SPAN_X,
        start: sample(),
        depth,
        angle,
        swayRate: 0.6 + 0.8 * fracAngle,
        size,
        alpha,
        crystal,
      };
      if (depth > 0.9) this.near.push(flake);
      else this.far.push(flake);
    }
  }

  createSimulation() {
    return new PostcardSnowSimulation(this);
  }
}

// --- PostcardCard Descriptor & Renderer ---

export function postcardLightAt(date = new Date()) {
  return isNightClock(date) ? "night" : "day";
}

export function buildPostcardSpec(state, time, treeGifts = null) {
  const rawBalls = Array.isArray(state.snowman) ? state.snowman : [];
  const validBalls =
    rawBalls.length >= 2 &&
    rawBalls.length <= 3 &&
    rawBalls.every((v) => typeof v === "number" && Number.isFinite(v) && v > 0)
      ? rawBalls.slice()
      : [];

  return {
    scene: state.wallpaper_scene || null,
    time,
    tree: state.tree && state.tree.enabled ? state.tree : null,
    treeGifts: treeGifts != null ? normalizeTreeGifts(treeGifts) : null,
    treeSize: Math.min(150, Math.max(60, state.tree_size ?? 100)),
    balls: validBalls,
    style: state.snowman_style || "plain",
    density: state.density || "Light",
    wind: state.wind || "Breeze",
    mode: state.flake_mode || "natural",
    size: state.flake_size || "small",
  };
}

export function postcardSpecKey(spec) {
  return JSON.stringify(spec);
}

export async function loadPostcardScene(spec, hostInfo) {
  if (!spec.scene) {
    throw new Error("Choose a Mistle scene in Wallpaper to make a postcard.");
  }
  const bgUrl = wallpaperPreviewUrl(hostInfo, spec.scene, spec.time);
  const cachedGifts = getCachedGiftsAtlas();
  const [background, treeAtlas, giftsAtlas, outfitAtlas, crystalArt] = await Promise.all([
    loadImage(bgUrl).catch(() => {
      throw new Error("The scene artwork is unavailable. Reinstall Mistle to restore it.");
    }),
    spec.tree
      ? loadTreeAtlas().catch(() => {
          throw new Error("The tree artwork is unavailable. Reinstall Mistle to restore it.");
        })
      : Promise.resolve(null),
    spec.tree
      ? (cachedGifts ? Promise.resolve(cachedGifts) : loadGiftsAtlas().catch(() => null))
      : Promise.resolve(null),
    spec.balls.length > 0 && spec.style !== "plain"
      ? loadSnowmanAtlas().catch(() => {
          throw new Error("The character artwork is unavailable. Reinstall Mistle to restore it.");
        })
      : Promise.resolve(null),
    spec.mode !== "natural"
      ? loadFlakeCrystals().catch(() => null)
      : Promise.resolve(null),
  ]);

  const snow = new PostcardSnow(spec, crystalArt);
  return { spec, background, treeAtlas, giftsAtlas, outfitAtlas, snow };
}

function makeOffscreen(w, h) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  return c;
}

export function postcardTreeLayout(spec, portrait) {
  let scale = 1.4 * Math.sqrt(spec.treeSize / 100);
  if (!spec.balls.length) return { scale, center: 640 };

  // Include overhanging gifts in the space between the crop and the snowman.
  let minX = 0;
  let maxX = 130;
  if (!spec.tree.plain && spec.treeGifts?.enabled) {
    for (const item of spec.treeGifts.items) {
      const half = TREE_GIFT_STYLES.find((style) => style.id === item.style).width / 2;
      minX = Math.min(minX, item.x - half);
      maxX = Math.max(maxX, item.x + half);
    }
  }
  const left = portrait ? 448 : 0;
  const right = 677;
  scale = Math.min(scale, (right - left) / (maxX - minX));
  const center = Math.min(right - (maxX - 65) * scale, Math.max(565, left + (65 - minX) * scale));
  return { scale, center };
}

export class PostcardRenderer {
  constructor(scene, aspectId, preview = false) {
    const aspect = POSTCARD_ASPECTS.find((a) => a.id === aspectId) || POSTCARD_ASPECTS[0];
    this.width = preview ? (aspect.id === "landscape" ? 800 : 288) : aspect.width;
    this.height = preview ? (aspect.id === "landscape" ? 450 : 512) : aspect.height;
    this.scene = scene;
    this.snowSim = scene.snow.createSimulation();
    this.scale = this.height / 720;
    this.visibleHalfW = this.width / (2 * this.scale);
    this.minStageX = 640 - this.visibleHalfW - 20;
    this.maxStageX = 640 + this.visibleHalfW + 20;

    // Pre-render backdrop & static foreground once
    this.backdrop = makeOffscreen(this.width, this.height);
    const bctx = this.backdrop.getContext("2d");
    this.applyStageTransform(bctx);
    bctx.imageSmoothingEnabled = true;
    bctx.imageSmoothingQuality = "high";
    bctx.drawImage(scene.background, 0, 0, 1280, 720);

    this.foreground = makeOffscreen(this.width, this.height);
    const fctx = this.foreground.getContext("2d");
    this.applyStageTransform(fctx);
    fctx.imageSmoothingEnabled = true;
    fctx.imageSmoothingQuality = "high";
    this.drawForeground(fctx);
  }

  applyStageTransform(ctx) {
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.translate(this.width / 2, 0);
    ctx.scale(this.scale, this.scale);
    ctx.translate(-640, 0);
  }

  drawForeground(ctx) {
    const { spec, treeAtlas, giftsAtlas, outfitAtlas } = this.scene;
    drawSnowGround(ctx, spec.time === "night");

    if (spec.tree && treeAtlas) {
      const { scale, center } = postcardTreeLayout(spec, this.width < this.height);
      drawContactShadow(ctx, center, 657, 67 * scale);
      ctx.save();
      ctx.translate(center - 65 * scale, 657 - 200 * scale);
      ctx.scale(scale, scale);
      drawTreeDesign(ctx, treeAtlas, spec.tree, giftsAtlas, spec.treeGifts);
      ctx.restore();
    }

    if (spec.balls.length > 0) {
      const x = spec.tree ? 744 : 640;
      drawSnowmanStack(ctx, x, 672, spec.balls, spec.style, outfitAtlas);
    }
  }

  renderTo(canvas, seconds = 0) {
    if (canvas.width !== this.width || canvas.height !== this.height) {
      canvas.width = this.width;
      canvas.height = this.height;
    }
    const ctx = canvas.getContext("2d", { willReadFrequently: false });
    this.drawAt(ctx, seconds);
  }

  drawAt(ctx, seconds = 0) {
    this.snowSim.advanceTo(seconds);

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(this.backdrop, 0, 0, this.width, this.height);

    ctx.save();
    this.applyStageTransform(ctx);
    this.snowSim.draw(ctx, false, this.minStageX, this.maxStageX);
    ctx.restore();

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(this.foreground, 0, 0, this.width, this.height);

    ctx.save();
    this.applyStageTransform(ctx);
    this.snowSim.draw(ctx, true, this.minStageX, this.maxStageX);
    ctx.restore();
  }
}

/**
 * Renders a full-resolution PNG base64 string (without data URL prefix).
 */
export function renderPostcardPngBase64(scene, aspectId) {
  const renderer = new PostcardRenderer(scene, aspectId, false);
  const canvas = makeOffscreen(renderer.width, renderer.height);
  const ctx = canvas.getContext("2d");
  renderer.drawAt(ctx, 0);
  const dataUrl = canvas.toDataURL("image/png");
  const idx = dataUrl.indexOf(",");
  if (idx < 0) throw new Error("Couldn’t draw the postcard.");
  return dataUrl.slice(idx + 1);
}

/**
 * Streams full-resolution RGBA frames to the Rust Media Foundation encoder (using a zero-copy
 * WebView2 SharedBuffer ring when available, or base64 fallback), pacing against `export_progress`.
 */
export function startPostcardMp4Export(
  scene,
  aspectId,
  { duration = POSTCARD_DURATION, fps = POSTCARD_FPS, onProgress, onDone } = {}
) {
  const jobId = allocExportJobId();
  const renderer = new PostcardRenderer(scene, aspectId, false);
  const totalFrames = duration * fps;
  const canvas = makeOffscreen(renderer.width, renderer.height);
  const ctx = canvas.getContext("2d", { alpha: false, willReadFrequently: true });

  let started = false;
  let cancelled = false;
  let finished = false;
  let nextToPush = 0;
  let completed = 0;
  let finishSent = false;
  let pumpScheduled = false;
  let pumpTimer = null;
  let sharedRing = null;

  const clearPumpTimer = () => {
    if (pumpTimer !== null) {
      clearTimeout(pumpTimer);
      pumpTimer = null;
    }
    pumpScheduled = false;
  };

  const releaseRing = () => {
    if (sharedRing && sharedRing.buffer) {
      const buffer = sharedRing.buffer;
      sharedRing.buffer = null;
      releaseSharedBuffer(buffer);
    }
    sharedRing = null;
  };

  const pump = () => {
    pumpTimer = null;
    pumpScheduled = false;
    if (!started || cancelled || finished) return;
    try {
      const maxInFlight = sharedRing ? Math.min(2, sharedRing.slots) : 2;
      if (nextToPush < totalFrames && nextToPush - completed < maxInFlight) {
        const idx = nextToPush++;
        const seconds = idx / fps;
        renderer.drawAt(ctx, seconds);
        const imageData = ctx.getImageData(0, 0, renderer.width, renderer.height);
        if (
          sharedRing &&
          sharedRing.buffer &&
          sharedRing.slots > 0 &&
          imageData.data.byteLength === sharedRing.frameBytes &&
          sharedRing.buffer.byteLength >= sharedRing.slots * sharedRing.frameBytes
        ) {
          const slot = idx % sharedRing.slots;
          new Uint8Array(
            sharedRing.buffer,
            slot * sharedRing.frameBytes,
            sharedRing.frameBytes
          ).set(imageData.data);
          pushMp4FrameSlot(jobId, idx, slot);
        } else {
          const rgbaBase64 = bytesToBase64(imageData.data);
          pushMp4Frame(jobId, idx, rgbaBase64);
        }
        if (nextToPush < totalFrames && nextToPush - completed < maxInFlight) {
          schedulePump();
        }
      } else if (nextToPush >= totalFrames && completed >= totalFrames && !finishSent) {
        finishSent = true;
        finishMp4Export(jobId);
      }
    } catch (err) {
      cancelled = true;
      finished = true;
      clearPumpTimer();
      cancelMp4Export(jobId);
      releaseRing();
      clearMp4ExportListener(jobId);
      if (onDone) {
        onDone({
          ok: false,
          cancelled: false,
          error: (err && err.message) || "Couldn’t render video frame.",
        });
      }
    }
  };

  const schedulePump = () => {
    if (pumpScheduled || cancelled || finished) return;
    pumpScheduled = true;
    pumpTimer = setTimeout(pump, 4);
  };

  beginMp4Export({
    jobId,
    width: renderer.width,
    height: renderer.height,
    fps,
    totalFrames,
    suggestedName: "Postcard.mp4",
    onSharedRing: (ring) => {
      if (cancelled || finished) {
        if (ring && ring.buffer) {
          const buffer = ring.buffer;
          ring.buffer = null;
          releaseSharedBuffer(buffer);
        }
        return;
      }
      if (sharedRing && sharedRing.buffer && sharedRing.buffer !== ring.buffer) {
        releaseRing();
      }
      sharedRing = ring;
    },
    onProgress: (fraction) => {
      if (cancelled || finished) return;
      if (!started) {
        // First progress (0.0) signals Save dialog succeeded & encoder initialized.
        started = true;
      } else {
        completed++;
      }
      if (onProgress) onProgress(fraction);
      schedulePump();
    },
    onDone: (result) => {
      finished = true;
      clearPumpTimer();
      releaseRing();
      if (onDone) onDone(result);
    },
  });

  return {
    jobId,
    cancel() {
      if (finished || cancelled) return;
      cancelled = true;
      clearPumpTimer();
      cancelMp4Export(jobId);
    },
    dispose() {
      cancelled = true;
      finished = true;
      clearPumpTimer();
      releaseRing();
      clearMp4ExportListener(jobId);
    },
  };
}
