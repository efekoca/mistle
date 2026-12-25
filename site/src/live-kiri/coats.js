import {
  Color,
  DataTexture,
  LinearFilter,
  LinearMipmapLinearFilter,
  SRGBColorSpace,
  Vector2,
} from 'three';
import { captureCoat } from 'rig/wardrobe.js';

const MELT = 0.4;
// Mixing the square roots makes the change look even, from a light coat to a dark one too.
const MIX = [
  'vec3 pigment=mix(sqrt(texture2D(map,vMapUv).rgb),sqrt(texture2D(otherMap,vMapUv).rgb),melt);',
  'diffuseColor.rgb*=pigment*pigment;',
].join('\n');
const HIGHLIGHTS = 'min(a,vec3(.62))+.378*d/(d+.378)';
const TONES = { ginger: [0, 0], black: [1, 0], white: [0, 1], grey: [0.2, 0] };

const pixel = (color) => {
  const { r, g, b } = new Color().fromArray(color).convertLinearToSRGB();
  return { width: 1, height: 1, data: Uint8Array.from([r, g, b, 1], (x) => Math.round(x * 255)) };
};

const load = (map, { image, color }) => {
  const next = image ?? pixel(color);
  if (map.image.width !== next.width) map.dispose();
  map.image = next;
  map.needsUpdate = true;
};

const createMap = () => {
  const map = new DataTexture();
  map.colorSpace = SRGBColorSpace;
  map.magFilter = LinearFilter;
  map.minFilter = LinearMipmapLinearFilter;
  map.generateMipmaps = true;
  map.anisotropy = 4;
  load(map, { color: [1, 1, 1] });
  return map;
};

const patch = (shader, from, to) => {
  if (!shader.fragmentShader.includes(from)) throw new Error(`The shader no longer has ${from}`);
  shader.fragmentShader = shader.fragmentShader.replace(from, to);
};

const extend = (material, name, change) => {
  const compile = material.onBeforeCompile;
  const key = material.customProgramCacheKey();
  material.customProgramCacheKey = () => `${key} ${name}`;
  material.onBeforeCompile = (shader, renderer) => {
    compile.call(material, shader, renderer);
    change(shader);
  };
};

// Every surface carries two paints, and one uniform melts the coat from one into the other.
// Kiri keeps moving meanwhile, and there is only ever one cat to see.
export class Coats {
  surfaces = [];
  sewn = new Map();
  worn = null;
  side = 1;
  age = MELT;
  tones = [new Vector2(), new Vector2()];
  tone = { value: new Vector2() };
  melt = { value: 0 };

  constructor(cat) {
    const first = captureCoat(cat);
    const materials = new Map();
    cat.root.traverse(({ isMesh, name, material }) => {
      if (isMesh && !materials.has(material)) materials.set(material, name);
    });
    for (const [material, name] of materials) {
      if (first.paint[name]) this.doublePaint(material, name);
      this.shareTone(material);
    }
    this.add(first);
    this.wear(first);
  }

  get isMelting() {
    return this.age < MELT;
  }

  doublePaint(material, name) {
    const maps = [createMap(), createMap()];
    material.map = maps[0];
    material.color.set(0xffffff);
    this.surfaces.push({ name, maps });
    extend(material, 'two paints', (shader) => {
      Object.assign(shader.uniforms, { otherMap: { value: maps[1] }, melt: this.melt });
      shader.fragmentShader = `uniform sampler2D otherMap;\nuniform float melt;\n${shader.fragmentShader}`;
      patch(shader, '#include <map_fragment>', MIX);
    });
  }

  // The coat also colors the light on the collar and the nose. The highlights of the white coat
  // come in with the melt instead of all at once.
  shareTone(material) {
    extend(material, 'shared tone', (shader) => {
      if (!shader.uniforms.coatTone) return;
      shader.uniforms.coatTone = this.tone;
      patch(
        shader,
        `outgoingLight=${HIGHLIGHTS};`,
        `outgoingLight=mix(outgoingLight,${HIGHLIGHTS},coatTone.y);`,
      );
    });
  }

  add(cut) {
    if (cut.isRough && this.sewn.has(cut.coat)) return;
    this.sewn.set(cut.coat, cut);
  }

  wear(cut, isMelting = false) {
    this.worn = cut;
    this.side = 1 - this.side;
    for (const { name, maps } of this.surfaces) load(maps[this.side], cut.paint[name]);
    this.tones[this.side].fromArray(TONES[cut.coat]);
    this.age = isMelting ? 0 : MELT;
    this.tick(0);
  }

  tick(dt) {
    this.age = Math.min(MELT, this.age + dt);
    const x = this.age / MELT;
    const done = x * x * (3 - 2 * x);
    this.melt.value = this.side ? done : 1 - done;
    this.tone.value.lerpVectors(...this.tones, this.melt.value);
  }
}
