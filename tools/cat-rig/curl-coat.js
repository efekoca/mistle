import { Matrix4, Vector3 } from 'three';
import { curve, mix, pi, surface, tau } from './shape.js';

// Cross-sections through a single pelt, from the rump to the
// shoulders. Give the folded leg room at the side of the pelvis and
// let the lower flank broaden where the kitten rests on the ground.
function pelt(u, t, turn) {
  const angle = tau * (u - 0.5);
  const depth = mix(2 * t - 1, -Math.cos(t * pi), 0.54);
  // Turn the rear of the grid with the pelvis before shaping each
  // section so the saddle ends above the tail.
  const yaw = 0.445 * turn * curve(0.42, -0.78, depth);
  const ring = Math.sqrt(Math.max(0, 1 - depth * depth));
  const right = Math.sin(angle) * ring,
    up = Math.cos(angle) * ring;
  const across = right * Math.cos(yaw) + depth * Math.sin(yaw);
  const d = depth * Math.cos(yaw) - right * Math.sin(yaw);
  const section = Math.max(1e-8, Math.hypot(across, up));
  const side = across / section,
    top = up / section;
  const z = mix(-1.053 - 0.043 * turn, 0.935 - 0.088 * turn, (d + 1) * 0.5);
  const r = Math.sqrt(Math.max(0, 1 - Math.abs(d) ** 2.92));
  const flank = Math.exp(-(((z + 0.45) / 0.5) ** 2));
  const tuck = Math.exp(-(((z + 0.304) / 0.31) ** 2 + ((top + 0.172) / 0.687) ** 2));
  const center =
    turn *
    (0.174 - 0.167 * z * z - 0.22 * curve(0.09, 0.89, z) - 0.148 * flank + 0.048 * curve(-0.47, -1.04, z));
  const knee = Math.exp(-(((z + 0.28) / 0.339) ** 2 + ((top + 0.42) / 0.514) ** 2));
  const bend = Math.exp(
    -(((z - 0.065 + 0.24 * (top + 0.12) ** 2) / 0.106) ** 2 + ((top + 0.28) / 0.59) ** 2),
  );
  const width =
    0.489 + 0.103 * flank - 0.124 * curve(0.242, 0.94, z) + 0.065 * tuck + 0.042 * knee - 0.03 * bend;
  const x = center + side * r * width * (1 - 0.1 * top * r);
  const mid = 0.502 + 0.055 * curve(-0.56, 0.05, z) - 0.039 * curve(0.33, 0.97, z);
  const spread = 1 + 0.331 * r * curve(0.22, -0.34, top) * (1 - top * top);
  const h =
    mid -
    0.036 +
    0.036 * curve(-0.32, 0.79, top) * flank +
    0.015 * turn * curve(-0.17, 0.31, z) * curve(0.89, 0.37, z);
  const y = mid + h * r * top * spread - 0.047 * knee * r;
  const cushion = 0.149 * r ** 3 * Math.min(0, top) ** 2 * curve(-0.24, -0.767, z);
  return [x, y, z + 0.014 * top * r * flank - cushion];
}

// Reuse both fur maps so wardrobe changes work on the whole pelt.
// The moving tail casts a soft contact shadow on the near flank.
function flankPaint(main, thighs, tail) {
  const weight = { value: 0 };
  const compile = main.onBeforeCompile,
    key = main.customProgramCacheKey();
  main.customProgramCacheKey = () => key + '-fold';
  main.onBeforeCompile = (shader, renderer) => {
    compile.call(main, shader, renderer);
    shader.uniforms.flankMap = { value: thighs[0].material.map };
    shader.uniforms.haunch = { value: thighs.map((mesh) => mesh.matrixWorld) };
    shader.uniforms.tailArc = { value: [3, 6, 9, 12, 15].map((i) => tail[i].p) };
    shader.uniforms.fold = weight;
    // While the garden hands off from the seated rig, project the
    // markings in the leg's own coordinates across the moving join.
    shader.vertexShader =
      'uniform mat4 haunch[2]; uniform float fold; varying vec3 legPoint;\n' +
      shader.vertexShader.replace(
        '#include <project_vertex>',
        `
        #include <project_vertex>
        if (fold > 0. && fold < 1.) {
          mat4 leg = uv.x < .5 ? haunch[0] : haunch[1];
          legPoint = (inverse(leg)*modelMatrix*vec4(transformed,1.)).xyz;
        }
      `,
      );
    shader.fragmentShader =
      'varying vec3 legPoint;uniform vec3 tailArc[5];uniform sampler2D flankMap;uniform float fold;\n' +
      shader.fragmentShader
        .replace(
          '#include <map_fragment>',
          `
    #include <map_fragment>
    if(fold>0.) {
      float a=abs(vMapUv.x-.5)*2.;
      float t=vMapUv.y;
      float back=1.-smoothstep(.394,.547,t);
      vec2 uvBack=vec2(.5+(vMapUv.x-.5)*(1.+.42*back*fold),t);
      vec3 spine=texture2D(map,uvBack).rgb;
      diffuseColor.rgb=mix(diffuseColor.rgb,spine,back*(1.-smoothstep(.48,.59,a)));
      float weight=smoothstep(.279,.361,a)*(1.-smoothstep(.681,.82,a))*back*smoothstep(.024,.146,t);
      vec2 uvHip=vec2(.5-clamp(.588-.923*t,0.,.499),clamp(.563+1.57*(.53-a)+.188*(t-.18),.04,.98));
      float coverage=fold*weight;
      if (fold<1.) {
        vec3 p=legPoint/vec3(.32,.52,.517);
        p.z+=.037*p.y/.517;
        float radius=length(p);
        vec2 legUV=vec2(.5-atan(max(abs(p.x),.00001),p.z)/6.2831853,.5+.5*p.y/max(radius,.001));
        float matchLeg=1.-smoothstep(.50,.95,fold);
        float nearLeg=(1.-smoothstep(1.05,1.42,radius))*smoothstep(.16,.31,a);
        uvHip=mix(uvHip,legUV,matchLeg);
        coverage=mix(coverage,max(weight,nearLeg),smoothstep(0.,.21,fold)*matchLeg);
      }
      vec3 ink=texture2D(flankMap,uvHip).rgb;
      diffuseColor.rgb=mix(diffuseColor.rgb, ink,coverage);
      vec3 rump=texture2D(flankMap,vec2(.5,.578)).rgb;
      diffuseColor.rgb=mix(diffuseColor.rgb,rump,fold*(1.-smoothstep(.0,.155,t)));
    }
  `,
        )
        .replace(
          '#include <opaque_fragment>',
          `
    if (fold > 0.) {
      float nearest=1.;
      for (int i=0; i<4; i++) {
        vec3 toFur=pointWorld-tailArc[i];
        vec3 link=tailArc[i+1]-tailArc[i];
        vec3 gap=toFur-link*clamp(dot(toFur,link)/dot(link,link),0.,1.);
        nearest=min(nearest,dot(gap,gap));
      }
      float occlusion=1.-smoothstep(.018,.145,nearest);
      outgoingLight*=1.-fold*.35*occlusion*smoothstep(.03,.31,distance(pointWorld,tailArc[0]));
    }
    #include <opaque_fragment>
  `,
        );
  };
  return weight;
}

// Sculpt the pose in model space, then undo the spine's weights at
// each ring once. Three applies the ordinary bone transforms afterwards,
// so the same vertices, stripes and snow seeds follow every breath.
function corrective(coat, turn) {
  const { skinIndex, skinWeight, uv } = coat.geometry.attributes;
  const w = 1 / uv.getX(1),
    cols = Math.round(w) + 1,
    rows = uv.count / cols;
  const g = surface(cols - 1, rows - 1, (u, t) => pelt(u, t, turn), true, true);
  const { position, normal } = g.attributes;
  const m = new Matrix4(),
    p = new Vector3(),
    matrices = coat.skeleton.boneMatrices;
  // Every longitude meets at one point. A shared normal keeps a
  // pinwheel of tiny highlights off the rump as the light turns.
  for (const offset of [0, position.count - cols]) {
    const n = new Vector3();
    for (let i = 0; i < cols; i++) n.add(p.fromBufferAttribute(normal, offset + i));
    n.normalize();
    for (let i = 0; i < cols; i++) normal.setXYZ(offset + i, n.x, n.y, n.z);
  }
  for (let i = 0; i < position.count; i++) {
    if (i % cols === 0) {
      m.elements.fill(0);
      for (let k = 0; k < 4; k++) {
        const bone = skinIndex.getComponent(i, k) * 16,
          weight = skinWeight.getComponent(i, k);
        for (let j = 0; j < 16; j++) m.elements[j] += weight * matrices[bone + j];
      }
      m.invert();
    }
    p.fromBufferAttribute(position, i).applyMatrix4(m);
    position.setXYZ(i, p.x, p.y, p.z);
    p.fromBufferAttribute(normal, i).transformDirection(m);
    normal.setXYZ(i, p.x, p.y, p.z);
  }
  return { position, normal };
}

const bodies = new WeakMap();

// At rest the shoulders are almost vertical. Keep the upright rig's
// spacing across the withers and let the haunch rest on the rear paw.
function sitting(g, low) {
  const { position, uv } = g.attributes;
  const cols = Math.round(1 / uv.getX(1)) + 1,
    rows = uv.count / cols;
  const p = new Vector3(),
    base = new Vector3();
  return surface(
    cols - 1,
    rows - 1,
    (u, t) => {
      const i = Math.round(t * (rows - 1)) * cols + Math.round(u * (cols - 1));
      p.fromBufferAttribute(low.position, i);
      base.fromBufferAttribute(position, i);
      p.lerp(base, curve(0.35, 0.66, t) * curve(-0.18, 0.21, base.y));
      p.y -= 0.043 * curve(0.065, -0.39, p.y) * curve(0.61, 0.35, t);
      p.x *= 1 - 0.029 * curve(0.36, 0.55, t);
      return p.toArray();
    },
    true,
    true,
  ).attributes;
}

export function fitCoat(cat, reference) {
  if (bodies.has(cat)) return bodies.get(cat);
  const coat = cat.root.getObjectByName('Coat');
  const thighs = cat.joint.legs.map(({ haunch, suffix }) => haunch.getObjectByName('Thigh' + suffix));
  const [low, mid, curl] = [0, 0.5, 1].map((turn) => {
    reference(turn);
    return corrective(coat, turn);
  });
  const g = coat.geometry;
  const seat = sitting(g, low);
  // Fit a quadratic through the half-turn so each flank takes an arc
  // around the spine. Linear interpolation cuts across the ribs.
  for (const key of ['position', 'normal']) {
    const control = mid[key].array;
    for (let i = 0; i < control.length; i++)
      control[i] = 2 * control[i] - 0.5 * (low[key].array[i] + curl[key].array[i]);
    g.morphAttributes[key] = [seat[key], low[key], mid[key], curl[key]];
  }
  coat.updateMorphTargets();
  const paint = flankPaint(coat.material, thighs, cat.joint.tail);
  coat.material.needsUpdate = true;
  function fit(down = 0, round = 0, fold = 0) {
    const blend = curve(0, 0.44, fold);
    const weights = coat.morphTargetInfluences;
    const seated = blend * (1 - down);
    const curled = blend * down * round ** 2;
    if (paint.value === fold && weights[0] === seated && weights[3] === curled) return;
    paint.value = fold;
    weights[0] = seated;
    weights[1] = blend * down * (1 - round) ** 2;
    weights[2] = blend * down * 2 * round * (1 - round);
    weights[3] = curled;
    coat.boundingSphere = null;
    // Flatten the seated haunches as the body descends. Carry the
    // outside of the knee until the pelt covers the full width.
    const inward = curve(0.325, 0.77, fold);
    const tuck = mix(0.5 * blend, 1, inward);
    for (const [i, thigh] of thighs.entries()) {
      const s = cat.joint.legs[i].s;
      thigh.position.set(
        -s * (0.11 + (i ? 0.087 : 0.019) * round) * inward,
        0.017 * tuck,
        (0.069 - 0.036 * round) * tuck,
      );
      thigh.scale.set(1 - 0.324 * inward, 1 - 0.266 * tuck, 1 - 0.32 * tuck);
    }
  }
  bodies.set(cat, fit);
  return fit;
}
export function releaseCoat(cat) {
  bodies.get(cat)?.();
}
