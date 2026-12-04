import assert from "node:assert/strict";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { BehaviorDirector } from "../src/behavior/director.ts";
import { MockClock } from "../src/behavior/clock.ts";
import { BehaviorScheduler } from "../src/behavior/scheduler.ts";
import { SeededRandom } from "../src/behavior/random.ts";
import { BEHAVIOR_CONFIG } from "../src/behavior/config.ts";
import { ProactiveMessenger } from "../src/behavior/messages.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day5");
await mkdir(artifacts, { recursive: true });

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${JSON.stringify(detail)})` : ""}`);
}

function snapshot(overrides = {}) {
  return {
    schemaVersion: 1,
    streamId: "test-stream",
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

function makeDirector({ clock, messages = [], controllerActions = [] } = {}) {
  const usedClock = clock ?? new MockClock();
  const director = new BehaviorDirector({
    clock: usedClock,
    seed: 12345,
    controller: {
      getMode: () => controllerActions.mode ?? "idle",
      setMode: (mode) => controllerActions.push({ kind: "set", mode }),
      playHappy: () => controllerActions.push({ kind: "happy" }),
      playSurprised: () => controllerActions.push({ kind: "surprised" }),
      touchEar: (side, strength) => controllerActions.push({ kind: "ear", side, strength }),
      debugPlayClip: (name) => {
        controllerActions.push({ kind: "clip", name });
        return true;
      }
    },
    onMessage: (message) => messages.push(message)
  });
  return { director, clock: usedClock, controllerActions, messages };
}

// 1–2. Idle autonomous blink and ear wiggle.
{
  const { director, clock, controllerActions } = makeDirector();
  director.start();
  director.observe(snapshot(), true);
  for (let at = 0; at <= 91_000; at += 250) {
    clock.advance(250);
    director.tick();
  }
  record("idle autonomous blink", controllerActions.some((action) => action.kind === "clip" && action.name === "Blink"));
  record("idle autonomous ear wiggle", controllerActions.some((action) => action.kind === "clip" && action.name === "EarWiggle"));
}

// 3. Study reduces autonomous frequency.
{
  const collect = (study) => {
    const clock = new MockClock();
    const scheduler = new BehaviorScheduler({
      clock,
      random: new SeededRandom(1),
      config: BEHAVIOR_CONFIG
    });
    scheduler.start();
    scheduler.setStudyMode(study);
    const seen = [];
    scheduler.on((action) => seen.push(action));
    for (let at = 250; at <= 180_000; at += 250) {
      clock.advance(250);
      scheduler.tick();
    }
    return seen;
  };
  const idleCount = collect(false).length;
  const studyCount = collect(true).length;
  record("study reduces action frequency", studyCount < idleCount, { idleCount, studyCount });
}

// 4–5. Rest -> Sleep, return -> WakeUp.
{
  const rest = makeDirector();
  rest.director.start();
  rest.director.observe(snapshot({ timer: { state: "break_due" } }), true);
  rest.director.observe(snapshot({ timer: { state: "on_break" } }), true);
  record(
    "rest enters sleep and pauses idle scheduling",
    rest.controllerActions.at(-1)?.mode === "sleepy" && rest.director.getScheduler().isPaused(),
    { actions: rest.controllerActions, scheduler: rest.director.getScheduler().getState() }
  );
  rest.director.observe(
    snapshot({ timer: { state: "running", roundId: "round-2" } }),
    true
  );
  record(
    "on break to running resumes idle scheduling",
    !rest.director.getScheduler().isPaused(),
    rest.director.getScheduler().getState()
  );

  const wakeDirector = makeDirector();
  wakeDirector.director.observe(snapshot({ scene: { scene: "rest" }, timer: { state: "on_break" } }), true);
  wakeDirector.director.observe(snapshot(), true);
  record("return triggers wake up", wakeDirector.controllerActions.some((action) => action.kind === "set" && action.mode === "idle"));
}

// 6–7. Study and break complete once, including reload history.
{
  const lastRound = {
    roundId: "round-1",
    sessionId: "round-1-e1",
    focusElapsedMs: 45_000,
    endedBy: "finished",
    message: "finished"
  };
  const first = makeDirector();
  first.director.observe(snapshot(), true);
  first.director.observe(snapshot({ timer: { lastRound } }), true);
  first.director.observe(snapshot({ timer: { lastRound } }), true);
  const celebrateCount = first.director.getTimeline()
    .filter((entry) => entry.kind === "Celebrate" && entry.accepted).length;
  record("study completion celebrates once", celebrateCount === 1, { celebrateCount });

  const reload = makeDirector();
  reload.director.observe(snapshot({
    timer: {
      lastRound: {
        ...lastRound,
        endedBy: "break_completed",
        message: "break completed"
      },
      completedSessions: 1
    }
  }), true);
  reload.director.observe(snapshot({
    timer: {
      lastRound: {
        ...lastRound,
        endedBy: "break_completed",
        message: "break completed"
      },
      completedSessions: 1
    }
  }), true);
  const reloadCelebrate = reload.director.getTimeline()
    .filter((entry) => entry.kind === "Celebrate" && entry.accepted).length;
  const reloadWake = reload.director.getTimeline()
    .filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
  record("reload does not replay history", reloadCelebrate === 0 && reloadWake === 0, { reloadCelebrate, reloadWake });

  const singleBreak = makeDirector();
  singleBreak.director.observe(snapshot(), true);
  singleBreak.director.observe(snapshot({
    timer: {
      lastRound: { ...lastRound, endedBy: "break_completed", message: "break" },
      completedBreaks: 1
    }
  }), true);
  singleBreak.director.observe(snapshot({
    timer: {
      lastRound: { ...lastRound, endedBy: "break_completed", message: "break" },
      completedBreaks: 1
    }
  }), true);
  const wakeCount = singleBreak.director.getTimeline()
    .filter((entry) => entry.kind === "WakeUp" && entry.reason.includes("breakCompleted")).length;
  record("break complete wakes once", wakeCount === 1, { wakeCount });
}

// 8. DND suppresses proactive messages.
{
  const { director, messages } = makeDirector();
  director.observe(snapshot({
    scene: { scene: "rest", fullscreen: false },
    timer: { state: "on_break" }
  }), true);
  director.observe(snapshot({
    scene: { scene: "idle", fullscreen: true },
    timer: { state: "running" }
  }), true);
  record("DND blocks proactive messages", messages.length === 0, messages);
}

// 9–12. Interaction priority, Happy protection, sleep touch, restore.
{
  const priority = makeDirector();
  priority.director.observe(snapshot(), true);
  priority.director.autonomousAction("Blink", 1000);
  priority.director.interaction({ type: "tap", region: "Head", durationMs: 20, strokes: 0, source: "pointer" });
  record("user interrupts low priority", priority.director.getTimeline().at(-1)?.kind === "Happy");

  const protectedHappy = makeDirector();
  protectedHappy.director.observe(snapshot(), true);
  protectedHappy.clock.advance(50);
  protectedHappy.director.interaction({ type: "tap", region: "Head", durationMs: 20, strokes: 0, source: "pointer" });
  protectedHappy.director.observe(snapshot(), true);
  const happyEntries = protectedHappy.director.getTimeline().filter((entry) => entry.kind === "Happy" && entry.accepted);
  record("happy not overwritten by idle", happyEntries.length === 1, happyEntries.length);

  const sleepingTouch = makeDirector();
  sleepingTouch.director.observe(snapshot({ scene: { scene: "rest" }, timer: { state: "on_break" } }), true);
  sleepingTouch.director.interaction({ type: "tap", region: "LeftEar", durationMs: 30, strokes: 0, source: "pointer" });
  record("sleep responds to user touch", sleepingTouch.controllerActions.some((action) => action.kind === "set" && action.mode === "idle"), sleepingTouch.controllerActions);

  const restore = makeDirector();
  restore.director.observe(snapshot(), true);
  restore.clock.advance(10_000);
  restore.director.interaction({ type: "doubleTap", region: "Head", durationMs: 30, strokes: 0, source: "pointer" });
  const before = restore.controllerActions.length;
  restore.clock.advance(901);
  restore.director.tick();
  record(
    "action restores after completion",
    restore.director.getTimeline().some((entry) => entry.reason === "restore:idle"),
    restore.director.getTimeline().filter((entry) => entry.reason.startsWith("restore:"))
  );
}

// 13. 30 minutes cannot accumulate bursts.
{
  const clock = new MockClock();
  const scheduler = new BehaviorScheduler({ clock, random: new SeededRandom(9), config: BEHAVIOR_CONFIG });
  scheduler.start();
  const seen = [];
  scheduler.on((action) => seen.push(action));
  for (let index = 0; index < 7_200; index += 1) {
    clock.advance(250);
    scheduler.tick();
  }
  const allowed = { Blink: 600, EarWiggle: 90, Curious: 40 };
  const counts = seen.reduce((all, action) => {
    all[action] = (all[action] ?? 0) + 1;
    return all;
  }, {});
  record("30 minutes without action backlog", Object.entries(counts).every(([action, count]) => count <= allowed[action] ?? 1), counts);
}

// 14. Remount is represented as one scheduler instance in the page adapter.
{
  const before = BehaviorScheduler.liveInstanceCount;
  const scheduler = new BehaviorScheduler({ clock: new MockClock(), random: new SeededRandom(2), config: BEHAVIOR_CONFIG });
  scheduler.start();
  scheduler.dispose();
  const after = BehaviorScheduler.liveInstanceCount;
  record("scheduler safety disposal", before === after, { before, after });
}

// 15. MockClock + seed reproducibility.
{
  const run = () => {
    const clock = new MockClock();
    const scheduler = new BehaviorScheduler({ clock, random: new SeededRandom(99), config: BEHAVIOR_CONFIG });
    scheduler.start();
    const seen = [];
    scheduler.on((action, at) => seen.push({ action, at }));
    for (let step = 0; step < 1_000; step += 1) {
      clock.advance(100);
      scheduler.tick();
    }
    return scheduler.getState().due.map((item) => `[${item.action}:${item.nextAtMs}]`).join("");
  };
  const first = run();
  const second = run();
  record("MockClock and fixed seed repeatable", first === second, first);
}

// 16. Manual sleepy mode keeps its posture after a transient action.
{
  const { director, clock, controllerActions } = makeDirector();
  director.start();
  director.observe(snapshot(), true);
  director.setExternalMode("sleepy");
  director.autonomousAction("Blink", 180);
  clock.advance(250);
  director.tick();
  const lastMode = [...controllerActions].reverse().find((action) => action.kind === "set")?.mode;
  record("external sleepy restores after action", lastMode === "sleepy", controllerActions);
}

// 17. A long pause does not release every overdue action at once.
{
  const clock = new MockClock();
  const scheduler = new BehaviorScheduler({
    clock,
    random: new SeededRandom(7),
    config: BEHAVIOR_CONFIG
  });
  scheduler.start();
  const seen = [];
  scheduler.on((action) => seen.push(action));
  clock.advance(30 * 60_000);
  scheduler.tick();
  scheduler.tick();
  record("overdue autonomous actions are coalesced", seen.length === 1, seen);
  scheduler.dispose();
}

// 18. Proactive messages are idempotent by event key.
{
  const messenger = new ProactiveMessenger({
    clock: new MockClock(),
    cooldowns: BEHAVIOR_CONFIG.messages
  });
  const input = {
    kind: "studyCompleted",
    eventKey: "study:round-1-e1",
    enabled: true,
    dnd: false
  };
  const first = messenger.offer(input);
  const second = messenger.offer(input);
  record("proactive message event is sent once", Boolean(first) && second === null);
}

// 19. Autonomous Curious reaches the avatar instead of being dropped.
{
  const { director, controllerActions } = makeDirector();
  director.start();
  director.observe(snapshot(), true);
  director.autonomousAction("Curious", 1_200);
  record(
    "autonomous curious reaches the avatar",
    controllerActions.some((action) => action.kind === "ear"),
    controllerActions
  );
  director.dispose();
}

// 20. Repeated OnBreak snapshots never resume the scheduler before the break ends.
{
  const { director, clock, controllerActions } = makeDirector();
  director.start();
  director.observe(snapshot(), true);
  director.observe(snapshot({ timer: { state: "break_due", roundId: "round-1" } }), true);
  director.observe(snapshot({ timer: { state: "on_break", roundId: "round-1" } }), true);
  const before = controllerActions.length;
  let pausedThroughout = true;
  for (let index = 0; index < 120; index += 1) {
    clock.advance(250);
    director.observe(snapshot({ timer: { state: "on_break", roundId: "round-1" } }), true);
    director.tick();
    pausedThroughout &&= director.getScheduler().isPaused();
  }
  const autonomousDuringBreak = controllerActions
    .slice(before)
    .filter((action) => action.kind === "clip" || action.kind === "ear").length;
  record(
    "repeated on_break snapshots keep the scheduler paused",
    pausedThroughout && autonomousDuringBreak === 0,
    { pausedThroughout, autonomousDuringBreak }
  );
  director.dispose();
}

const allPass = checks.every((check) => check.ok);
const report = {
  date: "2026-12-04",
  allPass,
  passed: checks.filter((check) => check.ok).length,
  total: checks.length,
  checks
};
await writeFile(path.join(artifacts, "behavior-regression.json"), JSON.stringify(report, null, 2));
await writeFile(path.join(artifacts, "behavior-timeline.json"), JSON.stringify(checks, null, 2));
console.log(allPass ? "BEHAVIOR_REGRESSION_OK" : "BEHAVIOR_REGRESSION_FAILED");
process.exitCode = allPass ? 0 : 1;
