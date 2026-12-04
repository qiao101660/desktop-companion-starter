import type { BehaviorClock } from "./clock";
import type { BehaviorConfig } from "./config";
import type { BehaviorRandom } from "./random";

export type AutonomousAction = "Blink" | "EarWiggle" | "Curious";

type DueAction = {
  action: AutonomousAction;
  nextAtMs: number;
  pausedDelayMs: number | null;
};

export interface BehaviorSchedulerOptions {
  clock: BehaviorClock;
  random: BehaviorRandom;
  config: BehaviorConfig;
}

/**
 * Bounded-random idle scheduler. It owns no timer primitive: production drives
 * `tick` from requestAnimationFrame and tests drive it from MockClock.
 */
export class BehaviorScheduler {
  static liveInstanceCount = 0;

  private readonly clock: BehaviorClock;
  private readonly random: BehaviorRandom;
  private readonly config: BehaviorConfig;
  private readonly due = new Map<AutonomousAction, DueAction>();
  private readonly listeners = new Set<(action: AutonomousAction, atMs: number) => void>();
  private started = false;
  private paused = false;
  private studyMode = false;
  private disposed = false;

  constructor(options: BehaviorSchedulerOptions) {
    this.clock = options.clock;
    this.random = options.random;
    this.config = options.config;
    BehaviorScheduler.liveInstanceCount += 1;
  }

  on(listener: (action: AutonomousAction, atMs: number) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  start(nowMs = this.clock.now()): void {
    if (this.disposed || this.started) return;
    this.started = true;
    for (const action of ["Blink", "EarWiggle", "Curious"] as const) {
      this.due.set(action, { action, nextAtMs: nowMs + this.delayFor(action), pausedDelayMs: null });
    }
  }

  pause(reason = "unspecified"): void {
    if (this.disposed || this.paused) return;
    const now = this.clock.now();
    this.paused = true;
    for (const due of this.due.values()) {
      due.pausedDelayMs = Math.max(0, due.nextAtMs - now);
      due.nextAtMs = Number.POSITIVE_INFINITY;
    }
    this.emitDebug("pause", reason);
  }

  resume(reason = "unspecified"): void {
    if (this.disposed || !this.paused) return;
    const now = this.clock.now();
    this.paused = false;
    for (const due of this.due.values()) {
      const delay = due.pausedDelayMs ?? this.delayFor(due.action);
      due.pausedDelayMs = null;
      due.nextAtMs = now + delay;
    }
    this.emitDebug("resume", reason);
  }

  setStudyMode(study: boolean): void {
    if (this.studyMode === study) return;
    this.studyMode = study;
  }

  /** One action at most per missed deadline, so a 30-minute gap cannot burst. */
  tick(nowMs = this.clock.now()): void {
    if (this.disposed || this.paused) return;
    let due: DueAction | null = null;
    for (const candidate of this.due.values()) {
      if (candidate.nextAtMs > nowMs) continue;
      if (!due || candidate.nextAtMs < due.nextAtMs) due = candidate;
    }
    if (!due) return;
    for (const candidate of this.due.values()) {
      if (candidate !== due && candidate.nextAtMs <= nowMs) {
        candidate.nextAtMs = nowMs + this.delayFor(candidate.action);
      }
    }
    for (const listener of this.listeners) listener(due.action, nowMs);
    due.nextAtMs = nowMs + this.delayFor(due.action);
  }

  isPaused(): boolean {
    return this.paused;
  }

  isStarted(): boolean {
    return this.started;
  }

  isDisposed(): boolean {
    return this.disposed;
  }

  getState(): {
    started: boolean;
    paused: boolean;
    studyMode: boolean;
    due: Array<{ action: AutonomousAction; nextAtMs: number | null }>;
    liveInstances: number;
  } {
    return {
      started: this.started,
      paused: this.paused,
      studyMode: this.studyMode,
      due: [...this.due.values()].map((item) => ({
        action: item.action,
        nextAtMs: Number.isFinite(item.nextAtMs) ? item.nextAtMs : null
      })),
      liveInstances: BehaviorScheduler.liveInstanceCount
    };
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.paused = false;
    this.listeners.clear();
    this.due.clear();
    BehaviorScheduler.liveInstanceCount = Math.max(0, BehaviorScheduler.liveInstanceCount - 1);
    this.emitDebug("dispose", "safe");
  }

  private delayFor(action: AutonomousAction): number {
    const range = this.config.scheduler[action === "Blink" ? "blink" : action === "EarWiggle" ? "earWiggle" : "curious"];
    const spread = Math.max(0, range.maxMs - range.minMs);
    const delay = range.minMs + this.random.next() * spread;
    return Math.round(this.studyMode ? delay * this.config.scheduler.studyMultiplier : delay);
  }

  private readonly debugListeners = new Set<(kind: string, reason: string) => void>();

  onDebug(listener: (kind: string, reason: string) => void): () => void {
    this.debugListeners.add(listener);
    return () => this.debugListeners.delete(listener);
  }

  private emitDebug(kind: string, reason: string): void {
    for (const listener of this.debugListeners) listener(kind, reason);
  }
}
