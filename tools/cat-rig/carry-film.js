import { createWinter, readBackground } from './winter.js';
import { Cradle } from './carry.js';
import { marker } from './live-film.js';
import { projection } from './gesture.js';
import { gardenView } from './garden-scene.js';
import { createSnowball } from './play.js';
import { fps } from './motion.js';
import { curve, rad, v } from './shape.js';

export const carryFrames = 720;
export const carryStills = new Set([
  0,
  58,
  71,
  80,
  87,
  98,
  118,
  133,
  176,
  216,
  239,
  247,
  256,
  261,
  266,
  269,
  273,
  278,
  285,
  301,
  343,
  409,
  438,
  471,
  518,
  570,
  601,
  633,
  689,
  carryFrames - 1,
]);
const first = 57,
  left = 244,
  second = 408,
  home = 573,
  end = 648;

export function actor(cat, dress) {
  const c = new Cradle(cat, false, () => 0.5, dress);
  c.enabled = false;
  c.setSnow(false);
  for (let i = end; i < carryFrames; i++) c.tick(1 / fps);
  return c;
}

// A seekable performance needs the incoming pose at each handoff, but
// not a second skeleton or hundreds of copies of the mesh. Record only
// the controller state and let the same rig pose the requested frame.
export function rehearsal(cat, dress) {
  const c = actor(cat, dress);
  const ball = createSnowball();
  const samples = [];
  for (let f = 0; f < carryFrames; f++) {
    direct(c, f);
    if (f === first - 1 || f === second - 1 || c.lift?.ground > 0) c.pose(cat, ball);
    const { clock, elapsed, mode, offset, aimX, aimY, eyeX, eyeY, blend, lift } = c;
    samples.push({
      clock,
      elapsed,
      mode,
      offset,
      aimX,
      aimY,
      eyeX,
      eyeY,
      blend,
      lift: lift && { ...lift },
      ball: c.ball.clone(),
    });
  }
  return (frame) => Object.assign(c, samples[frame]);
}

// Drive the interactive controller twice. The first release is higher;
// the second hand lowers Mistle almost all the way to the snow.
export function direct(c, f) {
  if (f === 20) c.look(-0.59, -0.27);
  if ((f === first || f === second) && !c.pickUp()) throw Error('Missed lift');
  if (f >= first && f < left) {
    const rise = curve(first, 112, f);
    const z = 0.41 * curve(79, 122, f) - 1.61 * curve(132, 216, f);
    const y =
      1.07 * rise - 0.12 * curve(122, 153, f) + 0.19 * curve(153, 197, f) - 0.16 * curve(201, left, f);
    c.guide(z, y);
  }
  if (f === 321) c.look(0.64, 0.23);
  if (f === 386) c.look(-0.2, -0.26);
  if (f >= second && f < home) {
    const z = -1.2 + 1.2 * curve(second + 23, 529, f);
    const y = 0.92 * curve(second, 475, f) + 0.13 * curve(472, 506, f) - 0.77 * curve(511, home, f);
    c.guide(z, y);
  }
  if ((f === left || f === home) && !c.lower()) throw Error('Missed landing');
  c.tick(1 / fps);
  if (f === end - 1) {
    if (c.mode !== 'awake' || c.offset !== 0) throw Error('Incomplete return');
    c.clock = 0;
  }
}

function hand(canvas, winter, c, f) {
  const [on, off] = f < 330 ? [first, left] : [second, home];
  const alpha = curve(on - 32, on - 9, f) * curve(off + 20, off + 1, f);
  if (!alpha) return;
  const grip = curve(on - 6, on + 3, f) * curve(off + 6, off, f);
  const slide = curve(on, on - 32, f) + curve(off, off + 20, f);
  const view = projection(canvas, winter);
  const p = v(-0.35, 0.92, -0.13);
  if (c.mode === 'carry') {
    p.z += c.lift.targetZ - c.offset;
    p.y += c.lift.targetY * curve(on, on + 10, f);
  } else if (f >= off) p.y += f < 330 ? 0.98 : 0.28;
  p.z -= slide * 0.61;
  p.y += slide * 0.41;
  marker(canvas.getContext('2d'), view.project(p), alpha, grip);
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const c = actor(winter.stage.cat);
  const ball = createSnowball();
  return (f, still) => {
    direct(c, f);
    if (still === null) {
      c.pose(c.cat, ball);
      return null;
    }
    winter.draw({
      id: 'play',
      frame: f,
      duration: carryFrames,
      act: (cat, ball) => c.pose(cat, ball),
      framing: (...args) => {
        const layout = gardenView(...args);
        const { camera } = layout;
        camera.height = 4.29;
        camera.focus = ((layout.center / canvas.height - 0.5) * camera.height) / Math.cos(camera.el * rad);
        camera.x = 0.53 * Math.sin(camera.az * rad);
        camera.z = 0.53 * Math.cos(camera.az * rad) - c.offset;
        return layout;
      },
    });
    hand(canvas, winter, c, f);
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
