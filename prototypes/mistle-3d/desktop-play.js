import { pose, syncBones, tailCount, tailLength } from './motion.js';
import { curve, mix, v } from './shape.js';
import { playPose, snowball } from './play.js';
import { pouncePose } from './pounce-pose.js';
import { catchTime, embrace, holdAt, hugFrames, hugPose } from './hug-pose.js';
import { desktopContact, claspTime, catchSocket, holdSamples, pushPhase } from './desktop-contact.js';
import { desktopWalk } from './desktop-walk.js';

// Each cut ends on a pose where Desk can still choose the next action.
// The ball itself is never in the capture.
export const playTracks = {
  stalk: 27, standStalk: 27, ready: 35, spring: 49, miss: 23,
  swat: 61, lowSwat: 61, cradle: holdSamples, follow: 121, unclasp: 15, flinch: 47, quietFlinch: 39,
};
const wait = 65;
const push = 105;
const touch = snowball.catchAt;
const catchEnd = snowball.stopAt;
const launch = snowball.releaseAt + embrace;
const aim = v(-0.12, 0.44, 2.9);

function snapshot(cat) {
  return {
    bones: cat.bones.map((b) => [b.p.clone(), b.q.clone()]),
    gaze: cat.gaze.map((g) => g.clone()),
    smile: cat.mouth.morphTargetInfluences[0],
    lids: cat.eyes.flat().map((eye) => [...eye.morphTargetInfluences]),
    whiskers: cat.whiskers.flat().map((w) => w.quaternion.clone()),
  };
}

// Bridge the same swat from sitting or stalking. Keep each tail link
// connected and rotate the ears and pendant about their own parents.
function bridge(cat, source, t) {
  if (!source || t >= 1) return;
  const { head, neck, ears, bell, tail } = cat.joint;
  const local = [...ears, bell].map((b) => {
    const parent = b === bell ? neck : head;
    return b.p.clone().sub(parent.p).applyQuaternion(parent.q.clone().invert());
  });
  cat.bones.forEach((b, i) => {
    const [p, q] = source.bones[i];
    b.p.lerp(p, 1 - t);
    b.q.slerp(q, 1 - t);
  });
  [...ears, bell].forEach((b, i) => {
    const parent = b === bell ? neck : head;
    const [origin, turn] = source.bones[cat.bones.indexOf(parent)];
    const offset = source.bones[cat.bones.indexOf(b)][0].clone().sub(origin).applyQuaternion(turn.clone().invert());
    b.p.copy(offset.lerp(local[i], t)).applyQuaternion(parent.q).add(parent.p);
  });
  for (let i = 1; i <= tailCount; i++) {
    const prev = tail[i - 1];
    tail[i].p.set(0, 0, tailLength / tailCount).applyQuaternion(prev.q).add(prev.p);
  }
  cat.gaze.forEach((g, i) => g.lerp(source.gaze[i], 1 - t));
  const face = cat.mouth.morphTargetInfluences;
  face[0] = mix(source.smile, face[0], t);
  cat.eyes.flat().forEach((eye, i) => {
    const weights = eye.morphTargetInfluences;
    for (let j = 0; j < weights.length; j++) weights[j] = mix(source.lids[i][j], weights[j], t);
  });
  cat.whiskers.flat().forEach((w, i) => w.quaternion.slerp(source.whiskers[i], 1 - t));
  syncBones(cat);
}

export function desktopPlay(cat, id, u) {
  let f, point, socket, travel = 0, shift = 0, cuff = 0;
  if (id === 'unclasp') {
    // The two wrists take the weight just before the kick. Leave
    // through that pose on a pickup instead of kicking an absent ball.
    const from = desktopPlay(cat, 'cradle', 184 / (holdSamples - 1));
    if (u === 0) return { cuff: from.cuff };
    const grip = snapshot(cat);
    pose(cat, 0);
    const t = curve(0, 1, u);
    bridge(cat, grip, t);
    return { cuff: from.cuff * (1 - t) };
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
    desktopContact(cat, frame + embrace, snowball.point(snowball.hitAt),
      curve(0, 0.29, u) * curve(0.9, 0.53, u), 0, true);
    if (coil) {
      shift = 9 * (1 - weight);
      cuff = 0.16 * (1 - weight);
    }
  } else if (id === 'cradle' || id === 'follow') {
    // The animal settles around the ball, rolls back, then strikes through
    // it. The release cue is the shared endpoint of these two tracks.
    f = id === 'cradle' ? claspTime(u) : mix(launch, hugFrames, u);
    const ball = snowball.point(catchTime(f));
    point = hugPose(cat, f, ball)?.point ?? ball;
    const strike = id === 'cradle' ? pushPhase(u) : 1;
    const ref = f > launch ? snowball.point(snowball.releaseAt) : point;
    ({ point, socket } = desktopContact(cat, f, ref, curve(launch + 57, launch + 6, f), strike));
    const t = f - holdAt;
    cuff = 0.16 * curve(0, 24, t) * curve(embrace, 212, t);
  } else if (id === 'miss') {
    pouncePose(cat, catchEnd, aim);
    desktopContact(cat, catchEnd, snowball.point(catchEnd), 1);
    if (u === 0) return { travel: 1 };
    const from = snapshot(cat);
    pose(cat, 0);
    bridge(cat, from, curve(0, 1, u));
    travel = 1;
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
      if (f > 111) desktopContact(cat, f, snowball.point(Math.max(touch, f)), curve(111, 131, f));
    }
    // Leave extra space for the outstretched tail. This camera translation
    // is undone when the captured pose is placed on the desktop.
    shift = 9 * curve(18, 54, f) * curve(138, 118, f);
    cuff = 0.16 * curve(14, 38, f) * curve(138, 127, f);
  }
  return { point, socket, travel, shift, cuff };
}
