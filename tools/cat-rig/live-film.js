import { createWinter, readBackground } from './winter.js';
import { Companion } from './companion.js';
import { projection, Drag } from './gesture.js';
import { fps } from './motion.js';
import { playFrames } from './play.js';
import { curve, mix, pi, tau } from './shape.js';

// This marker visualises the hand in the demonstration only. Its tip is the
// cursor used to drive both the gaze and the ball, in canvas coordinates.
export function marker(ctx, p, alpha, press) {
  if (!alpha) return;
  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.translate(p.x, p.y);
  const s = ctx.canvas.height / 820;
  ctx.scale(s, s);
  ctx.shadowColor = '#11254688';
  ctx.shadowBlur = 5 * s;
  ctx.shadowOffsetY = 1.5 * s;
  if (press) {
    ctx.beginPath();
    ctx.arc(0, 0, 21 - 6 * press, 0, tau);
    ctx.strokeStyle = '#aeffea';
    ctx.lineWidth = 2 * press;
    ctx.stroke();
    ctx.fillStyle = 'rgba(142,255,220,' + 0.19 * press + ')';
    ctx.fill();
  }
  ctx.rotate(-0.35);
  ctx.scale(1 - 0.08 * press, 1 - 0.08 * press);
  const hand = new Path2D(
    'M-3 17V2a3 3 0 0 1 6 0v8a3 3 0 0 1 6 0v1a3 3 0 0 1 6 1v2a3 3 0 0 1 6 1v6c0 5-3 11-5 12H2c-3-1-5-6-8-9l-5-6c-2-3 1-6 4-4l4 3Z',
  );
  ctx.fillStyle = '#fff';
  ctx.fill(hand);
  ctx.shadowColor = 'transparent';
  ctx.lineJoin = 'round';
  ctx.lineWidth = 1.65;
  ctx.strokeStyle = '#132a48';
  ctx.stroke(hand);
  ctx.restore();
}
const interpolate = (p, q, u) => ({ x: mix(p.x, q.x, u), y: mix(p.y, q.y, u) });
const pulse = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
export async function prepare(urls) {
  const canvas = document.querySelector('canvas');
  const w = (canvas.width = 1920),
    h = (canvas.height = 1080);
  const ctx = canvas.getContext('2d', { alpha: false });
  const winter = createWinter(canvas, { night: await readBackground(urls.night) });
  const c = new Companion(winter.stage.cat);
  const draw = (f) => winter.draw({ id: 'play', frame: f % playFrames, act: (cat, b) => c.pose(cat, b) });
  draw(0);
  const view = projection(canvas, winter);
  const ball = view.project(c.ball);
  const start = { x: 0.29 * w, y: 0.38 * h },
    high = { x: 0.696 * w, y: 0.25 * h };
  let drag, last;
  return function show(f, still) {
    const time = (f * 1000) / fps;
    const { x, y } = view.project(c.cat.joint.head.p);
    const top = { x: x - 0.088 * view.scale, y: y - 0.382 * view.scale };
    const sweep = (u) => ({
      x: top.x + (0.37 - 0.72 * u) * view.scale,
      y: top.y + (0.088 - 0.087 * Math.sin(u * pi)) * view.scale,
    });
    let mouse = start;
    if (f < 91) mouse = interpolate(start, high, curve(24, 91, f));
    else if (f < 113) mouse = interpolate(high, sweep(0), curve(91, 113, f));
    else if (f <= 159) mouse = sweep(curve(113, 159, f));
    else if (f < 210) {
      mouse = interpolate(sweep(1), ball, curve(159, 210, f));
      mouse.y -= h * 0.045 * Math.sin(pi * curve(159, 210, f));
    } else if (f <= 255) {
      const u = (f - 210) / 45;
      mouse = {
        x: ball.x + view.scale * (0.103 * Math.sin(pi * u) - 0.32 * u ** 3),
        y: ball.y - view.scale * u * u * (2 - u),
      };
    } else if (f < 300) {
      mouse = {
        x: last.x - view.scale * 0.18 * curve(255, 278, f),
        y: last.y - view.scale * 0.06 * curve(255, 278, f),
      };
    } else if (f >= 970) {
      const u = curve(1004, 1048, f);
      mouse = interpolate(
        { x: 0.73 * w, y: 0.38 * h },
        sweep(u),
        curve(970, 1004, f) * (1 - curve(1048, 1084, f)),
      );
    }
    const stroke = (f >= 113 && f <= 159) || (f >= 1004 && f <= 1048);
    if (f < 210)
      c.look(
        Math.tanh((mouse.x - x) / (1.38 * view.scale)),
        Math.tanh((y - mouse.y) / (1.12 * view.scale)),
      );
    if (stroke) c.stroke((mouse.x - x) / (0.67 * view.scale));
    if (f === 210) {
      if (!c.take()) throw Error('Ball unavailable');
      drag = new Drag(view, mouse, time, c.ball, 1);
    }
    if (f >= 210 && f <= 255) {
      const p = drag.move(mouse, time);
      c.drag(p.z, p.y);
      if (f === 255) {
        last = mouse;
        c.release(drag.release(time));
        if (c.mode !== 'toss') throw Error('Missed throw');
      }
    }
    if (f === 735 || f === 1194) {
      if (!c.sleep()) throw Error('Invalid sleep transition');
    }
    if (f) c.tick(1 / fps);
    draw(f);
    const a = pulse(f, 9, 24, 264, 282) + pulse(f, 970, 991, 1061, 1084);
    const down =
      pulse(f, 109, 116, 157, 163) + pulse(f, 207, 216, 254, 260) + pulse(f, 1000, 1008, 1047, 1055);
    marker(ctx, mouse, a, down);
    return still === null
      ? null
      : canvas.toDataURL(still ? 'image/png' : 'image/jpeg', 0.975).split(',')[1];
  };
}
