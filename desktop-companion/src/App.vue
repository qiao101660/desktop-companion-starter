<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { onMounted } from "vue";
import { isTauri } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import AvatarStage from "./components/AvatarStage.vue";
import StudyPanel from "./components/StudyPanel.vue";
import StudySettings from "./components/StudySettings.vue";
import BreakReminder from "./components/BreakReminder.vue";
import { useStudyPanel } from "./awareness/useStudyPanel";
import type { UsagiAvatarInfo, UsagiMode } from "./avatar/UsagiScene";

type StageApi = {
  loadModel: (file: File) => Promise<unknown>;
  setMode: (mode: UsagiMode) => void;
  runInteractionAction: (action: DebugAction) => boolean;
  setHitRegionsVisible: (visible: boolean) => void;
  /** Existing public celebration entry point; no new clip is introduced. */
  playHappy: () => void;
  /** Existing public ear reaction, reused as the reminder nudge. */
  touchEar: (side: "L" | "R", strength?: number) => void;
};

type DebugAction =
  | "petHead"
  | "touchLeftEar"
  | "touchRightEar"
  | "pokeLeftCheek"
  | "pokeRightCheek"
  | "touchBelly"
  | "annoyed"
  | "dragRelease"
  | "resetInteraction";

const stageRef = ref<StageApi | null>(null);
const fileInput = ref<HTMLInputElement | null>(null);

const status = ref("正在加载乌萨奇…");
const bubble = ref("今天也一起学习吧！");
const mode = ref<UsagiMode>("idle");
const info = ref<UsagiAvatarInfo | null>(null);
const isDesktop = ref(false);

// The interaction panel never ships visible: it is reachable in dev builds and
// behind ?debug=1 in a production bundle, so a packaged window can still be
// inspected without handing end users a row of test buttons.
const debugAvailable =
  import.meta.env.DEV || new URLSearchParams(window.location.search).has("debug");
const debugOpen = ref(false);
const hitRegionsVisible = ref(false);

const DEBUG_ACTIONS: ReadonlyArray<{ action: DebugAction; label: string }> = [
  { action: "petHead", label: "摸头" },
  { action: "touchLeftEar", label: "摸左耳" },
  { action: "touchRightEar", label: "摸右耳" },
  { action: "pokeLeftCheek", label: "戳左脸颊" },
  { action: "pokeRightCheek", label: "戳右脸颊" },
  { action: "touchBelly", label: "摸肚子" },
  { action: "annoyed", label: "生气" },
  { action: "resetInteraction", label: "重置互动" }
];
// Scale the full 420×680 design together, not just the model, so the feet,
// speech bubble and controls retain their spacing in a compact desktop window.
const viewport = ref({ width: window.innerWidth, height: window.innerHeight });
const shellStyle = computed(() => {
  const { width, height } = viewport.value;
  const scale = Math.min(1, width / 420, height / 680);
  return {
    width: `${width / scale}px`,
    height: `${height / scale}px`,
    transform: `scale(${scale})`,
    transformOrigin: "top left"
  };
});
function updateViewport() {
  viewport.value = { width: window.innerWidth, height: window.innerHeight };
}
let bubbleTimer: ReturnType<typeof setTimeout> | undefined;

const MODES: Array<{ id: UsagiMode; label: string; bubble: string }> = [
  { id: "idle", label: "清醒", bubble: "今天也一起学习吧！" },
  { id: "listening", label: "倾听", bubble: "我在听哦，你说吧。" },
  { id: "sleepy", label: "困倦", bubble: "有点困了…可以陪我一会儿吗？" }
];

const TAP_LINES = [
  "嘿！被你发现啦。",
  "摸头成功！",
  "我在认真陪你学习哦。",
  "再摸一下也可以。",
  "ヤハ！今天也要加油！"
];

// --- learning companion -----------------------------------------------------

const study = useStudyPanel();
// The study panel is a drawer, closed by default: the desktop window is 200 px
// wide and the character is the product. Opening it is a deliberate act.
const studyOpen = ref(false);
const settingsOpen = ref(false);

function toggleStudyPanel() {
  studyOpen.value = !studyOpen.value;
  if (!studyOpen.value) settingsOpen.value = false;
}

function openSettings() {
  settingsOpen.value = !settingsOpen.value;
}

/**
 * Mirror the timer state onto the character using only the existing modes and
 * all-public actions.
 *
 * The mapping is deliberately narrow: `setMode` chooses an existing clip
 * (`Idle` or `Sleep`) and the ear reaction is `touchEar`, which the interaction
 * layer already owns. Nothing writes a bone from here, so the "single writer"
 * rule from V0.3 still holds.
 */
const lastAnnounced = ref<string | null>(null);

watch(
  () => {
    const timer = study.timer.value;
    const scene = study.scene.value;
    return timer && scene ? `${timer.state}:${scene.scene}` : null;
  },
  (key) => {
    if (key === null || key === lastAnnounced.value) return;
    lastAnnounced.value = key;
    const [state, scene] = key.split(":");
    // Study is quiet on purpose: the character stays in its idle breathing loop
    // and the ears keep their low-frequency motion from the engine.
    if (state === "running" || state === "break_due") {
      stageRef.value?.setMode("idle");
      if (state === "break_due") {
        // A small ear flick, not a jump: the reminder must not startle someone
        // who is concentrating.
        stageRef.value?.touchEar("L", 0.5);
      }
      return;
    }
    if (state === "on_break" || scene === "rest") {
      stageRef.value?.setMode("sleepy");
      return;
    }
    stageRef.value?.setMode("idle");
  }
);

// A completed round celebrates exactly once. The cue id is the guard: the same
// id can arrive pushed and drained, and must play once.
const celebrated = new Set<string>();
watch(
  () => study.lastRound.value,
  (round) => {
    if (!round || round.endedBy !== "break_completed") return;
    if (celebrated.has(round.roundId)) return;
    celebrated.add(round.roundId);
    stageRef.value?.playHappy();
  }
);

watch(
  () => study.cues.value,
  (cues) => {
    const latest = cues[0];
    if (!latest) return;
    // A reminder and a finish both speak through the existing bubble: one
    // message area, no new panel.
    if (latest.kind === "break_finished") {
      showBubble(latest.message);
    }
  }
);

onMounted(() => {
  isDesktop.value = isTauri();
  window.addEventListener("resize", updateViewport);
});

function openModelPicker() {
  fileInput.value?.click();
}

async function onModelSelected(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;

  try {
    await stageRef.value?.loadModel(file);
    showBubble("新伙伴登场！");
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    showBubble(`模型加载失败：${message}`);
  } finally {
    input.value = "";
  }
}

function onStatus(message: string) {
  status.value = message;
}

function onReady(next: UsagiAvatarInfo) {
  info.value = next;
}

function onError(message: string) {
  status.value = message;
}

function onAvatarTap() {
  const line = TAP_LINES[Math.floor(Math.random() * TAP_LINES.length)] ?? "你好呀！";
  showBubble(line);
}

function selectMode(next: UsagiMode) {
  mode.value = next;
  stageRef.value?.setMode(next);
  const entry = MODES.find((item) => item.id === next);
  if (entry) showBubble(entry.bubble);
}

function toggleDebugPanel() {
  debugOpen.value = !debugOpen.value;
}

function toggleHitRegions() {
  hitRegionsVisible.value = !hitRegionsVisible.value;
  stageRef.value?.setHitRegionsVisible(hitRegionsVisible.value);
}

function runDebugAction(action: DebugAction) {
  stageRef.value?.runInteractionAction(action);
}

function showBubble(message: string) {
  bubble.value = message;
  if (bubbleTimer) clearTimeout(bubbleTimer);
  bubbleTimer = setTimeout(() => {
    bubble.value = "";
  }, 2400);
}

async function minimizeWindow() {
  if (isTauri()) {
    await getCurrentWindow().minimize();
  }
}

async function closeWindow() {
  if (isTauri()) {
    await getCurrentWindow().close();
  }
}

onBeforeUnmount(() => {
  window.removeEventListener("resize", updateViewport);
  if (bubbleTimer) clearTimeout(bubbleTimer);
});
</script>

<template>
  <main class="companion-shell" :style="shellStyle">
    <AvatarStage
      ref="stageRef"
      class="avatar-stage"
      @status="onStatus"
      @ready="onReady"
      @error="onError"
      @tap="onAvatarTap"
    />

    <header class="topbar">
      <div class="brand">
        <span class="brand-mark">✦</span>
        <span class="brand-name">USAGI</span>
        <span class="brand-subtitle">DESKTOP COMPANION</span>
      </div>

      <div class="toolbar-actions">
        <button
          class="tool-button study-toggle"
          :class="{ active: studyOpen }"
          title="学习陪伴"
          data-role="study-toggle"
          :aria-pressed="studyOpen"
          @click.stop="toggleStudyPanel"
        >
          <span aria-hidden="true">◎</span>
        </button>
        <button
          v-if="debugAvailable"
          class="tool-button debug-toggle"
          :class="{ active: debugOpen }"
          title="交互调试面板"
          data-role="debug-toggle"
          @click.stop="toggleDebugPanel"
        >
          <span aria-hidden="true">✦</span>
        </button>
        <button class="tool-button import-button" title="导入 VRM / GLB 模型" @click.stop="openModelPicker">
          <span aria-hidden="true">＋</span>
          <span>导入角色</span>
        </button>
        <button class="tool-button window-button" title="最小化" @click.stop="minimizeWindow">－</button>
        <button class="tool-button window-button close-button" title="关闭" @click.stop="closeWindow">×</button>
      </div>
    </header>

    <section
      v-if="debugAvailable && debugOpen"
      class="debug-panel"
      aria-label="角色互动调试面板"
    >
      <header class="debug-header">
        <span class="debug-title">交互调试</span>
        <button class="debug-close" title="收起面板" @click.stop="toggleDebugPanel">×</button>
      </header>
      <div class="debug-grid">
        <button
          class="debug-button"
          :class="{ active: hitRegionsVisible }"
          data-action="toggleHitRegions"
          :aria-pressed="hitRegionsVisible"
          @click.stop="toggleHitRegions"
        >
          {{ hitRegionsVisible ? "隐藏命中区域" : "显示命中区域" }}
        </button>
        <button
          v-for="item in DEBUG_ACTIONS"
          :key="item.action"
          class="debug-button"
          :data-action="item.action"
          @click.stop="runDebugAction(item.action)"
        >
          {{ item.label }}
        </button>
      </div>
    </section>

    <Transition name="drawer">
      <div v-if="studyOpen" class="study-drawer">
        <StudyPanel :study="study" />
        <button
          class="settings-tab"
          data-action="open-settings"
          :class="{ active: settingsOpen }"
          @click.stop="openSettings"
        >
          {{ settingsOpen ? "收起设置" : "设置" }}
        </button>
        <StudySettings v-if="settingsOpen" :study="study" @close="settingsOpen = false" />
      </div>
    </Transition>

    <BreakReminder :study="study" />

    <input
      ref="fileInput"
      class="file-input"
      type="file"
      accept=".vrm,.glb,model/gltf-binary"
      @change="onModelSelected"
    />

    <Transition name="bubble">
      <div v-if="bubble" class="speech-bubble">{{ bubble }}</div>
    </Transition>

    <div class="mood-bar">
      <button
        v-for="item in MODES"
        :key="item.id"
        class="mood-chip"
        :class="{ active: mode === item.id }"
        :aria-pressed="mode === item.id"
        @click.stop="selectMode(item.id)"
      >
        {{ item.label }}
      </button>
      <span v-if="info" class="asset-chip" :title="info.label">
        {{ info.format.toUpperCase() }} · {{ info.bones }} 骨
      </span>
    </div>

    <div class="bottom-hud">
      <span class="status-dot"></span>
      <span class="status-text">{{ status }}</span>
      <span class="hud-divider">·</span>
      <span class="hint-text">拖动角色移动窗口 · 单击互动 · 双击惊讶</span>
    </div>
  </main>
</template>
