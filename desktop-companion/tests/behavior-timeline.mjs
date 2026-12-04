import { MockClock } from "../src/behavior/clock.ts";
import { SeededRandom } from "../src/behavior/random.ts";
import { BehaviorScheduler } from "../src/behavior/scheduler.ts";
import { BEHAVIOR_CONFIG } from "../src/behavior/config.ts";

const startedAt = 0;
const clock = new MockClock(startedAt);
const scheduler = new BehaviorScheduler({
  clock,
  random: new SeededRandom(12345),
  config: BEHAVIOR_CONFIG
});
scheduler.start();
const timeline = [];
const lastSeen = new Map();
scheduler.on((action, atMs) => {
  const config = BEHAVIOR_CONFIG.scheduler[
    action === "Blink" ? "blink" : action === "EarWiggle" ? "earWiggle" : "curious"
  ];
  const previous = lastSeen.get(action) ?? 0;
  const delaySincePreviousMs = atMs - previous;
  lastSeen.set(action, atMs);
  timeline.push({
    atMs,
    action,
    delaySincePreviousMs,
    withinRange: delaySincePreviousMs >= config.minMs && delaySincePreviousMs <= config.maxMs,
    config
  });
});

for (let at = 250; at <= 90_250; at += 250) {
  clock.advance(250);
  scheduler.tick();
}

console.log(JSON.stringify({
  date: "2026-12-04",
  clock: "MockClock",
  seed: 12345,
  studyMode: false,
  events: timeline,
  nextDue: scheduler.getState().due,
  config: BEHAVIOR_CONFIG.scheduler
}, null, 2));
