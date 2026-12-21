import * as T from 'three';
import {
  v,
  q,
  curve,
  mix,
  shade,
  paint,
  surface,
  mesh,
  ink,
  oval,
  line,
  torus,
  add,
  skin,
  tau,
  pi,
} from './shape.js';
import { fur, coatFlow, legFlow, tailFlow } from './fluff.js';
import { makeFace } from './kitten.js';
import { coats } from './coats.js';
import { pose, tailCount, tailLength, foreLength, upperLength } from './motion.js';

function spineCoat(u, t, colors) {
  const ang = Math.abs(2 * u - 1);
  let c = shade(colors.crest, colors.coat, curve(0.22, 0.68, ang));
  for (let j = 0; j < 3; j++) {
    const f = [0.42, 0.515, 0.45][j];
    const k = ang / f;
    const offset = 0.21 + 0.174 * j + 0.054 * k * k + (1 - j) * 0.028 * k;
    const w = 0.047 * (1 - curve(0.16, 1, k) ** 1.75);
    if (k < 1)
      c = shade(
        c,
        colors.stripe,
        colors.markings *
          (1 - curve(w - 0.005, w + 0.006, Math.abs(t - offset))) *
          0.96 *
          curve(1, 0.87, k),
      );
  }
  // The shoulder keeps its colour down to the top of the foreleg.
  const shoulder = 0.15 * Math.exp(-(((t - 0.75) / 0.12) ** 2));
  const white =
    curve(0.69, 0.73, ang + 0.21 * curve(0.37, 1, t) - shoulder) + curve(0.87, 0.91, t) * curve(0.41, 0.52, ang);
  return shade(c, colors.bib, Math.min(1, white) * curve(0.15, 0.425, t));
}

function neckCoat(u, t, colors) {
  // The back of the neck is visible once the chin settles on the paws.
  // Continue the ginger saddle there, leaving cream on the throat.
  const back = -Math.sin(tau * u);
  // Above the collar the saddle comes further round, below the ears.
  const above = curve(0.58, 0.66, t);
  const ruff = curve(0.127 - 0.4 * above, 0.57 - 0.42 * above, back) * curve(0.42, 0.656, t);
  return shade(colors.throat, shade(colors.coat, colors.nape, curve(0.5, 0.94, t)), ruff);
}

function hindCoat(u, t, colors) {
  const a = Math.abs((u - 0.5) * tau);
  const y = 2 * t - 1;
  let c = shade(colors.flank, colors.crest, curve(-0.94, 0.74, y));
  for (let k = 0; k < 2; k++) {
    const progress = curve(0.93, 2.48, a);
    const h = (k ? -0.155 : 0.19) + (0.315 - 0.062 * k) * progress;
    const b =
      (1 - curve(0.144 * progress ** 0.58, 0.144 * progress ** 0.58 + 0.026, Math.abs(y - h))) *
      curve(0.9, 1.05, a) *
      (1 - curve(2.28, 3.14, a));
    c = shade(c, colors.stripe, b * colors.markings);
  }
  return c;
}

function tailCoat(u, t, colors) {
  const [light, base, band, shadow, tip] = colors.tail;
  const a = curve(0.14, 0.82, Math.abs(u - 0.5) * 2);
  let c = shade(light, base, a);
  const z = t + 0.018 * Math.cos(tau * u + 0.64);
  for (const b of [0.24, 0.463, 0.68]) {
    c = shade(c, shade(band, shadow, a), colors.markings * (1 - curve(0.048, 0.054, Math.abs(z - b))));
  }
  const whiteTip = colors.id === 'ginger' || colors.id === 'grey';
  return shade(c, tip, whiteTip ? curve(0.846, 0.86, z) : curve(0.82, 1, z));
}

// The palm and forearm share one surface. Roll the last quarter over
// the toes and let the toe grooves fade out before the wrist bends.
const wristZ = upperLength + foreLength;
const palmZ = wristZ + 0.106;
function toes(x, forward) {
  const valley = Math.exp(-(((Math.abs(x) - 0.324) / 0.069) ** 2));
  return forward - 0.056 * valley * curve(0.43, 0.98, forward);
}
function forecoat(u, t) {
  const a = (u - 0.5) * tau;
  const along = Math.min(1, t / 0.75);
  const angle = Math.max(0, t - 0.75) * tau;
  const z = mix(-0.108, palmZ, along);
  const width =
    (0.185 - 0.047 * curve(0.29, 0.83, along) - 0.057 * curve(0.388, 0.0, along)) *
    Math.sqrt(1 - (1 - curve(0, 0.265, along)) ** 2);
  const pad = curve(wristZ - 0.107, palmZ, z);
  const x = Math.sin(a) * Math.cos(angle);
  const y = Math.cos(a) * Math.cos(angle);
  const forward = Math.sin(angle);
  const radius = mix(width, 0.189, pad);
  const height = mix(width, 0.151 - 0.014 * forward, pad);
  return [
    x * radius * (1 + 0.117 * forward),
    mix(y * height, Math.max(-0.1173, y * height), curve(wristZ - 0.13, wristZ, z)),
    z + 0.228 * toes(x, forward),
  ];
}

// The bind frame for each articulated chain runs along +Z. Nodes are
// converted to parent-relative TRS once per pose, ready for glTF playback.
export function createKitten(coat = 'ginger') {
  if (!Object.hasOwn(coats, coat)) throw new RangeError('Unknown coat ' + coat);
  const colors = coats[coat];
  const root = new T.Group();
  root.name = 'Mistle';
  const bones = [],
    inverse = [];
  function bone(name, parent, z = 0) {
    const b = add(parent || root, new T.Bone(), name);
    b.idIndex = bones.length;
    bones.push(b);
    inverse.push(new T.Matrix4().makeTranslation(0, 0, -z));
    b.ref = { id: b.idIndex, z };
    b.p = v();
    b.q = q();
    return b;
  }
  const hips = bone('Pelvis', null, -0.53);
  const lumbar = bone('Lumbar', hips, -0.18);
  const ribs = bone('Ribs', lumbar, 0.18);
  const chest = bone('Withers', ribs, 0.53);
  const neck = bone('Neck', chest);
  const head = bone('Head', neck);
  const ears = [bone('EarR', head), bone('EarL', head)];
  const bell = bone('Bell', neck);
  const legs = [];
  for (const s of [-1, 1]) {
    const suffix = s < 0 ? 'R' : 'L';
    const shoulder = bone('Shoulder' + suffix, chest);
    const elbow = bone('Elbow' + suffix, shoulder, upperLength);
    const wrist = bone('Wrist' + suffix, elbow, wristZ);
    const paw = bone('Forepaw' + suffix, wrist, palmZ);
    const haunch = bone('Haunch' + suffix, hips);
    const knee = bone('Stifle' + suffix, haunch);
    const hock = bone('Hock' + suffix, knee);
    const foot = bone('Hindpaw' + suffix, hock);
    legs.push({ s, suffix, shoulder, elbow, wrist, paw, haunch, knee, hock, foot });
  }
  const tail = [];
  for (let i = 0; i <= tailCount; i++) {
    tail.push(
      bone('Tail' + String(i).padStart(2, '0'), i ? tail[i - 1] : hips, (tailLength * i) / tailCount),
    );
  }
  const rig = new T.Skeleton(bones, inverse);
  const joint = { hips, lumbar, ribs, chest, neck, head, ears, bell, legs, tail };
  const skinChain = (name, m, chain, g) =>
    skin(
      root,
      rig,
      name,
      m,
      chain.map((o) => o.ref),
      g,
    );
  const spine = surface(
    72,
    70,
    (u, t) => {
      const a = (u - 0.5) * tau,
        d = 2 * t - 1;
      const k = Math.sqrt(Math.max(1e-9, 1 - Math.abs(d) ** 2.55));
      const r = 0.54 * k * (1 - 0.264 * curve(0.55, 0.845, t));
      // Taper just the top of the withers where it meets the nape.
      const taper = 0.042 * curve(0.625, 0.783, t) * curve(0.934, 0.793, t) * curve(0.44, 1, Math.cos(a));
      return [Math.sin(a) * r * (1 - 0.083 * d), Math.cos(a) * r * (1.01 - 0.06 * d) - taper, 1.023 * d];
    },
    true,
    true,
  );
  skinChain(
    'Coat',
    fur('Saddle', 1024, 768, (u, t) => spineCoat(u, t, colors), coatFlow),
    [hips, lumbar, ribs, chest],
    spine,
  );
  const hinds = fur('Flank', 768, 512, (u, t) => hindCoat(u, t, colors), legFlow);
  const stockings = fur(
    'Socks',
    512,
    512,
    (u, v) => {
      const t = v / 0.75;
      const a =
        curve(0.36, 0.45, t + 0.045 * Math.cos(tau * u)) +
        curve(0.47, 0.88, Math.cos(tau * u)) * curve(0.1, 0.29, t);
      return shade(shade(colors.coat, colors.sleeve, 0.3), colors.bib, Math.min(1, a));
    },
    legFlow,
  );
  const feet = ink(colors.feet);
  for (const { s, suffix, shoulder, elbow, wrist, paw, haunch, knee, hock, foot } of legs) {
    // The last arm joint and the elbow point down the same axis.
    // Start blending into the paw slightly above the anatomical wrist.
    skin(
      root,
      rig,
      'Sleeve' + suffix,
      stockings,
      [shoulder.ref, elbow.ref, { ...wrist.ref, z: wristZ - 0.154 }, paw.ref],
      surface(64, 76, forecoat, true, true),
    );
    const g = surface(
      64,
      40,
      (u, t) => {
        const a = (u - 0.5) * tau;
        const k = Math.sqrt(Math.max(0, 1 - (2 * t - 1) ** 2));
        // Keep the top of the thigh inside the back, so no step or crouch pushes it through the stripes.
        const y = 2 * t - 1;
        const hip = 1 - 0.6 * curve(-0.1, 1, y);
        const top = 0.52 * y - 0.1 * curve(0, 1, y);
        return [0.32 * hip * k * Math.sin(a), top, 0.517 * k * Math.cos(a) - 0.037 * y];
      },
      false,
      true,
    );
    mesh(haunch, 'Thigh' + suffix, g, hinds);
    oval(hock, 'Heel' + suffix, ink(colors.heel), [0, 0, 0.231], [0.159, 0.139, 0.291]);
    oval(
      foot,
      'RearBoot' + suffix,
      feet,
      [0, 0, 0],
      [0.181, 0.138, 0.228],
      (p) => {
        p.y = Math.max(-0.85, p.y);
        p.z = toes(p.x, p.z);
        p.x *= 1 + 0.13 * p.z;
      },
      56,
    );
  }
  const plume = surface(
    48,
    164,
    (u, t) => {
      const a = (u - 0.5) * tau;
      const r =
        (0.182 - 0.064 * curve(0.19, 0.996, t)) *
        (1 + 0.025 * Math.sin(t * pi)) *
        Math.sqrt(Math.max(0, 1 - (Math.max(0, t - 0.933) / 0.067) ** 2));
      return [r * Math.sin(a), r * Math.cos(a), t * tailLength];
    },
    true,
    true,
  );
  skinChain(
    'Plume',
    fur('Ringed tail', 384, 768, (u, t) => tailCoat(u, t, colors), tailFlow),
    tail,
    plume,
  );

  // Collar, fine dark edging, rolled lips and a brass sleigh bell.
  oval(
    neck,
    'Bib',
    fur('Ruff', 512, 256, (u, t) => neckCoat(u, t, colors), legFlow),
    [0, -0.082, 0],
    [0.451, 0.531, 0.451],
    (p) => {
      const beneathBand = 1 + 0.02 * curve(0.115, 0.257, p.y) * curve(0.5, 0.257, p.y);
      p.x *= beneathBand;
      p.z *= beneathBand;
      // The high rear of the neck supports the skull. Keep the
      // collar band and front bib untouched when the head turns.
      p.z -= 0.045 * curve(0.32, 0.535, p.y) * curve(0.892, 0.561, p.y) * curve(-0.05, -0.76, p.z);
      p.x *= 1 + 0.19 * curve(-0.25, -0.66, p.y);
    },
    72,
  );
  mesh(neck, 'Mint', new T.CylinderGeometry(0.453, 0.461, 0.115, 64, 1, true), ink(0x53d1ac, 0.73));
  const seam = ink(0x247269);
  const trim = ink(0x76dfc1);
  torus(neck, 'CollarLower', seam, [0, -0.057, 0], 0.46, 0.017).rotation.x = pi / 2;
  torus(neck, 'CollarUpper', trim, [0, 0.057, 0], 0.453, 0.012).rotation.x = pi / 2;
  const brass = ink(0xffcc5c, 0.55, 0.15);
  const gold = ink(0xffe791, 0.48, 0.25);
  const aperture = ink(0x48242a);
  torus(bell, 'Bail', gold, [0, 0, 0], 0.05, 0.013);
  oval(bell, 'BellBody', brass, [0, -0.163, 0], [0.123, 0.121, 0.123]);
  torus(bell, 'BellRim', gold, [0, -0.162, 0], 0.121, 0.008).rotation.x = pi / 2;
  oval(bell, 'Opening', aperture, [0, -0.185, 0.119], [0.027, 0.028, 0.009]);
  line(
    bell,
    'Split',
    aperture,
    [
      [0, -0.187, 0.121],
      [0, -0.231, 0.102],
      [0, -0.26, 0.074],
      [0, -0.28, 0.017],
    ],
    0.009,
  );
  const kitten = { root, rig, bones, joint, coat, ...makeFace(head, ears, colors) };
  kitten.seek = (f) => pose(kitten, f);
  kitten.seek(0);
  return kitten;
}
