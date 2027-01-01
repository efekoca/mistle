// Everything the app needs to draw the cat itself: the meshes, what moves them in each frame and the pigment of
// each coat. `crates/effects-render/src/cat/model.rs` reads it and `shaders/kiri.wgsl` draws it.
import * as T from 'three';
import { coats } from './coats.js';
import { createStage } from './scene.js';
import { captureStage, tracks } from './desktop.js';
import { rad } from './shape.js';
import { lipCover } from './yawn-jaw.js';

// As in kiri.wgsl.
const MAPPED = 1, LIT = 2, SOFT = 4, SLEEVE = 8, CUFF = 16, IRIS = 32, INKED = 64, BOOT = 128, ICE = 256, BALL = 512, DYED = 1024, WHITE = 2048;

const sides = ['R', 'L'], whiskers = ['R0', 'R1', 'L0', 'L1'];
// These move on their own bone. The rest is fixed to one, or bends with several.
const pivots = [
  ...sides.map((s) => 'Eye' + s), ...whiskers.map((s) => 'Whisker' + s), ...sides.map((s) => 'Heel' + s),
  ...sides.map((s) => 'RearBoot' + s), ...sides.map((s) => 'Thigh' + s), 'Dendrite', 'Meltwater', 'Ball',
];
const still = ['EyeR', 'EyelidR', 'EyeL', 'EyelidL', 'Smile', 'Stem', ...whiskers.map((s) => 'Whisker' + s)];
const body = ['Inner', 'Outer', 'Ginger', 'Nose', 'Bail', 'BellBody', 'BellRim', 'Opening', 'Split', 'Bib', 'Mint',
  'CollarLower', 'CollarUpper', 'RearBootR', 'RearBootL', 'HeelL', 'ThighR', 'ThighL', 'SleeveR', 'SleeveL', 'Plume'];
export const washShapes = 16, scratchShapes = 16;
const swelling = ['hips', 'lumbar', 'ribs', 'chest'];

// The dyes of the hind legs as red, green and blue, so that a colour there tells how much of each it holds.
// What is left is the sock.
coats.dyes = { ...coats.ginger, flank: [255, 0, 0], crest: [0, 255, 0], heel: 0x0000ff, feet: 0x000000 };

export function modelStage(canvas, coat) {
  const stage = createStage(canvas, coat);
  const capture = captureStage(stage);
  const { cat, scene, renderer } = stage;
  const find = (name) => cat.root.getObjectByName(name);
  const uniforms = (name) => renderer.properties.get(find(name).material).uniforms ?? {};
  // The curl, the yawn, the bath and the flake make their meshes when they are first played.
  for (const [id, i] of [['walk', 20], ['curl', 40], ['yawn', 30], ['wash', 60], ['scratch', 60], ['hang', 5], ['cradle', 20], ['flake', 40]]) capture(id, i);
  const cuffs = [];
  cat.root.traverse((o) => { if (o.name.startsWith('Cuff')) cuffs.push(o); });
  const reach = (o) => -0.065 - o.geometry.attributes.pawRest.getZ(0);
  const lengths = [...new Set(cuffs.map((o) => reach(o).toFixed(5)))].map(Number);
  const flake = scene.getObjectByName('Fresh snow'), ice = scene.getObjectByName('Dendrite'), halo = ice.children[0];
  const drop = scene.getObjectByName('Meltwater'), wet = scene.getObjectByName('Damp fur');
  let ball, catcher;
  scene.traverse((o) => {
    if (o.isMesh && !o.name) o.material.type === 'ShadowMaterial' ? (catcher = o) : (ball = o);
  });

  // One row of numbers for each frame, in the order of `Row` in model.rs.
  let options, drawn, passes;
  const { display } = stage;
  stage.display = (o) => display((options = o));
  const draw = renderer.render.bind(renderer);
  renderer.render = (s, camera) => {
    draw(s, camera);
    if (s !== scene) return;
    if (!passes++) drawn = { row: row(), flake: flake.visible && melting() };
    // The second picture of a cradled ball holds what lies in front of it.
    else if (shown(catcher)) drawn.row[drawn.row.length - 1] = catcher.material.opacity;
  };
  const shown = (o) => { for (; o; o = o.parent) if (!o.visible) return 0; return 1; };
  const size = new T.Vector3(), at = new T.Vector3(), turn = new T.Quaternion();
  function row() {
    const r = [], { legs, tail } = cat.joint;
    for (const b of cat.bones) r.push(...b.p, ...b.q);
    for (const name of swelling) r.push(cat.joint[name].getWorldScale(size).x);
    for (const s of sides) r.push(find('Eye' + s).position.x, find('Eye' + s).position.y, ...find('Eye' + s).morphTargetInfluences);
    for (const s of whiskers) r.push(...find('Whisker' + s).quaternion);
    for (const s of sides) r.push(find('Heel' + s).scale.x, find('Heel' + s).scale.z, find('RearBoot' + s).scale.x);
    for (const s of sides) r.push(...find('Thigh' + s).position, ...find('Thigh' + s).scale);
    const pad = (weight) => stage.shade.visible ? weight : 0;
    const marks = stage.shade.children.slice(-2).map((o) => Number(o.visible) * o.userData.weight);
    r.push(...find('Ginger').morphTargetInfluences, ...find('Smile').morphTargetInfluences, ...find('Coat').morphTargetInfluences);
    r.push(uniforms('Coat').fold.value, uniforms('RearBootR').fore.value.w, uniforms('SleeveR').plumeEnd.value.w);
    r.push(...cat.gaze[0], ...cat.gaze[1]);
    const { az, x, z } = options;
    r.push(az, options.lightSide, options.roll, options.ground ?? 1, z * Math.sin(az * rad) - x * Math.cos(az * rad));
    r.push(pad(1), pad(marks[0]), pad(marks[1]));
    let soles = 0;
    for (const s of sides) {
      const o = cuffs.find((o) => o.name === 'Cuff' + s && o.visible), c = o?.userData.cuff;
      r.push(o ? 1 + lengths.findIndex((l) => Math.abs(l - reach(o)) < 1e-4) : 0, c?.weight ?? 0, Number(c?.grounded ?? 0));
      soles = Math.max(soles, c?.soles ?? 0);
    }
    r.push(soles, grooming(), shown(ball), ...ball.position, 0);
    return r;
  }
  const grooming = () => {
    const o = find('GroomingTongue');
    return o.visible ? o.morphTargetInfluences.reduce((sum, w, k) => sum + w * (k + 1), 0) / 8 : 0;
  };
  // The flake she catches, the wet fur under it and the bead it leaves.
  // Neither is there yet, or any more, at no size.
  const solid = (o) => o.scale.x > 0 && o.scale.y > 0 && shown(o);
  function melting() {
    const d = wet.material.uniforms, b = drop.material.uniforms, icy = solid(ice), damp = shown(wet), bead = solid(drop);
    const place = (o, on) => on ? [1, ...o.getWorldPosition(at), ...o.getWorldQuaternion(turn)] : [0, 0, 0, 0, 0, 0, 0, 1];
    return [...place(ice, icy), ice.scale.x, ...ice.morphTargetInfluences, ...ice.material[0].color, halo.material.opacity,
      damp, ...d.trail.value, d.moisture.value, d.spread.value, d.shade.value,
      ...place(drop, bead), ...(bead ? b.radii.value : [1, 1, 1]), b.shine.value];
  }
  function take(track, i) {
    passes = 0;
    const pictures = capture(track, i);
    return { pictures, row: drawn.row, flake: track === 'flake' ? drawn.flake || melting() : undefined };
  }
  return { stage, take, find, cuffs, lengths, reach, ice, drop, ball };
}

// The parts in the order of the index buffer: what throws no shadow, what does, then what comes and goes.
function meshes({ stage, take, find, cuffs, lengths, reach, ice, drop, ball }) {
  take('scratch', 60);
  const folded = find('HeelR').material;
  take('rest', 0);
  const all = [], list = [];
  stage.cat.root.traverse((o) => { if (o.isMesh) all.push(o); });
  for (const name of [...still, ...body, 'HeelR', 'Coat']) for (const o of all.filter((o) => o.name === name)) list.push({ o, m: o.material });
  list.push({ o: find('HeelR'), m: folded, folded: true });
  for (const length of lengths) for (const [leg, s] of sides.entries()) {
    // Every movement dresses its own pair. Only a pair that was shown has its colours.
    const o = cuffs.find((o) => o.name === 'Cuff' + s && Math.abs(reach(o) - length) < 1e-4 && o.userData.cuff);
    list.push({ o, m: o.material, cuff: [leg, length] });
  }
  for (const name of ['Yawn', 'Tongue', 'GroomingTongue']) list.push({ o: find(name), m: find(name).material });
  list.push({ o: ice, m: ice.material[0], group: 0 }, { o: ice, m: ice.material[1], group: 1 });
  list.push({ o: drop, m: drop.material }, { o: ball, m: ball.material });
  return list;
}

const rgb = (c) => (c ? [c.r, c.g, c.b] : [1, 1, 1]);
const srgb = (c) => Math.min(1, Math.max(0, c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055));
const linear = Float32Array.from({ length: 256 }, (_, i) => new T.Color().setRGB(i / 255, 0, 0, T.SRGBColorSpace).r);
const mapName = (o, m) => (o.name.startsWith('Eyelid') ? 'Lid sheen' : o.name === 'EyeL' ? 'Iris left' : o.name === 'Ginger' ? 'Face' : m.name);

function kindOf({ o, m, cuff, folded, group }) {
  const standard = m.isMeshStandardMaterial;
  return (o.name.startsWith('Eyelid') || (m.map && m.map.image.data) ? MAPPED : 0) | (standard ? LIT : 0)
    | (standard && m.onBeforeCompile !== T.Material.prototype.onBeforeCompile ? SOFT : 0)
    | (o.name.startsWith('Sleeve') ? SLEEVE : 0) | (o.name.startsWith('RearBoot') ? BOOT : 0)
    | (o.name === 'EyeR' || o.name === 'EyeL' ? IRIS : 0) | (cuff ? CUFF | DYED : 0) | (folded ? DYED : 0)
    | (m.vertexColors && !cuff && !folded ? INKED : 0) | (group === 1 ? ICE : group === 0 ? WHITE : 0) | (!o.name ? BALL : 0);
}

// The few shapes that a movement bends one mesh into, and how much of each every frame holds.
function basis(states, count) {
  const size = states[0].length, rest = new Float64Array(size), shapes = [], weights = states.map(() => []);
  const rows = states.map((s) => Float64Array.from(s));
  const dot = (a, b) => { let sum = 0; for (let i = 0; i < size; i++) sum += a[i] * b[i]; return sum; };
  for (let k = 0; k < count; k++) {
    let v = rows.reduce((a, b) => (dot(a, a) > dot(b, b) ? a : b)).slice();
    for (let n = 0; n < 40; n++) {
      const next = new Float64Array(size);
      for (const r of rows) { const d = dot(r, v); for (let i = 0; i < size; i++) next[i] += d * r[i]; }
      const length = Math.sqrt(dot(next, next)) || 1;
      v = next.map((n) => n / length);
    }
    const along = rows.map((r) => dot(r, v)), most = Math.max(...along.map(Math.abs)) || 1;
    rows.forEach((r, j) => { for (let i = 0; i < size; i++) r[i] -= along[j] * v[i]; });
    shapes.push(v.map((n) => n * most));
    along.forEach((d, j) => weights[j].push(d / most));
  }
  return { shapes, weights, rest };
}

// How much a turned normal or another dye counts next to a moved point.
const importance = [1, 0.15, 0.2];
const flatten = (g, from) => ['position', 'normal', 'color'].flatMap((key, k) => {
  const a = g.attributes[key], b = from?.[key];
  return a && (key !== 'color' || from?.color) ? Array.from(a.array, (n, i) => (n - b[i]) * importance[k]) : [];
});
const split = (shape, count) => [0, 1, 2].map((k) => Float32Array.from(shape.subarray(3 * k * count, 3 * (k + 1) * count), (n) => n / importance[k]));

function bends({ take, find }) {
  const result = {}, rows = {};
  const collect = (track, name, part, count, still) => {
    const states = [], frames = [];
    for (let i = 0; i < tracks[track]; i++) {
      take(track, i);
      const g = find(name).geometry;
      if (g !== still) { states.push(g.clone()); frames.push(i); }
    }
    const n = states[0].attributes.position.count;
    const keys = part === 'folded' ? ['position', 'normal', 'color'] : ['position', 'normal'];
    // A mesh of its own starts from the middle of what it becomes. The others start from how they rest.
    const from = Object.fromEntries(keys.map((key) => [key, part === 'folded'
      ? states.reduce((sum, g) => sum.map((m, i) => m + g.attributes[key].array[i] / states.length), new Float32Array(3 * n))
      : Float32Array.from(still.attributes[key].array)]));
    // The file keeps the direction of a normal and not its length.
    for (let i = 0; i < 3 * n; i += 3) {
      const length = Math.hypot(from.normal[i], from.normal[i + 1], from.normal[i + 2]);
      for (let k = i; k < i + 3; k++) from.normal[k] /= length;
    }
    const { shapes, weights } = basis(states.map((g) => flatten(g, from)), count);
    result[part] = { from, shapes: shapes.map((s) => split(s, n)) };
    rows[part] = Array.from({ length: tracks[track] }, () => new Array(count).fill(0));
    frames.forEach((i, k) => { rows[part][i] = weights[k]; });
    if (part === 'folded') rows.scratching = Array.from({ length: tracks[track] }, (_, i) => Number(frames.includes(i)));
  };
  take('rest', 0);
  const [sleeve, heel, thigh] = ['SleeveR', 'HeelR', 'ThighR'].map((name) => find(name).geometry);
  collect('wash', 'SleeveR', 'SleeveR', washShapes, sleeve);
  collect('scratch', 'HeelR', 'folded', scratchShapes, heel);
  collect('scratch', 'ThighR', 'ThighR', 1, thigh);
  take('rest', 0);
  return { bent: result, rows };
}

// The meshes themselves, run with the coat of dyes.
export function shapeUp(rig) {
  const { cat } = rig.stage, { bent, rows } = bends(rig);
  const parts = meshes(rig).map((part) => {
    const { o, m, cuff, folded, group } = part, g = o.geometry, a = g.attributes, n = a.position.count;
    const name = o.name || 'Ball', from = bent[folded ? 'folded' : name]?.from;
    // An eyelid lies on its eye.
    const pivot = pivots.indexOf(name.replace('Eyelid', 'Eye')), bone = pivot >= 0 ? cat.bones.length + pivot : cat.bones.indexOf(o.parent);
    const pos = Float32Array.from(folded ? from.position : cuff ? a.pawRest.array : a.position.array);
    const nor = Float32Array.from(folded ? from.normal : a.normal.array);
    if (cuff) for (let i = 2; i < pos.length; i += 3) pos[i] += cuff[1];
    if (pivot < 0 && !o.isSkinnedMesh) {
      o.updateMatrix();
      const turn = new T.Matrix3().getNormalMatrix(o.matrix), p = new T.Vector3();
      for (let i = 0; i < n; i++) {
        p.fromArray(pos, 3 * i).applyMatrix4(o.matrix).toArray(pos, 3 * i);
        p.fromArray(nor, 3 * i).applyNormalMatrix(turn).toArray(nor, 3 * i);
      }
    }
    const ink = new Float32Array(4 * n);
    const tint = folded ? from.color : (m.vertexColors || cuff) && a.color.array;
    const lips = rgb(cat.mouth.material.color);
    if (tint) for (let i = 0; i < n; i++) {
      const c = [0, 1, 2].map((k) => tint[3 * i + k]);
      if (kindOf(part) & INKED) {
        const own = name === 'Yawn' ? lipCover(2 * a.uv.getX(i) - 1, a.uv.getY(i)) : 0;
        ink.set([...c.map((v, k) => (own < 1 ? srgb((v - own * lips[k]) / (1 - own)) : 0)), own], 4 * i);
      } else ink.set(c, 4 * i);
    }
    const relative = g.morphTargetsRelative, { position = [], normal = [] } = folded ? {} : g.morphAttributes;
    const minus = (x, y) => Float32Array.from(x.array, (v, i) => v - y.array[i]);
    const shapes = bent[folded ? 'folded' : name]?.shapes
      ?? position.map((t, k) => [relative ? t.array : minus(t, a.position), normal[k] ? minus(normal[k], a.normal) : new Float32Array(3 * n), []]);
    let index = g.index ? g.index.array : Uint32Array.from({ length: n }, (_, i) => i);
    if (group !== undefined) index = index.filter((_, i) => g.groups.some((q) => q.materialIndex === group && i >= q.start && i < q.start + q.count));
    return compact({
      name: folded ? 'FoldedHeel' : cuff ? name + lengthName(rig.lengths, cuff[1]) : name + (group ?? ''), kind: kindOf(part), map: kindOf(part) & MAPPED ? mapName(o, m) : '',
      roughness: m.roughness ?? 0, metalness: m.metalness ?? 0, emissive: m.emissive ? rgb(m.emissive).map((v) => v * m.emissiveIntensity) : [0, 0, 0],
      socket: cuff ? [...cuff, 0, 0] : name === 'EyeR' ? [-0.334, -0.011, 0.138, 0.148] : name === 'EyeL' ? [0.334, -0.011, 0.138, 0.148] : [0, 0, 0, 0],
      bone, skinned: o.isSkinnedMesh, pos, nor, uv: a.uv.array, ink, index,
      bones: o.isSkinnedMesh ? a.skinIndex.array : [], weights: o.isSkinnedMesh ? a.skinWeight.array : [], shapes,
    });
  });
  return {
    parts, rows, bones: cat.bones.map((b) => b.ref.z), damp: cat.bones.indexOf(cat.joint.legs[0].paw),
    // The flake, its bead and the ball are on no bone.
    pivots: pivots.map((name) => rig.find(name)).map((o) => o ? [cat.bones.indexOf(o.parent), ...o.position] : [-1, 0, 0, 0]),
    wet: rig.stage.scene.getObjectByName('Damp fur').material.uniforms.center.value.toArray(),
  };
}
// Leaves out the points that the other half of a mesh uses.
function compact(part) {
  const used = [...new Set(part.index)].sort((a, b) => a - b);
  if (used.length === part.pos.length / 3) return part;
  const places = new Map(used.map((i, k) => [i, k]));
  const pick = (from, size) => Float32Array.from({ length: used.length * size }, (_, i) => from[used[Math.floor(i / size)] * size + (i % size)] ?? 0);
  return { ...part, pos: pick(part.pos, 3), nor: pick(part.nor, 3), uv: pick(part.uv, 2), ink: pick(part.ink, 4),
    index: part.index.map((i) => places.get(i)), shapes: part.shapes.map((shape) => shape.map((of) => pick(of, 3))) };
}

const lengthName = (lengths, length) => ['Sock', 'Mitten', 'Other'][lengths.indexOf(length)];

// One sheet of pigment at half the rig's own detail, which is still finer than any screen shows. The borders repeat
// each map's edge, so that four smaller copies of the sheet stay clean.
function sheetOf(maps, gutter = 16) {
  const width = Math.max(gutter && 1024, ...Array.from(maps.values(), (m) => m.width / 2)), places = new Map();
  let x = 0, y = 0, tall = 0;
  const order = [...maps].sort(([, a], [, b]) => b.height - a.height || b.width - a.width);
  for (const [name, { width: w, height: h }] of order) {
    const [W, H] = [w / 2 + 2 * gutter, h / 2 + 2 * gutter];
    if (x + W > width) [x, y, tall] = [0, y + tall, 0];
    places.set(name, [x + gutter, y + gutter, w / 2, h / 2]);
    x += W;
    tall = Math.max(tall, H);
  }
  const height = Math.ceil((y + tall) / 16) * 16, pixels = new Uint8Array(width * height * 3);
  for (const [name, { data, width: w }] of maps) {
    const [left, top, a, b] = places.get(name);
    for (let j = -gutter; j < b + gutter; j++) for (let i = -gutter; i < a + gutter; i++) {
      const u = 2 * Math.min(a - 1, Math.max(0, i)), v = 2 * Math.min(b - 1, Math.max(0, j)), at = 4 * (v * w + u);
      for (let c = 0; c < 3; c++) {
        const mean = [0, 4, 4 * w, 4 * w + 4].reduce((sum, k) => sum + linear[data[at + k + c]], 0) / 4;
        pixels[3 * ((top + j) * width + left + i) + c] = Math.round(255 * srgb(mean));
      }
    }
  }
  return { width, height, places: Object.fromEntries(places), pixels };
}

// The colours and the pigment of one coat.
export function paint(rig) {
  const maps = new Map(), list = meshes(rig);
  for (const { o, m } of list) {
    if (m.map?.image.data) maps.set(mapName(o, m), m.map.image);
    else if (o.name.startsWith('Eyelid')) maps.set('Lid sheen', { data: new Uint8Array(64 * 64 * 4).fill(255), width: 64, height: 64 });
  }
  const { cat } = rig.stage, coat = coats[cat.coat], dye = (name) => rgb(rig.find(name).material.color);
  const fur = (c) => rgb(new T.Color().setRGB(...c.map((n) => n / 255), T.SRGBColorSpace));
  // The crown gathers the whole turn of the face in one point, which needs every smaller copy down to the last.
  const face = new Map([['Face', maps.get('Face')]]);
  maps.delete('Face');
  const sheet = sheetOf(maps);
  return {
    places: { ...sheet.places, Face: [0, 0, 0, 0] }, maps: [sheetOf(face, 0), sheet],
    colors: list.map(({ o, m }) => (o.name === 'Yawn' ? rgb(cat.mouth.material.color) : rgb(m.color))),
    dyes: [fur(coat.flank), fur(coat.crest), dye('HeelR'), dye('RearBootR')],
  };
}
