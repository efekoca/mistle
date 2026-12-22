import { createWinter, readBackground } from './winter.js';
import { Garden } from './garden.js';
import { gardenScene, Tracks } from './garden-scene.js';
import { createSnowball, playFrames } from './play.js';
import { fps } from './motion.js';

export const gardenFrames = playFrames * 4;

// Predetermined inputs for a repeatable movie. The interactive garden
// uses its own timers, accepts real input and varies its walks.
function direct(c, frame) {
  if (frame === 88 || frame === 1640) {
    if (!c.sleep()) throw Error('Sleep transition at ' + frame);
  }
  if (frame === 258 && !c.stretch()) throw Error('Missed stretch');
  if (frame === 625 && !c.walk()) throw Error('Missed walk');
  if (frame === 790) c.look(0.72, 0.44);
  if (frame === 823 && (!c.trip?.waiting || !c.stroke(0.54))) throw Error('Missed greeting');
  if (frame === 865) c.look(-0.17, 0.09);
  if (frame === 933) c.look(0, 0);
  if (frame === 1528) c.look(-0.52, 0.27);
  if (frame === 1587) c.look(0, 0);
  c.tick(1 / fps);
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const c = new Garden(winter.stage.cat, false, () => 0.5);
  const tracks = new Tracks();
  const draw = gardenScene(winter, c, tracks);
  c.enabled = false;
  c.enter('sleep');
  // Warm up a full lap without rasterising. Even the oldest prints,
  // snow phase and breath then continue across the last frame.
  const ball = createSnowball();
  for (let f = 0; f < gardenFrames; f++) {
    direct(c, f);
    c.pose(c.cat, ball);
    tracks.sample(c);
  }
  c.trips = 0;
  return function render(f, still) {
    direct(c, f);
    draw();
    if (still === null) return null;
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
