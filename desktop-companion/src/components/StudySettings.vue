<script setup lang="ts">
// Settings.
//
// Three rules shape this component:
//
// 1. **Every change is validated by Rust.** The inputs are local drafts; saving
//    posts them and the backend either accepts (and echoes the config back) or
//    rejects with a field name. The component never decides that 44 minutes is
//    fine.
// 2. **Nothing is saved while typing.** A number input fires on every keystroke;
//    saving on each would write the settings file a dozen times for one edit and
//    briefly apply invalid values. There is one 保存设置 button.
// 3. **The panel shows the backend's config, not the draft.** After a save the
//    draft is replaced by what came back, so a clamp or a rejection is visible
//    instead of being masked by the UI's own memory.
import { computed, ref, watch } from "vue";
import type { StudyPanelApi } from "../awareness/useStudyPanel";
import type { AwarenessConfig, StudyAppId } from "../awareness/types";
import { CONFIG_LIMITS } from "../awareness/types";

const props = defineProps<{ study: StudyPanelApi }>();
const emit = defineEmits<{ (event: "close"): void }>();

const draft = ref<AwarenessConfig | null>(null);
const fieldError = ref<string | null>(null);
const savedAt = ref<number | null>(null);
const confirmingClear = ref(false);

// Adopt the backend config whenever it changes identity. Watching the ref rather
// than copying once means a rejected save rolls the form back to reality.
watch(
  () => props.study.config.value,
  (next) => {
    if (next) draft.value = { ...next, studyApps: [...next.studyApps] };
  },
  { immediate: true }
);

const apps = computed(() => props.study.apps.value);

function toggleApp(id: StudyAppId) {
  const current = draft.value;
  if (!current) return;
  const has = current.studyApps.includes(id);
  current.studyApps = has
    ? current.studyApps.filter((entry) => entry !== id)
    : [...current.studyApps, id];
  savedAt.value = null;
}

function isOn(id: StudyAppId): boolean {
  return draft.value?.studyApps.includes(id) ?? false;
}

async function save() {
  const current = draft.value;
  if (!current) return;
  fieldError.value = null;
  const outcome = await props.study.saveConfig({
    ...current,
    studyApps: [...current.studyApps]
  });
  if (outcome && !outcome.ok) {
    fieldError.value = outcome.error?.message ?? "保存失败";
    return;
  }
  savedAt.value = Date.now();
}

async function clearHistory() {
  if (!confirmingClear.value) {
    confirmingClear.value = true;
    return;
  }
  const outcome = await props.study.clearHistory();
  if (outcome?.ok) {
    confirmingClear.value = false;
    savedAt.value = Date.now();
  } else {
    fieldError.value = outcome?.error?.message ?? "清除失败";
  }
}

const savedLabel = computed(() => (savedAt.value === null ? null : "已保存"));
</script>

<template>
  <section v-if="draft" class="study-settings" aria-label="学习设置" data-panel="settings">
    <header class="settings-head">
      <div class="settings-heading">
        <button
          class="settings-back"
          data-action="close-settings"
          title="返回学习面板"
          @click.stop="emit('close')"
        >
          <span aria-hidden="true">←</span>返回
        </button>
        <div class="settings-title-block">
          <span class="settings-title">学习设置</span>
          <span class="settings-subtitle">按你的节奏来，保存后下一轮生效</span>
        </div>
      </div>
      <span v-if="savedLabel" class="settings-ok" data-role="settings-saved">{{ savedLabel }}</span>
    </header>

    <section class="settings-section">
      <div class="settings-section-head">
        <span class="settings-section-title">专注节奏</span>
        <span class="settings-section-note">到点后会提醒你休息</span>
      </div>
      <div class="settings-rhythm">
        <label class="field-card">
          <span class="field-label">学习目标</span>
          <span class="field-input-wrap">
            <input
              v-model.number="draft.focusMinutes"
              class="field-input"
              type="number"
              :min="CONFIG_LIMITS.focusMin"
              :max="CONFIG_LIMITS.focusMax"
              step="1"
              data-field="focusMinutes"
              @input="savedAt = null"
            />
            <span class="field-unit">分钟</span>
          </span>
        </label>
        <label class="field-card">
          <span class="field-label">休息时长</span>
          <span class="field-input-wrap">
            <input
              v-model.number="draft.breakMinutes"
              class="field-input"
              type="number"
              :min="CONFIG_LIMITS.breakMin"
              :max="CONFIG_LIMITS.breakMax"
              step="1"
              data-field="breakMinutes"
              @input="savedAt = null"
            />
            <span class="field-unit">分钟</span>
          </span>
        </label>
        <label class="field-card">
          <span class="field-label">离开判定</span>
          <span class="field-input-wrap">
            <input
              v-model.number="draft.idleMinutes"
              class="field-input"
              type="number"
              :min="CONFIG_LIMITS.idleMin"
              :max="CONFIG_LIMITS.idleMax"
              step="1"
              data-field="idleMinutes"
              @input="savedAt = null"
            />
            <span class="field-unit">分钟</span>
          </span>
        </label>
      </div>
      <p class="settings-hint">学习目标可设 15–90 分钟；离开判定越短，暂停越灵敏。</p>
    </section>

    <fieldset class="settings-section app-list">
      <legend class="settings-section-head">
        <span class="settings-section-title">学习软件</span>
        <span class="settings-section-note">在这些应用里自动开始计时</span>
      </legend>
      <label v-for="app in apps" :key="app.id" class="app-item">
        <input
          type="checkbox"
          :checked="isOn(app.id)"
          :data-app="app.id"
          @change="toggleApp(app.id)"
        />
        <span class="app-name">{{ app.displayName }}</span>
        <span class="app-exe">{{ app.exeNames[0] }}</span>
      </label>
      <p v-if="apps.length === 0" class="app-empty">无法读取学习软件列表</p>
    </fieldset>

    <section class="settings-section">
      <div class="settings-section-head">
        <span class="settings-section-title">陪伴习惯</span>
        <span class="settings-section-note">随时可以改</span>
      </div>
      <div class="settings-toggles">
        <label class="toggle">
          <span class="toggle-copy">
            <span class="toggle-name">全屏免打扰</span>
            <span class="toggle-note">看视频或开会时不弹出提醒</span>
          </span>
          <input v-model="draft.fullscreenDnd" type="checkbox" data-toggle="fullscreenDnd" />
        </label>
        <label class="toggle">
          <span class="toggle-copy">
            <span class="toggle-name">返回时问候</span>
            <span class="toggle-note">回到学习软件时打个招呼</span>
          </span>
          <input v-model="draft.returnGreeting" type="checkbox" data-toggle="returnGreeting" />
        </label>
        <label class="toggle">
          <span class="toggle-copy">
            <span class="toggle-name">完成时庆祝</span>
            <span class="toggle-note">每轮完成时让乌萨奇开心一下</span>
          </span>
          <input v-model="draft.celebrateCompletion" type="checkbox" data-toggle="celebrateCompletion" />
        </label>
        <label class="toggle">
          <span class="toggle-copy">
            <span class="toggle-name">场景感知</span>
            <span class="toggle-note">根据当前前台应用自动开始和暂停</span>
          </span>
          <input v-model="draft.enabled" type="checkbox" data-toggle="enabled" />
        </label>
      </div>
    </section>

    <div class="settings-actions">
      <button
        class="settings-save"
        data-action="save-settings"
        :disabled="props.study.busy.value"
        @click.stop="save"
      >
        保存设置
      </button>
      <button
        class="settings-clear"
        :class="{ confirming: confirmingClear }"
        data-action="clear-history"
        :disabled="props.study.busy.value"
        @click.stop="clearHistory"
      >
        {{ confirmingClear ? "再点一次确认清除" : "清除学习记录" }}
      </button>
    </div>

    <p v-if="fieldError" class="settings-error" data-role="settings-error">{{ fieldError }}</p>
  </section>
</template>
