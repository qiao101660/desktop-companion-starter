import * as THREE from "three";

/**
 * Hit-testing for the Usagi model.
 *
 * The shipped asset merges head, torso, both arms and both legs into a single
 * skinned `UsagiBody` shell (48804 triangles). There is no per-limb node to key
 * off, so region identification cannot be "which mesh did I hit". Instead we
 * build a set of invisible primitive proxies that track the rig's bones every
 * frame, and classify a click by which proxy the ray enters.
 *
 * Two invariants keep this honest:
 *   1. A click only counts when it also hits the *real* geometry. Proxies may be
 *      slightly generous, but empty space can never produce an action.
 *   2. Region choice is by declared priority, not ray distance, because proxies
 *      are volumes: a cheek proxy sits inside the head proxy, and the nearest
 *      surface is meaningless when both contain the same point.
 */

export type UsagiHitRegionId =
  | "Head"
  | "LeftEar"
  | "RightEar"
  | "LeftCheek"
  | "RightCheek"
  | "Belly"
  | "LeftArm"
  | "RightArm"
  | "LeftFoot"
  | "RightFoot";

/** Fixed order so tests, the debug panel and docs all agree. */
export const USAGI_HIT_REGIONS: readonly UsagiHitRegionId[] = [
  "Head",
  "LeftEar",
  "RightEar",
  "LeftCheek",
  "RightCheek",
  "Belly",
  "LeftArm",
  "RightArm",
  "LeftFoot",
  "RightFoot"
] as const;

export const USAGI_HIT_REGION_LABELS: Record<UsagiHitRegionId, string> = {
  Head: "头部",
  LeftEar: "左耳",
  RightEar: "右耳",
  LeftCheek: "左脸颊",
  RightCheek: "右脸颊",
  Belly: "肚子",
  LeftArm: "左手",
  RightArm: "右手",
  LeftFoot: "左脚",
  RightFoot: "右脚"
};

type Vec3 = readonly [number, number, number];

/**
 * Ellipsoid centred on `offset` from an anchor bone, or a chain of spheres
 * strung along a bone path. Chains follow the animated bend of an ear or an arm,
 * which a single rigid capsule cannot do.
 *
 * All numbers are in *normalised* scene units: the scene rescales every model to
 * 1.95 units tall and grounds it at y=0, so these constants stay valid for the
 * shipped GLB and for a user-imported VRM alike.
 */
type RegionShape =
  | { kind: "ellipsoid"; anchor: string; offset: Vec3; radii: Vec3 }
  | { kind: "chain"; bones: readonly string[]; radius: number; tail?: Vec3 };

type RegionSpec = {
  shape: RegionShape;
  /** Lower wins. Specific parts beat the big head/belly volumes. */
  priority: number;
};

/**
 * Geometry notes, measured from the shipped GLB with tests/probe-usagi-landmarks.mjs:
 *   head shell        y 0.59–1.39, half-width up to 0.68
 *   ear mesh          y 1.33–1.90 (bones stop at 1.714 → tail extension)
 *   blush             x 0.27–0.51, y 0.77–0.90, z≈0.29
 *   arm lobes         x 0.46–0.61, y 0.33–0.55
 *   feet              y 0–0.10, x ±0.25
 */
const REGION_SPECS: Record<UsagiHitRegionId, RegionSpec> = {
  Head: {
    shape: { kind: "ellipsoid", anchor: "Head", offset: [0, 0.155, 0.005], radii: [0.68, 0.4, 0.3] },
    priority: 50
  },
  LeftEar: {
    shape: {
      kind: "chain",
      bones: ["Ear_L_Base", "Ear_L_Mid", "Ear_L_Tip"],
      radius: 0.085,
      tail: [0, 0.11, 0]
    },
    priority: 20
  },
  RightEar: {
    shape: {
      kind: "chain",
      bones: ["Ear_R_Base", "Ear_R_Mid", "Ear_R_Tip"],
      radius: 0.085,
      tail: [0, 0.11, 0]
    },
    priority: 20
  },
  LeftCheek: {
    shape: { kind: "ellipsoid", anchor: "Head", offset: [0.39, 0, 0.235], radii: [0.12, 0.1, 0.09] },
    priority: 10
  },
  RightCheek: {
    shape: { kind: "ellipsoid", anchor: "Head", offset: [-0.39, 0, 0.235], radii: [0.12, 0.1, 0.09] },
    priority: 10
  },
  // Lower half of the round body only; the arm lobes take over past x≈0.46.
  Belly: {
    shape: { kind: "ellipsoid", anchor: "BodyRoot", offset: [0, 0.19, 0], radii: [0.46, 0.26, 0.28] },
    priority: 60
  },
  LeftArm: {
    shape: { kind: "chain", bones: ["Arm_L", "Hand_L"], radius: 0.085 },
    priority: 30
  },
  RightArm: {
    shape: { kind: "chain", bones: ["Arm_R", "Hand_R"], radius: 0.085 },
    priority: 30
  },
  LeftFoot: {
    shape: { kind: "ellipsoid", anchor: "Foot_L", offset: [0, -0.03, 0], radii: [0.13, 0.09, 0.11] },
    priority: 40
  },
  RightFoot: {
    shape: { kind: "ellipsoid", anchor: "Foot_R", offset: [0, -0.03, 0], radii: [0.13, 0.09, 0.11] },
    priority: 40
  }
};

const DEBUG_COLORS: Record<UsagiHitRegionId, number> = {
  Head: 0x7cc4ff,
  LeftEar: 0xffc857,
  RightEar: 0xf4a259,
  LeftCheek: 0xff7ba7,
  RightCheek: 0xe8557d,
  Belly: 0x8de3a6,
  LeftArm: 0xb08cff,
  RightArm: 0x8f6bff,
  LeftFoot: 0x74d3d3,
  RightFoot: 0x4fa8a8
};

export type UsagiHitRegionDescriptor = {
  region: UsagiHitRegionId;
  label: string;
  /** False when an anchor bone was missing from the rig (e.g. a foreign VRM). */
  active: boolean;
  /** World-space centre of the proxy cluster; null when inactive. */
  center: Vec3 | null;
  /** CSS pixel centre inside the page; null when inactive. */
  screen: [number, number] | null;
  shape: "ellipsoid" | "chain";
  proxies: number;
};

type RegionRuntime = {
  id: UsagiHitRegionId;
  spec: RegionSpec;
  proxies: THREE.Mesh[];
  /** Anchor object per proxy, same length as `proxies`. */
  anchors: THREE.Object3D[];
  /** Per-proxy offset added to the anchor's world position. */
  offsets: THREE.Vector3[];
};

const UNIT_SPHERE = new THREE.SphereGeometry(1, 18, 12);

export class UsagiHitRegionSet {
  private readonly camera: THREE.PerspectiveCamera;
  private readonly canvas: HTMLCanvasElement;
  private readonly raycaster = new THREE.Raycaster();
  private readonly pointer = new THREE.Vector2();
  private readonly group = new THREE.Group();
  private readonly regions = new Map<UsagiHitRegionId, RegionRuntime>();
  private readonly debugMaterials = new Map<THREE.Mesh, THREE.Material>();
  private readonly flatMaterial = new THREE.MeshBasicMaterial({ visible: false });

  private model: THREE.Object3D | null = null;
  private resolveBone: (name: string) => THREE.Object3D | null = () => null;
  private debugVisible = false;

  constructor(camera: THREE.PerspectiveCamera, canvas: HTMLCanvasElement) {
    this.camera = camera;
    this.canvas = canvas;
    this.group.name = "UsagiHitRegions";
  }

  get object3d(): THREE.Object3D {
    return this.group;
  }

  get isReady(): boolean {
    return this.regions.size > 0;
  }

  /**
   * Build proxies for `model`. `resolveBone` maps a contract bone name
   * (`Head`, `Ear_L_Mid`, `Foot_R`, …) to an object in the live rig; VRM
   * imports resolve through their humanoid map inside the scene.
   */
  attach(model: THREE.Object3D, resolveBone: (name: string) => THREE.Object3D | null) {
    this.detach();
    this.model = model;
    this.resolveBone = resolveBone;

    for (const region of USAGI_HIT_REGIONS) {
      const spec = REGION_SPECS[region];
      const runtime = this.buildRegion(region, spec);
      if (runtime) {
        this.regions.set(region, runtime);
        for (const mesh of runtime.proxies) this.group.add(mesh);
      }
    }
    this.update();
  }

  private buildRegion(region: UsagiHitRegionId, spec: RegionSpec): RegionRuntime | null {
    const runtime: RegionRuntime = {
      id: region,
      spec,
      proxies: [],
      anchors: [],
      offsets: []
    };

    const spawn = (anchor: THREE.Object3D, offset: THREE.Vector3, scale: THREE.Vector3) => {
      const mesh = new THREE.Mesh(UNIT_SPHERE, this.flatMaterial);
      mesh.name = `hit:${region}`;
      mesh.visible = false;
      mesh.scale.copy(scale);
      mesh.userData.hitRegion = region;
      runtime.proxies.push(mesh);
      runtime.anchors.push(anchor);
      runtime.offsets.push(offset);
    };

    const shape = spec.shape;
    if (shape.kind === "ellipsoid") {
      const anchor = this.resolveBone(shape.anchor);
      if (!anchor) return null;
      spawn(
        anchor,
        new THREE.Vector3(...shape.offset),
        new THREE.Vector3(...shape.radii)
      );
      return runtime;
    }

    const bones = shape.bones
      .map((name) => this.resolveBone(name))
      .filter((bone): bone is THREE.Object3D => bone !== null);
    if (bones.length === 0) return null;

    const radius = new THREE.Vector3().setScalar(shape.radius);
    for (const bone of bones) spawn(bone, new THREE.Vector3(), radius.clone());
    if (shape.tail) {
      const last = bones[bones.length - 1];
      if (last) spawn(last, new THREE.Vector3(...shape.tail), radius.clone());
    }
    return runtime;
  }

  /**
   * Re-seat every proxy against the current animated pose. Called once per
   * frame; cheap because it only reads world matrices.
   */
  update() {
    if (!this.model) return;
    this.model.updateMatrixWorld();

    for (const runtime of this.regions.values()) {
      for (let index = 0; index < runtime.proxies.length; index++) {
        const anchor = runtime.anchors[index];
        const mesh = runtime.proxies[index];
        if (!anchor || !mesh) continue;
        anchor.getWorldPosition(mesh.position);
        mesh.position.add(runtime.offsets[index] ?? new THREE.Vector3());
      }
    }
    // Raycasts run between renders; keep the proxy matrices current here so the
    // pick never uses a pose from two frames ago.
    this.group.updateMatrixWorld(true);
  }

  /** NDC coordinates for a client-space point. False when the canvas is degenerate. */
  private toPointer(clientX: number, clientY: number): boolean {
    const rect = this.canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return false;
    this.pointer.set(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1
    );
    this.raycaster.setFromCamera(this.pointer, this.camera);
    return true;
  }

  /**
   * Region under the pointer, or null when the ray misses the character.
   * A null result is the contract behind "clicking transparent pixels does
   * nothing": no model surface, no action.
   */
  pick(clientX: number, clientY: number): UsagiHitRegionId | null {
    if (!this.model || this.regions.size === 0) return null;
    if (!this.toPointer(clientX, clientY)) return null;

    // Gate first: the proxies are approximations, the mesh is the truth.
    if (this.raycaster.intersectObject(this.model, true).length === 0) return null;

    const meshes: THREE.Mesh[] = [];
    for (const runtime of this.regions.values()) meshes.push(...runtime.proxies);
    const hits = this.raycaster.intersectObjects(meshes, false);
    if (hits.length === 0) return null;

    const priorityOf = (mesh: THREE.Object3D) =>
      REGION_SPECS[(mesh.userData.hitRegion as UsagiHitRegionId) ?? "Head"].priority;

    let best: { mesh: THREE.Object3D; priority: number; distance: number } | null = null;
    for (const hit of hits) {
      const priority = priorityOf(hit.object);
      if (
        !best ||
        priority < best.priority ||
        (priority === best.priority && hit.distance < best.distance)
      ) {
        best = { mesh: hit.object, priority, distance: hit.distance };
      }
    }
    return best ? (best.mesh.userData.hitRegion as UsagiHitRegionId) : null;
  }

  /** True when the pointer is over actual geometry (used for the cursor). */
  hitsAvatar(clientX: number, clientY: number): boolean {
    if (!this.model) return false;
    if (!this.toPointer(clientX, clientY)) return false;
    return this.raycaster.intersectObject(this.model, true).length > 0;
  }

  setDebugVisible(visible: boolean) {
    this.debugVisible = visible;
    for (const runtime of this.regions.values()) {
      for (const mesh of runtime.proxies) {
        if (!visible) {
          mesh.material = this.flatMaterial;
          mesh.visible = false;
          mesh.renderOrder = 0;
          continue;
        }
        let material = this.debugMaterials.get(mesh);
        if (!material) {
          material = new THREE.MeshBasicMaterial({
            color: DEBUG_COLORS[runtime.id],
            transparent: true,
            opacity: 0.22,
            depthWrite: false,
            depthTest: false,
            side: THREE.DoubleSide
          });
          this.debugMaterials.set(mesh, material);
        }
        mesh.material = material;
        mesh.visible = true;
        mesh.renderOrder = 900;
      }
    }
  }

  isDebugVisible(): boolean {
    return this.debugVisible;
  }

  /** Snapshot for the debug panel and for acceptance scripts. */
  describe(): UsagiHitRegionDescriptor[] {
    if (this.model) this.model.updateMatrixWorld();
    const rect = this.canvas.getBoundingClientRect();
    const out: UsagiHitRegionDescriptor[] = [];
    const center = new THREE.Vector3();

    for (const region of USAGI_HIT_REGIONS) {
      const runtime = this.regions.get(region);
      const shape = REGION_SPECS[region].shape.kind;
      if (!runtime) {
        out.push({
          region,
          label: USAGI_HIT_REGION_LABELS[region],
          active: false,
          center: null,
          screen: null,
          shape,
          proxies: 0
        });
        continue;
      }

      center.set(0, 0, 0);
      for (const mesh of runtime.proxies) center.add(mesh.position);
      center.divideScalar(runtime.proxies.length);

      const world: Vec3 = [
        +center.x.toFixed(4),
        +center.y.toFixed(4),
        +center.z.toFixed(4)
      ];
      center.project(this.camera);
      out.push({
        region,
        label: USAGI_HIT_REGION_LABELS[region],
        active: true,
        center: world,
        screen: [
          Math.round(((center.x + 1) / 2) * rect.width + rect.left),
          Math.round(((1 - center.y) / 2) * rect.height + rect.top)
        ],
        shape,
        proxies: runtime.proxies.length
      });
    }
    return out;
  }

  detach() {
    for (const runtime of this.regions.values()) {
      for (const mesh of runtime.proxies) {
        this.group.remove(mesh);
        this.debugMaterials.get(mesh)?.dispose();
      }
    }
    this.debugMaterials.clear();
    this.regions.clear();
    this.model = null;
    this.debugVisible = false;
  }

  dispose() {
    this.detach();
    this.flatMaterial.dispose();
  }
}
