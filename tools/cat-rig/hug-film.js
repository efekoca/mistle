import { stockings } from './carry-fur.js';
import { placeSnowball } from './play.js';
import { snowOpacity } from './clips.js';
import { curve, mix, rad } from './shape.js';
import { createWinter, readBackground } from './winter.js';
import { pounceFur } from './pounce.js';
import { FlungSnow } from './pounce-snow.js';
import { rollIn, pounceView, shot } from './pounce-film.js';
import { catchTime, holdAt, hugFrames, hugPose, hugFur } from './hug-pose.js';
import { hugContact } from './hug-details.js';
import { turnBall, hugPhase } from './hug.js';

export const hugStills = new Set([
  0,
  43,
  73,
  105,
  117,
  125,
  131,
  138,
  154,
  174,
  203,
  222,
  230,
  242,
  248,
  255,
  262,
  270,
  276,
  282,
  289,
  293,
  302,
  315,
  326,
  335,
  349,
  365,
  384,
  392,
  402,
  413,
  420,
  428,
  437,
  445,
  451,
  460,
  470,
  492,
  512,
  539,
  578,
  596,
  601,
  606,
  621,
  646,
  680,
  716,
  hugFrames - 1,
]);

function review(...args) {
  const layout = pounceView(...args);
  layout.camera.followLight = true;
  return layout;
}

export function drawHug(winter, spray, dress, contact, state, framing = review) {
  const f = state.frame;
  const base = catchTime(f);
  return winter.draw({
    ...state,
    id: 'play',
    duration: hugFrames,
    framing,
    act(cat, ball) {
      const center = rollIn(base);
      const grasp = hugPose(cat, f, center);
      if (grasp) hugFur(dress, f);
      else pounceFur(dress, base);
      placeSnowball(ball, grasp?.point ?? center);
      if (grasp) turnBall(ball, grasp);
      const opacity = snowOpacity(ball);
      ball.children[0].material.opacity = opacity;
      ball.children[1].material.opacity *= opacity;
      ball.visible = opacity > 0;
      spray.update(base);
      contact(f, grasp?.point);
      return hugPhase(f);
    },
  });
}

// Arc around the turn, then settle at eye level for the little pause.
// Follow the weight transfer, not the individual kicks.
export function hugShot(frame) {
  const base = shot(catchTime(frame));
  const t = frame - holdAt;
  const arc = curve(-30, 78, t) * curve(269, 166, t);
  const follow = curve(7, 79, t) * curve(236, 166, t);
  const tail = curve(-94, 27, t) * curve(82, 32, t) + curve(152, 201, t) * curve(323, 206, t);
  return (cat, id, w, h) => {
    const layout = base(cat, id, w, h);
    const c = layout.camera;
    c.followLight = true;
    c.az = mix(c.az, -68, arc);
    c.el = mix(c.el, 14.3, arc);
    c.x = mix(c.x, 1.21, follow) - 0.44 * tail * Math.cos(c.az * rad);
    c.z = mix(c.z, -0.15, arc) + 0.44 * tail * Math.sin(c.az * rad);
    c.height = mix(c.height, 2.88, arc);
    c.focus = ((layout.center / h - 0.5 - 0.032 * arc) * c.height) / Math.cos(c.el * rad);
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
  const contact = hugContact(winter.stage);
  return (frame, still) => {
    if (still === null) return null;
    drawHug(winter, spray, dress, contact, { frame }, hugShot(frame));
    return canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
