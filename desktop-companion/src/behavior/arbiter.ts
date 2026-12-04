import type { BehaviorClock } from "./clock";
import type { BehaviorIntent } from "./policy";

/**
 * Priority and action-lock arbiter. A persistent posture can never clobber a
 * playing Happy/curious action; it is applied when that action lock expires.
 */
export class BehaviorArbiter {
  private active: BehaviorIntent | null = null;
  private activeUntilMs: number | null = null;
  private persistentIntent: BehaviorIntent | null = null;
  private externalSleepy = false;

  private readonly clock: BehaviorClock;

  constructor(clock: BehaviorClock) {
    this.clock = clock;
  }

  setExternalSleepy(value: boolean): void {
    this.externalSleepy = value;
    this.persistentIntent = value
      ? {
          kind: "Sleep",
          priority: 1,
          reason: "external_mode_sleepy",
          durationMs: 0,
          persistent: true
        }
      : null;
    if (!value) this.clearActive();
  }

  get activeIntent(): BehaviorIntent | null {
    return this.active;
  }

  submit(intent: BehaviorIntent): BehaviorIntent | null {
    if (intent.persistent) return this.setPersistent(intent);
    const now = this.clock.now();
    if (this.active && this.activeUntilMs !== null && now < this.activeUntilMs) {
      const isHigherPriority = intent.priority < this.active.priority;
      const isSamePriority = intent.priority === this.active.priority && intent.persistent === false;
      if (!isHigherPriority && !isSamePriority) return null;
      if (this.active.priority <= intent.priority && intent.reason === this.active.reason) return null;
    }
    this.active = intent;
    this.activeUntilMs = now + intent.durationMs;
    return intent;
  }

  setPersistent(intent: BehaviorIntent): BehaviorIntent | null {
    this.persistentIntent = intent;
    const now = this.clock.now();
    if (this.active && this.activeUntilMs !== null && now < this.activeUntilMs) return null;
    this.active = intent;
    this.activeUntilMs = null;
    return intent;
  }

  /** Returns the posture restore intent once the currently active action ends. */
  tick(): BehaviorIntent | null {
    const now = this.clock.now();
    if (!this.active || this.activeUntilMs === null) return null;
    if (now < this.activeUntilMs) return null;
    this.active = null;
    this.activeUntilMs = null;
    if (this.externalSleepy) return this.persistentIntent;
    if (!this.persistentIntent || this.persistentIntent.persistent) return this.persistentIntent;
    return null;
  }

  clearActive(): void {
    this.active = null;
    this.activeUntilMs = null;
  }
}
