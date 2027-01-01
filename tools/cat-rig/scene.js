import * as T from 'three';
import { rigOverlay } from './rig-overlay.js';
import { softLight } from './lighting.js';
import { add, v, rad } from './shape.js';
import { createKitten } from './model.js';

export function createStage(canvas, coat = 'ginger') {
  const scene = new T.Scene();
  const renderer = new T.WebGLRenderer({
    antialias: true,
    alpha: true,
    canvas,
    powerPreference: 'low-power',
    preserveDrawingBuffer: true,
  });
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = T.PCFSoftShadowMap;
  renderer.setClearColor(0, 0);
  const camera = new T.OrthographicCamera(-2.4, 2.4, 1.45, -1.45, 0.05, 40);
  const cat = createKitten(coat);
  scene.add(cat.root);
  const light = softLight(cat);
  const dome = add(scene, new T.HemisphereLight(0xfffaff, 0xe3f1ff, 1.47), 'Dome', 0, 1, 0);
  const key = add(scene, new T.DirectionalLight(0xfff3dc, 2.14), 'Silk', -3.37, 4.8, 0.34);
  key.castShadow = true;
  const keyPosition = key.position.clone();
  scene.add(key.target);
  key.shadow.mapSize.set(1536, 1536);
  Object.assign(key.shadow.camera, { left: -2.6, right: 2.6, top: 3.4, bottom: -2.6, far: 13 });
  key.shadow.normalBias = 0.014;
  key.shadow.bias = -0.00024;
  add(scene, new T.DirectionalLight(0xffebc9, 3.18), 'Rim', 2.4, 3, -3.5);
  add(scene, new T.DirectionalLight(0xb8ddff, 0.75), 'Sky', -3, 1, -2);
  add(scene, new T.DirectionalLight(0xfff7ef, 0.92), 'Bounce', -0.95, -1.6, 3.55);
  const fills = scene.children.filter((o) => o.isDirectionalLight && o !== key).map((o) => [o, o.position.clone()]);
  const shadowTex = document.createElement('canvas');
  shadowTex.width = shadowTex.height = 128;
  const context = shadowTex.getContext('2d');
  const grad = context.createRadialGradient(64, 64, 0, 64, 64, 64);
  for (let i = 0; i <= 24; i++)
    grad.addColorStop(i / 24, 'rgba(0,0,0,' + Math.exp(-5 * (i / 24) ** 2) * 0.998 + ')');
  context.fillStyle = grad;
  context.fillRect(0, 0, 128, 128);
  const shadow = new T.CanvasTexture(shadowTex);
  const shade = new T.Group();
  scene.add(shade);
  const contact = [];
  let touch = 1;
  function pad(anchor, w, d, opacity, h = 0) {
    let weight = 1;
    const g = new T.PlaneGeometry(w, d);
    const m = new T.MeshBasicMaterial({
      map: shadow,
      color: 0x172136,
      transparent: true,
      depthWrite: false,
      opacity,
    });
    const blob = add(shade, new T.Mesh(g, m), 'Contact');
    blob.rotation.x = -Math.PI / 2;
    contact.push(() => {
      if (!blob.visible) return;
      blob.position.set(anchor.p.x, 0.001, anchor.p.z);
      m.opacity = opacity * weight * touch * Math.min(1, Math.exp(-2.65 * (anchor.p.y - h)));
    });
    return (value) => {
      weight = blob.userData.weight = value;
      blob.visible = weight > 0;
    };
  }
  const { legs, tail, hips, chest } = cat.joint;
  pad(hips, 3.55, 3.86, 0.42, 0.74);
  pad(chest, 2.79, 3.23, 0.46, 0.63);
  for (const l of legs) {
    pad(l.paw, 0.87, 1.19, 0.47, 0.131);
    pad(l.foot, 1, 1.1, 0.54, 0.14);
    pad(l.haunch, 1.5, 1.95, 0.41, 0.55);
  }
  for (let i = 0; i < tail.length; i += 2) pad(tail[i], 0.97, 0.94, 0.27, 0.19);
  const helper = rigOverlay(cat.bones);
  scene.add(helper);
  function render(f, options) {
    cat.seek(f);
    display(options);
  }
  function display({
    followLight = false,
    lightSide = 1,
    az = -63,
    el = 6,
    height = 2.9,
    focus = 1.06,
    x = -0.082,
    z = -0.17,
    roll = 0,
    ground = 1,
  } = {}) {
    const view = v(Math.sin(az * rad) * Math.cos(el * rad), Math.sin(el * rad), Math.cos(az * rad) * Math.cos(el * rad));
    // The desktop turns this picture by the roll. Turn the lights back, so they stay above on screen.
    const lit = (direction) => direction.applyAxisAngle(view, -roll * rad);
    // Keep the shadow frustum over the moving cat, without rotating the sun.
    const { hips, chest } = cat.joint;
    key.target.position.set(0, 0, 0);
    if (followLight) key.target.position.set((hips.p.x + chest.p.x) / 2, 0, (hips.p.z + chest.p.z) / 2);
    // At a desktop facing swap, ease both sets of captured lights to
    // the same central direction so neither cheek flashes brighter.
    key.position.copy(keyPosition);
    key.position.x *= lightSide;
    key.position.z += 1.95 * (1 - lightSide);
    lit(key.position).add(key.target.position);
    for (const [fill, position] of fills) {
      fill.position.copy(position).x *= lightSide;
      lit(fill.position);
    }
    light(lit(dome.position.set(0, 1, 0)), lit(v(-0.705, 0.523, 0.473)));
    helper.sync();
    touch = ground;
    for (const fn of contact) fn();
    const ratio = canvas.width / canvas.height;
    Object.assign(camera, {
      left: (-height * ratio) / 2,
      right: (height * ratio) / 2,
      top: height / 2,
      bottom: -height / 2,
    });
    camera.updateProjectionMatrix();
    const target = v(x, focus, z);
    camera.position.copy(view).multiplyScalar(12).add(target);
    camera.lookAt(target);
    renderer.render(scene, camera);
  }
  function size(w, h) {
    renderer.setSize(w, h, false);
  }
  return { render, display, cat, size, camera, renderer, scene, helper, shade, contactShadow: pad };
}
