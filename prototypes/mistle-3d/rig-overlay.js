import * as T from 'three';
import { v } from './shape.js';

// A read-only overlay for the player. Keep the handles out of the glTF.
export function rigOverlay(bones) {
  const group = new T.Group();
  group.visible = false;
  const batch = (geometry, color, order) => {
    const material = new T.MeshBasicMaterial({ color, depthTest: false, depthWrite: false });
    const mesh = new T.InstancedMesh(geometry, material, bones.length);
    mesh.frustumCulled = false;
    mesh.renderOrder = order;
    group.add(mesh);
    return mesh;
  };
  const dot = new T.SphereGeometry(1, 10, 8);
  const link = new T.CylinderGeometry(1, 1, 1, 8);
  const lines = batch(link, 0x10354d, 991),
    cores = batch(link, 0x7cf0cf, 992);
  const sockets = batch(dot, 0x12374d, 993),
    joints = batch(dot, 0xd8fff4, 994);
  const axis = v(0, 1, 0),
    d = v(),
    t = new T.Object3D();
  group.sync = () => {
    if (!group.visible) return;
    let k = 0;
    for (const [i, b] of bones.entries()) {
      const r = b.name.startsWith('Tail') ? 0.017 : 0.032;
      t.position.copy(b.p);
      t.scale.setScalar(r);
      t.updateMatrix();
      sockets.setMatrixAt(i, t.matrix);
      t.scale.setScalar(r * 0.61);
      t.updateMatrix();
      joints.setMatrixAt(i, t.matrix);
      if (!b.parent.isBone) continue;
      d.subVectors(b.p, b.parent.p);
      const length = d.length();
      t.position.lerp(b.parent.p, 0.5);
      t.quaternion.setFromUnitVectors(axis, d.normalize());
      t.scale.set(0.012, length, 0.012);
      t.updateMatrix();
      lines.setMatrixAt(k, t.matrix);
      t.scale.set(0.006, length, 0.006);
      t.updateMatrix();
      cores.setMatrixAt(k++, t.matrix);
    }
    lines.count = cores.count = k;
    for (const batch of group.children) batch.instanceMatrix.needsUpdate = true;
  };
  return group;
}
