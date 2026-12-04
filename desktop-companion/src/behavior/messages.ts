import type { BehaviorClock } from "./clock";

export type ProactiveMessageKind = "returnGreeting" | "studyCompleted" | "breakCompleted";

export type ProactiveMessage = {
  kind: ProactiveMessageKind;
  text: string;
  atMs: number;
  eventKey: string;
};

const TEXTS: Record<ProactiveMessageKind, string> = {
  returnGreeting: "欢迎回来！我在这儿哦。",
  studyCompleted: "呀哈！这一轮完成得很好！",
  breakCompleted: "休息好了，我们清醒一点继续吧。"
};

/**
 * Local-rule messages only. There is deliberately no model call or network code
 * in this module.
 */
export class ProactiveMessenger {
  private readonly clock: BehaviorClock;
  private readonly cooldowns: Record<ProactiveMessageKind, number>;
  private readonly consumed = new Set<string>();
  private readonly lastSentAt = new Map<ProactiveMessageKind, number>();

  constructor(options: { clock: BehaviorClock; cooldowns: Record<ProactiveMessageKind, number> }) {
    this.clock = options.clock;
    this.cooldowns = options.cooldowns;
  }

  offer(options: {
    kind: ProactiveMessageKind;
    eventKey: string;
    enabled: boolean;
    dnd: boolean;
  }): ProactiveMessage | null {
    const { kind, eventKey, enabled, dnd } = options;
    if (this.consumed.has(eventKey)) return null;
    // An event suppressed by DND is consumed exactly once: V0.4 does not replay
    // stale greetings after leaving fullscreen.
    this.consumed.add(eventKey);
    if (!enabled || dnd) return null;
    const now = this.clock.now();
    const last = this.lastSentAt.get(kind);
    if (last !== undefined && now - last < this.cooldowns[kind]) return null;
    this.lastSentAt.set(kind, now);
    return { kind, text: TEXTS[kind], atMs: now, eventKey };
  }

  hasConsumed(eventKey: string): boolean {
    return this.consumed.has(eventKey);
  }
}
