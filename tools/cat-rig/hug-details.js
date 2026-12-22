import { Vector4 } from 'three';
import { curve } from './shape.js';
import { holdAt } from './hug-pose.js';

// When the supporting paw lifts, the contact moves to the cheek,
// shoulder and back. The same weights work from either side of the cat.
export function hugContact(stage) {
  const { head, lumbar, ribs } = stage.cat.joint;
  const cheek = stage.contactShadow(head, 2.26, 2.06, 0.62, 0.75);
  const shoulder = stage.contactShadow(ribs, 1.79, 1.67, 0.43, 0.54);
  const back = stage.contactShadow(lumbar, 1.77, 1.88, 0.51, 0.54);
  const tint = pawLighting(stage.cat);
  function update(frame = 0, point) {
    const t = frame - holdAt;
    tint(point, curve(0, 43, t) * curve(240, 199, t));
    cheek(curve(19, 58, t) * curve(219, 184, t));
    shoulder(curve(9, 42, t) * curve(230, 199, t));
    back(curve(12, 53, t) * curve(225, 193, t));
  }
  update();
  return update;
}

// Sample the bare underside in paw coordinates, before the heel folds.
// A continuous mask keeps all four toe pads round at film resolution
// without attaching five thin meshes to a deforming surface.
const toes = `
  if(grip.w>0. && sole.y<-.04){
    vec2 p=vec2(abs(sole.x),sole.z);
    float pad=min(length((p-vec2(.033,-.063))/vec2(.054,.059)),
                  length((p-vec2(0.,-.022))/vec2(.066,.061)));
    float inner=length((p-vec2(.036,.123))/vec2(.027,.046));
    float outer=length((p-vec2(.1,.075))/vec2(.025,.041));
    float d=min(pad,min(inner,outer));
    float feather=max(.053,fwidth(d));
    float tint=1.-smoothstep(1.-feather,1.+feather,d);
    vec3 pink=mix(vec3(.98,.37,.39),vec3(.8,.142,.2),smoothstep(.22,1.,d));
    pink*=mix(1.,.54,coatTone.x);
    diffuseColor.rgb=mix(diffuseColor.rgb,pink,grip.w*tint);
  }
`;

// Keep the white cuffs separate from the chest in the rim light and
// soften the contact with the snow only where its surface meets fur.
const wrapLight = `
  if(grip.w>0.){
    vec3 d=grip.xyz-pointWorld;
    float nearBall=1.-smoothstep(.286,.46,length(d));
    float shade=nearBall*(.22+.25*max(0.,dot(worldN,normalize(d))));
    vec3 extra=max(vec3(0.),outgoingLight-.58);
    vec3 soft=min(outgoingLight,vec3(.58))+.415*extra/(extra+.415);
    outgoingLight=mix(outgoingLight,soft*(1.-shade*vec3(1.,.85,.69)),grip.w);
  }
`;

function pawLighting(cat) {
  const grip = new Vector4(0, 0, 0, 0);
  // Both front sleeves share one material. The ankle cuffs are
  // independent because they bend around different hind paws.
  for (const name of ['SleeveR', 'Bib', 'Coat', 'CuffR', 'CuffL']) {
    const part = cat.root.getObjectByName(name);
    const m = part.material;
    const compile = m.onBeforeCompile;
    const key = m.customProgramCacheKey();
    const paw = name.startsWith('Cuff');
    if (paw) {
      const rest = part.geometry.attributes.position.clone();
      const foot = cat.joint.legs.find((leg) => leg.hock === part.parent).foot;
      const reach = foot.position.z;
      for (let i = 0; i < rest.count; i++) rest.setZ(i, rest.getZ(i) - reach);
      part.geometry.setAttribute('pawRest', rest);
    }
    m.customProgramCacheKey = () => key + (paw ? '-pads' : '-grip');
    m.onBeforeCompile = (shader, renderer) => {
      compile.call(m, shader, renderer);
      shader.uniforms.grip = { value: grip };
      shader.fragmentShader =
        'uniform vec4 grip;\n' +
        shader.fragmentShader.replace(
          '#include <opaque_fragment>',
          wrapLight + '\n#include <opaque_fragment>',
        );
      if (!paw) return;
      shader.vertexShader =
        'attribute vec3 pawRest; varying vec3 sole;\n' +
        shader.vertexShader.replace('#include <begin_vertex>', '#include <begin_vertex>\nsole=pawRest;');
      shader.fragmentShader =
        'varying vec3 sole;\n' +
        shader.fragmentShader.replace('#include <color_fragment>', '#include <color_fragment>\n' + toes);
    };
  }
  return (point, w) => (point ? grip.set(point.x, point.y, point.z, w) : grip.set(0, 0, 0, 0));
}
