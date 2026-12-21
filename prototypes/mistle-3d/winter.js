import { createStage } from './scene.js';
import { wardrobe } from './wardrobe.js';
import { tau } from './shape.js';
import { winterView } from './framing.js';
import { createSnowball } from './play.js';
import { bindClips, clips } from './clips.js';

export async function readBackground(src) {
  const photo = new Image();
  photo.src = src;
  await photo.decode();
  return photo;
}

// Static scenery is rasterised only on resize, zoom or time-of-day change.
// The shallow snow shelf leaves the cabin and lake visible behind the cat.
export function vista(ctx, photo, night, wide, y) {
  const { width: w, height: h } = ctx.canvas;
  const s = Math.max(w / photo.width, h / photo.height);
  const dw = photo.width * s,
    dh = photo.height * s;
  const blur = wide ? 0 : Math.min(5, h / 310);
  ctx.filter = blur ? 'blur(' + blur + 'px)' : 'none';
  const pad = 3 * blur;
  ctx.drawImage(photo, 0.5 * (w - dw) - pad, h - dh - pad, dw + 2 * pad, dh + 2 * pad);
  ctx.filter = 'none';
  if (!wide) {
    const top = y - h * 0.121;
    const fill = ctx.createLinearGradient(0, top, 0, h);
    const colors = night
      ? ['#aed2ee', '#86afda', '#5b83b8', '#2d4874']
      : ['#ffffff', '#deeffe', '#bddaf3', '#90b7df'];
    [0, 0.22, 0.52, 1].forEach((p, i) => fill.addColorStop(p, colors[i]));
    ctx.fillStyle = fill;
    ctx.beginPath();
    ctx.moveTo(0, h);
    ctx.lineTo(0, top + h * 0.014);
    ctx.bezierCurveTo(w * 0.28, top + h * 0.082, w * 0.45, top - h * 0.021, w * 0.68, top + h * 0.028);
    ctx.bezierCurveTo(w * 0.83, top + h * 0.06, w * 0.934, top + h * 0.014, w, top);
    ctx.lineTo(w, h);
    ctx.fill();
    ctx.fillStyle = night ? 'rgba(201,226,246,.22)' : 'rgba(252,254,255,.42)';
    ctx.beginPath();
    ctx.moveTo(0, y);
    ctx.bezierCurveTo(w * 0.31, y - h * 0.039, w * 0.64, y + h * 0.1, w, y - h * 0.066);
    ctx.lineTo(w, h);
    ctx.lineTo(0, h);
    ctx.fill();
  }
}

// Two layers with distinct fall speeds. Integer wraps make the flakes
// repeat exactly on the same frame as each motion clip.
export function snowfall(ctx, t, duration, foreground) {
  const { width: w, height: h } = ctx.canvas;
  const count = foreground ? 25 : 145;
  let seed = foreground ? 4863 : 1334;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  ctx.fillStyle = '#f5fbff';
  for (let i = 0; i < count; i++) {
    const z = random();
    const speed = Math.max(
      1,
      Math.round(((foreground ? 0.29 + z * 0.18 : 0.093 + z * 0.14) * duration) / 60),
    );
    const y = ((random() + t * speed) % 1) * 1.03 - 0.015;
    const x = random() + Math.sin(t * tau + random() * tau) * 0.026 + 0.047 * Math.sin(y * 5 + i);
    const r = Math.max(0.6, h * (foreground ? 0.002 + 0.0032 * z : 0.0008 + 0.002 * z));
    ctx.globalAlpha = (foreground ? 0.38 : 0.29) + 0.42 * z;
    if (foreground && Math.abs(x - 0.5) < 0.275 && y > 0.21 && y < 0.87) ctx.globalAlpha *= 0.25;
    ctx.beginPath();
    ctx.arc(x * w, y * h, r, 0, tau);
    ctx.fill();
  }
  ctx.globalAlpha = 1;
}

export function createWinter(canvas, photos) {
  const ctx = canvas.getContext('2d', { alpha: false });
  const landscape = document.createElement('canvas');
  const scene = document.createElement('canvas');
  const stage = createStage(scene);
  const wear = wardrobe(stage.cat);
  const ball = createSnowball();
  const seek = bindClips(stage, ball);
  let layout;
  let lastView = '';
  function draw({
    id = 'rest',
    frame = 0,
    duration = clips[id]?.frames,
    az = -63,
    day = false,
    snow = true,
    wide = false,
    ratio = 1,
    rig = false,
    act = null,
    framing = winterView,
    ground = null,
  } = {}) {
    const { width: w, height: h } = canvas;
    const phase = act ? act(stage.cat, ball) : seek(id, frame);
    layout = framing(stage.cat, id, w, h, wide, ratio, az);
    const { cw, ch, center, base, camera } = layout;
    const key = [w, h, day, wide, base].join();
    if (lastView !== key) {
      landscape.width = w;
      landscape.height = h;
      vista(landscape.getContext('2d'), photos[day ? 'day' : 'night'], !day, wide, base);
      lastView = key;
    }
    ctx.drawImage(landscape, 0, 0);
    const t = frame / duration;
    if (snow) snowfall(ctx, t, duration, false);
    if (scene.width !== cw || scene.height !== ch) stage.size(cw, ch);
    stage.helper.visible = rig;
    stage.display(camera);
    ground?.(ctx);
    ctx.drawImage(scene, Math.round((w - cw) / 2), Math.round(base - center));
    if (wide) {
      const front = ctx.createLinearGradient(0, h - 6 * ratio, 0, h);
      front.addColorStop(0, '#fbfeff');
      front.addColorStop(1, '#c9def5');
      ctx.fillStyle = front;
      ctx.beginPath();
      for (let x = 0; x <= w + 3; x += 3) {
        const d = (x - 0.5 * w) / ratio;
        ctx.lineTo(x, h - ratio * (4 + 0.45 * Math.sin(0.105 * d) + 0.5 * Math.sin(0.035 * d)));
      }
      ctx.lineTo(w, h);
      ctx.lineTo(0, h);
      ctx.fill();
    }
    if (snow) snowfall(ctx, t, duration, true);
    return phase;
  }
  return {
    draw,
    stage,
    wear,
    get layout() {
      return layout;
    },
  };
}
