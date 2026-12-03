<script setup lang="ts">
// The study dashboard.
//
// The panel is written for the person at the desk, not for the state machine:
// the current timer and the one useful next action come first, while round ids,
// stability strings and transport details live behind "更多信息". The backend
// remains the source of truth; this component only decides how to present it.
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
const emit = defineEmits<{ (event: "openSettings"): void }>();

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

const todayText = computed(() => durationLabel(props.study.todayLabel.value));

const goalText = computed(() => {
  const target = timer.value?.focusTargetMs ?? 0;
  return `${Math.round(target / 60_000)} 分钟`;
});

const elapsedText = computed(() =>
  timer.value ? clockLabel(timer.value.focusElapsedMs) : "00:00"
);

const targetClock = computed(() => clockLabel(timer.value?.focusTargetMs ?? 0));

const untilReminderText = computed(() => {
  const ms = timer.value?.untilReminderMs;
  return ms == null ? null : clockLabel(ms);
});

const breakText = computed(() => {
  const ms = timer.value?.breakRemainingMs;
  return ms == null ? null : clockLabel(ms);
});

const progressStyle = computed(() => ({
  width: `${Math.min(100, Math.max(0, props.study.percent.value))}%`
}));

const gateNote = computed(() =>
  timer.value?.restartGate === "awaiting_departure" && timer.value?.state === "stopped"
    ? "本轮已完成。离开学习软件再回来会自动开始下一轮，也可以直接开始。"
    : null
);

const guidance = computed(() => {
  const current = timer.value;
  if (!current) return "正在读取今天的专注状态…";
  if (current.state === "running") {
    return untilReminderText.value
      ? `保持这个节奏，${untilReminderText.value} 后提醒你休息。`
      : "正在专注，我会安静地陪着你。";
  }
  if (current.state === "on_break") {
    return breakText.value
      ? `还可以休息 ${breakText.value}，让眼睛也放松一下。`
      : "正在休息，起来活动一下吧。";
  }
  if (current.state === "break_due") return "这一轮完成了，起来活动一下吧。";
  if (current.state === "paused") return pauseLabel.value ?? "已暂停，准备好再继续。";
  return "准备好就开始，我会陪你完成这一轮。";
});

const roundNumber = computed(() => {
  const id = timer.value?.roundId;
  return id ? id.replace(/^round-/, "") : "—";
});
</script>

<template>
  <section class="study-panel" aria-label="学习仪表盘" data-panel="study">
    <header class="study-head">
      <div class="study-heading">
        <div class="study-title-row">
          <span class="study-title">学习陪伴</span>
          <span
            class="study-badge"
            :data-state="timer?.state ?? 'unknown'"
            data-role="timer-state"
          >{{ stateLabel }}</span>
        </div>
        <span class="study-subtitle">和乌萨奇一起，专注一小会儿</span>
      </div>
      <button
        class="study-settings-button"
        title="调整专注目标、休息时长和学习软件"
        data-action="open-settings"
        @click.stop="emit('openSettings')"
      >
        <span class="settings-glyph" aria-hidden="true">⚙</span>
        <span>设置</span>
      </button>
    </header>

    <div class="study-main">
      <div class="focus-card" :data-state="timer?.state ?? 'unknown'">
        <div class="focus-topline">
          <span>本轮专注</span>
          <span class="focus-target-clock">/ {{ targetClock }}</span>
        </div>

        <div class="focus-clock-row">
          <strong class="focus-clock" data-role="focus-elapsed">{{ elapsedText }}</strong>
          <span class="focus-round" :title="timer?.roundId ?? '尚未开始'">
            第 {{ roundNumber }} 轮
          </span>
        </div>

        <div class="focus-progress">
          <div class="progress-copy">
            <span>已完成 <b data-role="focus-percent">{{ props.study.percent.value }}%</b></span>
            <span v-if="untilReminderText" class="progress-extra">
              距休息 <b data-role="until-reminder">{{ untilReminderText }}</b>
            </span>
            <span v-else-if="breakText" class="progress-extra">
              休息剩余 <b data-role="break-remaining">{{ breakText }}</b>
            </span>
          </div>
          <div
            class="progress-track"
            role="progressbar"
            :aria-valuenow="props.study.percent.value"
            aria-valuemin="0"
            aria-valuemax="100"
          >
            <span class="progress-fill" :style="progressStyle"></span>
          </div>
        </div>

        <p v-if="pauseLabel" class="study-note pause-note" data-role="pause-reason">
          <span class="note-mark" aria-hidden="true">Ⅱ</span>{{ pauseLabel }}
        </p>
        <p v-else-if="gateNote" class="study-note gate-note" data-role="gate-note">
          <span class="note-mark" aria-hidden="true">✓</span>{{ gateNote }}
        </p>
        <p v-else class="focus-guidance">{{ guidance }}</p>
      </div>

      <div class="study-side">
        <dl class="study-stats">
          <div class="stat">
            <dt>今天累计</dt>
            <dd data-role="today-total">{{ todayText }}</dd>
          </div>
          <div class="stat">
            <dt>完成轮次</dt>
            <dd><span data-role="rounds">{{ timer?.completedSessions ?? 0 }}</span> 轮</dd>
          </div>
          <div class="stat">
            <dt>本次目标</dt>
            <dd data-role="focus-target">{{ goalText }}</dd>
          </div>
        </dl>

        <div
          class="scene-row"
          :data-tone="stabilityTone"
          :title="stabilityLabel"
          data-role="scene-row"
        >
          <span class="scene-dot" aria-hidden="true"></span>
          <span class="scene-copy">
            <span class="scene-kicker">当前</span>
            <span class="scene-foreground" data-role="foreground">{{ props.study.foregroundLabel.value }}</span>
          </span>
          <span class="scene-label" data-role="scene-label">{{ sceneLabel }}</span>
          <span class="sr-only" data-role="stability">{{ stabilityLabel }}</span>
        </div>
      </div>
    </div>

    <div v-if="timer?.state !== 'break_due'" class="study-controls">
      <button
        v-if="timer?.canStart && timer?.state !== 'on_break'"
        class="ctl primary"
        data-action="start"
        :disabled="props.study.busy.value"
        @click.stop="props.study.startRound()"
      >
        <span class="ctl-icon" aria-hidden="true">▶</span>开始专注
      </button>
      <button
        v-if="timer?.canPause"
        class="ctl"
        data-action="pause"
        :disabled="props.study.busy.value"
        @click.stop="props.study.pause()"
      >
        <span class="ctl-icon" aria-hidden="true">Ⅱ</span>暂停一下
      </button>
      <button
        v-if="timer?.canResume"
        class="ctl primary"
        data-action="resume"
        :disabled="props.study.busy.value"
        @click.stop="props.study.resume()"
      >
        <span class="ctl-icon" aria-hidden="true">▶</span>继续专注
      </button>
      <button
        v-if="timer?.canSkipBreak"
        class="ctl primary"
        data-action="skip-break"
        :disabled="props.study.busy.value"
        @click.stop="props.study.skipBreak()"
      >
        <span class="ctl-icon" aria-hidden="true">✓</span>结束休息
      </button>
      <button
        v-if="timer?.canFinish && timer?.state !== 'on_break'"
        class="ctl quiet"
        data-action="finish"
        :disabled="props.study.busy.value"
        @click.stop="props.study.finishRound()"
      >
        <span class="ctl-icon" aria-hidden="true">■</span>结束本轮
      </button>
    </div>

    <p v-if="props.study.lastError.value" class="study-error" data-role="error">
      {{ props.study.lastError.value }}
    </p>

    <details class="study-details">
      <summary>更多信息</summary>
      <div class="study-detail-grid">
        <span data-role="round-id">轮次 {{ timer?.roundId ?? "—" }}</span>
        <span data-role="stored">已记录 {{ snapshot?.storedRounds ?? 0 }} 轮</span>
        <span data-role="transport" :data-transport="props.study.transport">
          {{ props.study.transport === "tauri" ? "桌面运行" : "浏览器预览" }}
        </span>
      </div>
    </details>
  </section>
</template>
