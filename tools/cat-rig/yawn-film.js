import { winterView } from './framing.js';
import { frames, pose, phases } from './motion.js';
import { curve, mix, rad } from './shape.js';
import { stretchFrames, stretchPose } from './stretch.js';
import { createWinter, readBackground } from './winter.js';
import { yawnJaw } from './yawn-jaw.js';
import { yawnFrames, yawnPose } from './yawn-pose.js';

export const yawnFilmFrames = 1008;
export const yawnAt = 192;
const stretchAt = yawnAt + yawnFrames;
const settle = stretchAt + stretchFrames;
export const yawnStills = new Set([
  0,
  78,
  109,
  137,
  171,
  192,
  206,
  215,
  224,
  233,
  247,
  262,
  278,
  288,
  296,
  306,
  318,
  364,
  415,
  470,
  518,
  563,
  610,
  636,
  690,
  750,
  820,
  876,
  940,
  yawnFilmFrames - 1,
]);

// Split a single sleep cycle during a breath. Both inserts start and end
// on the identical seated pose. Seeking backwards needs no simulation.
export function morning(cat, jaw, f) {
  if (f >= yawnAt && f < stretchAt) {
    const t = f - yawnAt;
    jaw(yawnPose(cat, t), t);
    return 'Esneme';
  }
  jaw();
  if (f >= stretchAt && f < settle) {
    stretchPose(cat, f - stretchAt);
    return 'Gerinme';
  }
  const speed = frames / (yawnFilmFrames - stretchFrames - yawnFrames);
  const t = f < yawnAt ? frames + (f - yawnAt) * speed : (f - settle) * speed;
  pose(cat, t);
  return phases.filter(([k]) => t >= k).at(-1)[1];
}

export function drawMorning(winter, jaw, state, framing = winterView) {
  return winter.draw({
    ...state,
    id: 'rest',
    duration: yawnFilmFrames,
    framing,
    act(cat, ball) {
      ball.visible = false;
      return morning(cat, jaw, state.frame);
    },
  });
}

// Only the film moves the camera. In the player the viewer owns the angle
// and the scale, including the desktop-size inspection of the paws.
export function dolly(f) {
  const near = curve(54, 232, f) * curve(403, 275, f);
  return (cat, id, w, h) => {
    const layout = winterView(cat, id, w, h, false, 1, -63 + 10 * near);
    const { camera } = layout;
    const pan = mix(-0.14, 0.13, near);
    camera.x = pan * Math.cos(camera.az * rad);
    camera.z = -pan * Math.sin(camera.az * rad);
    layout.base = layout.center = h * mix(0.835, 1.151, near);
    camera.height = mix(3.49, 2.29, near);
    camera.focus = ((layout.center / h - 0.5) * camera.height) / Math.cos(camera.el * rad);
    return layout;
  };
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { day: await readBackground(urls.day) });
  const jaw = yawnJaw(winter.stage.cat);
  return (frame, still) => {
    if (still === null) return null;
    drawMorning(winter, jaw, { frame, day: true }, dolly(frame));
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
