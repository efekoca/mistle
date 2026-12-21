// The film rig handles a 0.29-unit prop. Desk's real ball is larger, and its
// location is in points on a fixed orthographic desktop camera.
import { v, q, rad, curve } from './shape.js';
import { syncBones, upperLength, foreLength } from './motion.js';
import { snowball } from './play.js';

const scale = 18;
const az = -63 * rad, el = 2 * rad;
export const right = v(Math.cos(az), 0, -Math.sin(az));
export const up = v(-Math.sin(az) * Math.sin(el), Math.cos(el), -Math.cos(az) * Math.sin(el));
const padHeight = 0.1173;
const screen = (p) => [p.dot(right) * scale, -p.dot(up) * scale];
const offset = (x, y) => right.clone().multiplyScalar(x / scale).addScaledVector(up, -y / scale);
const radius = 8;
export const catchSocket = [24, -radius];
const [center] = catchSocket;

// Solve to the moved wrist without stretching either bone.
function bend({ shoulder, elbow, wrist, paw }, lift, delta) {
  const upper = elbow.p.clone().sub(shoulder.p);
  const lower = wrist.p.clone().sub(elbow.p);
  const old = wrist.p.clone().sub(shoulder.p).normalize();
  shoulder.p.add(lift);
  wrist.p.add(delta);
  paw.p.add(delta);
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

// Swing the hanging bell just enough to clear the ball at the tip.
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

// Lean the neck and upper spine after the head so the muzzle clears the ball.
function followHead({ head, ears, neck, bell, chest, ribs, lumbar, hips }, weight, swat) {
  // Keep a little space on the incoming side of the swatting paw.
  const tuck = offset(swat ? -2.4 * weight : 0, 0);
  head.p.add(tuck);
  const lift = clearance(head, swat ? [19, -radius] : catchSocket, swat).multiplyScalar(weight);
  head.p.add(lift);
  const shift = lift.add(tuck);
  for (const ear of ears) ear.p.add(shift);
  for (const b of [neck, bell]) b.p.addScaledVector(shift, 0.82);
  chest.p.addScaledVector(shift, 0.57);
  ribs.p.addScaledVector(shift, 0.30);
  lumbar.p.addScaledVector(shift, 0.10);

  // Keep both neck links at their seated lengths.
  const support = swat ? weight : 0;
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
  return chestMove.addScaledVector(shift, 0.21 + 0.19 * support);
}

// Fit the end of a leap, or a swat, around the ball at the catch socket.
export function desktopContact(cat, source, weight, swat = false) {
  const { bell, legs } = cat.joint;
  const [px, py] = screen(source);
  const move = offset(catchSocket[0] - px, catchSocket[1] - py);
  const point = source.clone().add(move);
  const shoulderMove = followHead(cat.joint, weight, swat);
  if (!swat) {
    const clapper = bell.getObjectByName('BellBody').position.clone().applyQuaternion(bell.q).add(bell.p);
    const swing = swingClear(bell.p, clapper, point, (radius + 2.42) / scale);
    if (swing) bell.q.premultiply(q().slerp(swing, weight));
  }
  for (const leg of legs) {
    const amount = !swat && leg.s < 0 ? weight : 0;
    const radial = leg.paw.p.clone().sub(source).normalize();
    const change = move.clone().addScaledVector(radial, radius / scale - snowball.radius).multiplyScalar(amount);
    change.y = Math.max(padHeight - leg.paw.p.y, change.y);
    bend(leg, shoulderMove, change);
  }
  syncBones(cat);
}
