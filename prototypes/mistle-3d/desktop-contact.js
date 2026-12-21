// The film rig cradles a 0.29-unit prop. Desk's real ball is larger, and
// its location is in points on a fixed orthographic desktop camera.
import { v, q, rad, curve, mix } from './shape.js';
import { syncBones, upperLength, foreLength } from './motion.js';
import { snowball } from './play.js';
import { embrace, holdAt } from './hug-pose.js';

const scale = 18;
const az = -63 * rad, el = 2 * rad;
const right = v(Math.cos(az), 0, -Math.sin(az));
const up = v(-Math.sin(az) * Math.sin(el), Math.cos(el), -Math.cos(az) * Math.sin(el));
const towardCamera = right.clone().cross(up);
const padHeight = 0.1173;
const screen = (p) => [p.dot(right) * scale, -p.dot(up) * scale];
const offset = (x, y) => right.clone().multiplyScalar(x / scale).addScaledVector(up, -y / scale);
const span = (f, a, b, c, d) => curve(a, b, f) * curve(d, c, f);
const drive = snowball.hitAt + embrace;
const release = snowball.releaseAt + embrace;
const radius = 8;
export const catchSocket = [24, -radius];
const [center] = catchSocket;
export const holdSamples = 253;
const last = holdSamples - 1, thrust = 5;
const pushSeconds = thrust * 6.44 / last;
export const pushPhase = (u) => Math.max(0, 1 - (1 - u) * last / thrust);
const out = [92, -66];

// A little more time to close the paws, roll each shoulder over, and
// accelerate through the last five samples. Slopes agree at every knot.
const keys = [
  [0, snowball.stopAt, 1.65], [37, holdAt, 1.95], [50, 254, 1.3], [68, 270, 0.86],
  [90, 298, 1.85], [130, 392, 2.05], [138, 404, 1.2], [151, 420, 1.07],
  [163, 432, 0.95], [176, 445, 1.04], [191, 467, 2.03], [215, 524, 2.41],
  [230, 558, 2], [last - thrust, drive, 1.24], [last, release, 1.18],
];
export function claspTime(u) {
  const sample = Math.min(last, Math.max(0, u * last));
  const j = Math.max(1, keys.findIndex(([x]) => x >= sample));
  const [a, f, rate] = keys[j - 1], [b, to, end] = keys[j];
  const t = (sample - a) / (b - a);
  return mix(f, to, curve(0, 1, t)) + (b - a) * t * (1 - t) * (rate * (1 - t) - end * t);
}

// Roll the elbow pole with the old arm, and solve to the new wrist
// without stretching either bone. When planting, pivot about the pad.
function bend({ shoulder, elbow, wrist, paw }, lift, delta, plant) {
  const upper = elbow.p.clone().sub(shoulder.p);
  const lower = wrist.p.clone().sub(elbow.p);
  const old = wrist.p.clone().sub(shoulder.p).normalize();
  shoulder.p.add(lift);
  if (plant) {
    wrist.p.sub(paw.p).applyQuaternion(paw.q.clone().invert()).applyQuaternion(plant.turn).add(plant.grip);
    paw.p.copy(plant.grip);
    paw.q.copy(plant.turn);
  } else {
    wrist.p.add(delta);
    paw.p.add(delta);
  }
  const reach = wrist.p.clone().sub(shoulder.p);
  const length = reach.length();
  const limit = upperLength + foreLength;
  const slack = 0.06;
  const d = length < limit - slack ? length : limit - slack * Math.exp((limit - length) / slack - 1);
  reach.normalize();
  shoulder.p.addScaledVector(reach, length - d);
  const along = (upperLength ** 2 + d ** 2 - foreLength ** 2) / (2 * d);
  const pole = upper.clone().applyQuaternion(q().setFromUnitVectors(old, reach));
  pole.addScaledVector(reach, -pole.dot(reach)).normalize();
  elbow.p.copy(shoulder.p).addScaledVector(reach, along).addScaledVector(pole, Math.sqrt(upperLength ** 2 - along ** 2));
  const turn = (a, b, before) => q().setFromUnitVectors(before.normalize(), b.p.clone().sub(a.p).normalize());
  shoulder.q.premultiply(turn(shoulder, elbow, upper));
  elbow.q.premultiply(turn(elbow, wrist, lower));
  wrist.q.copy(elbow.q);
}

// Solve a separating displacement in the direction away from the ball.
// Use the real cheek and chin vertices, including the muzzle overhang.
function clearance(head, [x, y], swat) {
  const [cx, cy] = screen(head.p);
  const len = Math.hypot(cx - x, cy - y);
  const nx = (cx - x) / len, ny = (cy - y) / len;
  const verts = head.getObjectByName('Ginger').geometry.attributes.position;
  const p = v();
  // At the floor a 10 pt ball sits 2 pt higher and 3 pt farther
  // forward. Its centre converges to the same grip as it is lifted.
  const w = swat ? 1 : Math.max(curve(-14, -8, y), curve(21, center, x));
  const advance = swat ? 0 : 3 * w;
  let amount = -2;
  for (let i = 0; i < verts.count; i++) {
    p.fromBufferAttribute(verts, i).applyQuaternion(head.q);
    const rx = p.dot(right) * scale, ry = -p.dot(up) * scale;
    for (let k = 0; k <= 1; k++) {
      const dx = rx - advance * k, dy = ry + 2 * w * k;
      const r = k ? 10.7 : 9.2;
      const side = dx * ny - dy * nx;
      if (Math.abs(side) < r) {
        amount = Math.max(amount, Math.sqrt(r * r - side * side) - len - dx * nx - dy * ny);
      }
    }
  }
  // Ease into contact before the constraint becomes tight.
  const distance = amount > 1 ? amount : Math.max(0, amount + 1) ** 2 / 4;
  return offset(nx * distance, ny * distance);
}

// Ease into a separation constraint over the last bit of travel.
function separate(gap, required) {
  const slack = 0.04;
  if (gap >= required + slack) return gap;
  return required + Math.max(0, gap - required + slack) ** 2 / (4 * slack);
}

// Swing the leg or the hanging bell just enough to clear the ball at
// the tip. The links and the collar attachment keep their lengths.
function swingClear(pivot, tip, ball, required) {
  const from = tip.clone().sub(pivot);
  const to = ball.clone().sub(pivot);
  const a = from.length(), b = to.length(), gap = tip.distanceTo(ball);
  const distance = separate(gap, required);
  if (distance === gap) return;
  const cosine = (a * a + b * b - distance * distance) / (2 * a * b);
  const angle = Math.acos(Math.min(1, Math.max(-1, cosine))) - from.angleTo(to);
  return q().setFromAxisAngle(to.cross(from).normalize(), angle);
}

// During the shoulder roll the side of the mitten bears the weight.
// The usual upright paw pivot understates the thickness in that pose.
function supportMitten(cat, leg) {
  const sleeve = cat.root.getObjectByName('Sleeve' + leg.suffix);
  const point = v();
  // The cuff also has elbow weights. Recheck its new shape after bending.
  for (let pass = 0; pass < 4; pass++) {
    let low = 0;
    for (let i = 0; i < sleeve.geometry.attributes.position.count; i++) {
      sleeve.getVertexPosition(i, point).applyMatrix4(sleeve.matrixWorld);
      low = Math.min(low, point.y);
    }
    if (low >= -1e-5) break;
    bend(leg, v(), v(0, -low, 0));
    syncBones(cat);
  }
}

// The paws roll the snow along the ground first, then gather it onto
// the chest. Rejoin the authored kicks once the kitten is on its back.
function ballPath(f, phase, px, py, push) {
  if (f >= drive) {
    const travel = pushSeconds * push ** 2 / 2;
    return [center + out[0] * travel, -radius + out[1] * travel];
  }
  if (phase <= 0) return catchSocket;
  const t = f - holdAt;
  if (t > 150) {
    // Once the last kick ends, lower the ball past the supporting elbow
    // and let the other paw roll it forward as it reaches the ground.
    const settle = curve(150, 160, t);
    const roll = mix(10.72, center, curve(184, 231, t));
    const lower = mix(-24, -radius, curve(168, 199, t));
    return [mix(px, roll, settle), mix(py, lower, settle)];
  }
  const roll = mix(center, 6.3, curve(0, 50, phase));
  const scoop = mix(-radius, -24.5, curve(34, 72, phase));
  return [mix(roll, px, curve(50, 73, phase)), mix(scoop, py, curve(58, 74, phase))];
}

// Keep each ear's independent twitch relative to the skull.
function rotateHead(head, ears, turn) {
  for (const ear of ears) {
    ear.p.sub(head.p).applyQuaternion(turn).add(head.p);
    ear.q.premultiply(turn);
  }
  head.q.premultiply(turn);
}

// Let the eyes and muzzle lead the turn, before the upper body pushes up.
function turnToSnow(cat, t) {
  const { head, ears } = cat.joint;
  const weight = span(t, 149, 182, 207, 235);
  const look = curve(166, 219, t);
  const goal = q(mix(-0.24, 0.16, look), mix(-1.22, -0.51, look), -1.52 * (1 - look));
  const turn = goal.multiply(head.q.clone().invert());
  rotateHead(head, ears, q().slerp(turn, weight));
  const watch = curve(169, 201, t) * (1 - 0.47 * span(t, 222, 240, 243, 261));
  const shut = curve(0.47, 1, 1 - watch);
  for (const [i, group] of cat.eyes.entries()) {
    for (const eye of group) {
      eye.morphTargetInfluences[0] = curve(0, 0.67, 1 - watch) - shut;
      eye.morphTargetInfluences[1] = shut;
    }
    cat.gaze[i].set(mix(-0.02, 0.027 + i * 0.018, look) * watch, -0.043 * watch);
  }
}

// The far paw takes the weight first. Hold it until the near paw has
// rolled the ball away and landed, then reach out to cup the ball again.
function brace({ paw, s }, change, t, ball) {
  const near = s < 0;
  const support = near ? span(t, 196, 224, 241, 300) : span(t, 158, 190, 225, 260);
  if (!support) return;
  const target = near ? v(-0.407, padHeight, 0.83) : v(0.44, padHeight, 0.81);
  const turn = paw.q.clone().slerp(q(0, s * 0.062), support);
  const grip = paw.p.clone().add(change);
  if (!near && t < 190) grip.lerp(v(0.21, 0.96, 0.33), curve(158, 173, t));
  grip.lerp(target, support);
  const arc = Math.sin(Math.PI * support);
  if (near && t < 224) {
    grip.y += 0.017 * arc;
    grip.addScaledVector(towardCamera, 0.061 * arc);
  } else {
    grip.y += (near ? 0.116 : (t < 190 ? -0.046 : 0.06)) * arc;
  }
  const radial = grip.clone().sub(ball);
  const gap = radial.length();
  const distance = separate(gap, near ? 0.655 : 0.64);
  grip.addScaledVector(radial.normalize(), (distance - gap) * curve(0, 0.018, support));
  return { grip, turn };
}

function followHead({ head, ears, neck, bell, chest, ribs, lumbar, hips }, socket, phase, weight, swat, t) {
  const tilt = span(phase, 5, 30, 40, 64);
  if (tilt) rotateHead(head, ears, q().setFromAxisAngle(v(1, 0, 0).applyQuaternion(head.q), 0.19 * tilt));
  // Keep a little space on the incoming side of the swatting paw.
  const tuck = offset(swat ? -2.4 * weight : -4.6 * tilt, 0);
  const rise = span(t, 165, 180, 234, 262);
  if (rise) {
    const x = mix(30.4, 11.25, curve(182, 230, t));
    const y = mix(-15, -30.1, curve(175, 211, t)) + 4.5 * curve(211, 248, t);
    const [hx, hy] = screen(head.p);
    tuck.lerp(offset(x - hx, y - hy), rise);
  }
  head.p.add(tuck);
  const lift = clearance(head, swat ? [19, -radius] : socket, swat).multiplyScalar(weight);
  head.p.add(lift);
  const shift = lift.add(tuck);
  for (const ear of ears) ear.p.add(shift);
  for (const b of [neck, bell]) b.p.addScaledVector(shift, 0.82);
  chest.p.addScaledVector(shift, 0.57);
  ribs.p.addScaledVector(shift, 0.30);
  lumbar.p.addScaledVector(shift, 0.10);

  // As weight transfers to the shoulder, keep both neck links at their
  // seated lengths. The upper spine follows the head along the roll.
  const support = swat ? weight : curve(0, 19, phase);
  const axis = head.p.clone().sub(chest.p).normalize();
  axis.lerp(head.p.clone().sub(hips.p).normalize(), 1 / 3).normalize();
  const collar = head.p.clone().addScaledVector(axis, -0.45);
  const withers = collar.clone().addScaledVector(axis, -0.175);
  const neckMove = collar.sub(neck.p).multiplyScalar(support);
  const chestMove = withers.sub(chest.p).multiplyScalar(support);
  neck.p.add(neckMove);
  bell.p.add(neckMove);
  chest.p.add(chestMove);
  ribs.p.addScaledVector(chestMove, 0.63);
  lumbar.p.addScaledVector(chestMove, 0.29);
  return chestMove.addScaledVector(shift, 0.21 + (swat ? 0.19 : 0.31) * support);
}

// Pivot the pelvis over the loaded hind pad. Its height still comes
// from the roll, and the lower spine and tail follow the same translation.
function plantHindLeg({ hips, lumbar, ribs, tail, legs }, t) {
  const plant = span(t, 178, 194, 216, 234);
  if (!plant) return;
  const shift = v(0.403, 0, 0.096).sub(legs[1].foot.p).multiplyScalar(plant);
  shift.y = 0;
  hips.p.add(shift);
  lumbar.p.addScaledVector(shift, 0.63);
  ribs.p.addScaledVector(shift, 0.23);
  for (const b of tail) b.p.add(shift);
  for (const { haunch, knee, hock, foot } of legs) {
    for (const b of [haunch, knee, hock, foot]) b.p.add(shift);
  }
}

// Draw the near foot under the hip before the forepaw comes down.
function foldHock({ s, hock, foot }, t) {
  const tuck = s < 0 ? span(t, 168, 186, 204, 222) : -0.046 * span(t, 191, 198, 201, 206);
  if (!tuck) return;
  const fold = q(0.48 * tuck, -0.26 * tuck);
  hock.q.premultiply(fold);
  foot.p.sub(hock.p).applyQuaternion(fold).add(hock.p);
  foot.q.premultiply(q(0.14 * tuck, -0.16 * tuck));
}

export function desktopContact(cat, f, source, weight, push = 0, swat = false) {
  const { bell, legs } = cat.joint;
  const t = f - holdAt;
  // The source roll takes fewer frames on the way back up.
  const phase = Math.min(t, (embrace - t) * 1.19);
  const grip = span(f, 151, 196, 517, 563);
  const [px, py] = screen(source);
  const socket = ballPath(f, phase, px, py, push);
  const move = offset(socket[0] - px, socket[1] - py);
  const point = source.clone().add(move);
  if (t > 149 && t < 282) turnToSnow(cat, t);
  plantHindLeg(cat.joint, t);
  const shoulderMove = followHead(cat.joint, socket, phase, weight, swat, t);
  const clapper = bell.getObjectByName('BellBody').position.clone().applyQuaternion(bell.q).add(bell.p);
  const swing = swingClear(bell.p, clapper, point, (radius + 2.42) / scale);
  if (swing && !swat) bell.q.premultiply(q().slerp(swing, weight));
  for (const leg of legs) {
    const { knee, hock, foot } = leg;
    foldHock(leg, t);
    const kick = swingClear(knee.p, foot.p, point, (radius + 4.08) / scale);
    if (kick && !swat) {
      knee.q.premultiply(kick);
      for (const joint of [hock, foot]) {
        joint.p.sub(knee.p).applyQuaternion(kick).add(knee.p);
        joint.q.premultiply(kick);
      }
    }
    const near = leg.s < 0;
    const amount = swat ? 0 : (near ? 1 : grip) * weight;
    const radial = (near && f >= drive ? v(0, -0.145, -0.482) : leg.paw.p.clone().sub(source)).normalize();
    const change = move.clone().addScaledVector(radial, radius / scale - snowball.radius);
    change.multiplyScalar(amount);
    change.y = Math.max(padHeight - leg.paw.p.y, change.y);
    bend(leg, shoulderMove, change, brace(leg, change, t, point));
  }
  syncBones(cat);
  if (t > 0 && t < embrace) supportMitten(cat, legs[1]);
  return { point, socket };
}
