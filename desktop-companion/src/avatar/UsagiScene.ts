import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import type { GLTF } from "three/addons/loaders/GLTFLoader.js";
import { VRMLoaderPlugin, VRMUtils } from "@pixiv/three-vrm";
import type { VRM } from "@pixiv/three-vrm";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createFallbackAvatar } from "./fallbackAvatar";
import type { FallbackParts } from "./fallbackAvatar";
import { UsagiHitRegionSet } from "./UsagiHitRegion";
import type { UsagiHitRegionId } from "./UsagiHitRegion";
import { UsagiGestureRecognizer } from "./UsagiInteraction";
import type { UsagiGestureEvent } from "./UsagiInteraction";

export type UsagiMode = "idle" | "listening" | "sleepy";

export type UsagiAvatarInfo = {
  format: "glb" | "vrm" | "fallback";
  label: string;
  bones: number;
  expressions: string[];
  earBones: boolean;
  springBones: boolean;
};

export type UsagiSceneCallbacks = {
  onStatus: (message: string) => void;
  onTap: () => void;
  onReady: (info: UsagiAvatarInfo) => void;
  onError: (message: string) => void;
  /**
   * Every recognised gesture, with the region it happened on. Optional so the
   * scene still works for callers that only care about the legacy tap hook.
   */
  onInteraction?: (event: UsagiGestureEvent) => void;
};

const EYE_MESHES = ["Eye_L", "Eye_R"] as const;
const EAR_SEGMENTS = ["Base", "Mid", "Tip"] as const;
const MODEL_HEIGHT = 1.95;

/** Morph targets used when the asset has no VRM expression manager (plain GLB). */
const MORPH_EXPRESSIONS: Record<string, ReadonlyArray<readonly [string, string]>> = {
  blink: [["Eye_L", "blink"], ["Eye_R", "blink"]],
  happy: [["Eye_L", "happy"], ["Eye_R", "happy"], ["Mouth", "happy"]],
  surprised: [["Eye_L", "surprised"], ["Eye_R", "surprised"], ["Mouth", "surprised"]],
  sleepy: [["Eye_L", "sleepy"], ["Eye_R", "sleepy"], ["Mouth", "sleepy"]],
  angry: [["Eye_L", "angry"], ["Eye_R", "angry"], ["Mouth", "angry"]]
};

type EarState = { angle: number; velocity: number };
export type UsagiClip = "Idle" | "Blink" | "EarWiggle" | "Happy" | "Sleep";
const CLIP_NAMES: UsagiClip[] = ["Idle", "Blink", "EarWiggle", "Happy", "Sleep"];

/**
 * Desktop controller for the Usagi fan-art model.
 *
 * Loads the shipped GLB (or a user VRM/GLB), normalises it into the scene,
 * and drives idle breathing, damped ear sway, blinking and a small expression
 * state machine. Nothing here assumes the asset format: morph targets are read
 * by name so the same controller works for GLB and VRM.
 */
export class UsagiScene {
  private readonly canvas: HTMLCanvasElement;
  private readonly callbacks: UsagiSceneCallbacks;
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene: THREE.Scene;
  private readonly camera: THREE.PerspectiveCamera;
  private readonly cameraTarget = new THREE.Vector3(0, 0.87, 0);
  private readonly root: THREE.Group;
  private readonly clock = new THREE.Clock();
  private readonly resizeObserver: ResizeObserver;
  private readonly fallback: FallbackParts;
  private readonly shadow: THREE.Mesh;

  private model: THREE.Object3D | null = null;
  private vrm: VRM | null = null;
  private modelBounds = new THREE.Box3();
  private mixer: THREE.AnimationMixer | null = null;
  private clips = new Map<UsagiClip, THREE.AnimationClip>();
  private baseActions = new Map<UsagiClip, THREE.AnimationAction>();
  private faceActions = new Map<UsagiClip, THREE.AnimationAction>();
  private currentClip: UsagiClip | null = null;
  private nextEarWiggleAt = 8;
  private animationPaused = false;
  private speaking = false;
  private speakingApplied = false;
  private animationGeneration = 0;
  private bindingErrors: string[] = [];
  private surpriseFaceOverride = false;
  private bones = new Map<string, THREE.Bone>();
  private morphMeshes = new Map<string, THREE.Mesh>();
  /**
   * Bones the animation actually writes to. VRM models must go through the
   * normalised humanoid rig, otherwise `humanoid.update()` overwrites raw
   * rotations on every frame.
   */
  private poseRig: {
    head: THREE.Object3D | null;
    chest: THREE.Object3D | null;
    armLeft: THREE.Object3D | null;
    armRight: THREE.Object3D | null;
  } = { head: null, chest: null, armLeft: null, armRight: null };
  private earState: Record<"L" | "R", EarState> = {
    L: { angle: 0, velocity: 0 },
    R: { angle: 0, velocity: 0 }
  };

  private mode: UsagiMode = "idle";
  private elapsed = 0;
  private blinkWeight = 0;
  private blinkStartedAt = -1;
  private nextBlinkAt = 2.4;
  /**
   * Blinking is scheduled from `elapsed` and `Math.random()`, so it is the one
   * part of the pose a screenshot cannot reason about: any capture lands inside
   * the 150ms blink window with no warning, and the eyes come out as a slit.
   * Deterministic captures must suppress it rather than sample-and-hope.
   */
  private blinkSuppressed = false;
  private happyUntil = 0;
  private surprisedUntil = 0;
  private annoyedUntil = 0;
  private disposed = false;
  private expressionHold = false;
  private outlineMeshes: THREE.Mesh[] = [];
  private outlineShaders = new Set<{ uniforms: Record<string, { value: number }> }>();

  // ---- V0.3 interaction layer -------------------------------------------------
  private readonly hitRegions: UsagiHitRegionSet;
  private gestures: UsagiGestureRecognizer | null = null;
  private lastGesture: UsagiGestureEvent | null = null;
  private gestureCount = 0;
  /** Per-side additive ear rotation on top of whatever the mixer wrote. */
  private earImpulse: Record<"L" | "R", number> = { L: 0, R: 0 };
  private earImpulseVelocity: Record<"L" | "R", number> = { L: 0, R: 0 };
  /** True when the loaded clips animate the ear bones, so mixer output wins. */
  private earAnimTracked = false;
  private lastRegion: UsagiHitRegionId | null = null;
  private headShakeUntil = 0;
  private squashStartedAt = -1;
  private squashUntil = 0;
  private lastDoubleTapAt = 0;
  /** Newest-first ring of recognised gestures (debug panel + acceptance). */
  private gestureLog: UsagiGestureEvent[] = [];
  // V2-B baseline (frozen): no silhouette outline. Character readability comes
  // from PBR lighting and ambient occlusion. Face line art (eyes/brows/mouth/
  // blush) is real geometry and stays dark regardless of this setting.
  private outlineEnabled = false;
  private outlineWidth = 0.018;
  private info: UsagiAvatarInfo = {
    format: "fallback",
    label: "占位角色",
    bones: 0,
    expressions: [],
    earBones: false,
    springBones: false
  };

  constructor(canvas: HTMLCanvasElement, callbacks: UsagiSceneCallbacks) {
    this.canvas = canvas;
    this.callbacks = callbacks;

    this.renderer = new THREE.WebGLRenderer({
      canvas,
      alpha: true,
      antialias: true,
      // `readAlphaMask` reads the default framebuffer outside the draw call.
      // Without this the buffer may already be cleared and every pixel would
      // look transparent, which would turn the whole window into a ghost.
      preserveDrawingBuffer: true,
      powerPreference: "high-performance"
    });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setClearColor(0x000000, 0);
    this.renderer.outputColorSpace = THREE.SRGBColorSpace;
    // Neutral PBR mapping keeps the reference's cream/pink palette rather than
    // washing it into the old cinematic grey-white look.
    this.renderer.toneMapping = THREE.NeutralToneMapping;
    this.renderer.toneMappingExposure = 1.0;

    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(30, 1, 0.1, 100);
    this.camera.position.set(0, 1.02, 5.0);
    // Leave the tiny feet visible above the speech bubble and mood controls.
    this.camera.lookAt(0, 0.87, 0);

    this.root = new THREE.Group();
    this.scene.add(this.root);

    this.scene.add(new THREE.HemisphereLight(0xffffff, 0xe5d9bf, 1.6));

    const keyLight = new THREE.DirectionalLight(0xffffff, 2.0);
    keyLight.position.set(2.4, 4.0, 3.2);
    this.scene.add(keyLight);

    const rimLight = new THREE.DirectionalLight(0xffe4ed, 0.5);
    rimLight.position.set(-3.0, 2.2, 1.4);
    this.scene.add(rimLight);

    const shadow = new THREE.Mesh(
      new THREE.CircleGeometry(0.34, 32),
      new THREE.MeshBasicMaterial({
        color: 0x3d2d54,
        transparent: true,
        opacity: 0.13,
        depthWrite: false
      })
    );
    shadow.rotation.x = -Math.PI / 2;
    shadow.scale.set(1, 0.5, 1);
    shadow.position.y = 0.004;
    this.scene.add(shadow);
    this.shadow = shadow;

    this.fallback = createFallbackAvatar();
    this.root.add(this.fallback.group);

    this.resizeObserver = new ResizeObserver(() => this.resize());
    this.resizeObserver.observe(canvas);
    this.resize();

    this.canvas.style.cursor = "grab";

    this.hitRegions = new UsagiHitRegionSet(this.camera, canvas);
    this.scene.add(this.hitRegions.object3d);

    this.gestures = new UsagiGestureRecognizer(this.canvas, {
      pickRegion: (clientX, clientY) => this.hitRegions.pick(clientX, clientY),
      beginWindowDrag: () => this.beginWindowDrag(),
      onGesture: this.handleGesture
    });
    this.gestures.attach();
    // Historical hook: acceptance scripts and the old UI both dispatch a plain
    // dblclick. The recogniser owns double-tap detection; this listener only
    // covers synthetically dispatched events, guarded against double firing.
    this.canvas.addEventListener("dblclick", this.handleDoubleClick);

    this.renderer.setAnimationLoop(() => this.renderFrame());
  }

  /** Load a model from a URL (shipped asset or object URL for a picked file). */
  async loadModelFromUrl(url: string, label: string): Promise<UsagiAvatarInfo> {
    this.callbacks.onStatus(`正在加载 ${label}…`);

    const loader = new GLTFLoader();
    loader.register((parser) => new VRMLoaderPlugin(parser));

    let gltf: GLTF;
    try {
      gltf = await loader.loadAsync(url);
    } catch (error) {
      this.callbacks.onError(`模型加载失败：${label}`);
      throw error;
    }

    const vrm = (gltf.userData.vrm as VRM | undefined) ?? null;
    const sceneObject = gltf.scene;

    if (vrm) {
      VRMUtils.removeUnnecessaryVertices(sceneObject);
      VRMUtils.removeUnnecessaryJoints(sceneObject);
    }

    this.detachModel();
    this.vrm = vrm;
    this.model = sceneObject;
    this.root.add(sceneObject);

    try {
      const initialBounds = new THREE.Box3().setFromObject(sceneObject);
      const initialHeight = initialBounds.getSize(new THREE.Vector3()).y;
      if (!Number.isFinite(initialHeight) || initialHeight <= 0.001) {
        throw new Error("模型包围盒无效，无法归一化尺寸");
      }
      sceneObject.scale.setScalar(MODEL_HEIGHT / initialHeight);
      sceneObject.updateMatrixWorld(true);

      const bounds = new THREE.Box3().setFromObject(sceneObject);
      const center = bounds.getCenter(new THREE.Vector3());
      sceneObject.position.x -= center.x;
      sceneObject.position.z -= center.z;
      sceneObject.position.y -= bounds.min.y;
    } catch (error) {
      this.detachModel();
      this.callbacks.onError("模型尺寸异常，已回退到占位角色");
      throw error;
    }

    sceneObject.traverse((object) => {
      object.frustumCulled = false;
    });

    this.modelBounds = new THREE.Box3().setFromObject(sceneObject);
    this.indexRig(sceneObject);
    this.hitRegions.attach(sceneObject, (name) => this.resolveHitAnchor(name));
    this.addOutline(sceneObject);
    this.setupAnimations(gltf.animations);
    this.fallback.group.visible = false;

    this.info = {
      format: vrm ? "vrm" : "glb",
      label,
      bones: this.bones.size,
      expressions: [...this.morphMeshes.keys()],
      earBones: this.hasEarBones(),
      springBones: Boolean(vrm?.springBoneManager?.joints.size)
    };

    this.callbacks.onStatus(
      vrm ? `乌萨奇已就绪 · VRM 1.0 · 点击互动` : `乌萨奇已就绪 · 点击互动`
    );
    this.callbacks.onReady(this.info);
    this.playHappy();
    return this.info;
  }

  async loadModel(file: File): Promise<UsagiAvatarInfo> {
    const url = URL.createObjectURL(file);
    try {
      return await this.loadModelFromUrl(url, file.name);
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  private indexRig(object: THREE.Object3D) {
    this.bones.clear();
    this.morphMeshes.clear();

    object.traverse((child) => {
      if ((child as THREE.Bone).isBone) {
        this.bones.set(child.name, child as THREE.Bone);
      }
      if ((child as THREE.Mesh).isMesh && child.name) {
        const mesh = child as THREE.Mesh;
        if (mesh.morphTargetDictionary) {
          this.morphMeshes.set(mesh.name, mesh);
        }
      }
    });

    const humanoid = this.vrm?.humanoid;
    const pick = (humanBone: string, rawBone: string) =>
      (humanoid?.getNormalizedBoneNode(humanBone as never) ?? null) ||
      this.bones.get(rawBone) ||
      null;

    this.poseRig = {
      head: pick("head", "Head"),
      chest: pick("chest", "Chest"),
      armLeft: pick("leftUpperArm", "Arm_L"),
      armRight: pick("rightUpperArm", "Arm_R")
    };
  }

  /**
   * Cartoon outline via inverted hull: a slightly enlarged back-face shell
   * rendered behind each solid mesh. The shell shares the source geometry and
   * skeleton so bone animation and VRM SpringBone drive it in lockstep.
   * Face detail meshes (eyes/brows/blush/mouth) are already dark line art and
   * are skipped, otherwise their shells would read as black blobs.
   */
  private addOutline(root: THREE.Object3D) {
    if (!this.outlineEnabled) return;
    const width = this.outlineWidth; // local-space; ~0.6% of the normalized character height
    const skip = /^(Eye_|Brow_|Blush_|Cheek_|Mouth|InnerEar_)/;

    // Collect first, add later: adding shells during traverse would let the
    // walker visit each new shell and recurse into an infinite outline chain.
    const sources: THREE.Mesh[] = [];
    root.traverse((child) => {
      const source = child as THREE.Mesh;
      if (source.isMesh && !skip.test(source.name) && !source.name.includes("__outline")) {
        sources.push(source);
      }
    });

    for (const source of sources) {
      const material = new THREE.MeshBasicMaterial({
        color: 0x191713,
        side: THREE.BackSide,
        fog: false,
        toneMapped: false
      });
      material.onBeforeCompile = (shader) => {
        shader.uniforms.uOutlineWidth = { value: this.outlineWidth };
        shader.vertexShader = "uniform float uOutlineWidth;\n" + shader.vertexShader;
        shader.vertexShader = shader.vertexShader.replace(
          "#include <begin_vertex>",
          "#include <begin_vertex>\ntransformed += normalize(normal) * uOutlineWidth;"
        );
        this.outlineShaders.add(shader);
      };
      material.customProgramCacheKey = () => "usagi-outline-v2";

      let outline: THREE.Mesh;
      if ((source as THREE.SkinnedMesh).isSkinnedMesh) {
        const skinned = source as THREE.SkinnedMesh;
        const shell = new THREE.SkinnedMesh(source.geometry, material);
        shell.skeleton = skinned.skeleton;
        shell.bindMatrix.copy(skinned.bindMatrix);
        shell.bindMatrixInverse.copy(skinned.bindMatrixInverse);
        outline = shell;
      } else {
        outline = new THREE.Mesh(source.geometry, material);
      }
      outline.name = `${source.name}__outline`;
      outline.frustumCulled = false;
      outline.renderOrder = (source.renderOrder || 0) - 1;
      source.add(outline);
      this.outlineMeshes.push(outline);
    }
  }

  /** Toggle the cartoon outline on the currently loaded model. */
  setOutline(enabled: boolean) {
    this.outlineEnabled = enabled;
    for (const mesh of this.outlineMeshes) mesh.visible = enabled;
  }

  /** Adjust outline width live (local-space units) for A/B visual comparison. */
  setOutlineWidth(width: number) {
    this.outlineWidth = width;
    for (const shader of this.outlineShaders) {
      const uniform = shader.uniforms.uOutlineWidth;
      if (uniform) uniform.value = width;
    }
  }

  /** Imported raw-bone actions are deliberately never attached to a VRM. */
  private setupAnimations(imported: THREE.AnimationClip[]) {
    if (this.vrm || !this.model) return;
    this.bindingErrors = [];
    for (const name of CLIP_NAMES) {
      const clip = imported.find((item) => item.name === name);
      if (clip) this.clips.set(name, clip);
    }
    if (!this.clips.has("Idle")) return; // User GLBs without our contract keep their old controller.
    // Does any imported clip drive the ear bones? If so the mixer rewrites their
    // rotation every frame, which makes an additive touch impulse safe. If not,
    // the procedural ear spring owns those bones and the impulse must go
    // through it instead, or the two would fight every frame.
    this.earAnimTracked = [...this.clips.values()].some((clip) =>
      clip.tracks.some(
        (track) => /^Ear_[LR]_/.test(track.name) && track.name.endsWith(".quaternion")
      )
    );
    this.mixer = new THREE.AnimationMixer(this.model);
    this.animationGeneration++;
    for (const [name, source] of this.clips) {
      const boneTracks: THREE.KeyframeTrack[] = [];
      const faceTracks: THREE.KeyframeTrack[] = [];
      for (const track of source.tracks) {
        const path = THREE.PropertyBinding.parseTrackName(track.name);
        const node = THREE.PropertyBinding.findNode(this.model, path.nodeName) as THREE.Object3D | null;
        if (!node) {
          this.bindingErrors.push(`${name}: ${track.name}`);
          continue;
        }
        if (path.propertyName === "morphTargetInfluences") {
          if (name !== "Idle" && name !== "EarWiggle" &&
              (name !== "Blink" || node.name === "Eye_L" || node.name === "Eye_R")) {
            faceTracks.push(track.clone());
          }
        } else if (name !== "Blink" && (node as THREE.Bone).isBone &&
                   ["quaternion", "position", "scale"].includes(path.propertyName)) {
          boneTracks.push(track.clone());
        }
      }
      if (boneTracks.length) {
        const action = this.mixer.clipAction(new THREE.AnimationClip(`${name}:body`, source.duration, boneTracks));
        action.setLoop(name === "Idle" || name === "Sleep" ? THREE.LoopRepeat : THREE.LoopOnce, Infinity);
        action.clampWhenFinished = true;
        this.baseActions.set(name, action);
      }
      if (faceTracks.length) {
        const action = this.mixer.clipAction(new THREE.AnimationClip(`${name}:face`, source.duration, faceTracks));
        action.setLoop(name === "Sleep" ? THREE.LoopRepeat : THREE.LoopOnce, Infinity);
        action.clampWhenFinished = name === "Sleep";
        this.faceActions.set(name, action);
      }
    }
    this.mixer.addEventListener("finished", (event) => {
      if (this.animationPaused) return;
      if (this.currentClip && this.baseActions.get(this.currentClip) === event.action) {
        this.playClip(this.mode === "sleepy" ? "Sleep" : "Idle");
      }
    });
    this.root.position.y = 0;
    this.nextBlinkAt = this.elapsed + 2.4;
    this.nextEarWiggleAt = this.elapsed + 8;
    this.playClip(this.mode === "sleepy" ? "Sleep" : "Idle", 0);
  }

  private stopFaceActions() {
    for (const action of this.faceActions.values()) action.stop();
  }

  private playClip(name: UsagiClip, fade = 0.22): boolean {
    if (!this.mixer) return false;
    if (name === "Blink") {
      if (this.expressionHold || this.currentClip === "Happy" || this.currentClip === "Sleep" || this.elapsed < this.surprisedUntil) return false;
      const blink = this.faceActions.get(name);
      if (!blink) return false;
      blink.reset().setEffectiveWeight(1).play();
      return true;
    }
    const next = this.baseActions.get(name);
    if (!next) return false;
    // Only one skeleton action is the target. Stop stale outgoing actions before
    // restarting a quick interaction, but allow the current pose to crossfade.
    for (const [key, action] of this.baseActions) {
      if (key !== this.currentClip && action !== next) action.stop();
    }
    const previous = this.currentClip ? this.baseActions.get(this.currentClip) : null;
    next.reset().setEffectiveTimeScale(1).setEffectiveWeight(1).play();
    if (previous && previous !== next) {
      if (fade > 0) {
        next.crossFadeFrom(previous, fade, false);
      } else {
        // An instant switch has no fade to retire the outgoing action. Leaving it
        // running would keep it at weight 1 and blend two poses together, which
        // is exactly the residue that "instant" transitions are meant to avoid.
        previous.stop();
      }
    }
    this.currentClip = name;
    this.stopFaceActions();
    if (!this.expressionHold && this.elapsed >= this.surprisedUntil) {
      for (const expression of Object.keys(MORPH_EXPRESSIONS)) this.applyExpression(expression, 0);
      this.faceActions.get(name)?.reset().setEffectiveWeight(1).play();
    }
    return true;
  }

  private updateAnimation(delta: number) {
    if (!this.mixer || this.animationPaused) return;
    if (!this.blinkSuppressed && this.mode !== "sleepy" && this.elapsed >= this.nextBlinkAt) {
      this.playClip("Blink");
      this.nextBlinkAt = this.elapsed + 2.6 + Math.random() * 3.4;
    }
    if (this.mode !== "sleepy" && this.currentClip === "Idle" && this.elapsed >= this.nextEarWiggleAt) {
      this.playClip("EarWiggle");
      this.nextEarWiggleAt = this.elapsed + 8 + Math.random() * 7;
    }
    // Stop face bindings for a forced expression instead of mutating a constant
    // mixer output: PropertyMixer caches unchanged arrays and would not restore
    // them. "Surprised" and "annoyed" share this path — they are the same
    // mechanism with a different morph set, so they cannot both hold the face.
    const overrideName = this.faceOverrideExpression();
    const overrideActive = overrideName !== null;
    if (!this.expressionHold && overrideActive !== this.surpriseFaceOverride) {
      this.stopFaceActions();
      for (const expression of Object.keys(MORPH_EXPRESSIONS)) this.applyExpression(expression, 0);
      this.surpriseFaceOverride = overrideActive;
      if (!overrideActive && this.currentClip) this.resumeFaceAction();
    }
    this.mixer.update(delta);
    if (this.expressionHold) return;
    if (overrideName) {
      this.applyExpression(overrideName, 1);
    } else if (this.currentClip === "Happy") {
      // Existing expression semantics use a 0.9 happy maximum.
      for (const [meshName, targetName] of MORPH_EXPRESSIONS.happy ?? []) {
        const mesh = this.morphMeshes.get(meshName);
        const index = mesh?.morphTargetDictionary?.[targetName];
        if (index !== undefined && mesh?.morphTargetInfluences) mesh.morphTargetInfluences[index] = Math.min(0.9, mesh.morphTargetInfluences[index] ?? 0);
      }
    }
  }

  private updateCameraFraming(delta: number, immediate = false) {
    const pose = this.mixer ? this.currentClip : null;
    // Happy must fit both its jump apex and its standing landing, not only
    // the .5s showcase frame. Keep a little extra room for the ears and feet.
    const distance = pose === "Sleep" ? 6 : pose === "Happy" ? 6.3 : 5;
    const targetHeight = pose === "Sleep" ? 0.55 : pose === "Happy" ? 0.88 : 0.87;
    const blend = immediate ? 1 : 1 - Math.exp(-delta * 8);
    this.camera.position.lerp(new THREE.Vector3(0, 1.02, distance), blend);
    this.cameraTarget.lerp(new THREE.Vector3(0, targetHeight, 0), blend);
    this.camera.lookAt(this.cameraTarget);
    this.camera.updateMatrixWorld(true);
  }

  /** Debug-only on-demand projection of actual skinned/morphed vertices. */
  debugGetProjectedBounds() {
    if (!this.model) return null;
    this.model.updateWorldMatrix(true, true);
    this.model.traverse((object) => {
      if ((object as THREE.SkinnedMesh).isSkinnedMesh) (object as THREE.SkinnedMesh).skeleton.update();
    });
    const bounds = new THREE.Box3().setFromObject(this.model, true);
    if (bounds.isEmpty()) return null;
    const rect = this.canvas.getBoundingClientRect();
    const projected = new THREE.Box2();
    for (const x of [bounds.min.x, bounds.max.x]) {
      for (const y of [bounds.min.y, bounds.max.y]) {
        for (const z of [bounds.min.z, bounds.max.z]) {
          const point = new THREE.Vector3(x, y, z).project(this.camera);
          projected.expandByPoint(new THREE.Vector2((point.x + 1) * rect.width / 2, (1 - point.y) * rect.height / 2));
        }
      }
    }
    return { left: projected.min.x, top: projected.min.y, right: projected.max.x, bottom: projected.max.y, viewportWidth: rect.width, viewportHeight: rect.height };
  }

  /**
   * Put the face back on the clip that owns the current posture.
   *
   * `currentClip` is not the same thing as "the posture": transient clips
   * (`Blink`, `EarWiggle`) take it over for a second and have no face track of
   * their own. Resuming from `currentClip` alone therefore restored nothing
   * whenever a wiggle had landed inside a forced expression — which is why the
   * Sleep face could stay at 0 for ever after a surprise, and why that showed
   * up as a hang rather than as a wrong value. When the current clip has no
   * face action, fall back to the clip the mode implies; for `sleepy` the face
   * is driven by `updateExpressions`, so leaving it alone is correct there.
   */
  private resumeFaceAction() {
    if (!this.currentClip) return;
    const face = this.faceActions.get(this.currentClip);
    if (face) {
      face.reset().play();
      face.time = this.baseActions.get(this.currentClip)?.time ?? 0;
      return;
    }
    if (this.mode === "sleepy") return;
    const loop = this.faceActions.get("Idle");
    if (loop) {
      loop.reset().play();
      loop.time = this.baseActions.get("Idle")?.time ?? 0;
    }
  }

  /** Reserved mouth control only: this does not start audio or any service. */
  setSpeaking(active: boolean) {
    this.speaking = active;
    // Apply/reset in the render pipeline, respecting expressionHold and VRM's
    // expression update order. No hidden controller writes while held.
  }

  debugPlayClip(name: UsagiClip): boolean {
    this.animationPaused = false;
    return this.playClip(name, 0);
  }

  /** Freeze automatic scheduling and sample a clip deterministically. */
  debugSampleClip(name: UsagiClip, time: number) {
    if (!this.mixer) return this.getDebugState();
    for (const action of this.baseActions.values()) action.stop();
    this.stopFaceActions();
    this.currentClip = null;
    this.surprisedUntil = 0;
    this.surpriseFaceOverride = false;
    if (!this.expressionHold) {
      for (const expression of Object.keys(MORPH_EXPRESSIONS)) this.applyExpression(expression, 0);
    }
    this.animationPaused = false;
    this.playClip(name, 0);
    const body = this.baseActions.get(name);
    const face = this.faceActions.get(name);
    for (const action of [body, face]) {
      if (!action) continue;
      action.time = THREE.MathUtils.clamp(time, 0, Math.max(0, action.getClip().duration - 0.00001));
      action.paused = true;
    }
    this.mixer.update(0);
    // Blink has no body action; frame the retained standing body like Idle.
    this.updateCameraFraming(0, true);
    this.animationPaused = true;
    return this.getDebugState();
  }

  debugResumeAnimation() {
    this.animationPaused = false;
    this.playClip(this.mode === "sleepy" ? "Sleep" : "Idle", 0);
  }

  private hasEarBones(): boolean {
    return EAR_SEGMENTS.every(
      (segment) =>
        this.bones.has(`Ear_L_${segment}`) && this.bones.has(`Ear_R_${segment}`)
    );
  }

  setMode(mode: UsagiMode) {
    const unchanged = this.mode === mode;
    this.mode = mode;
    if (this.mixer) {
      // A celebration is already playing. Restarting the loop here is what cut
      // "开心摇耳" short: the study layer re-issues `setMode("idle")` on every
      // command that touches the timer and on every sampler tick, and each call
      // restarted Idle, taking the Happy clip down with it after ~380 ms
      // instead of the 1.4 s it is meant to last. `updateAnimation` already
      // retires Happy on its own schedule and falls back to the loop for the
      // current mode, so the only thing needed here is to leave it alone.
      //
      // `sleepy` deliberately keeps the old unconditional behaviour: it is the
      // rest posture, and a repeat request for it must still produce the Sleep
      // clip (a hold released while the mode is already sleepy re-asserts it).
      if (mode === "sleepy") this.playClip("Sleep");
      else if (this.currentClip !== "Happy" && !unchanged) this.playClip("Idle");
    }
    const label =
      mode === "listening" ? "倾听中 · 耳朵立起" : mode === "sleepy" ? "困倦中 · 慢慢呼吸" : "乌萨奇已就绪 · 点击互动";
    this.callbacks.onStatus(label);
  }

  getMode(): UsagiMode {
    return this.mode;
  }

  getInfo(): UsagiAvatarInfo {
    return this.info;
  }

  /**
   * Structured runtime state for automated checks. Only registered in dev
   * builds so a shipped app exposes no internals.
   */
  getDebugState() {
    const humanoidBones = [
      "hips", "spine", "head",
      "leftUpperArm", "leftLowerArm", "leftHand",
      "rightUpperArm", "rightLowerArm", "rightHand",
      "leftUpperLeg", "leftLowerLeg", "leftFoot",
      "rightUpperLeg", "rightLowerLeg", "rightFoot"
    ] as const;

    const manager = this.vrm?.expressionManager;
    const expressions = manager
      ? ["blink", "happy", "surprised", "sleepy"].filter((name) => manager.getExpression(name) !== null)
      : [];

    const earRotations = (["L", "R"] as const).map((side) => {
      const bone = this.bones.get(`Ear_${side}_Mid`);
      return bone ? Number(bone.rotation.x.toFixed(4)) : null;
    });

    const morphWeights: Record<string, number> = {};
    for (const meshName of ["Eye_L", "Eye_R", "Mouth"]) {
      const mesh = this.morphMeshes.get(meshName);
      if (!mesh?.morphTargetDictionary || !mesh.morphTargetInfluences) continue;
      for (const targetName of ["blink", "happy", "surprised", "sleepy", "aa"]) {
        const index = mesh.morphTargetDictionary[targetName];
        if (index === undefined) continue;
        morphWeights[`${meshName}.${targetName}`] = Number(
          (mesh.morphTargetInfluences[index] ?? 0).toFixed(3)
        );
      }
    }

    // meta is a VRM0/VRM1 union; read the VRM 1.0 fields defensively.
    const meta = (this.vrm?.meta ?? null) as
      | { metaVersion?: string; name?: string; licenseUrl?: string }
      | null;

    return {
      format: this.info.format,
      mode: this.mode,
      animation: {
        driver: this.mixer ? "mixer" : this.vrm ? "vrm-procedural" : "procedural",
        clips: [...this.clips].map(([name, clip]) => ({ name, duration: clip.duration, tracks: clip.tracks.map((track) => track.name) })),
        currentClip: this.currentClip,
        activeActions: [...this.baseActions.values(), ...this.faceActions.values()]
          .filter((action) => action.isRunning() || (action.enabled && action.paused))
          .map((action) => ({ name: action.getClip().name, time: action.time, weight: action.getEffectiveWeight(), running: action.isRunning() })),
        bindingErrors: [...this.bindingErrors],
        generation: this.animationGeneration,
        paused: this.animationPaused,
        speaking: this.speaking,
        framing: {
          position: this.camera.position.toArray(),
          target: this.cameraTarget.toArray()
        },
        boneQuaternions: Object.fromEntries([...this.bones].map(([name, bone]) => [name, bone.quaternion.toArray().map((value) => Number(value.toFixed(5)))]))
      },
      bones: this.bones.size,
      morphMeshes: [...this.morphMeshes.keys()],
      earRotations,
      morphWeights,
      modelHeight: Number(this.modelBounds.getSize(new THREE.Vector3()).y.toFixed(3)),
      modelGrounded: Math.abs(this.modelBounds.min.y) < 0.02,
      modelCenteredX: Math.abs(this.modelBounds.getCenter(new THREE.Vector3()).x) < 0.05,
      hasModel: this.model !== null,
      interaction: this.getInteractionState(),
      vrm: this.vrm
        ? {
            metaVersion: meta?.metaVersion ?? null,
            name: meta?.name ?? null,
            licenseUrl: meta?.licenseUrl ?? null,
            humanoidBones: humanoidBones.filter((name) => this.vrm?.humanoid?.getRawBoneNode(name)),
            expressions,
            springJoints: this.vrm.springBoneManager?.joints.size ?? 0
          }
        : null
    };
  }

  /**
   * GPU resource snapshot for material/size regression checks (dev only).
   * Mirrors what the renderer actually holds upload-on-demand, so texture and
   * geometry counters are a fair proxy for VRAM pressure between variants.
   */
  getRenderStats() {
    const info = this.renderer.info;
    return {
      memory: {
        geometries: info.memory.geometries,
        textures: info.memory.textures
      },
      render: {
        calls: info.render.calls,
        triangles: info.render.triangles,
        points: info.render.points,
        lines: info.render.lines
      },
      programs: info.programs?.length ?? 0,
      canvas: {
        width: this.renderer.domElement.width,
        height: this.renderer.domElement.height
      }
    };
  }

  /** Force an expression for verification; returns the applied weight. */
  debugSetExpression(name: string, value: number): number {
    const manager = this.vrm?.expressionManager;
    if (manager && manager.getExpression(name)) {
      manager.setValue(name, value);
      return manager.getValue(name) ?? 0;
    }
    for (const [meshName, targetName] of MORPH_EXPRESSIONS[name] ?? []) {
      this.setMorph(meshName, targetName, value);
    }
    return value;
  }

  /** Stop the controller overwriting expressions so tests can assert bindings. */
  debugHoldExpressions(enabled: boolean) {
    this.expressionHold = enabled;
    if (!this.mixer) return;
    if (enabled) {
      // Deactivating a PropertyMixer restores its original binding values.
      // Preserve the displayed pose first so "hold" really freezes it.
      const held = [...this.morphMeshes.values()].map((mesh) => ({ mesh, weights: mesh.morphTargetInfluences?.slice() }));
      this.stopFaceActions();
      for (const { mesh, weights } of held) {
        if (weights && mesh.morphTargetInfluences) {
          for (let index = 0; index < weights.length; index++) mesh.morphTargetInfluences[index] = weights[index] ?? 0;
        }
      }
    } else {
      for (const expression of Object.keys(MORPH_EXPRESSIONS)) this.applyExpression(expression, 0);
      this.surpriseFaceOverride = false;
      if (this.elapsed >= this.surprisedUntil) this.resumeFaceAction();
    }
  }

  /** Freeze automatic blinking so a capture always shows open eyes. */
  debugSetAutoBlink(enabled: boolean) {
    this.blinkSuppressed = !enabled;
    if (!enabled) {
      this.blinkWeight = 0;
      this.applyExpression("blink", 0);
      this.nextBlinkAt = Number.POSITIVE_INFINITY;
    } else {
      this.nextBlinkAt = this.elapsed + 2.4;
    }
    return !this.blinkSuppressed;
  }

  /** Weight of a named morph target on a named mesh, or 0 when unavailable. */
  private setMorph(meshName: string, targetName: string, weight: number) {
    const mesh = this.morphMeshes.get(meshName);
    if (!mesh?.morphTargetDictionary || !mesh.morphTargetInfluences) return;
    const index = mesh.morphTargetDictionary[targetName];
    if (index === undefined) return;
    mesh.morphTargetInfluences[index] = weight;
  }

  private setEyeMorph(targetName: string, weight: number) {
    for (const meshName of EYE_MESHES) this.setMorph(meshName, targetName, weight);
  }

  private updateBlink(delta: number) {
    if (this.blinkSuppressed || this.mode === "sleepy") {
      // Open the eyes immediately instead of easing shut on the next frame.
      this.blinkWeight = 0;
      return;
    }

    if (this.elapsed >= this.nextBlinkAt) {
      this.blinkStartedAt = this.elapsed;
      this.nextBlinkAt = this.elapsed + 2.6 + Math.random() * 3.4;
    }

    const duration = 0.15;
    const progress = this.elapsed - this.blinkStartedAt;
    const target = progress >= 0 && progress <= duration ? Math.sin((progress / duration) * Math.PI) : 0;
    this.blinkWeight += (target - this.blinkWeight) * Math.min(1, delta * 40);
  }

  /** Damped spring for the two ear chains; VRM uses its own SpringBone instead. */
  private updateEars(delta: number) {
    if (!this.hasEarBones()) return;
    if (this.vrm?.springBoneManager?.joints.size) return;

    const happy = this.elapsed < this.happyUntil;
    const listening = this.mode === "listening";
    const sleepy = this.mode === "sleepy";

    for (const side of ["L", "R"] as const) {
      const sway = Math.sin(this.elapsed * (sleepy ? 0.7 : 1.25) + (side === "L" ? 0 : 0.9));
      const direction = side === "L" ? 1 : -1;
      const baseTarget = sleepy ? -0.42 : listening ? 0.1 : sway * 0.16;
      const bounce = happy ? Math.sin(this.elapsed * 16 + (side === "L" ? 0 : 0.6)) * 0.2 : 0;
      const target = baseTarget + bounce + direction * (listening ? 0.06 : 0);

      const state = this.earState[side];
      const stiffness = sleepy ? 26 : 42;
      const damping = 8.5;
      state.velocity += (target - state.angle) * stiffness * delta;
      state.velocity *= Math.max(0, 1 - damping * delta);
      state.angle += state.velocity * delta;

      for (const [segmentIndex, segment] of EAR_SEGMENTS.entries()) {
        const bone = this.bones.get(`Ear_${side}_${segment}`);
        if (!bone) continue;
        const falloff = 0.42 + segmentIndex * 0.38;
        bone.rotation.x = state.angle * falloff * 0.55;
        bone.rotation.z = direction * state.angle * falloff * 0.22;
      }
    }
  }

  private updateBody(delta: number) {
    const breathing = this.mode === "sleepy" ? 0.55 : 1.35;
    const amplitude = this.mode === "sleepy" ? 0.02 : 0.013;
    const bob = Math.sin(this.elapsed * breathing) * amplitude;

    this.root.position.y = bob;

    const head = this.poseRig.head;
    if (head) {
      const tilt = this.mode === "listening" ? -0.12 : 0;
      const targetX = Math.sin(this.elapsed * 0.85) * 0.06 + tilt;
      head.rotation.x += (targetX - head.rotation.x) * Math.min(1, delta * 6);
      head.rotation.y = Math.sin(this.elapsed * 0.55) * 0.13;
      head.rotation.z = Math.sin(this.elapsed * 0.42) * 0.02;
    }

    const chest = this.poseRig.chest;
    if (chest) {
      chest.rotation.x = Math.sin(this.elapsed * breathing * 0.5) * 0.012;
    }

    const armLeft = this.poseRig.armLeft;
    const armRight = this.poseRig.armRight;
    if (armLeft && armRight) {
      const happy = this.elapsed < this.happyUntil;
      const swing = happy ? Math.sin(this.elapsed * 15) * 0.32 : Math.sin(this.elapsed * 1.3) * 0.06;
      armLeft.rotation.z = -0.2 - swing;
      armRight.rotation.z = 0.2 + swing * 0.7;
    }
  }

  /** Apply an expression through VRM's manager, or morph weights for plain GLB. */
  private applyExpression(name: string, weight: number) {
    const manager = this.vrm?.expressionManager;
    if (manager && manager.getExpression(name)) {
      manager.setValue(name, weight);
      return;
    }

    for (const [meshName, targetName] of MORPH_EXPRESSIONS[name] ?? []) {
      this.setMorph(meshName, targetName, weight);
    }
  }

  private updateExpressions() {
    if (this.expressionHold) return;

    const happy = this.elapsed < this.happyUntil ? 1 : 0;
    const surprised = this.elapsed < this.surprisedUntil ? 1 : 0;
    const angry = this.elapsed < this.annoyedUntil ? 1 : 0;
    const sleepy = this.mode === "sleepy" ? 1 : 0;

    this.applyExpression("happy", happy * 0.9 * (1 - surprised) * (1 - angry));
    this.applyExpression("surprised", surprised);
    this.applyExpression("angry", angry);
    this.applyExpression("sleepy", sleepy);
    this.applyExpression("blink", this.mode === "sleepy" ? 0 : this.blinkWeight);
  }

  /** Forced face expression currently taking over, if any. */
  private faceOverrideExpression(): string | null {
    if (this.elapsed < this.surprisedUntil) return "surprised";
    if (this.elapsed < this.annoyedUntil) return "angry";
    return null;
  }

  private renderFrame() {
    if (this.disposed) return;

    const delta = Math.min(this.clock.getDelta(), 0.05);
    this.elapsed += delta;

    if (this.mixer) {
      this.updateAnimation(delta);
    } else {
      this.updateBlink(delta);
      this.updateBody(delta);
      this.updateEars(delta);
      this.updateExpressions();
    }
    const speakingWeight = !this.expressionHold && !this.animationPaused && (this.speaking || this.speakingApplied)
      ? this.speaking ? 0.2 + Math.abs(Math.sin(this.elapsed * 13)) * 0.45 : 0
      : null;
    const speakingManager = this.vrm?.expressionManager;
    const managedMouth = Boolean(speakingManager?.getExpression("aa"));
    if (speakingWeight !== null && managedMouth) speakingManager?.setValue("aa", speakingWeight);

    if (this.vrm) {
      this.vrm.update(delta);
    }
    if (speakingWeight !== null) {
      // A custom VRM may not register an aa expression. In that case a named
      // mouth morph is the fallback, after VRM has updated its own bindings.
      if (!managedMouth) this.setMorph("Mouth", "aa", speakingWeight);
      this.speakingApplied = this.speaking;
    }

    if (!this.animationPaused) this.updateCameraFraming(delta);
    this.shadow.scale.set(1 + Math.sin(this.elapsed * 1.35) * 0.02, 0.5, 1);

    // Pose is final from here on: run the touch impulses, then re-seat the hit
    // proxies so a click this frame tests against the pose the user can see.
    this.updateEarImpulse(delta);
    this.updateSquash();
    this.hitRegions.update();

    this.renderer.render(this.scene, this.camera);
  }

  playHappy() {
    this.happyUntil = this.elapsed + 1.4;
    // Repeated petting events arrive every few strokes; restarting the clip each
    // time would visibly stutter. Extend the window and let the clip run out.
    if (this.mixer && this.currentClip !== "Happy") this.playClip("Happy");
  }

  playSurprised() {
    this.surprisedUntil = this.elapsed + 0.9;
    for (const side of ["L", "R"] as const) {
      this.earState[side].velocity += (side === "L" ? 1 : -1) * 3.4;
    }
  }

  // ---------------------------------------------------------------------------
  // V0.3 interaction surface
  // ---------------------------------------------------------------------------

  /**
   * Contract bone name → object in the loaded rig. The shipped GLB uses the
   * plain names; a user VRM resolves through its humanoid map. Ears have no
   * humanoid equivalent, so those regions simply go inactive on a foreign VRM
   * instead of throwing.
   */
  private resolveHitAnchor(name: string): THREE.Object3D | null {
    const direct = this.bones.get(name);
    if (direct) return direct;

    const humanoid = this.vrm?.humanoid;
    if (!humanoid) return null;
    const viaHumanoid: Record<string, string> = {
      Head: "head",
      BodyRoot: "hips",
      Chest: "chest",
      Arm_L: "leftUpperArm",
      Hand_L: "leftHand",
      Arm_R: "rightUpperArm",
      Hand_R: "rightHand",
      Foot_L: "leftFoot",
      Foot_R: "rightFoot"
    };
    const human = viaHumanoid[name];
    return human ? ((humanoid.getNormalizedBoneNode(human as never) as THREE.Object3D | null) ?? null) : null;
  }

  /** Native window drag, only meaningful inside Tauri. */
  private beginWindowDrag(): Promise<void> | null {
    if (!isTauri()) return null;
    this.callbacks.onStatus("搬运中 · 松手放到新位置");
    return getCurrentWindow()
      .startDragging()
      .catch((error) => {
        console.warn("Window drag failed:", error);
      });
  }

  private handleGesture = (event: UsagiGestureEvent) => {
    this.lastGesture = event;
    this.gestureCount += 1;
    this.gestureLog.unshift(event);
    if (this.gestureLog.length > 40) this.gestureLog.length = 40;
    if (event.region) this.lastRegion = event.region;

    switch (event.type) {
      case "tap":
        this.reactToRegion(event.region, "tap");
        // Legacy hook: the shell still owns the random tap bubble.
        this.callbacks.onTap();
        break;
      case "doubleTap":
        this.lastDoubleTapAt = Date.now();
        this.playSurprised();
        this.callbacks.onStatus("乌萨奇被吓到了 · 耳朵竖起");
        break;
      case "holdStart":
        this.reactToRegion(event.region, "hold");
        break;
      case "pet":
        this.reactToRegion(event.region, "pet");
        break;
      case "dragStart":
        this.callbacks.onStatus("搬运中 · 松手放到新位置");
        break;
      case "dragEnd":
        this.playDragRelease();
        break;
      case "cancel":
        this.releaseInteraction();
        break;
      default:
        break;
    }

    this.callbacks.onInteraction?.(event);
  };

  private reactToRegion(region: UsagiHitRegionId | null, kind: "tap" | "hold" | "pet") {
    switch (region) {
      case "Head":
        this.petHead(kind);
        return;
      case "LeftEar":
        this.touchEar("L", kind === "tap" ? 1 : 0.7);
        return;
      case "RightEar":
        this.touchEar("R", kind === "tap" ? 1 : 0.7);
        return;
      case "LeftCheek":
        this.pokeCheek("L");
        return;
      case "RightCheek":
        this.pokeCheek("R");
        return;
      case "Belly":
        this.touchBelly();
        return;
      case "LeftArm":
        this.nudgeLimb("左手臂");
        return;
      case "RightArm":
        this.nudgeLimb("右手臂");
        return;
      case "LeftFoot":
        this.nudgeLimb("左脚");
        return;
      case "RightFoot":
        this.nudgeLimb("右脚");
        return;
      default:
        return;
    }
  }

  /** 摸头。重复抚摸只续期，不重启 Happy，避免连击时姿态抖动。 */
  petHead(kind: "tap" | "hold" | "pet" = "tap") {
    this.playHappy();
    this.annoyedUntil = 0;
    const label =
      kind === "pet" ? "被摸得很舒服 · 一直摸下去" : kind === "hold" ? "被按住头 · 一动不动" : "摸头成功 · 好开心";
    this.callbacks.onStatus(label);
  }

  /**
   * Per-side ear reaction. The two ears are driven independently: a touch only
   * writes that side's impulse, so the other ear keeps its idle sway.
   */
  touchEar(side: "L" | "R", strength = 1) {
    this.nudgeEar(side, strength);
    this.callbacks.onStatus(
      side === "L" ? "摸了左耳 · 左边耳朵抖了一下" : "摸了右耳 · 右边耳朵抖了一下"
    );
  }

  private nudgeEar(side: "L" | "R", strength: number) {
    if (this.earAnimTracked) {
      // Clips own the ear bones this frame, so an additive offset is safe and
      // self-clearing: the mixer rewrites the base rotation every frame.
      this.earImpulse[side] += 0.4 * strength;
      this.earImpulseVelocity[side] += 1.2 * strength;
    } else {
      // Procedural spring owns the bones; injecting velocity is its native input.
      this.earState[side].velocity += 3 * strength;
    }
  }

  /** 戳脸颊：短暂惊讶 + 同侧耳朵抖一下。 */
  pokeCheek(side: "L" | "R") {
    this.surprisedUntil = Math.max(this.surprisedUntil, this.elapsed + 0.5);
    this.nudgeEar(side, 0.8);
    this.callbacks.onStatus(
      side === "L" ? "戳了左脸颊 · 有点惊讶" : "戳了右脸颊 · 有点惊讶"
    );
  }

  /** 摸肚子：Happy + 一次软弹的纵向挤压。 */
  touchBelly() {
    this.playHappy();
    this.squashStartedAt = this.elapsed;
    this.squashUntil = this.elapsed + 0.42;
    this.callbacks.onStatus("摸了摸肚子 · 软软的");
  }

  /** Arms and feet share the happy bounce; the region is what differs. */
  private nudgeLimb(label: string) {
    this.playHappy();
    this.callbacks.onStatus(`戳了${label} · 跟着晃了晃`);
  }

  /** 生气：angry 表情接管 1.8 秒，配一个短促的摇头。 */
  playAnnoyed() {
    this.surprisedUntil = 0;
    this.annoyedUntil = this.elapsed + 1.8;
    this.headShakeUntil = this.elapsed + 1.1;
    this.callbacks.onStatus("被逗烦了 · 眉毛皱起来");
  }

  /** 拖拽松手。 */
  playDragRelease() {
    this.playHappy();
    this.callbacks.onStatus("放下啦 · 我就待在这里");
  }

  /** Drop every transient interaction offset without replying a clip. */
  private releaseInteraction() {
    this.earImpulse.L = 0;
    this.earImpulse.R = 0;
    this.earImpulseVelocity.L = 0;
    this.earImpulseVelocity.R = 0;
    for (const side of ["L", "R"] as const) {
      this.earState[side].angle = 0;
      this.earState[side].velocity = 0;
    }
    this.annoyedUntil = 0;
    this.headShakeUntil = 0;
    this.squashUntil = 0;
    this.root.scale.setScalar(1);
  }

  /** 调试面板 / 验收用的完全复位。 */
  resetInteraction() {
    this.releaseInteraction();
    this.surprisedUntil = 0;
    this.happyUntil = 0;
    this.squashStartedAt = -1;
    this.lastGesture = null;
    this.gestures?.reset("api");
    if (this.mixer) {
      this.animationPaused = false;
      this.playClip(this.mode === "sleepy" ? "Sleep" : "Idle", 0);
    }
    this.callbacks.onStatus("互动状态已重置");
  }

  /** Additive ear/head impulses, applied after the mixer has written the pose. */
  private updateEarImpulse(delta: number) {
    // Head shake rides the same additive pass: cheap, and it cannot leave a
    // residue because the mixer overwrites the head every frame.
    if (this.headShakeUntil > this.elapsed && this.earAnimTracked) {
      const head = this.poseRig.head ?? this.bones.get("Head");
      if (head) head.rotation.z += Math.sin(this.elapsed * 26) * 0.055;
    }

    const energy =
      Math.abs(this.earImpulse.L) +
      Math.abs(this.earImpulse.R) +
      Math.abs(this.earImpulseVelocity.L) +
      Math.abs(this.earImpulseVelocity.R);
    if (energy < 1e-4) {
      this.earImpulse.L = 0;
      this.earImpulse.R = 0;
      this.earImpulseVelocity.L = 0;
      this.earImpulseVelocity.R = 0;
      return;
    }
    if (!this.earAnimTracked || !this.hasEarBones()) return;

    for (const side of ["L", "R"] as const) {
      const stiffness = 46;
      const damping = 9;
      this.earImpulseVelocity[side] += (0 - this.earImpulse[side]) * stiffness * delta;
      this.earImpulseVelocity[side] *= Math.max(0, 1 - damping * delta);
      this.earImpulse[side] += this.earImpulseVelocity[side] * delta;

      const direction = side === "L" ? 1 : -1;
      for (const [index, segment] of EAR_SEGMENTS.entries()) {
        const bone = this.bones.get(`Ear_${side}_${segment}`);
        if (!bone) continue;
        const falloff = 0.42 + index * 0.38;
        bone.rotation.x += this.earImpulse[side] * falloff;
        bone.rotation.z += direction * this.earImpulse[side] * falloff * 0.35;
      }
    }
  }

  /** Brief vertical squash used by the belly response. */
  private updateSquash() {
    if (this.squashStartedAt < 0 || this.elapsed >= this.squashUntil) {
      if (this.squashStartedAt >= 0) {
        this.root.scale.setScalar(1);
        this.squashStartedAt = -1;
      }
      return;
    }
    const span = Math.max(0.001, this.squashUntil - this.squashStartedAt);
    const progress = THREE.MathUtils.clamp(
      (this.elapsed - this.squashStartedAt) / span,
      0,
      1
    );
    const amount = Math.sin(Math.PI * progress) * 0.06;
    this.root.scale.set(1 + amount * 0.6, 1 - amount, 1 + amount * 0.6);
  }

  setHitRegionsVisible(visible: boolean) {
    this.hitRegions.setDebugVisible(visible);
    this.callbacks.onStatus(visible ? "命中区域可视化 · 已显示" : "命中区域可视化 · 已隐藏");
  }

  areHitRegionsVisible(): boolean {
    return this.hitRegions.isDebugVisible();
  }

  /**
   * Packed alpha mask for the Win32 `WM_NCHITTEST` handler.
   *
   * The native window asks Rust whether a point belongs to the character or the
   * UI; Rust cannot see the WebGL buffer, so the renderer publishes a small
   * binary mask. Coordinates are row-major from the top-left to match client
   * coordinates; `readPixels` itself starts at the bottom-left.
   */
  readAlphaMask(maxWidth = 105, maxHeight = 170, threshold = 16): {
    width: number;
    height: number;
    bits: string;
  } | null {
    const gl = this.renderer.getContext();
    const sourceWidth = gl.drawingBufferWidth;
    const sourceHeight = gl.drawingBufferHeight;
    if (sourceWidth < 2 || sourceHeight < 2) return null;

    const pixels = new Uint8Array(sourceWidth * sourceHeight * 4);
    gl.readPixels(
      0,
      0,
      sourceWidth,
      sourceHeight,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      pixels
    );

    const width = Math.min(maxWidth, sourceWidth);
    const height = Math.min(maxHeight, sourceHeight);
    const packed = new Uint8Array(Math.ceil((width * height) / 8));
    for (let y = 0; y < height; y += 1) {
      const sourceY = sourceHeight - 1 - Math.floor(((y + 0.5) * sourceHeight) / height);
      for (let x = 0; x < width; x += 1) {
        const sourceX = Math.floor(((x + 0.5) * sourceWidth) / width);
        const alpha = pixels[(sourceY * sourceWidth + sourceX) * 4 + 3] ?? 0;
        if (alpha > threshold) {
          const index = y * width + x;
          packed[index >> 3] |= 1 << (index & 7);
        }
      }
    }

    let bits = "";
    for (const byte of packed) bits += byte.toString(16).padStart(2, "0");
    return { width, height, bits };
  }

  /** Region + gesture snapshot for the debug panel and acceptance scripts. */
  getInteractionState() {
    return {
      regions: this.hitRegions.describe(),
      ready: this.hitRegions.isReady,
      debugVisible: this.hitRegions.isDebugVisible(),
      gesture: this.lastGesture,
      gestureCount: this.gestureCount,
      history: this.gestureLog.slice(0, 16),
      lastRegion: this.lastRegion,
      live: this.gestures?.getState() ?? null,
      earImpulse: { L: Number(this.earImpulse.L.toFixed(4)), R: Number(this.earImpulse.R.toFixed(4)) },
      rootScale: [this.root.scale.x, this.root.scale.y, this.root.scale.z].map((v) =>
        Number(v.toFixed(4))
      ),
      annoyed: this.elapsed < this.annoyedUntil,
      headShake: this.elapsed < this.headShakeUntil,
      earAnimTracked: this.earAnimTracked
    };
  }

  /** Run a named interaction action; used by the debug panel and tests. */
  debugRunAction(
    action:
      | "petHead"
      | "touchLeftEar"
      | "touchRightEar"
      | "pokeLeftCheek"
      | "pokeRightCheek"
      | "touchBelly"
      | "annoyed"
      | "dragRelease"
      | "resetInteraction"
  ): boolean {
    switch (action) {
      case "petHead":
        this.petHead("tap");
        return true;
      case "touchLeftEar":
        this.touchEar("L");
        return true;
      case "touchRightEar":
        this.touchEar("R");
        return true;
      case "pokeLeftCheek":
        this.pokeCheek("L");
        return true;
      case "pokeRightCheek":
        this.pokeCheek("R");
        return true;
      case "touchBelly":
        this.touchBelly();
        return true;
      case "annoyed":
        this.playAnnoyed();
        return true;
      case "dragRelease":
        this.playDragRelease();
        return true;
      case "resetInteraction":
        this.resetInteraction();
        return true;
      default:
        return false;
    }
  }

  private handleDoubleClick = (event: MouseEvent) => {
    // A real double-click already produced a doubleTap through the recogniser.
    // This handler exists for synthetically dispatched dblclick events, so it
    // must not replay the reaction the recogniser just fired.
    if (Date.now() - this.lastDoubleTapAt < 400) return;
    const region = this.hitRegions.pick(event.clientX, event.clientY);
    if (!region) return;
    this.playSurprised();
    this.callbacks.onStatus("乌萨奇被吓到了 · 耳朵竖起");
  };

  private resize() {
    const width = Math.max(1, this.canvas.clientWidth);
    const height = Math.max(1, this.canvas.clientHeight);
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
  }

  private detachModel() {
    if (!this.model) return;
    this.hitRegions.detach();
    this.releaseInteraction();
    this.mixer?.stopAllAction();
    this.mixer?.uncacheRoot(this.model);
    this.mixer = null;
    this.updateCameraFraming(0, true);
    this.clips.clear();
    this.baseActions.clear();
    this.faceActions.clear();
    this.currentClip = null;
    this.animationPaused = false;
    this.bindingErrors = [];
    this.surpriseFaceOverride = false;
    this.root.position.y = 0;
    this.root.remove(this.model);
    disposeObject3D(this.model);
    this.model = null;
    this.vrm = null;
    this.bones.clear();
    this.morphMeshes.clear();
    this.outlineMeshes.length = 0;
    this.outlineShaders.clear();
    this.fallback.group.visible = true;
  }

  dispose() {
    this.disposed = true;
    this.renderer.setAnimationLoop(null);
    this.resizeObserver.disconnect();

    this.gestures?.detach();
    this.gestures = null;
    this.canvas.removeEventListener("dblclick", this.handleDoubleClick);

    this.detachModel();
    this.hitRegions.dispose();
    disposeObject3D(this.fallback.group);
    this.renderer.dispose();
  }
}

function disposeObject3D(root: THREE.Object3D) {
  root.traverse((object) => {
    if (!(object instanceof THREE.Mesh)) return;

    object.geometry.dispose();
    const materials = Array.isArray(object.material) ? object.material : [object.material];
    for (const material of materials) {
      for (const value of Object.values(material)) {
        if (value instanceof THREE.Texture) value.dispose();
      }
      material.dispose();
    }
  });
}
