export interface BehaviorClock {
  now(): number;
}

/** Deterministic clock for tests and simulation. */
export class MockClock implements BehaviorClock {
  private currentMs: number;

  constructor(startMs = 0) {
    this.currentMs = startMs;
  }

  now(): number {
    return this.currentMs;
  }

  advance(deltaMs: number): number {
    this.currentMs += Math.max(0, deltaMs);
    return this.currentMs;
  }
}
