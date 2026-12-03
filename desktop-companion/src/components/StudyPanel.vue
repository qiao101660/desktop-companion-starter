<script setup lang="ts">
// The study dashboard.
//
// Layout note: the shipping window is 200×324 by default, so this panel is
// designed for a narrow column first and expands with the window. Nothing here
// scrolls horizontally, and the four sections are ordered by what a user needs
// most: the ring (how long now), the controls, then the scene detail.
import { computed } from "vue";
import type { StudyPanelApi } from "../awareness/useStudyPanel";
import {
  PAUSE_LABELS,
  SCENE_LABELS,
  STABILITY_LABELS,
  STABILITY_TONE,
  TIMER_LABELS,
  clockLabel,
  durationLabel
} from "../awareness/types";

const props = defineProps<{ study: StudyPanelApi }>();

const timer = computed(() => props.study.timer.value);
const scene = computed(() => props.study.scene.value);
const snapshot = computed(() => props.study.snapshot.value);

const stateLabel = computed(() =>
  timer.value ? TIMER_LABELS[timer.value.state] : "读取中"
);

const pauseLabel = computed(() => {
  const reason = timer.value?.pauseReason;
  return reason ? PAUSE_LABELS[reason] : null;
});

const sceneLabel = computed(() =>
  scene.value ? SCENE_LABELS[scene.value.scene] : "读取中"
);

const stabilityLabel = computed(() =>
  scene.value ? STABILITY_LABELS[scene.value.stability] : ""
);

const stabilityTone = computed(() =>
  scene.value ? STABILITY_TONE[scene.value.stability] : "unknown"
);

const todayText = computed(() =>
  durationLabel(props.study.todayLabel.value)
);

const goalText = computed(() => {
  const target = timer.value?.focusTargetMs ?? 0;
  return `${Math.round(target / 60_000)} 分钟`;
});

const elapsedText = computed(() =>
  timer.value ? clockLabel(timer.value.focusElapsedMs) : "00:00"
);

const untilReminderText = computed(() => {
  const ms = timer.value?.untilReminderMs;
  return ms == null ? null : clockLabel(ms);
});

const breakText = computed(() => {
  const ms = timer.value?.breakRemainingMs;
  return ms == null ? null : clockLabel(ms);
});

// A conic gradient rather than an SVG ring: one element, no layout pass, and the
// percentage is already clamped by the backend.
const ringStyle = computed(() => {
  const percent = props.study.percent.value;
  return {
    background: `conic-gradient(var(--study-accent) ${percent * 3.6}deg, rgba(255,255,255,0.1) 0deg)`
  };
});

const gateNote = computed(() =>
  timer.value?.restartGate === "awaiting_departure" && timer.value?.state === "stopped"
    ? "需要离开一下再回来，或点开始"
    : null
);
</script>

<template>
  <section class="study-panel" aria-label="学习仪表盘" data-panel="study">
    <header class="study-head">
      <span class="study-title">学习陪伴</span>
      <span
        class="study-badge"
        :data-state="timer?.state ?? 'unknown'"
        data-role="timer-state"
      >{{ stateLabel }}</span>
    </header>

    <div class="study-ring-row">
      <div class="study-ring" :style="ringStyle" data-role="focus-ring">
        <div class="study-ring-inner">
          <span class="study-ring-value" data-role="focus-elapsed">{{ elapsedText }}</span>
          <span class="study-ring-target">/ {{ clockLabel(timer?.focusTargetMs ?? 0) }}</span>
        </div>
      </div>

      <dl class="study-facts">
        <div class="fact">
          <dt>今日</dt>
          <dd data-role="today-total">{{ todayText }}</dd>
        </div>
        <div class="fact">
          <dt>目标</dt>
          <dd data-role="focus-target">{{ goalText }}</dd>
        </div>
        <div class="fact">
          <dt>完成</dt>
          <dd data-role="focus-percent">{{ props.study.percent.value }}%</dd>
        </div>
        <div v-if="untilReminderText" class="fact">
          <dt>距提醒</dt>
          <dd data-role="until-reminder">{{ untilReminderText }}</dd>
        </div>
        <div v-if="breakText" class="fact">
          <dt>休息剩余</dt>
          <dd data-role="break-remaining">{{ breakText }}</dd>
        </div>
      </dl>
    </div>

    <p v-if="pauseLabel" class="study-note" data-role="pause-reason">{{ pauseLabel }}</p>
    <p v-else-if="gateNote" class="study-note" data-role="gate-note">{{ gateNote }}</p>

    <div class="study-meta">
      <span class="meta-chip" data-role="round-id">
        轮次 {{ timer?.roundId ?? "—" }}
      </span>
      <span class="meta-chip" data-role="scene-label">{{ sceneLabel }}</span>
    </div>

    <!-- The scene row is the one place SelfWindow and Unknown must not be
         mistaken for a study application. -->
    <div class="scene-row" :data-tone="stabilityTone" data-role="scene-row">
      <span class="scene-dot" aria-hidden="true"></span>
      <span class="scene-foreground" data-role="foreground">{{ props.study.foregroundLabel.value }}</span>
      <span class="scene-stability" data-role="stability">{{ stabilityLabel }}</span>
    </div>

    <div class="study-controls">
      <button
        v-if="timer?.canStart"
        class="ctl primary"
        data-action="start"
        :disabled="props.study.busy.value"
        @click.stop="props.study.startRound()"
      >开始</button>
      <button
        v-if="timer?.canPause"
        class="ctl"
        data-action="pause"
        :disabled="props.study.busy.value"
        @click.stop="props.study.pause()"
      >暂停</button>
      <button
        v-if="timer?.canResume"
        class="ctl primary"
        data-action="resume"
        :disabled="props.study.busy.value"
        @click.stop="props.study.resume()"
      >继续</button>
      <button
        v-if="timer?.canFinish"
        class="ctl"
        data-action="finish"
        :disabled="props.study.busy.value"
        @click.stop="props.study.finishRound()"
      >结束</button>
      <button
        v-if="timer?.canSkipBreak"
        class="ctl"
        data-action="skip-break"
        :disabled="props.study.busy.value"
        @click.stop="props.study.skipBreak()"
      >结束休息</button>
    </div>

    <p v-if="props.study.lastError.value" class="study-error" data-role="error">
      {{ props.study.lastError.value }}
    </p>

    <footer class="study-foot">
      <span data-role="rounds">完成 {{ timer?.completedSessions ?? 0 }} 轮</span>
      <span data-role="stored">记录 {{ snapshot?.storedRounds ?? 0 }}</span>
      <span data-role="transport" :data-transport="props.study.transport">
        {{ props.study.transport === "tauri" ? "原生" : "预览" }}
      </span>
    </footer>
  </section>
</template>
