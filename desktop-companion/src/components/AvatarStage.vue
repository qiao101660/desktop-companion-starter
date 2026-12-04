<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { UsagiScene } from "../avatar/UsagiScene";
import type { UsagiAvatarInfo, UsagiMode } from "../avatar/UsagiScene";
import type { UsagiGestureEvent } from "../avatar/UsagiInteraction";

const emit = defineEmits<{
  status: [message: string];
  ready: [info: UsagiAvatarInfo];
  error: [message: string];
  tap: [];
  interaction: [event: UsagiGestureEvent];
}>();

type InteractionAction =
  | "petHead"
  | "touchLeftEar"
  | "touchRightEar"
  | "pokeLeftCheek"
  | "pokeRightCheek"
  | "touchBelly"
  | "annoyed"
  | "dragRelease"
  | "resetInteraction";

const canvas = ref<HTMLCanvasElement | null>(null);
const engine = shallowRef<UsagiScene | null>(null);

onMounted(() => {
  if (!canvas.value) return;

  try {
    engine.value = new UsagiScene(canvas.value, {
      onStatus: (message) => emit("status", message),
      onReady: (info) => emit("ready", info),
      onError: (message) => emit("error", message),
      onTap: () => emit("tap"),
      onInteraction: (event) => emit("interaction", event)
    });
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    emit("error", `3D 初始化失败：${message}`);
    return;
  }

  // Dev-only handle used by tests/avatar-e2e.mjs; stripped from production builds.
  if (import.meta.env.DEV) {
    (window as unknown as { __usagiDebug?: UsagiScene }).__usagiDebug = engine.value;
  }

  const defaultModelUrl = new URL(
    `${import.meta.env.BASE_URL}models/usagi.glb`,
    window.location.href
  ).toString();

  void engine.value.loadModelFromUrl(defaultModelUrl, "usagi.glb").catch(() => {
    emit("error", "乌萨奇模型加载失败 · 已显示占位角色，可点击「导入角色」");
  });
});

onBeforeUnmount(() => {
  engine.value?.dispose();
  engine.value = null;
});

async function loadModel(file: File) {
  if (!engine.value) {
    throw new Error("3D 场景尚未初始化");
  }
  return engine.value.loadModel(file);
}

function setMode(mode: UsagiMode) {
  engine.value?.setMode(mode);
}

/**
 * The mode `setMode` last stored.
 *
 * Exposed so the study layer can avoid re-issuing a mode that is already
 * current: repeating `setMode("sleepy")` re-triggers the Sleep clip, and
 * repeating `setMode("idle")` restarts the Idle loop. Callers that only want
 * "make sure it is not slumped" need to read before writing.
 */
function getMode(): UsagiMode | null {
  return engine.value?.getMode() ?? null;
}

function getInfo(): UsagiAvatarInfo | null {
  return engine.value?.getInfo() ?? null;
}

function setSpeaking(active: boolean) {
  engine.value?.setSpeaking(active);
}

function setOutline(enabled: boolean) {
  engine.value?.setOutline(enabled);
}

function setOutlineWidth(width: number) {
  engine.value?.setOutlineWidth(width);
}

function runInteractionAction(action: InteractionAction) {
  return engine.value?.debugRunAction(action) ?? false;
}

// Two of the scene's existing reactions, surfaced for the study panel's
// character linkage (§8). Neither is new animation work: the ear flick is what
// a click on the ear already plays, and the happy bounce is what a pat already
// plays. They are forwarded rather than reimplemented so the study layer cannot
// drift from the interaction layer's timing.
function playHappy() {
  engine.value?.playHappy();
}

function touchEar(side: "L" | "R", strength = 1) {
  engine.value?.touchEar(side, strength);
}

function playSurprised() {
  engine.value?.playSurprised();
}

function playClip(name: "Blink" | "EarWiggle") {
  return engine.value?.debugPlayClip(name) ?? false;
}

function setHitRegionsVisible(visible: boolean) {
  engine.value?.setHitRegionsVisible(visible);
}

function readAlphaMask() {
  return engine.value?.readAlphaMask() ?? null;
}

function getInteractionState() {
  return engine.value?.getInteractionState() ?? null;
}

defineExpose({
  loadModel,
  setMode,
  getMode,
  getInfo,
  setSpeaking,
  setOutline,
  setOutlineWidth,
  runInteractionAction,
  setHitRegionsVisible,
  readAlphaMask,
  getInteractionState,
  playHappy,
  touchEar,
  playSurprised,
  playClip
});
</script>

<template>
  <div class="stage-root">
    <canvas ref="canvas" class="avatar-canvas"></canvas>
  </div>
</template>
