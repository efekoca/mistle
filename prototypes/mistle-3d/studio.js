// The stills, player and films share a studio, lens and ground line.
import { phases, frames, fps } from './motion.js';

export const phaseAt = (f) => phases.filter(([k]) => f >= k).at(-1)[1];
export const seconds = (f) => (f / fps).toFixed(2).replace('.', ',');

export function studio(ctx, w, h, panels = 1, ground = 0.86) {
  const gradient = ctx.createLinearGradient(0, 0, 0, h);
  for (const [at, color] of [
    [0, '#112039'],
    [0.56, '#233d60'],
    [0.81, '#385577'],
    [1, '#203756'],
  ]) {
    gradient.addColorStop(at, color);
  }
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, w, h);
  for (let i = 0; i < panels; i++) {
    const cx = (w * (i + 0.5)) / panels;
    glow(ctx, cx, h * 0.56, (w * 0.58) / panels, h * 0.78, 'rgba(121,167,218,.25)');
    glow(ctx, cx, h * ground, (w * 0.591) / panels, h * 0.142, 'rgba(166,207,249,.38)');
    glow(ctx, cx, h * ground, (w * 0.45) / panels, h * 0.058, 'rgba(174,216,255,.19)');
  }
  // A few distant lights, kept outside of the face.
  for (const [x, y, r] of [
    [0.067, 0.208, 0.003],
    [0.164, 0.335, 0.007],
    [0.053, 0.39, 0.004],
    [0.198, 0.124, 0.003],
    [0.874, 0.322, 0.003],
    [0.931, 0.156, 0.006],
    [0.951, 0.531, 0.004],
    [0.447, 0.173, 0.002],
    [0.274, 0.243, 0.003],
  ]) {
    for (let i = 0; i < panels; i++) {
      glow(ctx, ((i + x) * w) / panels, y * h, r * h * 6, r * h * 6, 'rgba(164,207,249,.08)');
      glow(ctx, ((i + x) * w) / panels, y * h, r * h, r * h, 'rgba(209,235,255,.62)');
    }
  }
}

function glow(ctx, x, y, rx, ry, color) {
  ctx.save();
  ctx.translate(x, y);
  ctx.scale(rx, ry);
  const g = ctx.createRadialGradient(0, 0, 0.02, 0, 0, 1);
  g.addColorStop(0, color);
  g.addColorStop(1, 'transparent');
  ctx.fillStyle = g;
  ctx.fillRect(-1, -1, 2, 2);
  ctx.restore();
}

export function drawReference(ctx, image, cx, top, w) {
  const h = w / 1.6;
  const s = (h * 0.746) / 173;
  const x = cx - 168 * s;
  const y = top + h * 0.875 - 193 * s;
  glow(ctx, cx + 14 * s, y + 192 * s, 146 * s, 12 * s, 'rgba(7,18,39,.48)');
  glow(ctx, cx + 30 * s, y + 192 * s, 98 * s, 5 * s, 'rgba(7,18,39,.67)');
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(image, x, y, s * 336, s * 204);
}

export function filmLabels(ctx, width, height, f) {
  const scale = width / 1920;
  ctx.save();
  ctx.scale(scale, scale);
  const h = height / scale;
  ctx.fillStyle = 'rgba(198,224,255,.16)';
  ctx.fillRect(959, 66, 2, h - 252);
  const font = (weight, size) => {
    ctx.font = weight + ' ' + size + 'px -apple-system,BlinkMacSystemFont,Arial,sans-serif';
  };
  ctx.textBaseline = 'middle';
  for (const [cx, tag, name, color] of [
    [480, '2D', 'Mevcut kedi', '#d5e5fe'],
    [1440, '3D', 'Prototip', '#95f1d3'],
  ]) {
    font(550, 33);
    const tw = ctx.measureText(name).width;
    const x = cx - (tw + 84) / 2;
    ctx.beginPath();
    ctx.roundRect(x, 67, 64, 42, 12);
    ctx.fillStyle = color + '22';
    ctx.fill();
    ctx.fillStyle = color;
    font(680, 25);
    ctx.textAlign = 'center';
    ctx.fillText(tag, x + 32, 89);
    ctx.fillStyle = '#f5faff';
    ctx.textAlign = 'left';
    font(550, 33);
    ctx.fillText(name, x + 84, 89);
  }
  ctx.fillStyle = '#eff7ff';
  font(550, 30);
  ctx.fillText(phaseAt(f), 96, h - 89);
  ctx.fillStyle = '#d3e5fa';
  ctx.textAlign = 'right';
  font(500, 26);
  ctx.fillText(seconds(f) + '  /  ' + seconds(frames) + ' sn', 1824, h - 89);
  ctx.lineCap = 'round';
  ctx.lineWidth = 5;
  for (const [w, color] of [
    [1, 'rgba(199,229,255,.27)'],
    [f / (frames - 1), '#91e9d1'],
  ]) {
    ctx.beginPath();
    ctx.moveTo(308, h - 89);
    ctx.lineTo(308 + 1266 * w, h - 89);
    ctx.strokeStyle = color;
    ctx.stroke();
  }
  ctx.restore();
}
