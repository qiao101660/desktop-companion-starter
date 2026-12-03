// The panel's only state.
//
// Everything the study UI shows comes from here: one snapshot, one config, one
// list of app names, one queue of cue lines. No component keeps its own copy of
// a focus total, and no component computes one — that is the whole point of the
// Rust side being the source of truth.
//
// ## Reloads must not double anything
//
// Three rules, each of which was a bug waiting to happen:
//
// 1. **One subscription per page, disposed on unmount.** `onBeforeUnmount` calls
//    the disposer the client handed back, and the Tauri client also handles the
//    case where `listen` resolves *after* the unmount.
// 2. **A revision guard.** A snapshot is applied only if its `streamId` matches
//    the current one and its `revision` is newer. Without it, an event that was
//    already queued when `getSnapshot` returned could roll the panel back one
//    tick and make the clock appear to stutter.
// 3. **No local timer.** The panel re-renders when a snapshot arrives (once a
//    second from the backend, or on a command) and never advances any number
//    itself. If the backend stops, the panel freezes — which is honest, and
//    makes "two timers" impossible by construction.

import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from "vue";
import { getClient } from "./client";
import type {
  AwarenessConfig,
  CommandOutcome,
  CompanionCue,
  ContextSnapshot,
  StudyAppInfo
} from "./types";

export interface StudyCue {
  id: string;
  kind: string;
  message: string;
  at: number;
}

/** How many cue lines to keep for the bubble area. */
const CUE_KEEP = 3;

export function useStudyPanel() {
  const client = getClient();
  const transport = client.transport;

  const snapshot = shallowRef<ContextSnapshot | null>(null);
  const config = shallowRef<AwarenessConfig | null>(null);
  const apps = shallowRef<StudyAppInfo[]>([]);
  const cues = ref<StudyCue[]>([]);
  const lastError = ref<string | null>(null);
  /** Set while a command is in flight, so a double click cannot send two. */
  const busy = ref(false);

  let streamId = "";
  let revision = -1;
  const disposers: Array<() => void> = [];
  let disposed = false;

  function disposeAll() {
    if (disposed) return;
    disposed = true;
    for (const dispose of disposers) dispose();
    disposers.length = 0;
  }

  function apply(next: ContextSnapshot) {
    // A restarted backend has a new stream id; adopt it and reset the revision.
    if (next.streamId !== streamId) {
      streamId = next.streamId;
      revision = -1;
    }
    if (next.revision < revision) return;
    revision = next.revision;
    snapshot.value = next;
  }

  function pushCue(cue: CompanionCue) {
    // The same cue can arrive twice: once pushed, once drained by an initial
    // `takeCues`. Keyed by id, so the second is dropped rather than shown twice.
    if (cues.value.some((existing) => existing.id === cue.id)) return;
    cues.value = [
      { id: cue.id, kind: cue.kind, message: cue.message, at: Date.now() },
      ...cues.value
    ].slice(0, CUE_KEEP);
  }

  function record(outcome: CommandOutcome) {
    if (outcome.error) lastError.value = outcome.error.message;
    else lastError.value = null;
    apply(outcome.snapshot);
    return outcome;
  }

  async function run(action: () => Promise<CommandOutcome>) {
    if (busy.value) return null;
    busy.value = true;
    try {
      return record(await action());
    } catch (error) {
      lastError.value = error instanceof Error ? error.message : String(error);
      return null;
    } finally {
      busy.value = false;
    }
  }

  onMounted(async () => {
    const stateSubscription = client.onState(apply);
    const cueSubscription = client.onCue(pushCue);
    disposers.push(stateSubscription.dispose, cueSubscription.dispose);
    // A page navigation destroys the Vue tree without calling onBeforeUnmount.
    // Unlisten explicitly before the document goes away so the Rust event table
    // cannot retain a callback into a dead document.
    window.addEventListener("pagehide", disposeAll);
    window.addEventListener("beforeunload", disposeAll);
    try {
      // Wait for the native listener registration itself, not merely for the
      // call that starts it. Only then is it safe to take the initial snapshot:
      // every tick after this point is either delivered or superseded by it.
      await Promise.all([stateSubscription.ready, cueSubscription.ready]);
      const [initial, loadedConfig, appList, pending] = await Promise.all([
        client.getSnapshot(),
        client.getConfig(),
        client.studyApps(),
        client.takeCues()
      ]);
      apply(initial);
      config.value = loadedConfig;
      apps.value = appList;
      for (const cue of pending) pushCue(cue);
    } catch (error) {
      lastError.value = error instanceof Error ? error.message : String(error);
    }
  });

  onBeforeUnmount(() => {
    window.removeEventListener("pagehide", disposeAll);
    window.removeEventListener("beforeunload", disposeAll);
    disposeAll();
  });

  // --- derived --------------------------------------------------------------

  const timer = computed(() => snapshot.value?.timer ?? null);
  const scene = computed(() => snapshot.value?.scene ?? null);

  const todayLabel = computed(() => {
    const ms = snapshot.value?.today.focusDurationMs ?? 0;
    return ms;
  });

  const percent = computed(() => timer.value?.focusPercent ?? 0);

  const isRunning = computed(() => timer.value?.state === "running");
  const isPaused = computed(() => timer.value?.state === "paused");
  const isOnBreak = computed(() => timer.value?.state === "on_break");
  const reminder = computed(() => timer.value?.pendingReminder ?? null);
  const lastRound = computed(() => timer.value?.lastRound ?? null);

  /** A single line describing the current foreground, never conflating cases. */
  const foregroundLabel = computed(() => {
    const current = scene.value;
    if (!current) return "读取中…";
    if (!current.sensing) return "场景感知已关闭";
    if (current.selfWindow) return "乌萨奇的窗口";
    if (current.unknown) return "前台未知";
    if (current.studyApp && current.stability === "stable_study") {
      return apps.value.find((app) => app.id === current.studyApp)?.displayName ?? "学习应用";
    }
    if (current.studyApp && current.stability === "candidate_study") {
      const name = apps.value.find((app) => app.id === current.studyApp)?.displayName;
      return `${name ?? "学习应用"} 确认中`;
    }
    if (current.stability === "candidate_other") return "其他应用 确认中";
    if (current.stability === "stable_other") return "其他应用";
    return "待机";
  });

  // --- actions --------------------------------------------------------------

  const startRound = () => run(() => client.startRound());
  const pause = () => run(() => client.pause());
  const resume = () => run(() => client.resume());
  const finishRound = () => run(() => client.finishRound(timer.value?.roundId ?? null));
  const acceptBreak = () => run(() => client.acceptBreak());
  const snoozeBreak = () => run(() => client.snoozeBreak());
  const dismissBreak = () => run(() => client.dismissBreak());
  const skipBreak = () => run(() => client.skipBreak());
  const clearHistory = () => run(() => client.clearHistory(true));

  async function saveConfig(next: AwarenessConfig) {
    const outcome = await run(() => client.setConfig(next));
    if (outcome?.ok) config.value = next;
    return outcome;
  }

  function dismissCue(id: string) {
    cues.value = cues.value.filter((cue) => cue.id !== id);
  }

  return {
    transport,
    snapshot,
    config,
    apps,
    cues,
    lastError,
    busy,
    timer,
    scene,
    todayLabel,
    percent,
    isRunning,
    isPaused,
    isOnBreak,
    reminder,
    lastRound,
    foregroundLabel,
    startRound,
    pause,
    resume,
    finishRound,
    acceptBreak,
    snoozeBreak,
    dismissBreak,
    skipBreak,
    clearHistory,
    saveConfig,
    dismissCue
  };
}

export type StudyPanelApi = ReturnType<typeof useStudyPanel>;
