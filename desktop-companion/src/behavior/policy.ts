import type { ForegroundStability, PauseReason, SceneKind, TimerState } from "../awareness/types";
import type { UsagiGestureEvent } from "../avatar/UsagiInteraction";
import type { AutonomousAction } from "./scheduler";

export type BehaviorKind =
  | "Idle"
  | "Study"
  | "Rest"
  | "Sleep"
  | "WakeUp"
  | "Celebrate"
  | "Happy"
  | "Curious"
  | "Surprised"
  | "Calm"
  | "Blink"
  | "EarWiggle";

export const BEHAVIOR_PRIORITY = {
  user: 0,
  safety: 1,
  dnd: 2,
  studyEvent: 3,
  sleepWake: 4,
  idle: 5
} as const;

export type BehaviorPriority = (typeof BEHAVIOR_PRIORITY)[keyof typeof BEHAVIOR_PRIORITY];


export interface BehaviorIntent {
  kind: BehaviorKind;
  priority: BehaviorPriority;
  reason: string;
  durationMs: number;
  /** Persistent intents establish posture; transient intents hold an action lock. */
  persistent: boolean;
  silent?: boolean;
  wakeFromSleep?: boolean;
}

export type BehaviorPolicyInput = {
  scene: SceneKind;
  timerState: TimerState;
  stability: ForegroundStability;
  pauseReason: PauseReason | null;
  sessionState: "active" | "locked" | "suspended" | "unknown";
  fullscreen: boolean;
  dnd: boolean;
};

export function idleIntent(): BehaviorIntent {
  return { kind: "Idle", priority: BEHAVIOR_PRIORITY.idle, reason: "idle", durationMs: 0, persistent: true };
}

export class BehaviorPolicy {
  private readonly durations: {
    happy: number;
    surprised: number;
    curious: number;
    celebrate: number;
    wakeUp: number;
  };

  constructor(durations: {
    happy: number;
    surprised: number;
    curious: number;
    celebrate: number;
    wakeUp: number;
  }) {
    this.durations = durations;
  }

  baseline(input: BehaviorPolicyInput): BehaviorIntent {
    if (input.sessionState === "locked" || input.sessionState === "suspended") {
      return {
        kind: "Sleep",
        priority: BEHAVIOR_PRIORITY.safety,
        reason: "session_inactive",
        durationMs: 0,
        persistent: true,
        silent: true
      };
    }
    if (input.dnd) {
      return {
        kind: "Calm",
        priority: BEHAVIOR_PRIORITY.dnd,
        reason: "dnd",
        durationMs: 0,
        persistent: true,
        silent: true
      };
    }
    if (input.timerState === "on_break" || input.scene === "rest") {
      return {
        kind: "Rest",
        priority: BEHAVIOR_PRIORITY.studyEvent,
        reason: input.timerState === "on_break" ? "on_break" : "scene_rest",
        durationMs: 0,
        persistent: true
      };
    }
    if (input.timerState === "running" || input.scene === "study") {
      return {
        kind: "Study",
        priority: BEHAVIOR_PRIORITY.idle,
        reason: "study",
        durationMs: 0,
        persistent: true
      };
    }
    if (input.timerState === "paused" || input.scene === "paused") {
      return {
        kind: "Calm",
        priority: BEHAVIOR_PRIORITY.idle,
        reason: "paused",
        durationMs: 0,
        persistent: true
      };
    }
    return idleIntent();
  }

  userInteraction(event: UsagiGestureEvent, sleeping: boolean): BehaviorIntent {
    const wake = sleeping || undefined;
    if (event.type === "doubleTap") {
      return {
        kind: "Surprised",
        priority: BEHAVIOR_PRIORITY.user,
        reason: `doubleTap:${event.region ?? "none"}`,
        durationMs: this.durations.surprised,
        persistent: false,
        wakeFromSleep: wake
      };
    }
    if (event.region === "LeftEar" || event.region === "RightEar") {
      return {
        kind: "Curious",
        priority: BEHAVIOR_PRIORITY.user,
        reason: `touchEar:${event.region}`,
        durationMs: this.durations.curious,
        persistent: false,
        wakeFromSleep: wake
      };
    }
    return {
      kind: "Happy",
      priority: BEHAVIOR_PRIORITY.user,
      reason: `${event.type}:${event.region ?? "none"}`,
      durationMs: this.durations.happy,
      persistent: false,
      wakeFromSleep: wake
    };
  }

  roundStarted(): BehaviorIntent {
    return {
      kind: "Happy",
      priority: BEHAVIOR_PRIORITY.studyEvent,
      reason: "roundStarted",
      durationMs: this.durations.happy,
      persistent: false
    };
  }

  breakDue(): BehaviorIntent {
    return {
      kind: "Happy",
      priority: BEHAVIOR_PRIORITY.studyEvent,
      reason: "breakDue",
      durationMs: this.durations.happy,
      persistent: false
    };
  }

  autonomous(action: AutonomousAction, durationMs: number): BehaviorIntent {
    return {
      kind: action,
      priority: BEHAVIOR_PRIORITY.idle,
      reason: `autonomous:${action}`,
      durationMs,
      persistent: false
    };
  }

  studyCompleted(): BehaviorIntent {
    return {
      kind: "Celebrate",
      priority: BEHAVIOR_PRIORITY.studyEvent,
      reason: "studyCompleted",
      durationMs: this.durations.celebrate,
      persistent: false
    };
  }

  breakCompleted(): BehaviorIntent {
    return {
      kind: "WakeUp",
      priority: BEHAVIOR_PRIORITY.studyEvent,
      reason: "breakCompleted",
      durationMs: this.durations.wakeUp,
      persistent: false
    };
  }

  wakeUp(reason: string): BehaviorIntent {
    return {
      kind: "WakeUp",
      priority: BEHAVIOR_PRIORITY.sleepWake,
      reason,
      durationMs: this.durations.wakeUp,
      persistent: false
    };
  }
}
