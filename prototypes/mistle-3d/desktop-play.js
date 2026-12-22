import { pose } from './motion.js';
import { curve, mix, v } from './shape.js';
import { bridge, snapshot } from './pose-bridge.js';
import { playPose, snowball } from './play.js';
import { pouncePose } from './pounce-pose.js';
import { desktopContact, catchSocket } from './desktop-contact.js';
import { desktopWalk } from './desktop-walk.js';
import { arrival, followSamples, holdSamples, hugPose, unclaspPose } from './desktop-hug.js';

// Each cut ends on a pose where Desk can still choose the next action.
// The ball itself is never in the capture.
export const playTracks = {
  stalk: 27, standStalk: 27, ready: 35, spring: 49, miss: 23,
  swat: 61, lowSwat: 61, cradle: holdSamples, follow: followSamples, unclasp: 25, flinch: 47, quietFlinch: 39,
};
const wait = 65;
const push = 105;
const touch = snowball.catchAt;
const catchEnd = snowball.stopAt;
const aim = v(-0.12, 0.44, 2.9);

export function desktopPlay(cat, id, u) {
  let f, socket, travel = 0, shift = 0, cuff = 0, white = 0;
  if (id === 'cradle') {
    const sample = u * (holdSamples - 1);
    let leap;
    if (sample < arrival) {
      desktopPlay(cat, 'spring', 1);
      leap = snapshot(cat);
    }
    return hugPose(cat, sample, leap);
  }
  if (id === 'follow') {
    const { point, ...pose } = hugPose(cat, holdSamples - 1 + u * (followSamples - 1));
    return pose;
  }
  if (id === 'unclasp') {
    return unclaspPose(cat, u);
  }
  if (id === 'swat' || id === 'lowSwat') {
    // The two clocks (normal/reduced) both reach contact at sample 24.
    const coil = id === 'lowSwat';
    const weight = curve(0, 0.31, u);
    let from;
    if (u === 0 || u === 1) {
      if (coil && u === 0) pouncePose(cat, wait, aim);
      else pose(cat, 0);
      return { shift: coil && u === 0 ? 9 : 0, cuff: coil && u === 0 ? 0.16 : 0 };
    }
    if (weight < 1) {
      if (coil) pouncePose(cat, wait, aim);
      else pose(cat, 0);
      from = snapshot(cat);
    }
    const frame = u <= 0.4 ? mix(319, 365, u / 0.4) : mix(365, 436, (u - 0.4) / 0.6);
    if (u > 0.64) {
      pose(cat, 0);
      from = snapshot(cat);
    }
    playPose(cat, frame);
    bridge(cat, from, weight * curve(1, 0.64, u));
    desktopContact(cat, snowball.point(snowball.hitAt), curve(0, 0.29, u) * curve(0.9, 0.53, u), true);
    if (coil) {
      shift = 9 * (1 - weight);
      cuff = 0.16 * (1 - weight);
    }
  } else if (id === 'miss') {
    pouncePose(cat, catchEnd, aim);
    desktopContact(cat, snowball.point(catchEnd), 1);
    if (u === 0) return { travel: 1, white: 1 };
    const from = snapshot(cat);
    pose(cat, 0);
    bridge(cat, from, curve(0, 1, u));
    travel = 1;
    white = curve(0.75, 0.35, u);
  } else {
    let from;
    if (id === 'standStalk') {
      desktopWalk(cat, 'stand', 0);
      if (!u) return {};
      from = snapshot(cat);
    }
    if (id === 'spring') {
      // Cue::PounceCatch happens at 630 ms, the branch at 720 ms.
      f = u < 0.875 ? mix(push, touch, u / 0.875) : mix(touch, catchEnd, (u - 0.875) / 0.125);
      travel = curve(115, 133, f);
    } else if (id === 'ready') {
      f = mix(wait, push, u);
    } else {
      f = wait * u;
    }
    pouncePose(cat, f, aim);
    bridge(cat, from, curve(0, 0.82, u));
    if (id === 'spring') {
      socket = catchSocket;
      white = curve(0.45, 0.7, u);
      if (f > 111) desktopContact(cat, snowball.point(Math.max(touch, f)), curve(111, 131, f));
    }
    // Leave extra space for the outstretched tail. This camera translation
    // is undone when the captured pose is placed on the desktop.
    shift = 9 * curve(18, 54, f) * curve(138, 118, f);
    cuff = 0.16 * curve(14, 38, f) * curve(138, 127, f);
  }
  return { socket, travel, shift, cuff, white };
}
