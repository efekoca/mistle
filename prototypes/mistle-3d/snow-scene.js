import * as T from 'three';
import { Powder } from './powder.js';
import { Meltwater } from './meltwater.js';
import { desktopReach, touchFrame, thawFrame, meltFrame, catchRotation } from './reach.js';
import { curve, mix, q, rad, tau, v } from './shape.js';

const inverseCatchRotation = catchRotation.clone().invert();
const thawTime = (f) => (f - thawFrame) / (meltFrame - thawFrame);
// In the landing orientation arms 3 and 4 touch first, then 5 and 2.
// The thin branches soften toward their own stem before the stem melts.
const delays = [0.31, 0.37, 0.2, 0, 0.048, 0.125];
function softenBranches(geometry) {
  const { position } = geometry.attributes;
  const offsets = () => new T.BufferAttribute(new Float32Array(position.count * 3), 3);
  const tips = delays.map(offsets);
  const stems = delays.map(offsets);
  const core = offsets();
  for (let i = 0; i < position.count; i++) {
    const x = position.getX(i),
      y = position.getY(i);
    const r = Math.hypot(x, y);
    const arm = (Math.round((Math.atan2(x, y) * 6) / tau) + 6) % 6;
    // The tip has a much thinner edge than the centre.
    position.setZ(i, position.getZ(i) * (1 - 0.66 * curve(0.28, 1, r)));
    const z = position.getZ(i);
    const angle = (arm * tau) / 6;
    const u = Math.sin(angle),
      w = Math.cos(angle);
    const along = u * x + w * y,
      across = w * x - u * y;
    // Never pull a corner shared by two arms out of the central hexagon.
    // Compress the stem in its own frame so long triangles don't invert.
    if (along < 0.19) {
      core.setXYZ(i, -x, -y, -z);
      continue;
    }
    const twig = Math.sign(across) * Math.max(0, Math.abs(across) - 0.077);
    const lateral = 0.085 * across + 0.62 * twig;
    const axial = 0.326 * (along - 0.19);
    const dx = -axial * u - lateral * w,
      dy = -axial * w + lateral * u;
    tips[arm].setXYZ(i, dx, dy, -0.31 * z);
    const base = 0.19 + 0.062 * (along - 0.19);
    const fx = u * base + 0.16 * w * across,
      fy = w * base - 0.16 * u * across;
    stems[arm].setXYZ(i, fx - x - dx, fy - y - dy, -0.26 * z);
    core.setXYZ(i, -fx, -fy, -0.43 * z);
  }
  geometry.computeVertexNormals();
  geometry.morphTargetsRelative = true;
  geometry.morphAttributes.position = [...tips, ...stems, core];
}

function thaw(ice, f) {
  // Slow down as the thick branches overlap in time, keeping the rate
  // of water release smooth. The last stems soften together.
  const u = T.MathUtils.clamp(thawTime(f), 0, 1);
  const t = u + 0.19 * u * (1 - u) * (1 - 3 * u);
  const weights = ice.morphTargetInfluences;
  for (const [i, delay] of delays.entries()) {
    weights[i] = curve(delay * 0.55, 0.55 + delay * 0.55, t);
    weights[i + delays.length] = curve(0.15 + 0.92 * delay, 0.74 + 0.36 * delay, t);
  }
  weights[delays.length * 2] = curve(0.795, 1, t);
}

// Integrate the closed, bevelled mesh once for each frame of the thaw.
// A lookup keeps the liquid in step with the ice even on backwards seeks.
function meltVolumes(ice, caughtRadius) {
  const samples = [];
  const a = v(),
    b = v(),
    c = v();
  for (let f = thawFrame; f <= meltFrame; f++) {
    thaw(ice, f);
    let volume = 0;
    for (let i = 0; i < ice.geometry.attributes.position.count; i += 3) {
      ice.getVertexPosition(i, a);
      ice.getVertexPosition(i + 1, b);
      ice.getVertexPosition(i + 2, c);
      volume += a.dot(b.cross(c));
    }
    samples.push((Math.abs(volume) * caughtRadius ** 3) / 6);
  }
  thaw(ice, 0);
  return (f) => {
    if (f <= thawFrame) return 0;
    if (f >= meltFrame) return samples[0];
    const n = Math.floor(f) - thawFrame;
    return samples[0] - mix(samples[n], samples[n + 1], f - Math.floor(f));
  };
}

// One six-fold crystal with bevelled edges. Build a single outline so
// the branches cast the same shadow on the paw as the central crystal.
function dendrite() {
  const outline = new T.Shape();
  const side = [
    [-0.173 * Math.tan(Math.PI / 6), 0.173],
    [-0.061, 0.2],
    [-0.061, 0.31],
    [-0.213, 0.46],
    [-0.196, 0.542],
    [-0.13, 0.523],
    [-0.06, 0.463],
    [-0.06, 0.573],
    [-0.259, 0.768],
    [-0.232, 0.85],
    [-0.176, 0.829],
    [-0.052, 0.718],
    [-0.049, 0.91],
    [0, 0.99],
  ];
  const branch = [
    ...side,
    ...side
      .slice(1, -1)
      .reverse()
      .map(([x, y]) => [-x, y]),
  ];
  for (let k = 0; k < 6; k++) {
    const a = (-k * tau) / 6;
    for (const [j, [x, y]] of branch.entries()) {
      const u = x * Math.cos(a) - y * Math.sin(a),
        w = x * Math.sin(a) + y * Math.cos(a);
      if (k === 0 && j === 0) outline.moveTo(u, w);
      else outline.lineTo(u, w);
    }
  }
  outline.closePath();
  const geometry = new T.ExtrudeGeometry(outline, {
    depth: 0.075,
    bevelEnabled: true,
    bevelSize: 0.012,
    bevelThickness: 0.036,
    bevelSegments: 1,
  });
  geometry.translate(0, 0, -0.0375);
  softenBranches(geometry);
  const ice = new T.Mesh(geometry, [
    new T.MeshBasicMaterial({ color: 0xffffff }),
    new T.MeshPhongMaterial({ color: 0x88acbf, emissive: 0x4a687d, specular: 0x586576, shininess: 24 }),
  ]);
  ice.name = 'Dendrite';
  ice.castShadow = true;
  // A soft ring of scattered light also separates ice from the white coat.
  const n = 96,
    pixels = new Uint8Array(n * n * 4);
  for (let j = 0; j < n; j++)
    for (let i = 0; i < n; i++) {
      const x = (2 * i + 1 - n) / n,
        y = (2 * j + 1 - n) / n,
        r = Math.hypot(x, y);
      const ring = Math.exp(-6 * r * r);
      pixels.set([22, 140, 238, Math.round(145 * ring * curve(1, 0.8, r))], 4 * (j * n + i));
    }
  const map = new T.DataTexture(pixels, n, n);
  map.colorSpace = T.SRGBColorSpace;
  map.magFilter = map.minFilter = T.LinearFilter;
  map.needsUpdate = true;
  const bloom = new T.Sprite(new T.SpriteMaterial({ map, depthWrite: false, transparent: true }));
  bloom.scale.set(4.64, 4.64, 1);
  ice.add(bloom);
  return { ice, bloom };
}

export class SnowScene {
  constructor(stage, { desktop = false } = {}) {
    this.layer = new T.Group();
    this.layer.name = 'Fresh snow';
    stage.scene.add(this.layer);
    // The desktop builds up its own snow cover from the live weather.
    if (!desktop) this.powder = new Powder(stage.cat);
    const { ice, bloom } = dendrite();
    this.desktop = desktop;
    this.radius = desktop ? 0.176 : 0.091;
    this.released = meltVolumes(ice, this.radius);
    this.water = new Meltwater(stage.cat, desktop);
    this.landingNormal = this.water.normal.clone().applyQuaternion(catchRotation);
    this.layer.add(ice);
    if (this.powder) this.layer.add(this.powder.mesh);
    this.layer.add(this.water);
    this.ice = ice;
    this.bloom = bloom;
    this.layer.visible = false;
  }
  update(c, state = {}) {
    this.layer.visible = true;
    this.powder?.update(c);
    const ice = this.ice;
    const f = c.actionFrame,
      touch = touchFrame;
    const reaching = c.mode === 'reach';
    const volume = reaching ? this.released(f) : 0;
    this.water.update(reaching ? f : 0, volume);
    ice.visible = reaching && f < meltFrame;
    if (!ice.visible) return;
    const airborne = curve(touch, touch - 40, f);
    const t = thawTime(f);
    const melting = curve(0, 1, t);
    const scale = curve(0, c.origin ? 6 : 18, f);
    thaw(ice, f);
    const flutter = airborne * (c.reduced ? 0.18 : 1);
    const turn = 0.23 + flutter * (0.5 * Math.sin(f * 0.051) + 0.28 * Math.sin(f * 0.089));
    ice.position.copy(c.crystal);
    ice.quaternion.copy(
      q(
        -rad * (state.wide ? mix(8, 1.5, airborne) : 8) -
          0.44 * (1 - airborne) +
          0.31 * flutter * Math.sin(f * 0.049),
        -63 * rad + 0.33 * flutter * Math.sin(f * 0.071),
        turn,
      ),
    );
    // Tip into the landing. The low edge catches first and the lifted
    // side rolls down into the fur before the branches start to soften.
    const settle = curve(touch, touch + 13, f);
    if (f > touch - 26) {
      const tilt = 0.244 * curve(touch - 26, touch, f) + 0.46 * settle + 0.22 * melting;
      const normal = v(0, 0, 1).applyQuaternion(ice.quaternion);
      const flat = q().setFromUnitVectors(normal, this.landingNormal);
      const roll = this.desktop ? mix(0.44, 1, curve(0.29, 0.74, t)) : 1;
      ice.quaternion.premultiply(q().slerp(flat, tilt * roll));
    }
    // The lowest branches land on the rounded sides of the toe, below
    // its centre. Ease down to their measured contact height on approach.
    const tip = this.desktop
      ? curve(touch - 57, touch - 4, f) * mix(desktopReach.tip, 0.044, curve(touch - 19, touch, f))
      : 0;
    if (f >= touch) {
      const { paw, contact, drop } = this.water;
      // Follow the arc of the supporting edge as the upper side lowers.
      const sink = 0.73 * settle + 0.105 * settle * (1 - settle) + 0.27 * melting;
      ice.position.lerp(contact.clone().applyMatrix4(paw.matrixWorld), sink);
      ice.position.y += tip * (1 - 0.6 * melting);
      // The remaining ice settles into the water. Riding on the top of
      // a growing bead would lift the last branches back off the paw.
      if (drop.visible) {
        const immersion = mix(0.9, 0.5, curve(0.77, 1, t));
        const surface = v(0, drop.scale.y * immersion, 0)
          .applyQuaternion(drop.quaternion)
          .add(drop.position)
          .applyMatrix4(paw.matrixWorld);
        ice.position.lerp(surface, curve(0.34, 0.69, t));
      }
      ice.quaternion.premultiply(paw.getWorldQuaternion(q()).multiply(inverseCatchRotation));
    } else {
      ice.position.y += tip;
    }
    ice.scale.setScalar(scale * mix(this.radius, this.desktop ? 0.182 : 0.108, airborne));
    // In the air the backlit ice is white. On the paw the last wet
    // facets pick up the same cool skylight as the surrounding water.
    const wet = curve(0.48, 0.95, t);
    ice.material[0].color.setRGB(
      1 - 0.2 * melting - 0.37 * wet,
      1 - 0.09 * melting - 0.31 * wet,
      1 - 0.025 * melting - 0.2 * wet,
    );
    this.bloom.material.opacity = (state.day ? 0.68 : this.desktop ? 0.66 : 0.48) * (1 - 0.87 * settle) * (1 - melting);
  }
}
