import { curve, paint, tau } from './shape.js';

// Groom short fibres into the pigment map once. Strands only affect
// luminance: the boundary between two patches of colour never moves.
// A scaled strand direction field follows the UVs as the skin flexes.
export function fur(name, w, h, pigment, direction) {
  const material = paint(name, w, h, pigment);
  const pixels = material.map.image.data;
  const noise = new Float32Array(w * h);
  let seed = 491;
  const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296;
  const count = Math.round(w * h * 0.37);
  for (let i = 0; i < count; i++) {
    let x = random() * w,
      y = random() * h;
    const angle = direction(x / w, y / h) + 0.26 * (random() - 0.5);
    const dx = Math.cos(angle),
      dy = Math.sin(angle);
    const length = 6 + Math.floor(random() * 17);
    const amplitude = (random() - 0.5) * 10;
    for (let j = 0; j < length; j++, x += dx, y += dy) {
      if (y < 0 || y >= h - 1) break;
      const ix = Math.floor(x),
        iy = Math.floor(y),
        sx = x - ix,
        sy = y - iy;
      const left = iy * w + ((ix + w) % w),
        right = iy * w + ((ix + w + 1) % w);
      const k = j / length;
      const weight = amplitude * 4 * k * (1 - k);
      noise[left] += weight * (1 - sx) * (1 - sy);
      noise[right] += weight * sx * (1 - sy);
      noise[left + w] += weight * (1 - sx) * sy;
      noise[right + w] += weight * sx * sy;
    }
  }
  for (let i = 0; i < w * h; i++) {
    const delta = 7 * Math.tanh(noise[i] / 8);
    for (let j = 0; j < 3; j++) {
      const k = i * 4 + j;
      pixels[k] = Math.max(0, Math.min(255, Math.round(pixels[k] + delta)));
    }
  }
  return material;
}

export function cheekFlow(u, t) {
  const side = Math.sin((u - 0.5) * tau);
  return Math.atan2((t - 0.58) * 2.75, side);
}
export const coatFlow = (u, t) => -Math.PI / 2 + 0.38 * Math.sin(tau * u) * (0.75 + t);
export const legFlow = (u) => Math.PI / 2 - 0.8 * Math.sin(tau * u);
export const tailFlow = (u) => Math.PI / 2 + 0.09 * Math.cos(tau * u);
