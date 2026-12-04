/** All Day 5 timing constants. No other module may invent a behaviour delay. */
export const BEHAVIOR_CONFIG = {
  scheduler: {
    blink: { minMs: 3_000, maxMs: 7_000, durationMs: 180 },
    earWiggle: { minMs: 20_000, maxMs: 45_000, durationMs: 1_200 },
    curious: { minMs: 45_000, maxMs: 90_000, durationMs: 1_200 },
    studyMultiplier: 1.6
  },
  intent: {
    happyDurationMs: 1_400,
    surprisedDurationMs: 900,
    curiousDurationMs: 1_200,
    celebrateDurationMs: 1_400,
    wakeUpDurationMs: 1_000,
    blinkDurationMs: 180,
    earWiggleDurationMs: 1_200
  },
  messages: {
    returnGreeting: 120_000,
    studyCompleted: 60_000,
    breakCompleted: 60_000
  }
} as const;

export type BehaviorConfig = typeof BEHAVIOR_CONFIG;
