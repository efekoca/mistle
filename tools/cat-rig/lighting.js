import * as T from 'three';
import { v } from './shape.js';

// Approximate soft occlusion by integrating the solid angles of the nearby
// body volumes. This also follows the joints when the kitten folds up.
export function softLight(cat) {
  const { hips, lumbar, ribs, chest, neck, head, legs } = cat.joint;
  const anchors = [
    [hips, 0.48],
    [lumbar, 0.43],
    [ribs, 0.43],
    [chest, 0.37],
    [neck, 0.36],
    [head, 0.547],
    ...legs.flatMap((l) => [
      [l.haunch, 0.388],
      [l.paw, 0.16],
    ]),
  ];
  const spheres = anchors.map(([, radius]) => new T.Vector4(0, 0, 0, radius));
  const materials = new Set();
  cat.root.traverse((o) => {
    if (o.isMesh && o.material.isMeshStandardMaterial && o.material.metalness === 0)
      materials.add(o.material);
  });
  const tones = new T.Vector2(), up = v(0, 1, 0), wrap = v();
  for (const m of materials) {
    const foreleg = m.name === 'Socks';
    m.customProgramCacheKey = () => (foreleg ? 'softLight-paw' : 'softLight');
    m.onBeforeCompile = (shader) => {
      shader.uniforms.body = { value: spheres };
      Object.assign(shader.uniforms, { coatTone: { value: tones }, up: { value: up }, wrapped: { value: wrap } });
      shader.vertexShader =
        'varying vec3 pointWorld;\n' +
        shader.vertexShader.replace(
          '#include <project_vertex>',
          'pointWorld=(modelMatrix*vec4(transformed,1.)).xyz;\n#include <project_vertex>',
        );
      shader.fragmentShader =
        'varying vec3 pointWorld;\nuniform vec4 body[10];\nuniform vec2 coatTone;\nuniform vec3 up;\nuniform vec3 wrapped;\n' +
        shader.fragmentShader.replace(
          '#include <opaque_fragment>',
          [
            'vec3 worldN=inverseTransformDirection(normal,viewMatrix);',
            'float oc=0.;',
            'for(int i=0; i<10; i++){',
            '  vec3 d=body[i].xyz-pointWorld;',
            '  float len=length(d)+.001;',
            '  oc+=max(0.,dot(worldN,d)/len)*min(1.,pow(body[i].w/len,2.));',
            '}',
            'outgoingLight*=mix(.47,1.,exp(-.63*oc))*mix(.71,1.,smoothstep(0.,.205,pointWorld.y));',
            // A little bounce light on the pale muzzle keeps the lower
            // lip readable even when the head tucks into the chest.
            'float bib=smoothstep(.53,.79,diffuseColor.b)*smoothstep(.55,.83,diffuseColor.r);',
            'float top=smoothstep(-.49,-.29,pointWorld.y-body[5].y);',
            'outgoingLight+=vec3(.31,.269,.188)*bib*top*(1.-coatTone.y)*max(0.,1.-.64*outgoingLight.g);',
            'float velvet=pow(clamp(1.-abs(normal.z),0.,1.),3.);',
            'vec3 edge=mix(vec3(.19,.151,.105),vec3(.134,.206,.325),coatTone.x);',
            'outgoingLight+=edge*velvet*(.43+.57*max(0.,dot(worldN,up)));',
            // Under the chin, soften the key shadow across the wrist and
            // pads. Keep the toe grooves and the floor contact visible.
            ...(foreleg
              ? [
                  'float gap=length((body[5].xyz-pointWorld)*vec3(.81,.754,.8));',
                  'float cover=1.-smoothstep(.51,.821,gap);',
                  'float wrap=max(0.,dot(worldN,wrapped));',
                  'float bounce=(.472+.876*wrap+.45*smoothstep(.40,.581,gap))*mix(.71,1.,smoothstep(0.,.092,pointWorld.y));',
                  'vec3 shade=diffuseColor.rgb*vec3(.468,.475,.487)*bounce;',
                  'outgoingLight=mix(outgoingLight,shade,cover*.991);',
                ]
              : []),
            // Soft highlight rolloff keeps snowy fur below clipping. A cool
            // reflection picks up the underside of the dark paws.
            'if(coatTone.y>.0){',
            '  vec3 a=outgoingLight*vec3(.884,.924,.98);',
            '  vec3 d=max(vec3(0.),a-.62);',
            '  outgoingLight=min(a,vec3(.62))+.378*d/(d+.378);',
            '}',
            'outgoingLight+=coatTone.x*vec3(.022,.028,.045)*(.08+.92*max(0.,dot(worldN,up)));',
            '#include <opaque_fragment>',
          ].join('\n'),
        );
    };
  }
  return (sky, key) => {
    up.copy(sky);
    wrap.copy(key);
    tones.set(cat.coat === 'black' ? 1 : cat.coat === 'grey' ? 0.2 : 0, cat.coat === 'white' ? 1 : 0);
    anchors.forEach(([b, r], i) => spheres[i].set(b.p.x, b.p.y, b.p.z, r));
  };
}
