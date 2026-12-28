// The walls of the Cozy Box as the rig sees them. Points on the desktop from the middle of the box,
// x to the right and y up. The drawing looks down on the box more steeply than the camera on the cat.
import { rad, v } from '../shape.js';

const { cos, sin, hypot } = Math;
const scale = 18, el = 2 * rad, deep = 43.7 / 8.5, height = 18;
const right = [sin(27 * rad), sin(63 * rad)]; // on the screen, as [x, z] of the rig
const [L, F, G, B] = [[-46, 8.5], [14.5, 0], [46, 8.5], [-14.5, 17]];

// Each with its thickness and how high the rim is drawn over the edge. The blanket lies on the front corner.
const [cloth, bare] = [1.9, 0.9];
const walls = [
  { name: 'left', a: L, b: F, thick: 4.5, rim: (u) => (u > 0.8 ? cloth : bare), front: true },
  { name: 'right', a: F, b: G, thick: 3.4, rim: (u) => (u < 0.93 ? cloth : bare), front: true },
  { name: 'back left', a: B, b: L, thick: 3.4, rim: () => 0 },
  { name: 'back right', a: G, b: B, thick: 4.5, rim: () => 0 },
].map((wall) => {
  const [a, b] = [wall.a, wall.b].map(([x, y]) => [x, y * deep]);
  const way = [b[0] - a[0], b[1] - a[1]], long = hypot(...way);
  return { ...wall, from: a, way: way.map((n) => n / long), long };
});

const skin = /^(?!$|Contact|Whisker)/;
// Every third point of her on the desktop: x, y and how far back. The spot is where she stands, [x, y, how
// high over the ground of the box].
function* points(cat, [x, y, lift]) {
  const p = v();
  for (const mesh of cat.root.children.flatMap(function all(o) { return [o, ...o.children.flatMap(all)]; })) {
    if (!mesh.isMesh || !mesh.visible || !skin.test(mesh.name)) continue;
    for (let i = 0; i < mesh.geometry.attributes.position.count; i += 3) {
      mesh.getVertexPosition(i, p).applyMatrix4(mesh.matrixWorld);
      const near = scale * (p.z * right[0] - p.x * right[1]);
      yield [x + scale * (p.x * right[0] + p.z * right[1]), y + scale * p.y * cos(el) - near * sin(el), (y - lift) * deep - near, mesh.name];
    }
  }
}

const rim = (wall, x, u) => wall.a[1] + (wall.b[1] - wall.a[1]) * ((x - wall.a[0]) / (wall.b[0] - wall.a[0])) + height + wall.rim(u);

/** How far she reaches past the inner face of a wall at worst, below its rim, and with what. */
export function touching(cat, spot) {
  const worst = { into: 0 };
  for (const [x, y, back, part] of points(cat, spot)) {
    for (const wall of walls) {
      const p = [x - wall.from[0], back - wall.from[1]], u = (p[0] * wall.way[0] + p[1] * wall.way[1]) / wall.long;
      const out = p[0] * wall.way[1] - p[1] * wall.way[0], into = out + wall.thick;
      if (u < -0.02 || u > 1.02 || into <= worst.into || out > 0 && wall.front || rim(wall, x, u) <= y) continue;
      Object.assign(worst, { into, where: part + ' in the ' + wall.name + ' wall' });
    }
  }
  return worst;
}

/** The least room between her and the front rim, as they are drawn. All of her is over it above zero. */
export function over(cat, spot) {
  let least = Infinity;
  for (const [x, y] of points(cat, spot)) {
    if (x < L[0] || x > G[0]) continue;
    const wall = walls[x < F[0] ? 0 : 1];
    least = Math.min(least, y - rim(wall, x, (x - wall.a[0]) / (wall.b[0] - wall.a[0])));
  }
  return least;
}
