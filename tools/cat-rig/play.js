import * as T from 'three';
import { add, mesh, paint, v, q, curve, mix, tau, pi } from './shape.js';
import { pose, syncBones, upperLength, foreLength, tailCount, tailLength } from './motion.js';

export const playFrames = 504;
const catchAt = 138,
  stopAt = 148,
  hitAt = 356,
  releaseAt = 362;
export const playPhases = [
  [0, 'Seated'],
  [40, 'Watching'],
  [106, 'Reaching'],
  [catchAt, 'Catching'],
  [198, 'Cradling'],
  [264, 'Curious'],
  [314, 'Winding up'],
  [hitAt, 'Swatting'],
  [378, 'Bouncing'],
  [416, 'Settling'],
  [481, 'Seated'],
];

const wrap = (frame) => ((frame % playFrames) + playFrames) % playFrames;
const span = (f, a, b, c, d) => curve(a, b, f) * (1 - curve(c, d, f));
const pulse = (f, start, end) => Math.sin(pi * curve(start, end, f));
const radius = 0.29,
  lane = -0.12,
  restZ = 1.48,
  outside = 9.1;
const vz = 0.062,
  vy = 0.047,
  gravity = 0.0075;
const push = releaseAt - hitAt;
const contactSpeed = 0.019;
const clamp = (x) => T.MathUtils.clamp(x, 0, 1);
const padToCenter = v(0, 0.145, 0.482);

// Keep the interactive trajectory and the original shot in the same world units.
export const snowball = {
  radius,
  lane,
  restZ,
  catchAt,
  stopAt,
  hitAt,
  releaseAt,
  vz,
  vy,
  gravity,
  contactSpeed,
  point: center,
};

// The raised paw comes down behind the ball, then scoops upward for six
// frames. Integrate the pad's velocity in model units per frame. The ball
// follows this same point until it inherits the release velocity.
function stroke(f) {
  const t = T.MathUtils.clamp(f - hitAt, 0, push);
  const travel = (start, end) => t * (start + ((end - start) * t) / (2 * push));
  return v(lane, radius + travel(0.006, vy), restZ + travel(contactSpeed, vz)).sub(padToCenter);
}

// The approaching roll loses its remaining speed against the yielding paw.
// The ball then has exactly zero velocity until the second contact.
function center(f) {
  let z = restZ,
    y = radius;
  if (f < catchAt) {
    const t = catchAt - f;
    z += 0.02 * (stopAt - catchAt) + t * (0.04 + 0.00012 * t);
  } else if (f < stopAt) {
    z += (0.02 * (stopAt - f) ** 2) / (stopAt - catchAt);
  } else if (f > hitAt) {
    const carried = stroke(f).add(padToCenter);
    if (f <= releaseAt) return carried;
    let t = f - releaseAt;
    z = carried.z + vz * t;
    let h = carried.y - radius,
      speed = vy;
    for (let bounce = 0; bounce < 3; bounce++) {
      const impact = Math.sqrt(speed * speed + 2 * gravity * h);
      const flight = (speed + impact) / gravity;
      if (t < flight) {
        y += h + t * (speed - 0.5 * gravity * t);
        break;
      }
      t -= flight;
      h = 0;
      speed = 0.46 * impact;
    }
  }
  return v(lane, y, Math.min(outside, z));
}

export function createSnowball() {
  const ball = new T.Group();
  ball.name = 'Snowball';
  // Round off a few overlapping ridges of packed snow. Evaluate the
  // relief in 3D so both ends of the UV seam get the same profile.
  const geo = new T.SphereGeometry(radius, 96, 64);
  const pos = geo.attributes.position;
  const p = v();
  for (let i = 0; i < pos.count; i++) {
    p.fromBufferAttribute(pos, i).normalize();
    const { x, y, z } = p;
    const ridge = Math.sin(9 * y + 2 * Math.sin(4 * x + 3 * z));
    const dr = 0.007 * ridge + 0.005 * Math.cos(14 * z - 7 * y) * Math.sin(11 * x + 5 * y);
    pos.setXYZ(i, ...p.multiplyScalar(radius * (1 + dr)));
  }
  geo.computeVertexNormals();
  // Keep the grain fixed to the rolling surface, including on a reverse seek.
  let seed = 39;
  const noise = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 4294967296;
  const snow = paint('Powder', 512, 256, (u, t) => {
    const a = tau * u,
      b = pi * t;
    const d = Math.sin(6 * a + 2 * Math.sin(5 * b)) * Math.sin(b);
    const fold = Math.sin(21 * b + 2.4 * d + 1.1 * Math.cos(4 * a));
    const n = (noise() + noise() - 1) * 35 + d * 8 + fold * 6 + (noise() > 0.97 ? 34 : 0);
    return [181 + n, 210 + n, 242 + n];
  });
  snow.map.wrapS = T.RepeatWrapping;
  snow.bumpMap = snow.map;
  snow.bumpScale = 0.003;
  mesh(ball, 'Snow', geo, snow);
  const size = 96,
    pixels = new Uint8Array(size * size * 4);
  for (let j = 0; j < size * size; j++) {
    const x = ((j % size) + 0.5) / size - 0.5,
      y = (Math.floor(j / size) + 0.5) / size - 0.5;
    pixels.set([255, 255, 255, Math.round(255 * Math.exp(-22 * (x * x + y * y)))], j * 4);
  }
  const map = new T.DataTexture(pixels, size, size);
  map.magFilter = map.minFilter = T.LinearFilter;
  map.needsUpdate = true;
  const material = new T.MeshBasicMaterial({ map, color: 0x132640, transparent: true, depthWrite: false });
  const shade = add(ball, new T.Mesh(new T.PlaneGeometry(1.26, 1.26), material), 'Snow shadow');
  shade.rotation.x = -pi / 2;
  setSnowball(ball, 0);
  return ball;
}

export function setSnowball(ball, frame) {
  placeSnowball(ball, center(wrap(frame)));
}

export function placeSnowball(ball, p, offset = 0) {
  ball.position.copy(p);
  ball.visible = p.z < outside;
  const [snow, shade] = ball.children;
  snow.rotation.set((p.z + offset - restZ) / radius, 0, 0);
  const air = p.y - radius;
  shade.position.y = 0.001 - p.y;
  shade.material.opacity = 0.54 * Math.exp(-3.2 * air);
  shade.scale.setScalar(1 + air * 1.25);
}

const floor = 0.1173;
const axis = v(0, 0, 1);
const point = (a, b) => q().setFromUnitVectors(axis, b.clone().sub(a).normalize());

// Sweep from the toe around the side of the mitten. The contact envelope
// is the ball radius plus the three radii of the pad in its local axes.
function cradle(s, z, angle, y, yaw) {
  const lateral = Math.sin(angle - yaw) / (radius + 0.189);
  const forward = Math.cos(angle - yaw) / (radius + 0.228);
  const reach =
    Math.sqrt((1 - ((y - radius) / (0.145 + radius)) ** 2) / (lateral ** 2 + forward ** 2)) -
    0.005 +
    0.007 * curve(0.25, 0.91, angle - yaw);
  return v(lane + s * reach * Math.sin(angle), y, z - reach * Math.cos(angle));
}

function nearPaw(f) {
  const meet = curve(103, 136, f);
  const scoop = curve(149, 173, f);
  const curl = span(f, 202, 223, 248, 277);
  const y = mix(0.314, floor, scoop) + 0.153 * curl;
  const yaw = 0.245 + 0.13 * scoop + 0.08 * curl;
  const catchPaw = cradle(
    -1,
    center(T.MathUtils.clamp(f, catchAt, stopAt)).z,
    0.245 + 1.01 * scoop + 0.075 * curl,
    y,
    yaw,
  );
  const p = v(-0.353, floor, 0.579).lerp(catchPaw, meet);
  p.y += 0.216 * pulse(f, 103, 135);
  p.x -= 0.118 * pulse(f, 103, 137);
  const draw = curve(305, 341, f);
  p.lerp(v(-0.525, 0.44, 0.725), draw);
  p.y += 0.088 * pulse(f, 307, 344);
  p.x -= 0.104 * pulse(f, 304, 337);
  // Uncoil low under the ball and lift through it. Keep the same contact
  // point throughout the drive, then let the toes trail behind the snow.
  const wind = clamp((f - 338) / (hitAt - 338));
  const swing = curve(0, 1, wind);
  p.lerp(stroke(f), swing);
  p.z -= contactSpeed * (hitAt - 338) * wind * wind * (1 - wind);
  p.y += 0.046 * pulse(f, 338, 350) - 0.019 * pulse(f, 350, hitAt);
  const follow = curve(releaseAt, 374, f);
  const t = clamp((f - releaseAt) / 12);
  const carry = 12 * t * (1 - t) ** 2;
  p.z += vz * carry + 0.255 * follow;
  p.y += vy * carry + 0.216 * follow;
  p.x -= 0.119 * follow;
  const down = curve(378, 412, f);
  p.lerp(v(-0.353, floor, 0.579), down);
  p.x -= 0.128 * pulse(f, 378, 412);
  const pitch = 0.22 * pulse(f, 104, 135) + 0.31 * pulse(f, 307, 354) - 0.15 * span(f, 363, 375, 379, 409);
  const turn = mix(mix(mix(-0.062, yaw, meet), 0.32, draw), 0, swing) - 0.062 * down;
  return [p, q(pitch, turn, 0)];
}

function farPaw(f) {
  const step = span(f, 64, 91, 416, 445);
  const cup = span(f, 175, 201, 279, 302);
  const p = v(0.353, floor, 0.579 + 0.336 * step).lerp(cradle(1, restZ, 1.27, floor, 0.37), cup);
  const lift = pulse(f, 64, 91) + pulse(f, 175, 201) + pulse(f, 279, 302) + pulse(f, 416, 445);
  p.x += 0.069 * lift;
  p.y += 0.103 * lift;
  return [p, q(0.157 * lift, 0.062 - 0.432 * cup, 0)];
}

// Solve the two rigid links from the moving scapula to the wrist. As in
// the sitting clip, the elbow folds back alongside the ribs.
export function foreleg(leg, sh, [p, r], open) {
  const { shoulder, elbow, wrist, paw } = leg;
  paw.p.copy(p);
  paw.q.copy(r);
  // Undo the small toe-out of the seated paw before rotating the wrist offset.
  const offset = v(0, 0.0397, -0.099).applyQuaternion(q(0, -leg.s * 0.062));
  wrist.p.copy(p).add(offset.applyQuaternion(r));
  shoulder.p.copy(sh);
  const delta = wrist.p.clone().sub(sh);
  const dist = delta.length();
  const along = (upperLength ** 2 - foreLength ** 2 + dist ** 2) / (2 * dist);
  const bend = Math.sqrt(upperLength ** 2 - along ** 2);
  const behind = v(0, -delta.z, delta.y).normalize().applyAxisAngle(delta.clone().normalize(), -open);
  elbow.p
    .copy(sh)
    .addScaledVector(delta, along / dist)
    .addScaledVector(behind, bend);
  shoulder.q.copy(point(sh, elbow.p));
  // Avoid twisting the sleeve as the elbow folds almost straight back.
  const down = v(0, -1, 0);
  const hanging = q()
    .setFromUnitVectors(down, elbow.p.clone().sub(sh).normalize())
    .multiply(q(pi / 2));
  shoulder.q.slerp(hanging, curve(0.02, 0.31, Math.abs(open)));
  elbow.q.copy(point(elbow.p, wrist.p));
  wrist.q.copy(elbow.q);
}

function tailMotion(tail, f, low) {
  const step = tailLength / tailCount;
  const p = tail[0].p.clone().add(v(0, 0.019 * low, -0.07 * low));
  for (const [i, b] of tail.entries()) {
    const u = i / tailCount,
      t = f - 13 * u;
    const tip = curve(0.33, 1, u);
    const flick =
      pulse(t, 26, 67) -
      0.58 * pulse(t, 62, 110) +
      0.85 * pulse(t, 116, 166) -
      0.51 * pulse(t, 173, 232) +
      0.88 * pulse(t, 266, 312) -
      0.69 * pulse(t, 301, 350) +
      1.3 * pulse(t, 342, 391) -
      0.81 * pulse(t, 376, 442);
    const swing = 0.1 * Math.sin((tau * 3 * f) / playFrames) + 0.36 * flick;
    b.q.premultiply(q(0, swing * tip - 0.16 * low * u)).multiply(q((0.23 * low - 0.16 * flick) * tip));
    b.p.copy(p);
    p.addScaledVector(axis.clone().applyQuaternion(b.q), step);
  }
}

function expression(cat, f, look, hug) {
  const { ears, head } = cat.joint;
  cat.mouth.morphTargetInfluences[0] = mix(cat.mouth.morphTargetInfluences[0], 0.34 + 0.62 * hug, look);
  for (const [i, ear] of ears.entries()) {
    const s = i ? 1 : -1;
    const t = f - i * 0.7;
    const flick =
      pulse(t, 23 + 7 * i, 40 + 7 * i) -
      0.42 * pulse(t, 37 + 7 * i, 52 + 7 * i) +
      pulse(t, 256 + 9 * i, 276 + 9 * i) +
      0.55 * pulse(t, 393 + 11 * i, 416 + 11 * i);
    const listen = look - hug;
    const local = q(
      -0.045 - 0.131 * flick + 0.075 * listen - 0.104 * hug,
      s * (0.176 - 0.105 * listen + 0.137 * flick),
      -s * (0.044 + 0.148 * flick + 0.081 * hug - 0.043 * listen),
    );
    ear.p
      .set(0.464 * s, 0.276, -0.092)
      .applyQuaternion(head.q)
      .add(head.p);
    const alert = span(f, 8, 23, 450, 485);
    ear.q.slerp(head.q.clone().multiply(local), alert);
    for (const [j, w] of cat.whiskers[i].entries()) {
      w.quaternion.slerp(
        q(0, -s * 0.046 * listen * (1 - 0.22 * j), s * (0.02 * listen - 0.043 * hug)),
        alert,
      );
    }
    const close =
      span(t, 144, 151, 153, 165) +
      span(t, 190, 212, 250, 271) +
      0.38 * pulse(t, 327, 350) +
      span(t, 430, 437, 439, 452);
    const shut = curve(0.47, 1, close);
    const down = span(t, 54, 128, 353, 379);
    const watch = span(t, 16, 39, 399, 446);
    cat.gaze[i]
      .lerp(new T.Vector2(0.009 * s + 0.036, -0.015 - 0.028 * down), watch)
      .multiplyScalar(1 - close);
    for (const eye of cat.eyes[i]) {
      eye.morphTargetInfluences[0] = curve(0, 0.67, close) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
  }
}

export function playPose(cat, frame) {
  const f = wrap(frame);
  pose(cat, 0);
  if (!f) return;
  const { hips, lumbar, ribs, chest, neck, head, legs, bell, tail } = cat.joint;
  const breath = Math.sin((tau * 3 * f) / playFrames);
  const look = span(f, 24, 64, 401, 473);
  const low =
    0.49 * span(f, 54, 107, 399, 463) +
    0.26 * span(f, 97, 139, 377, 426) +
    0.25 * span(f, 151, 207, 257, 314) -
    0.16 * pulse(f, 309, 353) +
    0.18 * pulse(f, 339, 386);
  const hug = span(f, 168, 221, 249, 292);
  const lean =
    -0.041 * pulse(f, 55, 98) +
    0.063 * span(f, 93, 120, 146, 173) -
    0.051 * pulse(f, 164, 209) -
    0.052 * pulse(f, 271, 315) +
    0.072 * span(f, 298, 328, 378, 407) -
    0.044 * pulse(f, 405, 456);
  const reach = span(f, 92, 135, 306, 343) + span(f, 335, 363, 379, 403);
  hips.p.add(v(0.1 * lean, -0.064 * low + 0.005 * breath, -0.08 * low));
  hips.q.multiply(q(0.208 * low));
  lumbar.p.add(v(0.28 * lean, -0.2 * low + 0.01 * breath, -0.052 * low));
  lumbar.q.multiply(q(0.49 * low, 0, -0.18 * lean));
  ribs.p.add(v(0.72 * lean, -0.37 * low + 0.013 * breath, 0.054 * low));
  ribs.q.multiply(q(0.77 * low, 0, -0.61 * lean));
  chest.p.add(v(lean, -0.45 * low + 0.012 * breath, 0.256 * low + 0.054 * reach));
  chest.q.multiply(q(1.09 * low, 0, -0.88 * lean));
  for (const leg of legs) {
    const { s, haunch, knee, shoulder } = leg;
    const shift = v(0.032 * s * low, -0.015 * low + 0.003 * breath, -0.044 * low);
    haunch.p.add(shift);
    knee.p.add(shift);
    knee.q.copy(point(knee.p, leg.hock.p));
    haunch.q.slerp(q(0.1, 0.124 * s, 0.115 * s), low);
    const sh = shoulder.p
      .clone()
      .add(
        v(
          0.04 * s * low + lean,
          -0.339 * low + 0.004 * breath - 0.23 * s * lean,
          0.04 * low + 0.094 * reach + 0.054 * pulse(f, 276, 332),
        ),
      );
    const open = s < 0 ? 0.29 * span(f, 97, 124, 147, 168) + 0.395 * span(f, 317, 350, 370, 407) : 0;
    const tuck = pulse(f, 98, 130) + pulse(f, 320, 356);
    sh.y -= 0.04 * reach;
    if (s < 0) {
      sh.y -= 0.05 * tuck + 0.049 * span(f, 350, 366, 382, 401) + 0.014 * pulse(f, 336, 356);
      sh.z -= 0.06 * tuck + 0.113 * span(f, 337, 354, 359, 374);
      sh.x -= 0.054 * span(f, 325, 349, 360, 379);
    }
    sh.x -= 0.105 * open;
    foreleg(leg, sh, s < 0 ? nearPaw(f) : farPaw(f), open);
  }
  tailMotion(tail, f, low);

  const notice = pulse(f, 19, 82);
  const watch = span(f, 57, 136, 345, 389);
  const tilt = pulse(f, 151, 195) - pulse(f, 272, 319);
  const recoil = pulse(f, 137, 162);
  const follow = pulse(f, 352, 416);
  const nuzzle = pulse(f, 207, 253);
  head.p.add(
    v(
      0.75 * lean + 0.042 * look - 0.047 * hug,
      -0.34 * low - 0.085 * hug + 0.057 * notice - 0.04 * recoil + 0.006 * breath + 0.049 * follow,
      0.253 * low + 0.126 * hug + 0.065 * reach - 0.055 * recoil,
    ),
  );
  head.q.slerp(
    q(
      0.166 + 0.302 * watch - 0.246 * hug - 0.106 * follow,
      -0.285 - 0.117 * hug - 0.055 * nuzzle + 0.109 * follow,
      -0.051 + 0.143 * tilt + 0.165 * hug + 0.095 * notice + 0.041 * nuzzle,
    ),
    look,
  );
  neck.p.add(v(0.8 * lean, -0.35 * low + 0.012 * hug + 0.009 * breath, 0.178 * low + 0.034 * reach));
  neck.q.multiply(q(0.177 * low + 0.1 * hug, 0.152 * look, -0.38 * lean));
  const slide = 0.78 * span(f, 55, 113, 389, 456);
  bell.p
    .set(0.482 * Math.sin(slide), -0.026, 0.482 * Math.cos(slide))
    .applyQuaternion(neck.q)
    .add(neck.p);
  bell.q.multiply(q(0.093 * recoil - 0.138 * follow, slide, 0.055 * tilt));
  expression(cat, f, look, hug);
  syncBones(cat);
}
