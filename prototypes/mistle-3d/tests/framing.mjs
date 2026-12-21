import assert from 'node:assert/strict';
import { Vector3 } from 'three';
import { clips } from '../clips.js';
import { createKitten } from '../model.js';
import { winterView } from '../framing.js';
import { rad } from '../shape.js';

const cat = createKitten();
const meshes = [];
cat.root.traverse((obj) => {
  if (obj.isMesh) meshes.push(obj);
});
const vertex = new Vector3();
const screens = [
  [1920, 1080],
  [1280, 711],
  [960, 784],
  [700, 720],
  [390, 721],
  [320, 445],
  [576, 160, true, 2],
];
for (const [id, clip] of Object.entries(clips)) {
  let left = 1,
    above = 1,
    below = 1,
    worst;
  for (let f = 0; f < clip.frames; f++) {
    clip.pose(cat, f);
    const views = screens.map((screen) => {
      const { cw, ch, center, camera } = winterView(cat, id, ...screen);
      const { x, z, el, height } = camera;
      const a = el * rad;
      return {
        x,
        z,
        top: center / ch,
        bottom: 1 - center / ch,
        width: (height * cw) / ch,
        height,
        sin: Math.sin(a),
        cos: Math.cos(a),
        screen,
      };
    });
    for (const m of meshes) {
      // The radial envelope covers every azimuth, including a drag
      // between two frames. Rotate the sampled vertex set every frame.
      for (let j = f % 11; j < m.geometry.attributes.position.count; j += 11) {
        m.getVertexPosition(j, vertex).applyMatrix4(m.matrixWorld);
        for (const v of views) {
          const x = vertex.x - v.x,
            z = vertex.z - v.z,
            d = Math.sqrt(x * x + z * z);
          const margin = 0.5 - d / v.width;
          if (margin < left) {
            left = margin;
            worst = [m.name, f, v.screen[0]];
          }
          above = Math.min(above, v.top - (vertex.y * v.cos + d * v.sin) / v.height);
          below = Math.min(below, v.bottom + (vertex.y * v.cos - d * v.sin) / v.height);
        }
      }
    }
  }
  console.log(
    id,
    'worst horizontal margin',
    left.toFixed(4),
    worst,
    'vertical',
    above.toFixed(4),
    below.toFixed(4),
  );
  assert(left > 0.01 && above > 0.01 && below > 0.01, 'Cat crosses frame at ' + worst);
}
