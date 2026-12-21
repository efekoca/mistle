import { createStage } from './scene.js';
import { curve } from './shape.js';
import { frames } from './motion.js';
import { studio, drawReference, filmLabels } from './studio.js';

function canvas(w, h) {
  const c = document.createElement('canvas');
  c.width = w;
  c.height = h;
  return c.getContext('2d', { willReadFrequently: w === 512 });
}
const png = (c) => c.canvas.toDataURL().split(',')[1];
const jpeg = (c) => c.canvas.toDataURL('image/jpeg', 0.99).split(',')[1];

export function films() {
  const stage = createStage(document.createElement('canvas'));
  stage.size(1600, 1000);
  const rig = stage.renderer.domElement;
  const hero = canvas(1600, 1000),
    pair = canvas(1920, 880),
    mask = canvas(512, 320);
  const backdrop = canvas(1600, 1000),
    twin = canvas(1920, 880);
  studio(backdrop, 1600, 1000);
  studio(twin, 1920, 880, 2, 0.715);
  let previous;
  return async (f, encoded, still, detail) => {
    stage.render(f);
    hero.drawImage(backdrop.canvas, 0, 0);
    hero.drawImage(rig, 0, 0);
    pair.drawImage(twin.canvas, 0, 0);
    const im = new Image();
    im.src = encoded;
    await im.decode();
    drawReference(pair, im, 480, 148, 896);
    pair.imageSmoothingQuality = 'high';
    pair.drawImage(rig, 992, 148, 896, 560);
    filmLabels(pair, 1920, 880, f);
    // Measure the silhouette separately from the matte and studio shadows.
    mask.clearRect(0, 0, 512, 320);
    mask.drawImage(rig, 0, 0, 512, 320);
    const rgba = mask.getImageData(0, 0, 512, 320).data;
    let l = 512,
      t = 320,
      r = 0,
      b = 0,
      area = 0,
      change = 0;
    for (let i = 0; i < rgba.length; i += 4) {
      const alpha = rgba[i + 3];
      if (previous) change += Math.abs(alpha - previous[i + 3]);
      if (alpha < 200) continue;
      const x = (i / 4) % 512,
        y = Math.floor(i / 2048);
      l = Math.min(x, l);
      t = Math.min(y, t);
      r = Math.max(x, r);
      b = Math.max(y, b);
      area++;
    }
    previous = rgba;
    const data = {
      hero: jpeg(hero),
      pair: jpeg(pair),
      stats: [f, l, t, r, b, area, Math.round(change / 255)],
    };
    if (still)
      Object.assign(data, {
        subject: rig.toDataURL().split(',')[1],
        poster: png(hero),
        compare: png(pair),
      });
    if (detail) {
      // Ease around the nape, follow the sleeping face, return to profile.
      // Only move the camera. All three views use the same pose and clock.
      const { x, y, z } = stage.cat.joint.head.p;
      const az = -132 - 14 * curve(0, 56, f) + 102 * curve(50, 305, f) - 88 * curve(351, frames, f);
      stage.render(f, { az, el: 6, height: 1.935, x, focus: y + 0.022, z: z - 0.12 });
      hero.drawImage(backdrop.canvas, 0, 0);
      hero.drawImage(rig, 0, 0);
      data.detail = jpeg(hero);
    }
    return data;
  };
}
