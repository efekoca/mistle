import { Mesh, MeshBasicMaterial, ShadowMaterial, SphereGeometry } from 'three';

// The snowball itself is drawn by the agent. Capture only the shadow it casts
// on the fur and, in the layer in front of it, the shadow of the paws and chin.
const soft = `
  float facing = smoothstep(.02, .5, dot(normalize(ballNormal), normalize(sun)));
  float limb = smoothstep(.02, .3, normalize(ballView).z);
`;
const strength = 0.3;
export function lapBall({ scene }, radius) {
  const shape = new SphereGeometry(radius, 64, 48);
  const caster = new Mesh(shape, new MeshBasicMaterial({ colorWrite: false, depthWrite: false }));
  caster.castShadow = true;
  const material = new ShadowMaterial({ color: 0x1d3050, opacity: strength });
  const sun = scene.getObjectByName('Silk');
  const direction = { value: sun.position.clone() };
  material.onBeforeCompile = (shader) => {
    shader.uniforms.sun = direction;
    shader.vertexShader = 'varying vec3 ballNormal; varying vec3 ballView;\n'
      + shader.vertexShader.replace('#include <fog_vertex>', '#include <fog_vertex>\nballNormal=normal; ballView=normalMatrix*normal;');
    shader.fragmentShader = 'uniform vec3 sun; varying vec3 ballNormal; varying vec3 ballView;\n'
      + shader.fragmentShader
        .replace('void main() {', 'void main() {' + soft)
        .replace('( 1.0 - getShadowMask() )', '( 1.0 - getShadowMask() ) * facing * limb');
  };
  const catcher = new Mesh(shape, material);
  catcher.receiveShadow = true;
  // In front of the ball, what lies inside or behind it stays hidden.
  caster.renderOrder = -1;
  caster.scale.setScalar(0.99);
  scene.add(caster, catcher);
  return (point, front = false, shade = 1) => {
    caster.visible = Boolean(point);
    caster.material.depthWrite = front;
    catcher.visible = front && shade > 0;
    material.opacity = strength * shade;
    if (!point) return;
    caster.position.copy(point);
    catcher.position.copy(point);
    direction.value.copy(sun.position).sub(sun.target.position);
  };
}
