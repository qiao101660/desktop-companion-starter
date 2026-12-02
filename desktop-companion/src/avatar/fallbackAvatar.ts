import * as THREE from "three";

export type FallbackParts = {
  group: THREE.Group;
  head: THREE.Group;
  earLeft: THREE.Group;
  earRight: THREE.Group;
  leftArm: THREE.Group;
  rightArm: THREE.Group;
  leftEye: THREE.Mesh;
  rightEye: THREE.Mesh;
  mouth: THREE.Mesh;
};

/**
 * Procedural stand-in used only when the shipped GLB cannot be read.
 * It mirrors the shipped silhouette (wide head, long ears, short limbs) so a
 * failed asset load still renders something recognisable instead of a blank
 * window.
 */
export function createFallbackAvatar(): FallbackParts {
  const group = new THREE.Group();

  const yellow = new THREE.MeshStandardMaterial({ color: 0xf6d46a, roughness: 0.85 });
  const pink = new THREE.MeshStandardMaterial({ color: 0xe8a2b2, roughness: 0.9 });
  const ink = new THREE.MeshStandardMaterial({ color: 0x332d2a, roughness: 0.55 });

  const torso = new THREE.Mesh(new THREE.SphereGeometry(0.34, 28, 20), yellow);
  torso.scale.set(1, 0.94, 0.66);
  torso.position.y = 0.52;
  group.add(torso);

  const head = new THREE.Group();
  head.position.y = 1.02;
  group.add(head);

  const headMesh = new THREE.Mesh(new THREE.SphereGeometry(0.46, 32, 24), yellow);
  headMesh.scale.set(1.24, 0.9, 0.62);
  head.add(headMesh);

  const earLeft = new THREE.Group();
  const earRight = new THREE.Group();
  for (const [ear, side] of [
    [earLeft, 1],
    [earRight, -1]
  ] as const) {
    ear.position.set(side * 0.2, 0.42, 0);
    ear.rotation.z = side * -0.08;

    const outer = new THREE.Mesh(new THREE.CapsuleGeometry(0.085, 0.42, 6, 14), yellow);
    outer.scale.set(1, 1, 0.62);
    outer.position.y = 0.26;
    ear.add(outer);

    const inner = new THREE.Mesh(new THREE.CapsuleGeometry(0.05, 0.3, 4, 10), pink);
    inner.scale.set(1, 1, 0.3);
    inner.position.set(0, 0.28, 0.048);
    ear.add(inner);

    head.add(ear);
  }

  const leftEye = new THREE.Mesh(new THREE.SphereGeometry(0.048, 16, 12), ink);
  leftEye.position.set(0.17, 0.05, 0.37);
  leftEye.scale.set(1, 1.7, 0.5);
  head.add(leftEye);

  const rightEye = new THREE.Mesh(new THREE.SphereGeometry(0.048, 16, 12), ink);
  rightEye.position.set(-0.17, 0.05, 0.37);
  rightEye.scale.set(1, 1.7, 0.5);
  head.add(rightEye);

  const mouth = new THREE.Mesh(new THREE.TorusGeometry(0.035, 0.008, 8, 16, Math.PI), ink);
  mouth.position.set(0, -0.08, 0.375);
  mouth.rotation.z = Math.PI;
  head.add(mouth);

  const leftArm = new THREE.Group();
  leftArm.position.set(0.3, 0.62, 0);
  leftArm.rotation.z = -0.32;
  const leftArmMesh = new THREE.Mesh(new THREE.SphereGeometry(0.12, 16, 12), yellow);
  leftArmMesh.scale.set(0.85, 1.5, 0.85);
  leftArmMesh.position.y = -0.14;
  leftArm.add(leftArmMesh);
  group.add(leftArm);

  const rightArm = new THREE.Group();
  rightArm.position.set(-0.3, 0.62, 0);
  rightArm.rotation.z = 0.32;
  const rightArmMesh = new THREE.Mesh(new THREE.SphereGeometry(0.12, 16, 12), yellow);
  rightArmMesh.scale.set(0.85, 1.5, 0.85);
  rightArmMesh.position.y = -0.14;
  rightArm.add(rightArmMesh);
  group.add(rightArm);

  for (const x of [0.16, -0.16]) {
    const foot = new THREE.Mesh(new THREE.SphereGeometry(0.14, 18, 12), yellow);
    foot.scale.set(1, 0.55, 1.3);
    foot.position.set(x, 0.11, 0.03);
    group.add(foot);
  }

  return { group, head, earLeft, earRight, leftArm, rightArm, leftEye, rightEye, mouth };
}
