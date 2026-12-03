// Dumps the Usagi rig's normalised world-space landmarks so the hit-region
// proxies can be placed against measured geometry instead of guessed constants.
//
// Usage: node tests/probe-usagi-landmarks.mjs
// Requires `npm run dev` on http://127.0.0.1:1420.
import { launchPreview } from "./lib/browser.mjs";

const browser = await launchPreview({ debugPort: 9423, artifacts: "tests/artifacts/v03" });

try {
  await browser.waitFor(
    "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
    "GLB 加载完成"
  );

  const data = await browser.evaluate(`(() => {
    const scene = window.__usagiDebug;
    const canvas = document.querySelector('.avatar-canvas');
    const rect = canvas.getBoundingClientRect();
    const Vector3 = scene.camera.position.constructor;
    const Box3 = scene.modelBounds.constructor;

    const model = scene.model;
    model.updateMatrixWorld(true);
    model.traverse((o) => { if (o.isSkinnedMesh) o.skeleton.update(); });

    const bones = {};
    for (const [name, bone] of scene.bones) {
      const p = bone.getWorldPosition(new Vector3());
      const projected = p.clone().project(scene.camera);
      bones[name] = {
        world: [ +p.x.toFixed(4), +p.y.toFixed(4), +p.z.toFixed(4) ],
        screen: [
          Math.round((projected.x + 1) * rect.width / 2),
          Math.round((1 - projected.y) * rect.height / 2)
        ]
      };
    }

    const box = new Box3().setFromObject(model, true);
    const size = box.getSize(new Vector3());

    // Silhouette profile of the merged body shell. UsagiBody holds head, torso,
    // arms and legs in a single skinned mesh, so the only way to know where a
    // limb actually is, is to measure posed vertices in horizontal bands.
    const profile = [];
    const body = model.getObjectByName('UsagiBody');
    if (body?.isSkinnedMesh && typeof body.getVertexPosition === 'function') {
      const count = body.geometry.attributes.position.count;
      const point = new Vector3();
      const bands = new Map();
      for (let i = 0; i < count; i++) {
        body.getVertexPosition(i, point);
        body.localToWorld(point);
        const key = Math.round(point.y / 0.05) * 0.05;
        const band = bands.get(key) ?? { y: key, minX: Infinity, maxX: -Infinity, minZ: Infinity, maxZ: -Infinity, n: 0 };
        band.minX = Math.min(band.minX, point.x); band.maxX = Math.max(band.maxX, point.x);
        band.minZ = Math.min(band.minZ, point.z); band.maxZ = Math.max(band.maxZ, point.z);
        band.n++;
        bands.set(key, band);
      }
      for (const band of [...bands.values()].sort((a, b) => b.y - a.y)) {
        profile.push({
          y: +band.y.toFixed(2),
          minX: +band.minX.toFixed(3), maxX: +band.maxX.toFixed(3),
          minZ: +band.minZ.toFixed(3), maxZ: +band.maxZ.toFixed(3),
          verts: band.n
        });
      }
    }
    const meshes = {};
    model.traverse((o) => {
      if (!o.isMesh) return;
      const b = new Box3().setFromObject(o, true);
      meshes[o.name] = {
        type: o.isSkinnedMesh ? 'SkinnedMesh' : 'Mesh',
        tris: o.geometry?.index ? o.geometry.index.count / 3 : (o.geometry?.attributes?.position?.count ?? 0) / 3,
        min: [ +b.min.x.toFixed(3), +b.min.y.toFixed(3), +b.min.z.toFixed(3) ],
        max: [ +b.max.x.toFixed(3), +b.max.y.toFixed(3), +b.max.z.toFixed(3) ]
      };
    });

    return {
      canvas: { clientW: canvas.clientWidth, clientH: canvas.clientHeight, bufW: canvas.width, bufH: canvas.height },
      rect: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
      modelScale: model.scale.x,
      modelPosition: [model.position.x, model.position.y, model.position.z].map((v) => +v.toFixed(4)),
      bounds: { min: box.min.toArray().map((v) => +v.toFixed(3)), max: box.max.toArray().map((v) => +v.toFixed(3)), size: size.toArray().map((v) => +v.toFixed(3)) },
      camera: { position: scene.camera.position.toArray().map((v) => +v.toFixed(3)), fov: scene.camera.fov },
      meshCount: Object.keys(meshes).length,
      profile,
      meshes,
      bones
    };
  })()`);

  console.log(JSON.stringify(data, null, 2));
} finally {
  await browser.close();
}
