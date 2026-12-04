<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import AvatarStage from "./components/AvatarStage.vue";
import StudyPanel from "./components/StudyPanel.vue";
import StudySettings from "./components/StudySettings.vue";
import BreakReminder from "./components/BreakReminder.vue";
import { useStudyPanel } from "./awareness/useStudyPanel";
import type { UsagiAvatarInfo, UsagiMode } from "./avatar/UsagiScene";
import { BehaviorDirector } from "./behavior/director";

type StageApi = {
  loadModel: (file: File) => Promise<unknown>;
  setMode: (mode: UsagiMode) => void;
  /** The mode last stored, so a mode already in effect is not re-asserted. */
  getMode: () => UsagiMode | null;
  runInteractionAction: (action: DebugAction) => boolean;
  setHitRegionsVisible: (visible: boolean) => void;
  /** Binary alpha mask published to the native hit-test hook. */
  readAlphaMask: () => { width: number; height: number; bits: string } | null;
  /** Existing public celebration entry point; no new clip is introduced. */
  playHappy: () => void;
  playSurprised: () => void;
  playClip: (name: "Blink" | "EarWiggle") => boolean;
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
const pixelThrough = ref(false);
let hitMaskTimer: ReturnType<typeof setInterval> | undefined;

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

async function toggleStudyPanel() {
  studyOpen.value = !studyOpen.value;
  if (!studyOpen.value) settingsOpen.value = false;
  await syncWindowMode();
}

function openSettings() {
  settingsOpen.value = !settingsOpen.value;
}

/**
 * Mirror the timer state onto the character using only the existing modes and
 * all-public actions.
 *
 * The mapping is deliberately narrow: `setMode` chooses an existing clip
 * (`Idle` or `Sleep`), `playHappy` reuses the Happy clip, and `touchEar` is the
 * interaction layer's own ear impulse. Nothing writes a bone from here, so the
 * "single writer" rule from V0.3 still holds.
 */
const behavior = new BehaviorDirector({
  clock: { now: () => performance.now() },
  seed: 42,
  controller: {
    getMode: () => stageRef.value?.getMode?.() ?? null,
    setMode: (next) => stageRef.value?.setMode(next),
    playHappy: () => stageRef.value?.playHappy(),
    playSurprised: () => stageRef.value?.playSurprised(),
    touchEar: (side, strength) => stageRef.value?.touchEar(side, strength),
    debugPlayClip: (name) => stageRef.value?.playClip(name) ?? false
  },
  onMessage: (message) => showBubble(message.text)
});

watch(
  () => study.snapshot.value,
  (snapshot) => {
    if (!snapshot) return;
    behavior.observe(snapshot, study.config.value?.proactiveMessages ?? true);
  }
);

watch(
  () => study.cues.value,
  (cues) => {
    const latest = cues[0];
    if (!latest) return;
    if (latest.kind === "break_reminder" || latest.kind === "break_finished") {
      showBubble(latest.message);
    }
  }
);

/**
 * The drawer is designed at 420×680 and the pet window is 200×324. Growing the
 * native window is the only way to show it at a readable size; the CSS scale in
 * `shellStyle` then does nothing, and shrinking restores the character framing.
 */
async function syncWindowMode() {
  if (!isTauri()) return;
  try {
    await invoke("window_set_mode", { mode: studyOpen.value ? "study" : "pet" });
  } catch {
    // A missing command (older binary) must not break opening the drawer.
  }
}

function onCompanionPaused(paused: boolean) {
  behavior.setCompanionPaused(paused);
  showBubble(paused ? "先安静一会儿，学习计时还在继续。" : "我回来啦！");
}

const unlisten: UnlistenFn[] = [];

/**
 * Chrome rectangles that must stay clickable even though they are not part of
 * the WebGL canvas. Everything else is decided by the rendered alpha channel.
 */
const HIT_CHROME = [
  ".topbar",
  ".debug-panel",
  ".study-drawer",
  ".break-reminder",
  ".break-running",
  ".speech-bubble",
  ".mood-bar",
  ".bottom-hud"
];

function collectHitRects() {
  const width = Math.max(1, window.innerWidth);
  const height = Math.max(1, window.innerHeight);
  const rects: Array<{ x0: number; y0: number; x1: number; y1: number }> = [];
  for (const selector of HIT_CHROME) {
    for (const element of document.querySelectorAll<HTMLElement>(selector)) {
      const box = element.getBoundingClientRect();
      if (box.width <= 0 || box.height <= 0) continue;
      rects.push({
        x0: box.left / width,
        y0: box.top / height,
        x1: box.right / width,
        y1: box.bottom / height
      });
    }
  }
  return rects;
}

function publishHitMask() {
  if (!isTauri() || !pixelThrough.value) return;
  const mask = stageRef.value?.readAlphaMask?.();
  if (!mask) return;
  const rects = collectHitRects();
  if (import.meta.env.DEV) {
    (
      window as unknown as { __usagiHitMaskDebug?: Record<string, unknown> }
    ).__usagiHitMaskDebug = {
      at: Date.now(),
      width: mask.width,
      height: mask.height,
      rects
    };
  }
  void invoke("window_set_hit_mask", { mask: { ...mask, rects } }).catch(() => {});
}

function setPixelThrough(enabled: boolean) {
  pixelThrough.value = enabled;
  if (hitMaskTimer) {
    clearInterval(hitMaskTimer);
    hitMaskTimer = undefined;
  }
  if (enabled) {
    publishHitMask();
    hitMaskTimer = setInterval(publishHitMask, 300);
  }
}

onMounted(async () => {
  isDesktop.value = isTauri();
  window.addEventListener("resize", updateViewport);
  window.addEventListener("pagehide", disposeAll);
  window.addEventListener("beforeunload", disposeAll);
  behavior.start();
  behaviorFrame = requestAnimationFrame(behaviorFrameCallback);
  if (import.meta.env.DEV || new URLSearchParams(window.location.search).has("debug")) {
    (window as unknown as { __usagiBehaviorDirector?: BehaviorDirector }).__usagiBehaviorDirector = behavior;
  }
  if (isTauri()) {
    unlisten.push(
      await listen<{ paused: boolean }>("usagi:companion-paused", (event) =>
        onCompanionPaused(event.payload.paused)
      )
    );
    unlisten.push(
      await listen("usagi:open-study", () => {
        // The tray item is a request to look at the panel, not a toggle.
        if (!studyOpen.value) {
          settingsOpen.value = false;
          toggleStudyPanel();
        }
      })
    );
    unlisten.push(
      await listen<{ enabled: boolean }>("usagi:pixel-click-through", (event) =>
        setPixelThrough(event.payload.enabled)
      )
    );
    const windowStatus = await invoke<{ pixelClickThrough: boolean }>("window_get_status").catch(
      () => null
    );
    if (windowStatus?.pixelClickThrough) setPixelThrough(true);
  }
});

let behaviorFrame = 0;

function behaviorFrameCallback() {
  behavior.tick();
  behaviorFrame = requestAnimationFrame(behaviorFrameCallback);
}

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
  if (import.meta.env.DEV) {
    const scope = window as unknown as { __usagiTapCount?: number };
    scope.__usagiTapCount = (scope.__usagiTapCount ?? 0) + 1;
  }
  const line = TAP_LINES[Math.floor(Math.random() * TAP_LINES.length)] ?? "你好呀！";
  showBubble(line);
}

function onAvatarInteraction(event: Parameters<BehaviorDirector["interaction"]>[0]) {
  behavior.interaction(event);
}

function selectMode(next: UsagiMode) {
  mode.value = next;
  if (next === "sleepy") behavior.setExternalMode(next);
  else behavior.setExternalMode(null);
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
  if (!isTauri()) return;
  try {
    await invoke("window_hide_to_tray");
  } catch {
    await getCurrentWindow().close();
  }
}

let disposed = false;

function disposeAll() {
  if (disposed) return;
  disposed = true;
  window.removeEventListener("resize", updateViewport);
  window.removeEventListener("pagehide", disposeAll);
  window.removeEventListener("beforeunload", disposeAll);
  if (behaviorFrame) cancelAnimationFrame(behaviorFrame);
  behaviorFrame = 0;
  behavior.dispose();
  if (hitMaskTimer) clearInterval(hitMaskTimer);
  hitMaskTimer = undefined;
  if (bubbleTimer) clearTimeout(bubbleTimer);
  for (const off of unlisten) off();
  unlisten.length = 0;
}

onBeforeUnmount(disposeAll);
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
      @interaction="onAvatarInteraction"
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
          title="打开或收起学习陪伴面板"
          data-role="study-toggle"
          :aria-pressed="studyOpen"
          :aria-expanded="studyOpen"
          @click.stop="toggleStudyPanel"
        >
          <span aria-hidden="true">◷</span>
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
        <button class="tool-button window-button close-button" title="隐藏到托盘" @click.stop="closeWindow">×</button>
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
        <!-- One drawer, two pages. The dashboard and settings are never stacked:
             the 200×324 window has no room for both, and the settings page is
             now a deliberate destination rather than a footer tab. -->
        <StudyPanel v-if="!settingsOpen" :study="study" @open-settings="openSettings" />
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
