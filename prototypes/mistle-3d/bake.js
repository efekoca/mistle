import * as T from 'three';
import { GLTFExporter } from 'three/addons/exporters/GLTFExporter.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { createKitten } from './model.js';
import { fps } from './motion.js';
import { clips, snowOpacity } from './clips.js';
import { createSnowball, setSnowball } from './play.js';

function record(cat, snow, { name, frames, seek }) {
  const tracks = [],
    times = [],
    channels = [];
  const add = (obj, key, Type) => channels.push({ obj, key, Type, values: [] });
  for (const b of cat.bones) {
    add(b, 'position', T.VectorKeyframeTrack);
    add(b, 'quaternion', T.QuaternionKeyframeTrack);
  }
  for (const eye of cat.eyes.flat()) {
    add(eye, 'morphTargetInfluences', T.NumberKeyframeTrack);
    add(eye, 'position', T.VectorKeyframeTrack);
  }
  add(cat.mouth, 'morphTargetInfluences', T.NumberKeyframeTrack);
  for (const whisker of cat.whiskers.flat()) add(whisker, 'quaternion', T.QuaternionKeyframeTrack);
  if (snow) {
    add(snow, 'position', T.VectorKeyframeTrack);
    add(snow, 'quaternion', T.QuaternionKeyframeTrack);
    add(snow, 'scale', T.VectorKeyframeTrack);
  }
  for (let i = 0; i <= frames; i++) {
    seek(i);
    times.push(i / fps);
    for (const { obj, key, values } of channels) {
      let a = Array.from(obj[key]);
      if (
        key === 'quaternion' &&
        values.length &&
        a.reduce((sum, v, j) => sum + v * values[values.length - 4 + j], 0) < 0
      )
        a = a.map((x) => -x);
      values.push(...a);
    }
  }
  for (const { obj, key, Type, values } of channels) {
    tracks.push(new Type(obj.name + '.' + key, times, values).optimize());
  }
  return new T.AnimationClip(name, frames / fps, tracks);
}

function validate(cat, snow, imported, animation, { name, frames, seek }) {
  const mixer = new T.AnimationMixer(imported);
  mixer.clipAction(animation).play();
  const prop = snow && imported.getObjectByName(snow.name);
  let error = 0;
  const target = new T.Vector3(),
    source = new T.Vector3();
  const pairs = cat.bones.map((b) => [b, imported.getObjectByName(b.name)]);
  const meshes = [];
  cat.root.traverse((m) => {
    if (m.isSkinnedMesh) meshes.push([m, imported.getObjectByName(m.name)]);
  });
  const rotations = [...pairs, ...cat.whiskers.flat().map((w) => [w, imported.getObjectByName(w.name)])];
  const qa = new T.Quaternion(),
    qb = new T.Quaternion();
  const expressions = [...cat.eyes.flat(), cat.mouth].map((o) => [o, imported.getObjectByName(o.name)]);
  for (let i = 0; i < frames; i++) {
    seek(i);
    mixer.setTime(i / fps);
    imported.updateMatrixWorld(true);
    if (snow) {
      error = Math.max(
        error,
        snow.position.distanceTo(prop.position),
        snow.scale.distanceTo(prop.scale),
        qa.copy(snow.quaternion).normalize().angleTo(qb.copy(prop.quaternion).normalize()),
      );
    }
    for (const [a, b] of pairs) {
      error = Math.max(error, a.getWorldPosition(source).distanceTo(b.getWorldPosition(target)));
    }
    // Ear and whisker pivots can be stationary even if an entire
    // rotation track is missing. Compare rotations as well as origins.
    for (const [a, b] of rotations) {
      error = Math.max(error, qa.copy(a.quaternion).normalize().angleTo(qb.copy(b.quaternion).normalize()));
    }
    for (const [a, b] of expressions) {
      error = Math.max(error, a.position.distanceTo(b.position));
      for (let k = 0; k < a.morphTargetInfluences.length; k++)
        error = Math.max(error, Math.abs(a.morphTargetInfluences[k] - b.morphTargetInfluences[k]));
    }
    for (const [a, b] of meshes) {
      for (let j = 0; j < 9; j++) {
        const k = Math.floor((a.geometry.attributes.position.count * (j + 0.5)) / 9);
        error = Math.max(error, a.getVertexPosition(k, source).distanceTo(b.getVertexPosition(k, target)));
      }
    }
  }
  console.log(
    'GLB ' +
      name +
      ' · ' +
      pairs.length +
      ' joints, ' +
      meshes.length +
      ' skins, ' +
      frames +
      ' frames. Maximum sample error ' +
      error,
  );
  if (!(error < 0.0001)) throw new Error('Animation differs after export');
  mixer.stopAllAction();
}

export async function bake(coat = 'ginger', winter = false) {
  const cat = createKitten(coat);
  const ball = winter && createSnowball();
  const snow = ball && ball.children[0].clone();
  if (snow) cat.root.add(snow);
  const actions = (winter ? Object.keys(clips) : ['rest']).map((id) => {
    const { frames, pose } = clips[id];
    return {
      name: winter ? id : 'Mistle',
      frames,
      seek(f) {
        pose(cat, f);
        if (!snow) return;
        setSnowball(ball, id === 'play' ? f : 0);
        // glTF core supports transform tracks but no visibility track.
        // Park the inactive ball at the origin so it doesn't affect framing.
        const amount = id === 'play' ? snowOpacity(ball) : 0;
        if (amount > 0) snow.position.copy(ball.position);
        else snow.position.set(0, 0, 0);
        snow.scale.setScalar(amount);
        snow.quaternion.copy(ball.children[0].quaternion);
      },
    };
  });
  const animations = actions.map((action) => record(cat, snow, action));
  actions[0].seek(0);
  const binary = await new GLTFExporter().parseAsync(cat.root, { binary: true, trs: true, animations });
  const gltf = await new GLTFLoader().parseAsync(binary, '');
  if (gltf.animations.length !== animations.length) throw new Error('Lost a clip');
  actions.forEach((action, i) => validate(cat, snow, gltf.scene, gltf.animations[i], action));
  const bytes = new Uint8Array(binary);
  const blocks = [];
  for (let i = 0; i < bytes.length; i += 24576)
    blocks.push(btoa(String.fromCharCode(...bytes.subarray(i, i + 24576))));
  return blocks.join('');
}
