// One client for both transports.
//
// In a Tauri window the client calls the real commands and subscribes to the
// real events. In a browser (the Vite dev server, the headless acceptance runs)
// there is no Rust, so the same interface is served by an in-process mock that
// follows the same rules. Both paths implement `AwarenessClient`, which is what
// lets the panel's tests drive a 45-minute round in milliseconds and still
// exercise the code that ships.
//
// What the mock deliberately does *not* do: it does not duplicate the timer's
// arithmetic from scratch. It owns a copy of the same state machine the Rust
// tracker implements — five states, the same transitions — because a browser
// preview of a study panel with no timer would be a static picture. The two
// implementations are kept honest by the acceptance script, which asserts the
// Rust behaviour through the probe and the browser behaviour through this mock
// against the same numbers.

import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AwarenessConfig,
  CommandOutcome,
  CompanionCue,
  ContextSnapshot,
  StudyAppInfo
} from "./types";

export const EVENT_STATE = "awareness:state";
export const EVENT_CUE = "awareness:cue";

type IpcDebugStats = {
  stateListenersRequested: number;
  stateListenersLive: number;
  stateListenersRegistered: number;
  stateListenersUnsubscribed: number;
  stateCancelledBeforeReady: number;
  cueListenersRequested: number;
  cueListenersLive: number;
  cueListenersRegistered: number;
  cueListenersUnsubscribed: number;
  stateEvents: number;
  cueEvents: number;
  snapshotRequests: number;
  snapshotRevisions: number[];
  lastStateRevision: number | null;
  streamIds: string[];
  firstStateEventAtMs: number | null;
};

const debugStats: IpcDebugStats = {
  stateListenersRequested: 0,
  stateListenersLive: 0,
  stateListenersRegistered: 0,
  stateListenersUnsubscribed: 0,
  stateCancelledBeforeReady: 0,
  cueListenersRequested: 0,
  cueListenersLive: 0,
  cueListenersRegistered: 0,
  cueListenersUnsubscribed: 0,
  stateEvents: 0,
  cueEvents: 0,
  snapshotRequests: 0,
  snapshotRevisions: [],
  lastStateRevision: null,
  streamIds: [],
  firstStateEventAtMs: null
};

function noteStream(streamId: string) {
  if (!debugStats.streamIds.includes(streamId)) {
    debugStats.streamIds.push(streamId);
  }
}

export interface AwarenessClient {
  /** Which transport is in use, for the panel's diagnostics line. */
  readonly transport: "tauri" | "mock";
  getConfig(): Promise<AwarenessConfig>;
  setConfig(config: AwarenessConfig): Promise<CommandOutcome>;
  getSnapshot(): Promise<ContextSnapshot>;
  takeCues(): Promise<CompanionCue[]>;
  studyApps(): Promise<StudyAppInfo[]>;
  startRound(): Promise<CommandOutcome>;
  pause(): Promise<CommandOutcome>;
  resume(): Promise<CommandOutcome>;
  finishRound(roundId?: string | null): Promise<CommandOutcome>;
  acceptBreak(): Promise<CommandOutcome>;
  snoozeBreak(): Promise<CommandOutcome>;
  dismissBreak(): Promise<CommandOutcome>;
  skipBreak(): Promise<CommandOutcome>;
  clearHistory(confirm: boolean): Promise<CommandOutcome>;
  /** Subscribe to pushed state and wait for the native listener to be ready. */
  onState(handler: (snapshot: ContextSnapshot) => void): AwarenessSubscription;
  /** Subscribe to pushed cues and wait for the native listener to be ready. */
  onCue(handler: (cue: CompanionCue) => void): AwarenessSubscription;
}

export type AwarenessSubscription = {
  /** Resolves only after the native event listener is registered. */
  ready: Promise<void>;
  dispose: () => void;
};

// --- Tauri transport --------------------------------------------------------

function tauriClient(): AwarenessClient {
  return {
    transport: "tauri",
    getConfig: () => invoke<AwarenessConfig>("awareness_get_config"),
    setConfig: (config) => invoke<CommandOutcome>("awareness_set_config", { config }),
    getSnapshot: async () => {
      debugStats.snapshotRequests += 1;
      const snapshot = await invoke<ContextSnapshot>("awareness_get_snapshot");
      debugStats.snapshotRevisions.push(snapshot.revision);
      debugStats.lastStateRevision = Math.max(
        debugStats.lastStateRevision ?? 0,
        snapshot.revision
      );
      noteStream(snapshot.streamId);
      return snapshot;
    },
    takeCues: () => invoke<CompanionCue[]>("awareness_take_cues"),
    studyApps: () => invoke<StudyAppInfo[]>("awareness_study_apps"),
    startRound: () => invoke<CommandOutcome>("awareness_start_round"),
    pause: () => invoke<CommandOutcome>("awareness_pause"),
    resume: () => invoke<CommandOutcome>("awareness_resume"),
    finishRound: (roundId) =>
      invoke<CommandOutcome>("awareness_finish_round", { roundId: roundId ?? null }),
    acceptBreak: () => invoke<CommandOutcome>("awareness_accept_break"),
    snoozeBreak: () => invoke<CommandOutcome>("awareness_snooze_break"),
    dismissBreak: () => invoke<CommandOutcome>("awareness_dismiss_break"),
    skipBreak: () => invoke<CommandOutcome>("awareness_skip_break"),
    clearHistory: (confirm) => invoke<CommandOutcome>("awareness_clear_history", { confirm }),
    onState: (handler) => {
      debugStats.stateListenersRequested += 1;
      let dispose: (() => void) | undefined;
      let cancelled = false;
      let live = false;
      const ready = listen<ContextSnapshot>(EVENT_STATE, ({ payload }) => {
        debugStats.stateEvents += 1;
        debugStats.firstStateEventAtMs ??= performance.now();
        debugStats.lastStateRevision = Math.max(
          debugStats.lastStateRevision ?? 0,
          payload.revision
        );
        noteStream(payload.streamId);
        handler(payload);
      }).then((off) => {
        // The listener can resolve after the component unmounted; without this
        // the panel would keep a subscription per mount and greet twice.
        if (cancelled) {
          debugStats.stateCancelledBeforeReady += 1;
          off();
          return;
        }
        dispose = off;
        live = true;
        debugStats.stateListenersRegistered += 1;
        debugStats.stateListenersLive += 1;
      });
      return {
        ready: ready.catch(() => undefined),
        dispose: () => {
          if (cancelled) return;
          cancelled = true;
          if (live) {
            dispose?.();
            live = false;
            debugStats.stateListenersLive -= 1;
            debugStats.stateListenersUnsubscribed += 1;
          }
        }
      };
    },
    onCue: (handler) => {
      debugStats.cueListenersRequested += 1;
      let dispose: (() => void) | undefined;
      let cancelled = false;
      let live = false;
      const ready = listen<CompanionCue>(EVENT_CUE, ({ payload }) => {
        debugStats.cueEvents += 1;
        handler(payload);
      }).then((off) => {
        if (cancelled) {
          off();
          return;
        }
        dispose = off;
        live = true;
        debugStats.cueListenersRegistered += 1;
        debugStats.cueListenersLive += 1;
      });
      return {
        ready: ready.catch(() => undefined),
        dispose: () => {
          if (cancelled) return;
          cancelled = true;
          if (live) {
            dispose?.();
            live = false;
            debugStats.cueListenersLive -= 1;
            debugStats.cueListenersUnsubscribed += 1;
          }
        }
      };
    }
  };
}

// --- the mock --------------------------------------------------------------

export const MOCK_STEP_MS = 1_000;

/**
 * The browser stand-in for the Rust timer.
 *
 * It is intentionally a small transcription of the rules that matter to the
 * panel — the five states, the reminder threshold, snooze measured in study
 * time, the break clock, and the restart gate — so a person clicking through the
 * preview sees the product behave, and so the acceptance script can assert the
 * panel against a real state machine rather than a frozen object.
 *
 * It is not a second source of truth in production: this file is only reachable
 * when `isTauri()` is false.
 */
export class MockAwareness implements AwarenessClient {
  readonly transport = "mock" as const;

  private config: AwarenessConfig = {
    schemaVersion: 1,
    enabled: true,
    focusMinutes: 45,
    breakMinutes: 5,
    idleMinutes: 5,
    fullscreenDnd: true,
    returnGreeting: true,
    celebrateCompletion: true,
    proactiveMessages: true,
    studyApps: ["vscode", "visual_studio", "pycharm", "clion", "windows_terminal"]
  };

  private state: "stopped" | "running" | "paused" | "break_due" | "on_break" = "stopped";
  private roundId: string | null = null;
  private roundSerial = 0;
  private roundEventSerial = 0;
  private focusMs = 0;
  private nextReminderAt: number | null = null;
  private reminders = 0;
  private dismissed = false;
  private pending: CompanionCue | null = null;
  private pauseReason: string | null = null;
  private breakElapsedMs = 0;
  private gate: "open" | "awaiting_departure" = "open";
  private departed = false;
  private completedSessions = 0;
  private completedBreaks = 0;
  private lastRound: ContextSnapshot["timer"]["lastRound"] = null;
  private elapsedSinceRoundStart = 0;

  private scene: ContextSnapshot["scene"] = {
    scene: "idle",
    reason: "no_qualifying_window",
    stability: "candidate_study",
    studyApp: "vscode",
    selfWindow: false,
    unknown: false,
    idleSeconds: null,
    fullscreen: false,
    sessionState: "active",
    sensing: true,
    studyAllowed: false
  };

  private dayTotals = { focusDurationMs: 0, rounds: 0, breaks: 0 };
  private history: Array<{ id: string; ms: number; reason: string }> = [];
  private revision = 0;
  private streamId = `mock-${Math.random().toString(36).slice(2, 10)}`;
  private stateHandlers = new Set<(snapshot: ContextSnapshot) => void>();
  private cueHandlers = new Set<(cue: CompanionCue) => void>();
  private timer: ReturnType<typeof setInterval> | null = null;
  private observers = 0;

  constructor() {
    this.startTicking();
  }

  /**
   * One tick per second, on the same conceptual clock the Rust sampler uses.
   *
   * Reference counted by subscriptions so a panel that unmounts stops the clock:
   * "reloading the page does not produce a second timer" has to hold for the
   * mock too, or the acceptance script would be testing a browser artefact.
   */
  private startTicking() {
    if (this.timer !== null) return;
    this.timer = setInterval(() => this.tick(MOCK_STEP_MS), MOCK_STEP_MS);
  }

  private stopTicking() {
    if (this.timer === null) return;
    clearInterval(this.timer);
    this.timer = null;
  }

  private emitState() {
    const snapshot = this.snapshotNow();
    for (const handler of this.stateHandlers) handler(snapshot);
  }

  private emitCue(cue: CompanionCue) {
    for (const handler of this.cueHandlers) handler(cue);
  }

  /** Advance the model by `ms`. Public so a test can walk 45 minutes at once. */
  tick(ms: number) {
    if (!this.config.enabled) {
      this.emitState();
      return;
    }
    const seconds = ms / 1000;
    const studyAllowed = this.scene.scene === "study" && this.scene.studyAllowed;

    if (this.state === "on_break") {
      const frozen = this.scene.sessionState !== "active" || this.pauseReason === "manual_pause";
      if (!frozen) this.breakElapsedMs += ms;
      if (this.breakElapsedMs >= this.config.breakMinutes * 60_000) {
        const roundId = this.roundId ?? "";
        const cue: CompanionCue = {
          id: `${roundId}#break-finished-${Date.now()}`,
          kind: "break_finished",
          message: "休息结束，准备好了就继续吧",
          roundId,
          atUnixMs: Date.now()
        };
        // `endRound` fills in `lastRound` on the break-completed path too (the
        // Rust tracker sets `FinishedRound` for every end). The panel reads that
        // summary for its "break finished" line, so overwriting it here with a
        // zero-length copy would leave the line without its message.
        this.endRound("break_completed");
        this.completedBreaks += 1;
        this.dayTotals.breaks += 1;
        this.emitCue(cue);
      }
      this.emitState();
      return;
    }

    if (this.state === "running" || this.state === "break_due") {
      if (studyAllowed) {
        this.focusMs += seconds * 1000;
        this.elapsedSinceRoundStart += seconds * 1000;
        this.lastRound = null;
        if (
          !this.dismissed &&
          this.pending === null &&
          this.nextReminderAt !== null &&
          this.focusMs >= this.nextReminderAt
        ) {
          this.reminders += 1;
          const roundId = this.roundId ?? "";
          const cue: CompanionCue = {
            id: `${roundId}#reminder-${this.reminders}`,
            kind: "break_reminder",
            message: `已经学习 ${label(this.focusMs)} 啦，起来活动一下？`,
            roundId,
            atUnixMs: Date.now()
          };
          this.pending = cue;
          this.state = "break_due";
          this.nextReminderAt = null;
          this.emitCue(cue);
        }
      }
      if (this.scene.scene !== "study" && this.scene.sessionState === "active") {
        this.state = "paused";
        this.pauseReason = "context_ineligible";
      } else if (this.scene.sessionState !== "active") {
        this.state = "paused";
        this.pauseReason =
          this.scene.sessionState === "locked" ? "session_locked" : "system_suspended";
      } else if (this.pauseReason !== "manual_pause") {
        this.state = this.pending ? "break_due" : "running";
        this.pauseReason = null;
      }
      this.emitState();
      return;
    }

    if (this.state === "paused") {
      if (this.pauseReason === "manual_pause") {
        this.emitState();
        return;
      }
      if (studyAllowed) {
        this.state = this.pending ? "break_due" : "running";
        this.pauseReason = null;
      }
      this.emitState();
      return;
    }

    // stopped: automatic rounds open only when the gate allows, and only on a
    // credited sample — exactly the rule the Rust tracker enforces.
    if (studyAllowed && this.gate === "open") {
      this.beginRound();
    }
    this.emitState();
  }

  private beginRound() {
    this.roundSerial += 1;
    this.state = "running";
    this.roundId = `round-${this.roundSerial}`;
    this.focusMs = 0;
    this.elapsedSinceRoundStart = 0;
    this.pauseReason = null;
    this.nextReminderAt = this.config.focusMinutes * 60_000;
    this.reminders = 0;
    this.dismissed = false;
    this.pending = null;
    this.breakElapsedMs = 0;
  }

  private endRound(reason: "finished" | "break_completed" | "break_skipped") {
    if (this.roundId === null) return;
    const id = this.roundId;
    const focus = Math.round(this.focusMs);
    this.roundEventSerial += 1;
    if (reason === "finished") {
      this.gate = "awaiting_departure";
      this.departed = false;
    }
    this.completedSessions += 1;
    this.dayTotals.focusDurationMs += focus;
    this.dayTotals.rounds += 1;
    this.history.push({ id, ms: focus, reason });
    this.lastRound = {
      roundId: id,
      sessionId: `${id}-e${this.roundEventSerial}`,
      focusElapsedMs: focus,
      endedBy: reason,
      message:
        reason === "finished"
          ? "本轮已结束"
          : reason === "break_completed"
            ? "休息完成，辛苦了"
            : "休息提前结束"
    };
    this.state = "stopped";
    this.roundId = null;
    this.pending = null;
    this.nextReminderAt = null;
  }

  /** The scene the panel shows. Tests set it to simulate a foreground change. */
  setScene(patch: Partial<ContextSnapshot["scene"]>) {
    this.scene = { ...this.scene, ...patch };
    this.emitState();
  }

  /**
   * How many state subscriptions are live.
   *
   * Exposed so the acceptance script can assert "a page reload leaves exactly
   * one subscription" — the property that makes a second timer impossible. A
   * `Set` of handlers is the count; there is no separate bookkeeping to drift.
   */
  get observerCount(): number {
    return this.stateHandlers.size;
  }

  /** Whether the mock's own interval is running. Also for the script. */
  get clockRunning(): boolean {
    return this.timer !== null;
  }

  /** Feed the mock a foreground stability the way the classifier would. */
  setStability(stability: ContextSnapshot["scene"]["stability"]) {
    const study = stability === "stable_study" || stability === "candidate_study";
    this.setScene({
      stability,
      scene: study ? (stability === "stable_study" ? "study" : "idle") : "idle",
      studyAllowed: stability === "stable_study",
      selfWindow: stability.startsWith("self_window"),
      unknown: stability === "unknown"
    });
    // The gate: a confirmed departure is remembered, a confirmed return opens it.
    if (stability === "stable_other") this.departed = true;
    if (stability === "stable_study" && this.departed) {
      this.gate = "open";
      this.departed = false;
    }
  }

  snapshotNow(): ContextSnapshot {
    this.revision += 1;
    const focusTargetMs = this.config.focusMinutes * 60_000;
    const focusPercent =
      focusTargetMs === 0 ? 0 : Math.min(100, Math.floor((this.focusMs * 100) / focusTargetMs));
    const untilReminderMs =
      this.nextReminderAt === null ? null : Math.max(0, this.nextReminderAt - this.focusMs);
    const reminderOutstanding = this.pending !== null || this.state === "break_due";
    const manuallyPaused = this.pauseReason === "manual_pause";
    const hasRound = this.state !== "stopped";
    return {
      schemaVersion: 1,
      streamId: this.streamId,
      revision: this.revision,
      enabled: this.config.enabled,
      scene: {
        ...this.scene,
        sensing: this.config.enabled,
        fullscreen: this.scene.scene === "dnd"
      },
      timer: {
        state: this.state,
        roundId: this.roundId,
        pauseReason: (this.pauseReason as ContextSnapshot["timer"]["pauseReason"]) ?? null,
        focusElapsedMs: Math.round(this.focusMs),
        focusTargetMs,
        focusPercent,
        untilReminderMs,
        breakRemainingMs:
          this.state === "on_break"
            ? Math.max(0, this.config.breakMinutes * 60_000 - this.breakElapsedMs)
            : null,
        breakTotalMs: this.config.breakMinutes * 60_000,
        pendingReminder: this.pending
          ? {
              id: this.pending.id,
              roundId: this.pending.roundId ?? "",
              reminderIndex: this.reminders,
              message: this.pending.message
            }
          : null,
        completedSessions: this.completedSessions,
        completedBreaks: this.completedBreaks,
        restartGate: this.gate,
        lastRound: this.lastRound,
        canStart: this.state === "stopped" || this.state === "on_break",
        canPause:
          (this.state === "running" || this.state === "break_due" || this.state === "on_break") &&
          !manuallyPaused,
        canResume: manuallyPaused,
        canFinish: hasRound,
        canAcceptBreak: reminderOutstanding,
        canSnooze: reminderOutstanding,
        canDismiss: reminderOutstanding,
        canSkipBreak: this.state === "on_break"
      },
      today: { ...this.dayTotals },
      localDay: new Date().toISOString().slice(0, 10),
      storedRounds: this.history.length,
      health: this.config.enabled ? "ok" : "disabled",
      healthCode: null
    };
  }

  private outcome(ok: boolean, error?: { code: string; message: string }): CommandOutcome {
    return {
      ok,
      snapshot: this.snapshotNow(),
      error: error ? { ...error, field: null } : null
    };
  }

  async getConfig(): Promise<AwarenessConfig> {
    return { ...this.config };
  }

  async setConfig(config: AwarenessConfig): Promise<CommandOutcome> {
    if (config.focusMinutes < 15 || config.focusMinutes > 90) {
      return this.outcome(false, {
        code: "focus_minutes_out_of_range",
        message: "学习目标需在 15–90 分钟之间"
      });
    }
    if (config.breakMinutes < 1 || config.breakMinutes > 30) {
      return this.outcome(false, {
        code: "break_minutes_out_of_range",
        message: "休息时长需在 1–30 分钟之间"
      });
    }
    if (config.idleMinutes < 1 || config.idleMinutes > 60) {
      return this.outcome(false, {
        code: "idle_minutes_out_of_range",
        message: "空闲阈值需在 1–60 分钟之间"
      });
    }
    const enabledBefore = this.config.enabled;
    this.config = { ...config, studyApps: [...config.studyApps] };
    if (enabledBefore && !config.enabled) {
      this.state = "stopped";
      this.roundId = null;
      this.pending = null;
    }
    if (!enabledBefore && config.enabled) {
      this.scene = { ...this.scene, sensing: true };
    }
    this.emitState();
    return this.outcome(true);
  }

  async getSnapshot(): Promise<ContextSnapshot> {
    return this.snapshotNow();
  }

  async takeCues(): Promise<CompanionCue[]> {
    return [];
  }

  async studyApps(): Promise<StudyAppInfo[]> {
    return [
      { id: "vscode", displayName: "VS Code", exeNames: ["Code.exe", "Code - Insiders.exe"] },
      { id: "visual_studio", displayName: "Visual Studio", exeNames: ["devenv.exe"] },
      { id: "pycharm", displayName: "PyCharm", exeNames: ["pycharm64.exe", "pycharm.exe"] },
      { id: "clion", displayName: "CLion", exeNames: ["clion64.exe", "clion.exe"] },
      { id: "windows_terminal", displayName: "Windows Terminal", exeNames: ["WindowsTerminal.exe"] }
    ];
  }

  async startRound(): Promise<CommandOutcome> {
    if (this.state === "on_break") this.endRound("break_skipped");
    if (this.state === "stopped") {
      this.gate = "open";
      this.departed = false;
      this.beginRound();
    }
    this.emitState();
    return this.outcome(true);
  }

  async pause(): Promise<CommandOutcome> {
    if (this.state === "running" || this.state === "break_due" || this.state === "on_break") {
      this.state = this.state === "on_break" ? this.state : "paused";
      this.pauseReason = "manual_pause";
    }
    this.emitState();
    return this.outcome(true);
  }

  async resume(): Promise<CommandOutcome> {
    if (this.pauseReason === "manual_pause") {
      this.pauseReason = null;
      if (this.state === "paused") this.state = this.pending ? "break_due" : "running";
    }
    this.emitState();
    return this.outcome(true);
  }

  async finishRound(roundId?: string | null): Promise<CommandOutcome> {
    if (roundId != null && this.roundId !== roundId) {
      return this.outcome(false, { code: "stale_round", message: "这一轮已经结束了" });
    }
    if (this.state === "on_break") {
      this.endRound("break_skipped");
    } else if (this.state !== "stopped") {
      this.endRound("finished");
    }
    this.emitState();
    return this.outcome(true);
  }

  async acceptBreak(): Promise<CommandOutcome> {
    if (this.pending !== null || this.state === "break_due") {
      this.pending = null;
      this.state = "on_break";
      this.pauseReason = null;
      this.breakElapsedMs = 0;
    }
    this.emitState();
    return this.outcome(true);
  }

  async snoozeBreak(): Promise<CommandOutcome> {
    if (this.pending !== null || this.state === "break_due") {
      this.pending = null;
      this.nextReminderAt = this.focusMs + 5 * 60_000;
      this.state = "running";
    }
    this.emitState();
    return this.outcome(true);
  }

  async dismissBreak(): Promise<CommandOutcome> {
    if (this.pending !== null || this.state === "break_due") {
      this.pending = null;
      this.dismissed = true;
      this.nextReminderAt = null;
      this.state = "running";
    }
    this.emitState();
    return this.outcome(true);
  }

  async skipBreak(): Promise<CommandOutcome> {
    if (this.state === "on_break") this.endRound("break_skipped");
    this.emitState();
    return this.outcome(true);
  }

  async clearHistory(confirm: boolean): Promise<CommandOutcome> {
    if (!confirm) {
      return this.outcome(false, {
        code: "confirmation_required",
        message: "清除学习记录需要确认"
      });
    }
    this.history = [];
    this.dayTotals = { focusDurationMs: 0, rounds: 0, breaks: 0 };
    this.completedSessions = 0;
    this.completedBreaks = 0;
    this.lastRound = null;
    this.emitState();
    return this.outcome(true);
  }

  onState(handler: (snapshot: ContextSnapshot) => void): AwarenessSubscription {
    this.stateHandlers.add(handler);
    this.observers += 1;
    this.startTicking();
    // Push the current state on subscribe, the way a Tauri listener plus an
    // initial `getSnapshot` would leave the panel.
    handler(this.snapshotNow());
    return {
      ready: Promise.resolve(),
      dispose: () => {
        this.stateHandlers.delete(handler);
        this.observers -= 1;
        if (this.observers === 0) this.stopTicking();
      }
    };
  }

  onCue(handler: (cue: CompanionCue) => void): AwarenessSubscription {
    this.cueHandlers.add(handler);
    return {
      ready: Promise.resolve(),
      dispose: () => {
        this.cueHandlers.delete(handler);
      }
    };
  }
}

function label(ms: number): string {
  const total = Math.floor(ms / 1000);
  return `${String(Math.floor(total / 60)).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
}

// --- selection --------------------------------------------------------------

let singleton: AwarenessClient | null = null;

/**
 * The client for this page.
 *
 * One instance per page, chosen once. A singleton matters: two clients in one
 * page would be two subscriptions and, in the mock, two clocks — the exact
 * "second timer" bug the acceptance script looks for.
 */
export function getClient(): AwarenessClient {
  if (singleton === null) {
    singleton = isTauri() ? tauriClient() : new MockAwareness();
    // A handle the acceptance script drives. Present only when explicitly asked
    // for, so a production window carries no debug surface.
    if (import.meta.env.DEV || new URLSearchParams(location.search).has("debug")) {
      const debugWindow = window as unknown as Record<string, unknown>;
      if (!isTauri()) debugWindow.__usagiAwareness = singleton;
      debugWindow.__usagiAwarenessDebug = {
        client: singleton,
        stats: () => ({
          ...debugStats,
          snapshotRevisions: [...debugStats.snapshotRevisions],
          streamIds: [...debugStats.streamIds]
        })
      };
    }
  }
  return singleton as AwarenessClient;
}

/** Drop the singleton. Only tests use this. */
export function resetClient(): void {
  singleton = null;
}
