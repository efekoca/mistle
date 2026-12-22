import { stockings } from './carry-fur.js';
import { playFrames, placeSnowball, snowball } from './play.js';
import { snowOpacity } from './clips.js';
import { curve, rad, v } from './shape.js';
import { winterView } from './framing.js';
import { createWinter, readBackground } from './winter.js';
import { pounceFur, pouncePhase } from './pounce.js';
import { pouncePose } from './pounce-pose.js';
import { FlungSnow } from './pounce-snow.js';

// Integrate a smooth change in playback speed. Keep the camera, snow,
// ball and skeleton on one clock during both slow-motion passes.
function ramp(t, length) {
  if (t <= 0) return 0;
  if (t >= length) return t - 0.5 * length;
  const u = t / length;
  return length * u ** 3 * (1 - 0.5 * u);
}
export const pounceFilmFrames = playFrames + 96;
// Four film frames per pose from lift-off to landing. The second
// slowdown lasts through the entire push, including paw separation.
export const filmTime = (f) =>
  f - 0.75 * (ramp(f - 100, 24) - ramp(f - 196, 24)) - 0.5 * (ramp(f - 411, 16) - ramp(f - 459, 16));
export const pounceStills = new Set([
  0,
  17,
  32,
  47,
  58,
  69,
  80,
  92,
  103,
  116,
  128,
  138,
  148,
  156,
  170,
  184,
  191,
  196,
  201,
  207,
  210,
  216,
  230,
  251,
  273,
  301,
  328,
  345,
  370,
  398,
  412,
  425,
  431,
  437,
  443,
  449,
  459,
  466,
  473,
  481,
  493,
  517,
  557,
  582,
  pounceFilmFrames - 1,
]);

// A ball rolls down the last few lengths of the slope. Match position
// and speed at first touch, then keep the exact two-paw cradle and bat.
export function rollIn(f) {
  if (f >= snowball.catchAt) return snowball.point(f);
  const { lane, radius, catchAt, stopAt, restZ } = snowball;
  const d = catchAt - f;
  const meet = snowball.point(catchAt).z;
  const rate = (2 * (meet - restZ)) / (stopAt - catchAt);
  const acceleration = (meet + rate * catchAt - 6.4) / catchAt ** 2;
  return v(lane, radius, meet + d * (rate - acceleration * d));
}

export function pounceView(cat, id, w, h, wide, ratio, az) {
  const layout = winterView(cat, id, w, h, wide, ratio, az);
  if (!wide) {
    const { camera } = layout;
    const top = Math.min(h * 0.28, (h / ratio < 458 ? 65 : 111) * ratio);
    const scale = Math.min((layout.center - top) / 2.56, w / 7.26);
    camera.height = h / scale;
    camera.x = camera.z = 0;
    camera.focus = (layout.center - 0.5 * h) / (scale * Math.cos(camera.el * rad));
  }
  return layout;
}

export function drawPounce(winter, spray, dress, state, framing = pounceView) {
  const f = state.frame;
  return winter.draw({
    ...state,
    id: 'play',
    duration: playFrames,
    framing,
    act(cat, ball) {
      const center = rollIn(f);
      pouncePose(cat, f, center);
      pounceFur(dress, f);
      placeSnowball(ball, center);
      const opacity = snowOpacity(ball);
      ball.children[0].material.opacity = opacity;
      ball.children[1].material.opacity *= opacity;
      ball.visible = opacity > 0;
      spray.update(f);
      return pouncePhase(f);
    },
  });
}

export function shot(f) {
  // Follow the shoulders just enough to leave the tail room to uncurl.
  const stalk = curve(2, 70, f) * curve(163, 111, f);
  const meet = curve(116, 218, f) * curve(359, 276, f);
  const follow = curve(324, 395, f) * curve(488, 396, f);
  return (cat, id, w, h) => {
    const layout = winterView(cat, id, w, h, false, 1, -57 - 8 * stalk + 10 * meet - 9 * follow);
    const { camera } = layout;
    const pan = 0.27 - 0.58 * stalk + 0.26 * meet + 0.55 * follow;
    camera.x = pan * Math.cos(camera.az * rad);
    camera.z = -pan * Math.sin(camera.az * rad);
    camera.el = 7 + 5 * stalk - 1.6 * meet - 5.2 * curve(97, 122, f) * curve(162, 129, f);
    camera.height = 3.51 + 0.48 * stalk - 0.62 * meet + 0.27 * follow;
    camera.focus = ((layout.center / h - 0.5) * camera.height) / Math.cos(camera.el * rad);
    return layout;
  };
}

export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  canvas.width = 1920;
  canvas.height = 1080;
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const spray = new FlungSnow(winter.stage);
  const dress = stockings(winter.stage.cat);
  return (f, still) => {
    if (still === null) return null;
    const frame = filmTime(f);
    drawPounce(winter, spray, dress, { frame }, shot(frame));
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
