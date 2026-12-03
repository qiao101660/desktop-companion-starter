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
//    briefly apply invalid values. There is one 保存 button.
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
}

function isOn(id: StudyAppId): boolean {
  return draft.value?.studyApps.includes(id) ?? false;
}

async function save() {
  const current = draft.value;
  if (!current) return;
  fieldError.value = null;
  const outcome = await props.study.saveConfig({ ...current, studyApps: [...current.studyApps] });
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

const savedLabel = computed(() => {
  if (savedAt.value === null) return null;
  return "已保存";
});
</script>

<template>
  <section v-if="draft" class="study-settings" aria-label="学习设置" data-panel="settings">
    <header class="settings-head">
      <span class="settings-title">设置</span>
      <button class="settings-close" title="收起" data-action="close-settings" @click.stop="emit('close')">
        ×
      </button>
    </header>

    <label class="field">
      <span class="field-label">学习目标（分钟）</span>
      <input
        v-model.number="draft.focusMinutes"
        class="field-input"
        type="number"
        :min="CONFIG_LIMITS.focusMin"
        :max="CONFIG_LIMITS.focusMax"
        step="1"
        data-field="focusMinutes"
      />
    </label>

    <label class="field">
      <span class="field-label">休息时长（分钟）</span>
      <input
        v-model.number="draft.breakMinutes"
        class="field-input"
        type="number"
        :min="CONFIG_LIMITS.breakMin"
        :max="CONFIG_LIMITS.breakMax"
        step="1"
        data-field="breakMinutes"
      />
    </label>

    <label class="field">
      <span class="field-label">空闲阈值（分钟）</span>
      <input
        v-model.number="draft.idleMinutes"
        class="field-input"
        type="number"
        :min="CONFIG_LIMITS.idleMin"
        :max="CONFIG_LIMITS.idleMax"
        step="1"
        data-field="idleMinutes"
      />
    </label>

    <fieldset class="app-list">
      <legend class="field-label">学习软件</legend>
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
      <p v-if="apps.length === 0" class="app-empty">无法读取白名单</p>
    </fieldset>

    <label class="toggle">
      <input v-model="draft.fullscreenDnd" type="checkbox" data-toggle="fullscreenDnd" />
      <span>全屏免打扰</span>
    </label>
    <label class="toggle">
      <input v-model="draft.returnGreeting" type="checkbox" data-toggle="returnGreeting" />
      <span>返回时问候</span>
    </label>
    <label class="toggle">
      <input v-model="draft.celebrateCompletion" type="checkbox" data-toggle="celebrateCompletion" />
      <span>完成时庆祝</span>
    </label>
    <label class="toggle">
      <input v-model="draft.enabled" type="checkbox" data-toggle="enabled" />
      <span>场景感知</span>
    </label>

    <div class="settings-actions">
      <button class="settings-save" data-action="save-settings" :disabled="props.study.busy.value" @click.stop="save">
        保存
      </button>
      <button
        class="settings-clear"
        :class="{ confirming: confirmingClear }"
        data-action="clear-history"
        :disabled="props.study.busy.value"
        @click.stop="clearHistory"
      >
        {{ confirmingClear ? "确认清除？" : "清除记录" }}
      </button>
    </div>

    <p v-if="fieldError" class="settings-error" data-role="settings-error">{{ fieldError }}</p>
    <p v-else-if="savedLabel" class="settings-ok" data-role="settings-saved">{{ savedLabel }}</p>
  </section>
</template>
