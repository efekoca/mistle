import { createStage } from './scene.js';
import { createWinter, readBackground, vista, snowfall } from './winter.js';
import { frames } from './motion.js';

// Four independent rigs in the same light. The small delays make their
// sleepy blinks and breathing fall on different beats.
function family(canvas, night) {
  const ctx = canvas.getContext('2d');
  const { width: w, height: h } = canvas;
  const base = document.createElement('canvas');
  base.width = w;
  base.height = h;
  vista(base.getContext('2d'), night, true, false, h * 0.485);
  const group = [
    ['grey', 0.28, 0.489, 0.17, -54, 7],
    ['white', 0.716, 0.49, 0.173, -58, 478],
    ['ginger', 0.291, 0.92, 0.184, -61, 0],
    ['black', 0.708, 0.92, 0.183, -53, 47],
  ].map(([id, x, y, scale, az, delay]) => {
    const img = document.createElement('canvas');
    const stage = createStage(img, id);
    const s = h * scale;
    // Keep the tail's contact shadow inside the layer when the cat lies down.
    const padding = Math.ceil(0.62 * s);
    stage.size(Math.ceil(4.66 * s) + 2 * padding, Math.ceil(2.92 * s));
    return (f) => {
      stage.render((f + delay) % frames, {
        az,
        el: 7,
        height: img.height / s,
        focus: 1.066,
        z: 0.02,
        x: -0.065,
      });
      // Mirror the pair on the right so both kittens look into the frame.
      ctx.save();
      ctx.translate(Math.round(x * w), Math.round(y * h - img.height / 2 - 1.058 * s));
      if (x > 0.5) ctx.scale(-1, 1);
      ctx.drawImage(img, -Math.round(img.width / 2), 0);
      ctx.restore();
    };
  });
  return (frame) => {
    ctx.drawImage(base, 0, 0);
    snowfall(ctx, frame / frames, frames, false);
    for (const draw of group) draw(frame);
    snowfall(ctx, frame / frames, frames, true);
  };
}

export async function prepare(id, urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const photos = { night: await readBackground(urls.night), day: await readBackground(urls.day) };
  const draw = id === 'family' ? family(canvas, photos.night) : createWinter(canvas, photos).draw;
  return (frame, save) => {
    if (id === 'family') draw(frame);
    else draw({ id, frame, day: id === 'walk' });
    return canvas.toDataURL(save ? 'image/png' : 'image/jpeg', 0.976).split(',')[1];
  };
}
