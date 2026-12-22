import * as T from 'three';
import { crystalOffset, touchFrame, thawFrame, meltFrame, soakFrame } from './reach.js';
import { curve, q, v } from './shape.js';

// The end of the sleeve is bound entirely to the paw. Reuse its triangles
// in bind space so moisture follows the toe grooves even in profile.
function dampFur(geometry, center) {
  const material = new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    polygonOffset: true,
    polygonOffsetFactor: -1,
    polygonOffsetUnits: -1,
    uniforms: {
      center: { value: center },
      trail: { value: v() },
      shade: { value: 0 },
      spread: { value: 0 },
      moisture: { value: 0 },
    },
    vertexShader: `
      uniform vec3 center;
      varying vec3 delta;
      void main() {
        delta = position - center;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.);
      }`,
    fragmentShader: `
      uniform float moisture, spread, shade;
      uniform vec3 trail;
      varying vec3 delta;
      void main() {
        // Darken the fur under the ice before the first water appears.
        // Fibres stay wet all the way from first contact to the meniscus.
        float shadow = shade * (1. - smoothstep(.014, .103, length(delta)));
        float t = clamp(dot(delta,trail) / max(dot(trail,trail), .000001), 0., 1.);
        vec3 p = (delta - t * trail) / spread;
        float r = length(p * vec3(1.18, .97, .92));
        float across = delta.x + .16 * delta.z * p.x;
        float band = fwidth(across);
        if (r >= 1. && shadow <= 0.) discard;
        float hair = sin(636.*across + 1.75 * sin(179.*across)) * sin(321.*across + 17.*delta.z);
        hair *= 1. - smoothstep(.0009, .0038, band);
        float stain = 1. - smoothstep(.09, .97, r + .106 * hair);
        float wet = moisture * stain * (.83 + .15*t + .13*hair);
        gl_FragColor = vec4(.009, .022, .049, shadow + wet * (1. - shadow));
        #include <colorspace_fragment>
      }`,
  });
  const mesh = new T.Mesh(geometry, material);
  mesh.name = 'Damp fur';
  return mesh;
}

// A shallow, slightly uneven meniscus. The reflected sky stays in world
// space as the paw rotates. The underlying coat shows through the centre.
function bead() {
  const material = new T.ShaderMaterial({
    transparent: true,
    depthWrite: false,
    uniforms: { shine: { value: 0 }, radii: { value: v() } },
    vertexShader: `
      varying vec3 viewNormal;
      varying float cap;
      uniform vec3 radii;
      void main() {
        // Bend the contact line down around the curved toe as it spreads.
        vec3 p = position;
        cap = p.y;
        vec2 d = p.xz * radii.xz;
        vec2 slope = vec2(4.7, 3.1) * d;
        p.y -= .5 * dot(d, slope) / radii.y;
        vec3 n = normal;
        n.xz += slope * n.y * radii.xz / radii.y;
        viewNormal = normalMatrix * n;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(p, 1.);
      }`,
    fragmentShader: `
      uniform float shine;
      varying vec3 viewNormal;
      varying float cap;
      void main() {
        vec3 n = normalize(viewNormal);
        vec3 r = reflect(vec3(0.,0.,-1.), n);
        float sky = smoothstep(-.16, .48, dot(r, viewMatrix[1].xyz));
        float edge = pow(1. - max(0.,n.z), 2.);
        vec3 key = mat3(viewMatrix) * normalize(vec3(-.71,1.,.22));
        // A sharp reflection can move across a whole desktop pixel in a
        // single frame. Spread its energy over the projected normal range.
        vec3 dx = dFdx(n), dy = dFdy(n);
        float width = .064 + min(.34, .5 * (dot(dx,dx) + dot(dy,dy)));
        float highlight = smoothstep(1. - width, 1., dot(key,r)) * .064 / width;
        vec3 water = mix(vec3(.86,.88,.89),vec3(.12,.24,.355),sky);
        water = mix(water, vec3(.82,.94,1.), edge);
        water = mix(water, vec3(1.), highlight);
        float opacity = .16 + .23 * sky + .27 * edge + .74 * highlight;
        float contact = smoothstep(0., .32, cap);
        gl_FragColor = vec4(water, min(.85,opacity) * shine * contact);
        #include <colorspace_fragment>
      }`,
  });
  const geometry = new T.SphereGeometry(1, 40, 16, 0, Math.PI * 2, 0, Math.PI / 2);
  const pos = geometry.attributes.position;
  for (let i = 0; i < pos.count; i++) {
    const x = pos.getX(i),
      y = pos.getY(i),
      z = pos.getZ(i);
    const a = Math.atan2(z, x);
    const uneven = 1 + (1 - y * y) * (0.082 * Math.sin(3 * a) + 0.052 * Math.cos(5 * a));
    pos.setXYZ(i, x * uneven, y, z * uneven + 0.12 * y * y);
  }
  geometry.computeVertexNormals();
  const mesh = new T.Mesh(geometry, material);
  mesh.name = 'Meltwater';
  mesh.renderOrder = 2;
  return mesh;
}

export class Meltwater extends T.Group {
  constructor(cat, desktop = false) {
    super();
    this.desktop = desktop;
    const { paw, suffix } = cat.joint.legs.find((leg) => leg.s < 0);
    this.paw = paw;
    this.matrixAutoUpdate = false;
    this.visible = false;
    const center = crystalOffset.clone();
    center.z += paw.ref.z;
    this.patch = dampFur(cat.root.getObjectByName('Sleeve' + suffix).geometry, center);
    // A second view of the same triangles stays in bind coordinates.
    // A seek can therefore resolve the contact without the previous pose.
    this.toe = new T.Mesh(this.patch.geometry, this.patch.material);
    this.ray = new T.Raycaster(center.clone(), v(0, -1, 0));
    const hit = this.ray.intersectObject(this.toe, false)[0];
    if (!hit) throw Error('Meltwater missed the front paw');
    center.copy(hit.point);
    this.patch.position.z = -paw.ref.z;
    this.contact = center.clone().add(this.patch.position);
    this.normal = hit.normal.normalize();
    this.drop = bead();
    this.add(this.patch, this.drop);
  }

  update(f, volume) {
    this.visible = f > touchFrame - 7 && f < soakFrame + 24;
    if (!this.visible) return;
    this.matrix.copy(this.paw.matrixWorld);
    this.matrixWorldNeedsUpdate = true;

    // Some water wicks into the coat immediately. As the ice softens,
    // gravity draws the remaining film a little way down the curved toe.
    const wick = curve(thawFrame + 0.4 * (meltFrame - thawFrame), soakFrame, f);
    const spread = Math.cbrt(volume);
    const damp = this.patch.material.uniforms;
    damp.shade.value = 0.2 * curve(touchFrame - 7, touchFrame + 7, f) * (1 - curve(thawFrame, meltFrame, f));
    damp.spread.value = 0.012 + spread * (1.12 + 0.58 * wick);
    damp.moisture.value =
      0.42 * curve(thawFrame, meltFrame - 19, f) * (1 - curve(meltFrame + 12, soakFrame + 24, f));

    // The crystal pins the water until the last few branches soften.
    // Resolve the downhill displacement on the real toe, including its
    // changing normal, so the cap cannot hover when the wrist folds.
    const trail = damp.trail.value;
    trail
      .set(0, -1, 0)
      .applyQuaternion(this.paw.getWorldQuaternion(q()).invert())
      .projectOnPlane(this.normal);
    const slide = curve(meltFrame - 14, meltFrame + 22, f);
    const distance = this.desktop ? 0.025 : 0.046;
    trail.multiplyScalar((distance * slide) / Math.sqrt(trail.lengthSq() + 0.065 ** 2));

    // Constrain the exposed half-ellipsoid to the water released so far.
    const drop = this.drop;
    const remaining = 1 - curve(meltFrame - 4, soakFrame, f);
    // A fractional seek can round the last trace of water to zero.
    drop.visible = remaining > 0 && volume > 0;
    if (!drop.visible) return;
    // The damp patch keeps spreading, but the exposed water recedes.
    // Lose footprint area and height together so the glint never grows
    // into a wide lens as the toe rolls down.
    const radius = spread * (this.desktop ? 0.665 + 0.047 * wick : 0.7 + 0.092 * wick) * Math.sqrt(remaining);
    const retained = this.desktop ? 0.55 - 0.16 * wick : 0.7;
    const free = volume * retained * remaining ** 2;
    const length = radius * (1.16 + 0.23 * wick);
    const height = free / ((2 / 3) * Math.PI * radius * length);
    this.ray.ray.origin.copy(damp.center.value).add(trail);
    this.ray.ray.origin.y = 0.3;
    const { point, normal } = this.ray.intersectObject(this.toe, false)[0];
    normal.normalize();
    drop.position
      .copy(point)
      .add(this.patch.position)
      .addScaledVector(normal, -0.001 - 0.002 * wick);
    drop.quaternion.setFromUnitVectors(v(0, 1, 0), normal);
    drop.scale.set(radius, Math.max(0.0001, height), length);
    drop.material.uniforms.radii.value.copy(drop.scale);
    drop.material.uniforms.shine.value = this.desktop
      ? curve(0.002, 0.031, height) * (1.04 - 0.26 * wick)
      : curve(0.005, 0.016, height);
  }
}
