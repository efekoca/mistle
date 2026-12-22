import assert from 'node:assert/strict';
import { createKitten } from '../model.js';
import { wardrobe, captureCoat } from '../wardrobe.js';
import { coats } from '../coats.js';
import { clips } from '../clips.js';

// Paint swaps must preserve skinning, expression controls, all textures
// (including the two independent ears) and the fractional pose.
const base = createKitten();
const closet = wardrobe(base);
const parts = (cat) => {
  const meshes = [];
  cat.root.traverse((p) => {
    if (p.isMesh) meshes.push(p);
  });
  return meshes;
};

// Average a small patch of a finished fur map to ignore individual fibres.
function light(cat, name, u, v) {
  const { data, width, height } = cat.root.getObjectByName(name).material.map.image;
  let sum = 0;
  for (let y = -3; y <= 3; y++) {
    for (let x = -3; x <= 3; x++) {
      const i = 4 * ((Math.floor(v * height) + y) * width + Math.floor(u * width) + x);
      sum += 0.2126 * data[i] + 0.7152 * data[i + 1] + 0.0722 * data[i + 2];
    }
  }
  return sum / 49;
}

// A foreleg is one colour up to the shoulder, so it reads the same in every pose.
function checkSleeves(cat) {
  for (const name of ['SleeveR', 'SleeveL']) {
    const lights = [0.05, 0.15, 0.3, 0.5, 0.7].flatMap((v) => [0.1, 0.5, 0.9].map((u) => light(cat, name, u, v)));
    assert(Math.max(...lights) - Math.min(...lights) < 8, cat.coat + ' · patchy ' + name);
  }
}

function checkStripes(cat) {
  const patches = [
    // Mesh, u, v inside a stripe, v on the adjacent coat.
    ['Ginger', 0.5, 0.81, 0.66],
    ['Coat', 0.5, 0.384, 0.3],
    ['ThighR', 0.257, 0.425, 0.59],
    ['Plume', 0.25, 0.463, 0.37],
  ];
  for (const [name, u, stripe, fur] of patches) {
    assert(light(cat, name, u, fur) - light(cat, name, u, stripe) > 24, cat.coat + ' · faint stripe on ' + name);
  }
}

const compare = (a, b, label) => {
  assert.equal(a.length, b.length, label);
  for (let i = 0; i < a.length; i++) {
    const l = a[i],
      r = b[i],
      part = label + ' ' + l.name;
    assert.equal(l.name, r.name, part);
    assert(l.material.color.equals(r.material.color), part + ' pigment');
    assert.equal(l.material.type, r.material.type, part + ' shader');
    assert.equal(l.material.map?.colorSpace, r.material.map?.colorSpace, part + ' colour space');
    const src = l.material.map?.image,
      ref = r.material.map?.image;
    if (src || ref) {
      assert.equal(src.width, ref.width, part + ' width');
      assert.equal(src.height, ref.height, part + ' height');
      assert(Buffer.from(src.data.buffer).equals(Buffer.from(ref.data.buffer)), part + ' pixels');
    }
    assert(l.matrixWorld.equals(r.matrixWorld), part + ' placement');
    assert.deepEqual(l.morphTargetInfluences, r.morphTargetInfluences, part + ' morph');
  }
};
assert.throws(() => closet.wear('unknown'), /Missing/);
for (const name of [...Object.keys(coats).slice(1), 'ginger']) {
  const fresh = createKitten(name);
  checkSleeves(fresh);
  if (name === 'black' || name === 'white') checkStripes(fresh);
  if (!closet.has(name)) closet.add(captureCoat(fresh));
  for (const [id, t] of [
    ['rest', 232.25],
    ['play', 358.5],
    ['walk', 313.5],
  ]) {
    if (name !== 'ginger') closet.wear('ginger');
    clips[id].pose(base, t);
    const before = base.bones.map((b) => b.matrixWorld.clone());
    closet.wear(name);
    clips[id].pose(fresh, t);
    base.bones.forEach((b, i) =>
      assert(b.matrixWorld.equals(before[i]) && b.matrixWorld.equals(fresh.bones[i].matrixWorld), b.name),
    );
    compare(parts(base), parts(fresh), name + ' ' + id);
  }
  console.log(name, '·', parts(fresh).length, 'surfaces · rest, play, walk');
}
