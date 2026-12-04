import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { BehaviorDirector } from "../src/behavior/director.ts";
import { MockClock } from "../src/behavior/clock.ts";
import { BehaviorScheduler } from "../src/behavior/scheduler.ts";
import { SeededRandom } from "../src/behavior/random.ts";
import { BEHAVIOR_CONFIG } from "../src/behavior/config.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day5-final");
await mkdir(artifacts, { recursive: true });

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

function snapshot(overrides = {}) {
  return {
    schemaVersion: 1,
    streamId: "final-stability",
    revision: 1,
    enabled: true,
    scene: {
      scene: "idle",
      reason: "test",
      stability: "stable_other",
      studyApp: null,
      selfWindow: false,
      unknown: false,
      idleSeconds: 0,
      fullscreen: false,
      sessionState: "active",
      sensing: true,
      studyAllowed: false,
      ...overrides.scene
    },
    timer: {
      state: "stopped",
      roundId: null,
      pauseReason: null,
      focusElapsedMs: 0,
      focusTargetMs: 45 * 60_000,
      focusPercent: 0,
      untilReminderMs: null,
      breakRemainingMs: null,
      breakTotalMs: 300_000,
      pendingReminder: null,
      completedSessions: 0,
      completedBreaks: 0,
      restartGate: "open",
      lastRound: null,
      canStart: true,
      canPause: false,
      canResume: false,
      canFinish: false,
      canAcceptBreak: false,
      canSnooze: false,
      canDismiss: false,
      canSkipBreak: false,
      ...overrides.timer
    },
    today: { focusDurationMs: 0, rounds: 0, breaks: 0 },
    localDay: "2026-12-04",
    storedRounds: 0,
    health: "ok",
    healthCode: null,
    ...overrides.root
  };
}

function harness({ seed = 20261204, clock = new MockClock() } = {}) {
  let mode = "idle";
  const actions = [];
  const messages = [];
  const weights = {
    sleepy: 0,
    happy: 0,
    surprised: 0,
    blink: 0
  };
  const clipUntil = { blink: 0 };
  const director = new BehaviorDirector({
    clock,
    seed,
    controller: {
      getMode: () => mode,
      setMode: (next) => {
        mode = next;
        actions.push({ kind: "setMode", mode: next });
        if (next === "sleepy") {
          weights.sleepy = 1;
          weights.blink = 0;
        } else {
          weights.sleepy = 0;
          weights.blink = 0;
        }
      },
      playHappy: () => {
        weights.happy = 1;
        actions.push({ kind: "happy" });
      },
      playSurprised: () => {
        weights.surprised = 1;
        actions.push({ kind: "surprised" });
      },
      touchEar: (side, strength) => actions.push({ kind: "ear", side, strength }),
      debugPlayClip: (name) => {
        actions.push({ kind: "clip", name });
        if (name === "Blink") {
          weights.blink = 1;
          clipUntil.blink = clock.now() + BEHAVIOR_CONFIG.scheduler.blink.durationMs;
        }
        return true;
      }
    },
    onMessage: (message) => messages.push(message)
  });
  return {
    director,
    clock,
    actions,
    messages,
    weights,
    get blinkWeight() {
      return clock.now() < clipUntil.blink ? weights.blink : 0;
    },
    get mode() {
      return mode;
    }
  };
}

function advance(h, ms, onTick) {
  for (let elapsed = 0; elapsed < ms; elapsed += 250) {
    h.clock.advance(250);
    h.director.tick();
    onTick?.(elapsed + 250);
  }
}

// 1. Ten deterministic Sleep / WakeUp / OnBreak cycles.
const runSummaries = [];
for (let run = 1; run <= 10; run += 1) {
  const startInstances = BehaviorScheduler.liveInstanceCount;
  const h = harness();
  h.director.start();
  h.director.observe(snapshot(), true);
  advance(h, 5_000);

  h.director.observe(snapshot({ timer: { state: "break_due", roundId: "round-1" } }), true);
  h.director.observe(snapshot({ timer: { state: "on_break", roundId: "round-1" } }), true);
  advance(h, 1_500);
  const sleepReached = h.mode === "sleepy";
  const onBreakPaused = h.director.getScheduler().isPaused();

  const beforeIdleRepeat = h.actions.length;
  for (let index = 0; index < 12; index += 1) {
    h.clock.advance(250);
    h.director.observe(snapshot({ timer: { state: "on_break", roundId: "round-1" } }), true);
    h.director.tick();
  }
  const idleOverwrite = h.actions.slice(beforeIdleRepeat).some(
    (action) => action.kind === "setMode" && action.mode === "idle"
  );

  h.director.interaction({ type: "tap", region: "LeftEar", screenX: 0, screenY: 0 });
  advance(h, 1_500);
  const sleepRestored = h.mode === "sleepy";

  h.director.observe(
    snapshot({ timer: { state: "running", roundId: "round-2", completedSessions: 1 } }),
    true
  );
  const runningResumed = h.mode === "idle" && !h.director.getScheduler().isPaused();

  h.director.observe(
    snapshot({
      timer: {
        state: "stopped",
        completedSessions: 1,
        completedBreaks: 1,
        lastRound: {
          roundId: "round-2",
          sessionId: "round-2-e2",
          focusElapsedMs: 45 * 60_000,
          endedBy: "break_completed",
          message: "rest complete"
        }
      }
    }),
    true
  );
  advance(h, 1_500);
  const firstWakeupCount = h.director
    .getTimeline()
    .filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
  for (let index = 0; index < 8; index += 1) {
    h.clock.advance(250);
    h.director.observe(
      snapshot({
        timer: {
          state: "stopped",
          completedSessions: 1,
          completedBreaks: 1,
          lastRound: {
            roundId: "round-2",
            sessionId: "round-2-e2",
            focusElapsedMs: 45 * 60_000,
            endedBy: "break_completed",
            message: "rest complete"
          }
        }
      }),
      true
    );
    h.director.tick();
  }
  const finalWakeupCount = h.director
    .getTimeline()
    .filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
  // Let an in-flight Blink clip finish without ticking in new autonomous work.
  h.clock.advance(BEHAVIOR_CONFIG.scheduler.blink.durationMs + 100);
  const noMorphResidue = h.weights.sleepy === 0 && h.blinkWeight === 0;
  const morphResidue = { sleepy: h.weights.sleepy, blink: h.blinkWeight };
  const signature = JSON.stringify(
    h.actions.map((action) =>
      action.kind === "clip" ? `${action.kind}:${action.name}` : JSON.stringify(action)
    )
  );
  const endInstances = BehaviorScheduler.liveInstanceCount;
  h.director.dispose();
  const disposedInstances = BehaviorScheduler.liveInstanceCount;

  runSummaries.push({
    run,
    sleepReached,
    onBreakPaused,
    idleOverwrite,
    sleepRestored,
    runningResumed,
    firstWakeupCount,
    finalWakeupCount,
    noMorphResidue,
    morphResidue,
    signature,
    startInstances,
    endInstances,
    disposedInstances
  });
}

record(
  "10/10 Sleep reached and OnBreak paused",
  runSummaries.every((run) => run.sleepReached && run.onBreakPaused),
  runSummaries.map((run) => ({ run: run.run, sleepReached: run.sleepReached, onBreakPaused: run.onBreakPaused }))
);
record(
  "Sleep was never overwritten by repeated Idle snapshots",
  runSummaries.every((run) => !run.idleOverwrite)
);
record(
  "Sleep restored after user ear touch",
  runSummaries.every((run) => run.sleepRestored && run.runningResumed),
  runSummaries.map((run) => ({ run: run.run, sleepRestored: run.sleepRestored, runningResumed: run.runningResumed }))
);
record(
  "WakeUp consumed exactly once in all runs",
  runSummaries.every((run) => run.firstWakeupCount === 1 && run.finalWakeupCount === 1),
  runSummaries.map((run) => ({ run: run.run, first: run.firstWakeupCount, final: run.finalWakeupCount }))
);
record(
  "no residual sleepy/blink morph state",
  runSummaries.every((run) => run.noMorphResidue),
  runSummaries.map((run) => ({ run: run.run, residue: run.morphResidue }))
);
record(
  "fixed seed produced identical controller sequences",
  new Set(runSummaries.map((run) => run.signature)).size === 1
);
record(
  "disposed runs returned the live instance count",
  runSummaries.every((run) => run.startInstances + 1 === run.endInstances && run.disposedInstances === run.startInstances),
  runSummaries.map((run) => ({ run: run.run, start: run.startInstances, end: run.endInstances, disposed: run.disposedInstances }))
);

// 2. Scheduler lifecycle and idempotent start/dispose.
{
  const baseline = BehaviorScheduler.liveInstanceCount;
  const clock = new MockClock();
  const scheduler = new BehaviorScheduler({
    clock,
    random: new SeededRandom(77),
    config: BEHAVIOR_CONFIG
  });
  scheduler.start();
  scheduler.start();
  const oneInstance = BehaviorScheduler.liveInstanceCount === baseline + 1;
  const threeDeadlines = scheduler.getState().due.length === 3;

  const first = [];
  const second = [];
  scheduler.on((action, at) => first.push(`${action}@${at}`));
  scheduler.on((action, at) => second.push(`${action}@${at}`));
  for (let elapsed = 0; elapsed < 100_000; elapsed += 250) {
    clock.advance(250);
    scheduler.tick();
  }
  const subscribersAgree = JSON.stringify(first) === JSON.stringify(second);
  const noExtraSchedulerEvents = first.length === new Set(first).size;

  scheduler.dispose();
  const afterFirstDispose = BehaviorScheduler.liveInstanceCount;
  scheduler.dispose();
  const afterSecondDispose = BehaviorScheduler.liveInstanceCount;
  record(
    "scheduler creates one instance and start is idempotent",
    oneInstance && threeDeadlines,
    { oneInstance, threeDeadlines }
  );
  record(
    "duplicate subscribers observe the same single event stream",
    subscribersAgree && noExtraSchedulerEvents,
    { first: first.length, second: second.length, same: subscribersAgree }
  );
  record(
    "duplicate dispose is safe and decrements only once",
    afterFirstDispose === baseline && afterSecondDispose === baseline,
    { baseline, afterFirstDispose, afterSecondDispose }
  );
}

// 3. Thirty-minute mixed scenario.
{
  const startInstances = BehaviorScheduler.liveInstanceCount;
  const h = harness({ seed: 12345 });
  const marks = {
    sleep: 0,
    study: 0,
    rest: 0,
    dnd: 0,
    celebrate: 0,
    wake: 0
  };
  let current = snapshot();
  let dndMessageStart = 0;
  let restAutonomousStart = 0;
  let restAutonomousEnd = null;
  let studyInteractionAccepted = false;

  h.director.start();
  h.director.observe(current, true);
  for (let elapsed = 250; elapsed <= 30 * 60_000; elapsed += 250) {
    const second = elapsed / 1_000;
    if (elapsed % 2_000 === 0 && ![240, 540, 570, 720, 780, 900, 1_020, 1_200, 1_500, 1_560].includes(second)) {
      h.director.observe(current, true);
    }
    if (second === 240) {
      current = snapshot({
        scene: { scene: "study", stability: "stable_study", studyAllowed: true, studyApp: "vscode" },
        timer: { state: "running", roundId: "round-1" }
      });
      marks.study += 1;
      h.director.observe(current, true);
    } else if (second === 480) {
      const before = h.director.getTimeline().length;
      h.director.interaction({ type: "pet", region: "Head", screenX: 0, screenY: 0 });
      studyInteractionAccepted = h.director
        .getTimeline()
        .slice(before)
        .some((entry) => entry.accepted && entry.reason.startsWith("user:"));
    } else if (second === 540) {
      current = snapshot({
        scene: { scene: "study", stability: "stable_study", studyAllowed: true, studyApp: "vscode" },
        timer: { state: "break_due", roundId: "round-1" }
      });
      h.director.observe(current, true);
    } else if (second === 570) {
      current = snapshot({
        scene: { scene: "study", stability: "stable_study", studyAllowed: true, studyApp: "vscode" },
        timer: { state: "on_break", roundId: "round-1", breakRemainingMs: 240_000 }
      });
      h.director.observe(current, true);
      marks.rest += 1;
      marks.sleep += h.mode === "sleepy" ? 1 : 0;
      restAutonomousStart = h.actions.filter((action) => action.kind === "clip").length;
    } else if (second === 720) {
      h.director.interaction({ type: "tap", region: "RightEar", screenX: 0, screenY: 0 });
    } else if (second === 780) {
      restAutonomousEnd = h.actions.filter((action) => action.kind === "clip").length;
      current = snapshot({
        scene: { scene: "study", stability: "stable_study", studyAllowed: true, studyApp: "vscode" },
        timer: { state: "running", roundId: "round-2", completedSessions: 1 }
      });
      h.director.observe(current, true);
    } else if (second === 900) {
      current = snapshot({
        scene: { scene: "dnd", stability: "stable_other", fullscreen: true },
        timer: { state: "running", roundId: "round-2" }
      });
      h.director.observe(current, true);
      marks.dnd += 1;
      dndMessageStart = h.messages.length;
    } else if (second === 1_020) {
      const dndMessages = h.messages.length - dndMessageStart;
      record("DND window emitted no proactive message", dndMessages === 0, { dndMessages });
      current = snapshot({ timer: { state: "running", roundId: "round-2" } });
      h.director.observe(current, true);
    } else if (second === 1_200) {
      current = snapshot({
        scene: { scene: "study", stability: "stable_study", studyAllowed: true, studyApp: "vscode" },
        timer: { state: "running", roundId: "round-3", completedSessions: 1 }
      });
      h.director.observe(current, true);
    } else if (second === 1_500) {
      current = snapshot({
        timer: {
          state: "stopped",
          completedSessions: 2,
          lastRound: {
            roundId: "round-3",
            sessionId: "round-3-e3",
            focusElapsedMs: 45 * 60_000,
            endedBy: "finished",
            message: "finished"
          }
        }
      });
      h.director.observe(current, true);
      marks.celebrate += h.director
        .getTimeline()
        .filter((entry) => entry.kind === "Celebrate" && entry.accepted).length;
    } else if (second === 1_560) {
      current = snapshot({
        timer: {
          state: "stopped",
          completedSessions: 2,
          completedBreaks: 1,
          lastRound: {
            roundId: "round-3",
            sessionId: "round-3-e4",
            focusElapsedMs: 45 * 60_000,
            endedBy: "break_completed",
            message: "break completed"
          }
        }
      });
      h.director.observe(current, true);
      marks.wake += h.director
        .getTimeline()
        .filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
    }
    h.clock.advance(250);
    h.director.tick();
  }

  const clips = h.actions.filter((action) => action.kind === "clip");
  const autonomous = {
    Blink: clips.filter((action) => action.name === "Blink").length,
    EarWiggle: clips.filter((action) => action.name === "EarWiggle").length,
    Curious: h.director
      .getTimeline()
      .filter((entry) => entry.accepted && entry.kind === "Curious" && entry.reason.startsWith("autonomous:"))
      .length
  };
  const restAutonomous = (restAutonomousEnd ?? clips.length) - restAutonomousStart;
  const celebrateCount = h.director
    .getTimeline()
    .filter((entry) => entry.kind === "Celebrate" && entry.accepted).length;
  const wakeCount = h.director
    .getTimeline()
    .filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
  const messageKeys = h.messages.map((message) => message.eventKey);
  const uniqueMessageKeys = new Set(messageKeys);
  const due = h.director.getScheduler().getState().due;
  const queueHealthy = due.length === 3 && due.every((item) => item.nextAtMs === null || Number.isFinite(item.nextAtMs));
  const timelineBounded = h.director.getTimeline().length < 2_000;
  const endInstances = BehaviorScheduler.liveInstanceCount;
  h.director.dispose();

  record(
    "30-minute run exercised Idle/Study/Rest/DND",
    marks.study === 1 && marks.rest === 1 && marks.sleep === 1 && marks.dnd === 1,
    marks
  );
  record(
    "30-minute autonomous BLink/EarWiggle/Curious occurred",
    autonomous.Blink > 0 && autonomous.EarWiggle > 0 && autonomous.Curious > 0 && clips.length > 0,
    { autonomous, clips: clips.length }
  );
  record(
    "Rest paused autonomous clips",
    restAutonomous === 0,
    { restAutonomous, restAutonomousStart, totalClips: clips.length }
  );
  record("user interaction won during Study", studyInteractionAccepted);
  record(
    "study completion celebrated exactly once",
    celebrateCount === 1 && marks.celebrate >= 1,
    { celebrateCount, marks }
  );
  record(
    "break completion woke exactly once",
    wakeCount === 1 && marks.wake >= 1,
    { wakeCount, marks }
  );
  record(
    "message event keys remained unique",
    messageKeys.length === uniqueMessageKeys.size,
    { count: messageKeys.length, keys: messageKeys }
  );
  record(
    "scheduler queue remained bounded",
    queueHealthy && timelineBounded,
    { due, timeline: h.director.getTimeline().length }
  );
  record(
    "30-minute run disposed its only scheduler",
    endInstances === startInstances + 1 && BehaviorScheduler.liveInstanceCount === startInstances,
    { startInstances, endInstances, disposed: BehaviorScheduler.liveInstanceCount }
  );
}

const allPass = checks.every((check) => check.ok);
const report = {
  date: "2026-12-04",
  allPass,
  passed: checks.filter((check) => check.ok).length,
  total: checks.length,
  checks,
  sleepRuns: runSummaries
};
await writeFile(
  path.join(artifacts, "day5-final-stability.json"),
  JSON.stringify(report, null, 2)
);
console.log(allPass ? "DAY5_FINAL_STABILITY_OK" : "DAY5_FINAL_STABILITY_FAILED");
process.exitCode = allPass ? 0 : 1;
