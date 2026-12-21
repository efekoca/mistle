import { createWinter, readBackground } from './winter.js';
import { SnowGarden } from './flurry.js';
import { SnowScene } from './snow-scene.js';
import { gardenView } from './garden-scene.js';
import { shakeFrames } from './shake.js';
import { touchFrame, thawFrame, meltFrame, reachFrames } from './reach.js';
import { createSnowball, playFrames } from './play.js';
import { fps } from './motion.js';
import { curve, rad } from './shape.js';

export const flurryFrames = playFrames * 2;
const first = 166,
  shake = 795;
const end = shake + shakeFrames;
export const stillFrames = [
  0,
  89,
  169,
  196,
  229,
  273,
  309,
  341,
  first + touchFrame,
  first + touchFrame + 33,
  first + (thawFrame + meltFrame) / 2,
  first + meltFrame - 26,
  first + meltFrame,
  first + meltFrame + 25,
  first + meltFrame + 47,
  first + reachFrames + 11,
  753,
  816,
  828,
  838,
  842,
  849,
  866,
  893,
  967,
  flurryFrames - 1,
];

// Keep the falling crystal in shot, then ease in
// as the kitten turns the raised paw toward herself.
export function filmView(f, cat, id, w, h, wide, ratio) {
  const push = curve(206, 398, f) * curve(shake - 35, first + meltFrame + 18, f);
  const az = -63 - 4.7 * push;
  const layout = gardenView(cat, id, w, h, wide, ratio, az);
  const { camera } = layout;
  const height = 3.86 - 0.76 * push;
  const x = 0.154 + 0.275 * push;
  camera.x = x * Math.cos(az * rad) + 0.53 * Math.sin(az * rad);
  camera.z = 0.53 * Math.cos(az * rad) - x * Math.sin(az * rad);
  camera.height = height;
  camera.focus = ((layout.center / h - 0.5) * height) / Math.cos(camera.el * rad);
  return layout;
}

export function direct(c, f) {
  if (f === 34) c.look(-0.54, 0.32);
  if (f === 121 || f === 743) c.look(0, 0);
  if (f === first && !c.catchFlake()) throw Error('Missed flake');
  if (f === first + reachFrames + 8) c.look(0.51, 0.17);
  if (f === 719) c.look(-0.35, 0.28);
  if (f === shake && !(c.cover === 1 && c.shake())) throw Error('Missed shake');
  c.tick(1 / fps);
  // Local time for the next idle performance starts on the last beat
  // of the shake. The weather's phase comes from the movie frame.
  if (f === end - 1) {
    if (c.mode !== 'awake' || c.cover !== 0) throw Error('Incomplete shake');
    c.clock = 0;
  }
}

export function actor(cat) {
  const c = new SnowGarden(cat, false, () => 0.5);
  c.enabled = false;
  for (let i = end; i < flurryFrames; i++) c.tick(1 / fps);
  return c;
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const snow = new SnowScene(winter.stage);
  const c = actor(winter.stage.cat);
  const ball = createSnowball();
  return function render(f, still) {
    direct(c, f);
    if (still === null) {
      c.pose(c.cat, ball);
      return null;
    }
    winter.draw({
      id: 'play',
      frame: f % playFrames,
      act: (cat, ball) => {
        const phase = c.pose(cat, ball);
        snow.update(c);
        return phase;
      },
      framing: (...args) => filmView(f, ...args),
    });
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
