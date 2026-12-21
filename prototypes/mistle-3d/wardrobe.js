import * as T from 'three';

// One set of bones and one animation clock. Only the paint varies. The
// material references stay alive so the gaze and studio shader keep working.
function surfaces(cat) {
  const materials = new Map();
  cat.root.traverse((o) => {
    if (o.isMesh && !materials.has(o.name)) materials.set(o.name, o.material);
  });
  return materials;
}

export function captureCoat(cat) {
  const paint = {};
  const seen = new Set();
  for (const [name, m] of surfaces(cat)) {
    if (
      seen.has(m) ||
      [
        'Nose',
        'Mint',
        'CollarUpper',
        'CollarLower',
        'Bail',
        'BellBody',
        'BellRim',
        'Split',
        'Opening',
      ].includes(name)
    )
      continue;
    seen.add(m);
    const image = m.map?.image;
    paint[name] = {
      color: m.color.toArray(),
      image: image && { width: image.width, height: image.height, data: image.data },
    };
  }
  return { coat: cat.coat, paint };
}

export function wardrobe(cat) {
  const targets = surfaces(cat);
  const initial = captureCoat(cat);
  const layers = new Map([[cat.coat, initial.paint]]);
  function add({ coat, paint }) {
    for (const name of Object.keys(initial.paint)) {
      if (!paint[name]) throw new Error('Missing ' + name + ' for ' + coat);
    }
    layers.set(coat, paint);
  }
  function wear(coat) {
    if (cat.coat === coat) return;
    const paint = layers.get(coat);
    if (!paint) throw new Error('Missing coat ' + coat);
    for (const [key, { image, color }] of Object.entries(paint)) {
      // Ear shells are separate meshes with identical, symmetric paint.
      const meshes =
        key === 'Inner' || key === 'Outer'
          ? cat.joint.ears.map((ear) => ear.getObjectByName(key).material)
          : [targets.get(key)];
      for (const m of meshes) {
        m.color.fromArray(color);
        if (image) {
          if (!m.map) {
            m.map = new T.DataTexture(image.data, image.width, image.height);
            m.map.colorSpace = T.SRGBColorSpace;
            m.map.magFilter = T.LinearFilter;
            m.map.minFilter = T.LinearMipmapLinearFilter;
            m.map.generateMipmaps = true;
            m.map.anisotropy = 4;
            m.needsUpdate = true;
          }
          m.map.image = image;
          m.map.needsUpdate = true;
        } else if (m.map) {
          m.map.dispose();
          m.map = null;
          m.needsUpdate = true;
        }
      }
    }
    cat.coat = coat;
  }
  return { add, wear, has: (coat) => layers.has(coat) };
}
