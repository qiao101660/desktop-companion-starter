import type { ContextSnapshot, TimerView } from "../awareness/types";
import type { UsagiGestureEvent } from "../avatar/UsagiInteraction";
import { BehaviorArbiter } from "./arbiter.ts";
import type { BehaviorClock } from "./clock.ts";
import { BEHAVIOR_CONFIG, type BehaviorConfig } from "./config.ts";
import { EmotionController } from "./emotionController.ts";
import { ProactiveMessenger, type ProactiveMessage } from "./messages.ts";
import { BehaviorPolicy, type BehaviorIntent } from "./policy.ts";
import { SeededRandom } from "./random.ts";
import { BehaviorScheduler, type AutonomousAction } from "./scheduler.ts";

export type BehaviorTimelineEntry = {
  atMs: number;
  kind: string;
  reason: string;
  priority: number;
  accepted: boolean;
  message: string | null;
};

export type BehaviorDirectorOptions = {
  clock: BehaviorClock;
  seed?: number;
  config?: BehaviorConfig;
  controller: EmotionController["controller"];
  onMessage?: (message: ProactiveMessage) => void;
};

export class BehaviorDirector {
  private readonly clock: BehaviorClock;
  private readonly config: BehaviorConfig;
  private readonly policy: BehaviorPolicy;
  private readonly arbiter: BehaviorArbiter;
  private readonly emotion: EmotionController;
  private readonly scheduler: BehaviorScheduler;
  private readonly messenger: ProactiveMessenger;
  private readonly onMessageCallback?: (message: ProactiveMessage) => void;
  private readonly timeline: BehaviorTimelineEntry[] = [];
  private readonly consumedEvents = new Set<string>();
  private lastSnapshot: ContextSnapshot | null = null;
  private lastTimerState: TimerView["state"] | null = null;
  private activeInitialRoundId: string | null | undefined;
  private firstSnapshotSeen = false;
  private initialSnapshot = false;
  private externalSleepy = false;
  private companionPaused = false;

  constructor(options: BehaviorDirectorOptions) {
    this.clock = options.clock;
    this.config = options.config ?? BEHAVIOR_CONFIG;
    this.onMessageCallback = options.onMessage;
    this.scheduler = new BehaviorScheduler({
      clock: this.clock,
      random: new SeededRandom(options.seed ?? 42),
      config: this.config
    });
    this.policy = new BehaviorPolicy({
      happy: this.config.intent.happyDurationMs,
      surprised: this.config.intent.surprisedDurationMs,
      curious: this.config.intent.curiousDurationMs,
      celebrate: this.config.intent.celebrateDurationMs,
      wakeUp: this.config.intent.wakeUpDurationMs
    });
    this.arbiter = new BehaviorArbiter(this.clock);
    this.emotion = new EmotionController(options.controller);
    this.messenger = new ProactiveMessenger({
      clock: this.clock,
      cooldowns: this.config.messages
    });
  }


  start(): void {
    this.scheduler.on((action, atMs) => this.autonomousAction(action, atMs));
    this.scheduler.start();
  }

  tick(nowMs = this.clock.now()): void {
    this.scheduler.tick(nowMs);
    const restore = this.arbiter.tick();
    if (restore) this.dispatch(restore, "restore");
  }

  observe(snapshot: ContextSnapshot, proactiveMessages: boolean): void {
    const timer = snapshot.timer;
    const scene = snapshot.scene;
    const first = this.lastSnapshot === null;
    const previous = this.lastSnapshot;
    const sessionInactive =
      scene.sessionState === "locked" || scene.sessionState === "suspended";
    // "暂停主动陪伴" freezes autonomous actions and messages, but the timer keeps
    // running in Rust. Consume the events that happen while paused so resuming
    // does not celebrate a round that finished minutes ago.
    if (this.companionPaused) {
      this.firstSnapshotSeen = true;
      this.consumeTimerEventsSilently(timer);
      this.lastSnapshot = snapshot;
      return;
    }
    if (this.externalSleepy) {
      if (sessionInactive) this.scheduler.pause("external_sleepy_session_inactive");
      this.lastSnapshot = snapshot;
      return;
    }
    const dnd = scene.scene === "dnd" || scene.fullscreen;
    if (!this.firstSnapshotSeen) {
      this.firstSnapshotSeen = true;
      this.initialSnapshot = true;
    }

    if (first) {
      this.activeInitialRoundId = timer.roundId;
      this.lastTimerState = timer.state;
      if (timer.lastRound?.sessionId) {
        const studyKey = `study:${timer.lastRound.sessionId}`;
        const breakKey = `break:${timer.lastRound.sessionId}:break_completed`;
        if (timer.lastRound.endedBy === "finished") this.consumedEvents.add(studyKey);
        if (timer.lastRound.endedBy === "break_completed") this.consumedEvents.add(breakKey);
      }
    }

    // A resume must never undo a break pause: OnBreak snapshots repeat for the
    // whole break, so the pause has to be reasserted on every observation.
    const onBreak = timer.state === "on_break";
    if (sessionInactive) this.scheduler.pause("session_inactive");
    else if (dnd) this.scheduler.pause("dnd");
    else if (onBreak) this.scheduler.pause("on_break");
    else this.scheduler.resume("session_active");

    if (sessionInactive || dnd) {
      this.applyBaseline(snapshot, dnd);
    } else {
      const wokeFromRest =
        previous?.scene.scene === "rest" && scene.scene === "idle" && scene.sessionState === "active";
      const wokeFromDesktop =
        previous !== null && previous.scene.sessionState !== "active" && scene.sessionState === "active";
      if (wokeFromRest || wokeFromDesktop) {
        this.dispatch(this.policy.wakeUp(wokeFromRest ? "returned_from_rest" : "returned_to_desktop"), "wake");
        this.offerMessage("returnGreeting", `return:${snapshot.streamId}`, proactiveMessages, false);
      }
      this.handleTimerChanges(timer, proactiveMessages, dnd);
      this.applyBaseline(snapshot, dnd);
    }

    this.scheduler.setStudyMode(scene.scene === "study" || timer.state === "running");
    this.lastSnapshot = snapshot;
    this.initialSnapshot = false;
  }

  interaction(event: UsagiGestureEvent): void {
    if (event.type === "dragStart" || event.type === "cancel") return;
    const sleeping = this.lastSnapshot?.scene.scene === "rest" || this.lastTimerState === "on_break";
    this.dispatch(this.policy.userInteraction(event, sleeping), "user");
  }

  setExternalMode(mode: "idle" | "listening" | "sleepy" | null): void {
    this.externalSleepy = mode === "sleepy";
    this.arbiter.setExternalSleepy(this.externalSleepy);
  }

  /**
   * Tray pause. Unlike a session pause this does not change posture — it stops
   * the scheduler and suppresses messages until the user resumes.
   */
  setCompanionPaused(paused: boolean): void {
    if (this.companionPaused === paused) return;
    this.companionPaused = paused;
    if (paused) this.scheduler.pause("companion_paused");
    else this.scheduler.resume("companion_resumed");
  }

  isCompanionPaused(): boolean {
    return this.companionPaused;
  }

  autonomousAction(action: AutonomousAction, atMs: number): void {
    const range = action === "Blink" ? this.config.scheduler.blink : this.config.scheduler.earWiggle;
    const durationMs = action === "Curious" ? this.config.scheduler.curious.durationMs : range.durationMs;
    this.dispatch(this.policy.autonomous(action, durationMs), "autonomous");
  }

  getScheduler(): BehaviorScheduler {
    return this.scheduler;
  }

  getTimeline(): BehaviorTimelineEntry[] {
    return [...this.timeline];
  }

  dispose(): void {
    this.scheduler.dispose();
  }

  private handleTimerChanges(
    timer: TimerView,
    proactiveMessages: boolean,
    dnd: boolean
  ): void {
    if (timer.roundId !== null && this.activeInitialRoundId !== timer.roundId) {
      this.dispatch(this.policy.roundStarted(), "study");
    }
    this.activeInitialRoundId = timer.roundId;

    if (timer.state === "break_due" && this.lastTimerState !== "break_due") {
      this.dispatch(this.policy.breakDue(), "study");
    }

    if (
      timer.state === "on_break" &&
      this.lastTimerState !== "on_break"
    ) {
      this.scheduler.pause("on_break");
    } else if (timer.state !== "on_break" && this.lastTimerState === "on_break") {
      this.scheduler.resume("break_finished");
    }

    const lastRound = timer.lastRound;
    if (lastRound?.sessionId) {
      const studyKey = `study:${lastRound.sessionId}`;
      if (lastRound.endedBy === "finished" && !this.consumedEvents.has(studyKey)) {
        this.consumedEvents.add(studyKey);
        this.dispatch(this.policy.studyCompleted(), "study");
        this.offerMessage("studyCompleted", studyKey, proactiveMessages, dnd);
      }
      const breakKey = `break:${lastRound.sessionId}:break_completed`;
      if (lastRound.endedBy === "break_completed" && !this.consumedEvents.has(breakKey)) {
        this.consumedEvents.add(breakKey);
        this.dispatch(this.policy.breakCompleted(), "study");
        this.offerMessage("breakCompleted", breakKey, proactiveMessages, dnd);
      }
    }

    this.lastTimerState = timer.state;
  }

  /** Mark events as seen without animating or messaging. */
  private consumeTimerEventsSilently(timer: TimerView): void {
    if (timer.roundId !== null) this.activeInitialRoundId = timer.roundId;
    const lastRound = timer.lastRound;
    if (lastRound?.sessionId) {
      if (lastRound.endedBy === "finished") {
        this.consumedEvents.add(`study:${lastRound.sessionId}`);
      }
      if (lastRound.endedBy === "break_completed") {
        this.consumedEvents.add(`break:${lastRound.sessionId}:break_completed`);
      }
    }
    this.lastTimerState = timer.state;
  }

  private applyBaseline(snapshot: ContextSnapshot, dnd: boolean): void {
    const scene = snapshot.scene;
    const intent = this.policy.baseline({
      scene: scene.scene,
      timerState: snapshot.timer.state,
      stability: scene.stability,
      pauseReason: snapshot.timer.pauseReason,
      sessionState: scene.sessionState,
      fullscreen: scene.fullscreen,
      dnd
    });
    this.dispatch(intent, "baseline");
  }

  private dispatch(intent: BehaviorIntent, source: string): void {
    const accepted = this.arbiter.submit(intent);
    if (this.initialSnapshot) {
      // The initial snapshot is state restore, not historical celebration.
      this.initialSnapshot = false;
      this.timeline.push({
        atMs: this.clock.now(),
        kind: intent.kind,
        reason: `initial:${intent.reason}`,
        priority: intent.priority,
        accepted: true,
        message: null
      });
      if (!intent.silent) this.emotion.apply(intent);
      return;
    }
    this.timeline.push({
      atMs: this.clock.now(),
      kind: intent.kind,
      reason: `${source}:${intent.reason}`,
      priority: intent.priority,
      accepted: Boolean(accepted),
      message: null
    });
    if (accepted && !accepted.silent) this.emotion.apply(accepted);
  }

  private offerMessage(
    kind: "returnGreeting" | "studyCompleted" | "breakCompleted",
    key: string,
    enabled: boolean,
    dnd: boolean
  ): void {
    const message = this.messenger.offer({ kind, eventKey: key, enabled, dnd });
    if (!message) return;
    this.onMessageCallback?.(message);
  }
}
