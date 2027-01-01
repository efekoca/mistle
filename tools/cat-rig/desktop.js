// Offline capture for the desktop resident. The agent owns the clock, direction,
// translation, snow coverage and contact with the floor. No scenery is baked in.
import { createStage } from './scene.js';
import { curve, rad } from './shape.js';
import { pose, syncBones } from './motion.js';
import { affectionPose } from './affection.js';
import { breatheSeated, react, reactions } from './desktop-idle.js';
import { curlPose, asleepAt, wakeAt, curlFrames } from './curl-pose.js';
import { curlContact } from './curl-film.js';
import { yawnPose, yawnFrames } from './yawn-pose.js';
import { yawnJaw } from './yawn-jaw.js';
import { shakePose, shakeFrames } from './shake.js';
import { desktopTurn, turnTracks } from './desktop-turn.js';
import { desktopPlant, desktopWalk, plants } from './desktop-walk.js';
import { clearCarry, desktopCarry, dropTracks } from './desktop-carry.js';
import { fallEntry, fallTracks } from './desktop-fall.js';
import { desktopFlee, fleeTracks } from './desktop-flee.js';
import { desktopWall, wallTracks } from './desktop-wall.js';
import { brace, openInAir } from './desktop-landing.js';
import { stockings, unfolded } from './carry-fur.js';
import { desktopPlay, playTracks } from './desktop-play.js';
import { boxTracks, desktopBox } from './desktop-box.js';
import { desktopRouse, rouseTracks } from './desktop-rouse.js';
import { burstTracks, desktopBurst } from './desktop-burst.js';
import { desktopShove, shoveTracks } from './desktop-shove.js';
import { desktopRub, rubTracks } from './desktop-rub.js';
import { desktopPurr, purrTracks } from './desktop-purr.js';
import { desktopShy, shyTracks } from './desktop-shy.js';
import { lapBall } from './lap-ball.js';
import { desktopStartle } from './desktop-startle.js';
import { desktopReach, reachFrames, reachPose, touchFrame } from './reach.js';
import { SnowScene } from './snow-scene.js';
import { clearLife, desktopLife, lifeTracks } from './life.js';

// Inclusive endpoints. Loaf, sleep and wake are three cuts of the same take.
// The scheduler can hold the middle poses indefinitely without moving the feet.
export const tracks = {
  rest: 41, front: 49, pet: 17,
  loaf: 57, curl: 87, sleep: 41, dream: 17, wake: 133,
  yawn: 64, quietYawn: 52, shake: 49,
  rise: 26, stand: 1, stretch: 110, start: 41, walk: 81, stop: 41, sit: 34,
  ...turnTracks, lift: 23, hang: 55, hangHalf: 55, hangShut: 55, ...dropTracks, land: 29,
  ...playTracks,
  flake: 256,
  flakeLift: 69,
  ...Object.fromEntries(Object.entries(reactions).map(([id, [, count]]) => [id, count])),
  ...plants,
  ...lifeTracks,
  ...fallTracks,
  ...fleeTracks,
  ...wallTracks,
  ...shoveTracks,
  ...shyTracks,
  ...boxTracks,
  ...rouseTracks,
  ...burstTracks,
  ...rubTracks,
  ...purrTracks,
};
export const flightTracks = { ...fleeTracks, ...wallTracks, ...shyTracks, ...boxTracks, ...burstTracks };
export const width = 224, height = 144, floor = 110;
const scale = 36;

// `detail` takes that many pixels for each one of the picture, both ways. Everything else stays in the picture's own.
export function desktopCapture(canvas, coat, detail = 1) {
  return captureStage(createStage(canvas, coat), detail);
}

export function captureStage(stage, detail = 1) {
  const { cat, camera } = stage;
  const contact = curlContact(stage);
  const jaw = yawnJaw(cat);
  const ball = lapBall(stage, 8 / 18);
  let flake;
  // The walking hocks are shorter than the ones folded under to sit.
  desktopWalk(cat, 'stand', 0);
  const socks = stockings(cat);
  pose(cat, 0);
  const mittens = stockings(cat);
  const plume = cat.joint.tail.map((b) => ({ p: b.p.clone(), q: b.q.clone() }));
  const [w, h] = [width * detail, height * detail];
  stage.size(w, h);
  const gl = stage.renderer.getContext();
  if (!gl.getContextAttributes().premultipliedAlpha) throw Error('Capture requires premultiplied alpha');
  const raw = new Uint8Array(w * h * 4);
  const project = (b) => {
    const p = (b.p ?? b).clone().project(camera);
    return [(p.x * width) / 2, ((1 - p.y) * height) / 2 - floor].map((n) => n / 2);
  };
  function read() {
    gl.readPixels(0, 0, w, h, gl.RGBA, gl.UNSIGNED_BYTE, raw);
    let bytes = '';
    for (let y = h - 1; y >= 0; y--)
      bytes += String.fromCharCode(...raw.subarray(y * w * 4, (y + 1) * w * 4));
    return btoa(bytes);
  }
  return (track, i) => {
    const phase = i / Math.max(1, tracks[track] - 1);
    const reaction = reactions[track];
    const entry = fallEntry(track, i);
    const reaching = Object.hasOwn(fallTracks, track);
    const id = entry?.id ?? reaction?.[0] ?? track;
    const u = reaction ? Number(id !== 'rest' && id !== 'sleep') : entry?.phase ?? phase;
    let az = -63;
    const airborne = reaching || ['lift', 'hang', 'hangHalf', 'hangShut', 'lower', 'fallHang', 'fallLift', 'scoop', 'extend'].includes(id);
    // The carry dresses the legs itself while the feet hang.
    const hanging = airborne && !reaching && id !== 'scoop' && u !== { lower: 1, extend: 0 }[id];
    socks(0);
    mittens(0);
    ball();
    if (flake) flake.layer.visible = false;
    let play, turnLoad, flight;
    stage.shade.visible = !airborne;
    if (!airborne || reaching) clearCarry(cat);
    clearLife(cat);
    jaw();
    const f = {
      loaf: 110 * u, curl: 110 + (asleepAt - 110) * u,
      sleep: asleepAt, dream: asleepAt, purrAsleep: asleepAt, wake: wakeAt + (curlFrames - wakeAt) * u,
    }[id];
    if (f !== undefined) {
      // A seamless 192-frame breath. A twitch is a separate scheduled beat.
      const restTime = id === 'sleep' ? 192 * (1 + u) : id === 'wake' ? 90 * curve(0.76, 0, u) : 0;
      const dreamTime = id === 'dream' ? 386 + 36 * u : undefined;
      if (id === 'purrAsleep') desktopPurr(cat, id, u);
      // In a fall the lying coat opens with the legs.
      else curlPose(cat, f, { nesting: curve(0.6, 0, entry?.t ?? 0), restTime, dreamTime });
      // The original curl tucks the root a little closer to the hips.
      // Ease it out of the shared seated pose at both ends of the take.
      const seated = 1 - curve(0, 27, f) * curve(curlFrames, 810, f);
      if (seated > 0) {
        for (const [j, b] of cat.joint.tail.entries()) {
          b.p.lerp(plume[j].p, seated);
          b.q.slerp(plume[j].q, seated);
        }
        syncBones(cat);
      }
      contact(f);
      az -= 35 * curve(162, 275, f) * curve(715, 592, f);
    } else {
      contact();
      switch (id) {
        case 'brace': brace(cat, u); break;
        case 'yawn': case 'quietYawn':
          jaw(yawnPose(cat, u * yawnFrames, Number(id === 'quietYawn')), u * yawnFrames);
          break;
        case 'flake': {
          flake ??= new SnowScene(stage, { desktop: true });
          const actionFrame = (reachFrames - 1) * u;
          const crystal = reachPose(cat, actionFrame, null, desktopReach);
          flake.update({ mode: 'reach', actionFrame, crystal });
          break;
        }
        case 'flakeLift':
          // If interrupted before contact, retract only the raised paw.
          // The snowflake must never be played backwards into the sky.
          reachPose(cat, touchFrame * u, null, desktopReach);
          break;
        case 'shake': shakePose(cat, u * shakeFrames); break;
        case 'plantStart': case 'plantWalk': case 'plantStop':
          desktopPlant(cat, id, i); break;
        case 'start': case 'walk': case 'stop': case 'rise': case 'stand': case 'sit': case 'stretch':
          desktopWalk(cat, id, u); break;
        case 'turn': case 'turnOut': case 'sitTurn': case 'sitTurnOut': case 'front':
          turnLoad = [];
          az = desktopTurn(cat, id, u, turnLoad);
          break;
        case 'lift': case 'hang': case 'hangHalf': case 'hangShut': case 'lower': case 'fallHang': case 'fallLift':
        case 'scoop': case 'extend': case 'cushion': case 'absorb': case 'softLand': case 'land':
          desktopCarry(cat, id, u); break;
        case 'flinch': case 'quietFlinch': desktopStartle(cat, u, id === 'quietFlinch'); break;
        case 'wash': case 'scratch': case 'preen': case 'watch': desktopLife(cat, id, u); break;
        case 'rest':
          pose(cat, 0);
          breatheSeated(cat, u);
          break;
        case 'shove': case 'shoveNear': desktopShove(cat, id, u); break;
        case 'rub': desktopRub(cat, u); break;
        case 'purr': desktopPurr(cat, id, u); break;
        case 'shy': desktopShy(cat, u); flight = {}; break;
        case 'pet': affectionPose(cat, { pet: curve(0, 1, u), side: -0.4 }); break;
        default:
          if (Object.hasOwn(fleeTracks, id)) flight = desktopFlee(cat, id, u);
          else if (Object.hasOwn(wallTracks, id)) flight = desktopWall(cat, id, u);
          else if (Object.hasOwn(boxTracks, id)) flight = desktopBox(cat, id, u);
          else if (id === 'burst') flight = desktopBurst(cat, u);
          else if (Object.hasOwn(rouseTracks, id)) {
            flight = desktopRouse(cat, id, u);
            contact(flight.fold);
          }
          if (flight) break;
          if (!Object.hasOwn(playTracks, id)) throw Error('Unknown capture ' + id);
          play = desktopPlay(cat, id, u);
          if (play.joy) jaw(0, 60);
          az = play.az ?? az;
          // The leap ends without the ball's shadow.
          if (i) ball(play.point);
      }
    }
    if (reaction) react(cat, track, phase);
    az = flight?.az ?? az;
    let roll = flight?.roll ?? 0;
    let lightSide = flight?.lightSide ?? (Object.hasOwn(turnTracks, id) ? curve(1, 0.42, u) : 1);
    if (entry) {
      clearLife(cat);
      contact(f === undefined ? undefined : 0);
      const eased = openInAir(cat, entry.t);
      az += (-63 - az) * eased;
      lightSide += (1 - lightSide) * eased;
      roll *= 1 - eased;
    }
    if (play || id === 'flinch' || id === 'quietFlinch') mittens(play?.cuff ?? cat.joint.legs.map(unfolded), true, play?.soles);
    else if (entry || !hanging && f === undefined && id !== 'scratch') socks(cat.joint.legs.map(unfolded), true);
    const el = 2;
    const shift = play?.shift ?? 0;
    const offset = 2 * shift / scale;
    stage.display({ height: height / scale, el, az,
      lightSide, roll, ground: flight?.ground,
      x: -offset * Math.cos(az * rad), z: offset * Math.sin(az * rad),
      focus: (floor - height / 2) / (scale * Math.cos(el * rad)), followLight: true });
    const image = read();
    let silhouette;
    if (id === 'flake' && (flake.ice.visible || flake.water.visible)) {
      // A falling crystal must not receive a second cap of live snow or
      // enlarge the clickable area when it passes close to the whiskers.
      flake.layer.visible = false;
      stage.renderer.render(stage.scene, camera);
      silhouette = read();
    }
    const { legs, head, chest, hips } = cat.joint;
    const feet = legs.flatMap(({ paw, foot }) => [paw, foot]);
    const load = turnLoad ?? feet.map((b) => Math.max(0, Math.min(1, 1 - 18 * (b.p.y - 0.1173))));
    const total = load.reduce((sum, n) => sum + n, 0);
    if (!total && !airborne && !play && !flight) throw Error('No support: ' + id + ' ' + i);
    let socket = [0, 0], front = null;
    if (id === 'swat' || id === 'lowSwat' || Object.hasOwn(shoveTracks, id)) socket = project(legs[0].paw);
    if (id === 'spring' || id === 'cradle') socket = play.socket;
    if (id === 'cradle') {
      // A second depth cut keeps the visible parts of the clasp in front
      // of the independent ball drawn by Metal, including during the roll.
      const far = camera.far;
      camera.far = -play.point.clone().applyMatrix4(camera.matrixWorldInverse).z - 0.01;
      camera.updateProjectionMatrix();
      ball(play.point, true, play.shade);
      stage.renderer.render(stage.scene, camera);
      front = read();
      camera.far = far;
      camera.updateProjectionMatrix();
    }
    return [image, ...feet.map(project), reaching ? [0, 0, 0, 0] : load.map((w) => total ? w / total : flight ? 0 : 0.25),
      ...[head, chest, hips].map(project), [shift, flight?.travel ?? play?.travel ?? 0, ...socket], front, silhouette];
  };
}
