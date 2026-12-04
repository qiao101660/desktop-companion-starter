// The IPC contract, mirroring `src-tauri/src/context/ipc.rs`.
//
// These types are the whole vocabulary between the panel and the timer. The
// panel never computes a focus total, never derives a state name, and never
// decides whether a button is enabled from a combination of fields: everything
// it needs arrives in one snapshot, computed once on the Rust side. When a shape
// here changes, the Rust `ipc.rs` tests that assert camelCase keys change with
// it — that pair of files is the contract.

export type TimerState =
  | "stopped"
  | "running"
  | "paused"
  | "break_due"
  | "on_break";

export type SceneKind =
  | "study"
  | "idle"
  | "rest"
  | "dnd"
  | "paused"
  | "unavailable";

export type ForegroundStability =
  | "candidate_study"
  | "candidate_other"
  | "stable_study"
  | "stable_other"
  | "self_window_retained"
  | "self_window_expired"
  | "unknown"
  | "session_inactive";

export type PauseReason =
  | "context_ineligible"
  | "manual_pause"
  | "session_locked"
  | "system_suspended"
  | "fullscreen_dnd"
  | "unavailable";

export type RestartGate = "open" | "awaiting_departure";

export type StudyAppId =
  | "vscode"
  | "visual_studio"
  | "pycharm"
  | "clion"
  | "windows_terminal";

export type Health = "ok" | "degraded" | "unavailable" | "disabled";

export interface DayTotals {
  focusDurationMs: number;
  rounds: number;
  breaks: number;
}

export interface LastRound {
  roundId: string;
  sessionId: string;
  focusElapsedMs: number;
  endedBy: "finished" | "break_completed" | "break_skipped" | "interrupted";
  message: string;
}

export interface PendingReminder {
  id: string;
  roundId: string;
  reminderIndex: number;
  message: string;
}

export interface TimerView {
  state: TimerState;
  roundId: string | null;
  pauseReason: PauseReason | null;
  focusElapsedMs: number;
  focusTargetMs: number;
  focusPercent: number;
  untilReminderMs: number | null;
  breakRemainingMs: number | null;
  breakTotalMs: number;
  pendingReminder: PendingReminder | null;
  completedSessions: number;
  completedBreaks: number;
  restartGate: RestartGate;
  lastRound: LastRound | null;
  canStart: boolean;
  canPause: boolean;
  canResume: boolean;
  canFinish: boolean;
  canAcceptBreak: boolean;
  canSnooze: boolean;
  canDismiss: boolean;
  canSkipBreak: boolean;
}

export interface SceneView {
  scene: SceneKind;
  reason: string;
  stability: ForegroundStability;
  studyApp: StudyAppId | null;
  selfWindow: boolean;
  unknown: boolean;
  idleSeconds: number | null;
  fullscreen: boolean;
  sessionState: "active" | "locked" | "suspended" | "unknown";
  sensing: boolean;
  studyAllowed: boolean;
}

export interface ContextSnapshot {
  schemaVersion: number;
  streamId: string;
  revision: number;
  enabled: boolean;
  scene: SceneView;
  timer: TimerView;
  today: DayTotals;
  localDay: string;
  storedRounds: number;
  health: Health;
  healthCode: string | null;
}

export interface CompanionCue {
  id: string;
  kind: "break_reminder" | "break_finished" | string;
  message: string;
  roundId: string | null;
  atUnixMs: number;
}

export interface AwarenessConfig {
  schemaVersion: number;
  enabled: boolean;
  focusMinutes: number;
  breakMinutes: number;
  idleMinutes: number;
  fullscreenDnd: boolean;
  returnGreeting: boolean;
  celebrateCompletion: boolean;
  proactiveMessages?: boolean;
  studyApps: StudyAppId[];
}

export interface StudyAppInfo {
  id: StudyAppId;
  displayName: string;
  exeNames: string[];
}

export interface CommandError {
  code: string;
  message: string;
  field: string | null;
}

export interface CommandOutcome {
  ok: boolean;
  snapshot: ContextSnapshot;
  error: CommandError | null;
}

/** Ranges the Rust side enforces; repeated here only to bound the inputs. */
export const CONFIG_LIMITS = {
  focusMin: 15,
  focusMax: 90,
  breakMin: 1,
  breakMax: 30,
  idleMin: 1,
  idleMax: 60
} as const;

/** `MM:SS`, matching the Rust `clock_label`. */
export function clockLabel(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  const mm = minutes > 99 ? `${minutes}+` : String(minutes).padStart(2, "0");
  return `${mm}:${String(seconds).padStart(2, "0")}`;
}

/** Minutes as a readable "1 小时 26 分钟". */
export function durationLabel(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  if (hours > 0 && minutes > 0) return `${hours} 小时 ${minutes} 分钟`;
  if (hours > 0) return `${hours} 小时`;
  if (minutes > 0) return `${minutes} 分钟`;
  return `${total} 秒`;
}

export const SCENE_LABELS: Record<SceneKind, string> = {
  study: "学习中",
  idle: "待机",
  rest: "休息中",
  dnd: "免打扰",
  paused: "已暂停",
  unavailable: "无法识别"
};

export const TIMER_LABELS: Record<TimerState, string> = {
  stopped: "未开始",
  running: "计时中",
  paused: "已暂停",
  break_due: "该休息了",
  on_break: "休息中"
};

export const STABILITY_LABELS: Record<ForegroundStability, string> = {
  candidate_study: "学习软件确认中",
  candidate_other: "其他应用确认中",
  stable_study: "学习软件已确认",
  stable_other: "其他应用已确认",
  self_window_retained: "乌萨奇的窗口",
  self_window_expired: "乌萨奇的窗口",
  unknown: "前台未知",
  session_inactive: "会话不可用"
};

export const PAUSE_LABELS: Record<PauseReason, string> = {
  context_ineligible: "当前不在学习应用",
  manual_pause: "手动暂停",
  session_locked: "锁屏中",
  system_suspended: "系统休眠",
  fullscreen_dnd: "全屏免打扰",
  unavailable: "感知暂时不可用"
};

export const STABILITY_TONE: Record<ForegroundStability, string> = {
  candidate_study: "pending",
  candidate_other: "pending",
  stable_study: "study",
  stable_other: "other",
  self_window_retained: "self",
  self_window_expired: "self",
  unknown: "unknown",
  session_inactive: "unknown"
};
