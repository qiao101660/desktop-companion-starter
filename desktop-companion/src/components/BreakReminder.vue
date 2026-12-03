<script setup lang="ts">
// The break reminder.
//
// Three answers, no fourth: start the break, ask again after five more minutes
// of study, or stop asking for this round. The plan (§5.4) is explicit that
// dismissing does not end the round and does not forbid an early break — the
// panel keeps "开始休息" reachable through the main button, which is why the
// dismiss path is not a dead end.
//
// It renders as an inline card, not a modal: the window is 200 px wide and
// always-on-top, so a modal would either be clipped or steal the whole desktop.
import { computed } from "vue";
import type { StudyPanelApi } from "../awareness/useStudyPanel";
import { clockLabel } from "../awareness/types";

const props = defineProps<{ study: StudyPanelApi }>();

const reminder = computed(() => props.study.reminder.value);
const timer = computed(() => props.study.timer.value);
const visible = computed(() => reminder.value !== null || timer.value?.state === "break_due");

const lastRound = computed(() => props.study.lastRound.value);
const finishedMessage = computed(() => {
  const round = lastRound.value;
  if (!round) return null;
  if (round.endedBy === "break_completed") return round.message;
  return null;
});

const breakRemaining = computed(() => {
  const ms = timer.value?.breakRemainingMs;
  return ms == null ? null : clockLabel(ms);
});
</script>

<template>
  <Transition name="reminder">
    <section
      v-if="visible"
      class="break-reminder"
      aria-live="polite"
      data-panel="break-reminder"
    >
      <header class="reminder-head">
        <span class="reminder-title">该休息一下了</span>
        <span class="reminder-elapsed" data-role="reminder-elapsed">
          已学 {{ clockLabel(timer?.focusElapsedMs ?? 0) }}
        </span>
      </header>
      <p class="reminder-body" data-role="reminder-message">
        {{ reminder?.message ?? "已经学了一段时间，起来活动一下吧" }}
      </p>
      <div class="reminder-actions">
        <button
          class="reminder-action primary"
          data-action="accept-break"
          :disabled="props.study.busy.value"
          @click.stop="props.study.acceptBreak()"
        >开始休息</button>
        <button
          class="reminder-action"
          data-action="snooze-break"
          :disabled="props.study.busy.value"
          @click.stop="props.study.snoozeBreak()"
        >稍后 5 分钟</button>
        <button
          class="reminder-action"
          data-action="dismiss-break"
          :disabled="props.study.busy.value"
          @click.stop="props.study.dismissBreak()"
        >本轮忽略</button>
      </div>
    </section>
  </Transition>

  <!-- The break is running: a single quiet line, not a panel. -->
  <div v-if="breakRemaining" class="break-running" data-panel="break-running">
    <span class="break-running-label">休息中</span>
    <span class="break-running-clock" data-role="break-clock">{{ breakRemaining }}</span>
  </div>

  <!-- The break finished: a line, not a celebration panel. The animation layer
       does the celebrating; a second card would compete with it. -->
  <Transition name="reminder">
    <p
      v-if="finishedMessage"
      class="break-finished"
      role="status"
      data-panel="break-finished"
      data-role="break-finished-message"
    >{{ finishedMessage }}</p>
  </Transition>
</template>
