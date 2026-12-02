<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { UsagiScene } from "../avatar/UsagiScene";
import type { UsagiAvatarInfo, UsagiMode } from "../avatar/UsagiScene";

const emit = defineEmits<{
  status: [message: string];
  ready: [info: UsagiAvatarInfo];
  error: [message: string];
  tap: [];
}>();

const canvas = ref<HTMLCanvasElement | null>(null);
const engine = shallowRef<UsagiScene | null>(null);

onMounted(() => {
  if (!canvas.value) return;

  try {
    engine.value = new UsagiScene(canvas.value, {
      onStatus: (message) => emit("status", message),
      onReady: (info) => emit("ready", info),
      onError: (message) => emit("error", message),
      onTap: () => emit("tap")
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

defineExpose({ loadModel, setMode, getInfo, setSpeaking, setOutline, setOutlineWidth });
</script>

<template>
  <div class="stage-root">
    <canvas ref="canvas" class="avatar-canvas"></canvas>
  </div>
</template>
