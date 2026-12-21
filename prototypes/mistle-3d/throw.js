import { v, mix } from './shape.js';
import { snowball as ball, playFrames } from './play.js';
import { fps } from './motion.js';

const { radius, lane, catchAt, releaseAt } = ball;
const g = ball.gravity * fps * fps;
const meet = ball.point(catchAt);
const incomingSpeed = ((meet.z - ball.restZ) * 2) / (ball.stopAt - catchAt);
const clamp = (x, lo, hi) => Math.min(hi, Math.max(lo, x));
export const home = () => v(lane, radius, 2.98);
export const heldPoint = (z, y, limit = 3.41) => v(lane, clamp(y, radius, 1.95), clamp(z, 2.18, limit));

// Integrate the flight between each impact analytically. Sample by elapsed
// time so a missed paint cannot miss a collision or alter the next bounce.
function hops(p, vy, restitution) {
  const arcs = [];
  let h = p.y - radius,
    elapsed = 0;
  for (let i = 0; i < 4; i++) {
    const speed = Math.sqrt(vy * vy + 2 * g * h);
    const duration = (vy + speed) / g;
    if (duration < 0.016 && !h) break;
    arcs.push({ start: elapsed, end: elapsed + duration, h, vy });
    elapsed += duration;
    h = 0;
    vy = speed * restitution;
  }
  return {
    arcs,
    elapsed,
    height(t) {
      const arc = arcs.find((a) => t < a.end);
      if (!arc) return radius;
      const dt = t - arc.start;
      return radius + Math.max(0, arc.h + dt * (arc.vy - 0.5 * g * dt));
    },
  };
}

// The paw imparts its measured release velocity. Each snow impact absorbs
// momentum, then rolling friction brings the same ball to rest within reach.
const leave = ball.point(releaseAt);
const flight = hops(leave, ball.vy * fps, 0.46);
export function batted(t) {
  let z = leave.z,
    speed = ball.vz * fps;
  for (const { start, end } of flight.arcs) {
    z += speed * Math.max(0, Math.min(t, end) - start);
    if (t < end) break;
    speed *= 0.56;
  }
  const roll = clamp(t - flight.elapsed, 0, speed / 2.3);
  z += roll * (speed - 1.15 * roll);
  return v(lane, flight.height(t), z);
}

export function toss(
  origin,
  { vz = 0, vy = 0, tap = false, approach = false, gentle = false, pounce = false, limit } = {},
) {
  const p = heldPoint(origin.z, origin.y, limit);
  const toward = tap || vz < -0.32 || (approach && vz < -0.045);
  const air = hops(p, clamp(tap ? (gentle || pounce ? 0 : 1.55) : vy, -3.4, 3.25), 0.32);
  if (!toward) {
    const stop = Math.max(0.28, air.elapsed + 0.16);
    const z = heldPoint(p.z + vz * stop * 0.38, p.y, limit).z;
    return {
      caught: false,
      duration: stop,
      at(t) {
        const u = clamp(t / stop, 0, 1);
        return { frame: 0, point: v(lane, air.height(t), mix(p.z, z, 1 - (1 - u) ** 2)) };
      },
    };
  }

  const d = p.z - meet.z;
  const speed = tap ? 1.22 : clamp(0.92 + Math.abs(vz) * 0.31, 0.98, 2.45);
  // Reserve time for the shoulder and elbow to open even on a very
  // short throw. The distance and incoming speed still affect arrival.
  // A pounce has its own take-off and landing times. Adapt the slow
  // roll to the distance instead of stretching a jump in mid-air.
  const duration = pounce
    ? catchAt / fps
    : Math.max(air.elapsed + 0.045, 1.26 + 0.18 * d + 0.24 * (2.45 - speed));
  const drag = 0.22;
  // Match the last rolling velocity to the contact clip's initial derivative.
  const endRate = (d * (1 - drag)) / duration / incomingSpeed;
  const avg = catchAt / duration;
  const startRate = 1.5 * avg - 0.5 * endRate;
  const settle = 0.22;
  const lead = settle * (endRate + fps) * 0.5;
  function after(t) {
    if (t < settle) return catchAt + t * (endRate + (0.5 * (fps - endRate) * t) / settle);
    return catchAt + lead + (t - settle) * fps;
  }
  // In reduced motion the same catching paw yields, then nudges the
  // snowball back along the ground without the hug or an airborne kick.
  const stop = duration + settle + (ball.stopAt - catchAt - lead) / fps;
  const push = 0.49,
    returnTime = 1.86;
  const pushRate = (2 * (ball.stopAt - catchAt)) / push;
  const rollSpeed = pushRate * incomingSpeed;
  function nudge(t) {
    if (t < push) {
      const frame = ball.stopAt - (ball.stopAt - catchAt) * (t / push) ** 2;
      return { frame, point: ball.point(frame) };
    }
    const u = clamp((t - push) / returnTime, 0, 1);
    const frame = (1 - u) ** 2 * (catchAt + u * (2 * catchAt - pushRate * returnTime));
    const z = meet.z + rollSpeed * returnTime * u * (1 - u * 0.5);
    return { frame, point: v(lane, radius, z) };
  }
  const finish = gentle ? stop + push + returnTime : duration + settle + (playFrames - catchAt - lead) / fps;
  return {
    caught: true,
    contact: duration,
    duration: finish,
    at(t) {
      if (t < duration) {
        const u = clamp(t / duration, 0, 1);
        const frame = pounce ? t * fps : duration * (startRate * u + ((endRate - startRate) * u ** 3) / 3);
        const z = p.z - d * u * (1 + drag - drag * u);
        return { frame, point: v(lane, air.height(t), z) };
      }
      if (gentle && t >= stop) return nudge(t - stop);
      const frame = Math.min(playFrames, after(t - duration));
      const point = frame <= releaseAt ? ball.point(frame) : batted((frame - releaseAt) / fps);
      return { frame, point };
    },
  };
}
