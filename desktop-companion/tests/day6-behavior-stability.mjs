// Day 6 stability: sleep transitions, scheduler lifecycle, a 30-minute run.
//
// Deterministic by construction: every director gets a MockClock and a fixed
// seed, so a failure can be replayed exactly. The 30-minute run is simulated —
// no real timer is involved — and its timeline is written next to the report.
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { BehaviorDirector } from "../src/behavior/director.ts";
import { MockClock } from "../src/behavior/clock.ts";
import { BehaviorScheduler } from "../src/behavior/scheduler.ts";
import { SeededRandom } from "../src/behavior/random.ts";
import { BEHAVIOR_CONFIG } from "../src/behavior/config.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day6");
await mkdir(artifacts, { recursive: true });

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

function baseSnapshot(overrides = {}) {
  return {
    schemaVersion: 1,
    streamId: "day6-stability",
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

function harness({ seed = 4242, clock = new MockClock() } = {}) {
  let mode = "idle";
  const actions = [];
  const messages = [];
  const weights = { sleepy: 0, happy: 0, surprised: 0 };
  const director = new BehaviorDirector({
    clock,
    seed,
    controller: {
      getMode: () => mode,
      setMode: (next) => {
        mode = next;
        actions.push({ kind: "setMode", mode: next, at: clock.now() });
        weights.sleepy = next === "sleepy" ? 1 : 0;
        if (next !== "sleepy") weights.happy = 0;
      },
      playHappy: () => {
        weights.happy = 1;
        actions.push({ kind: "happy", at: clock.now() });
      },
      playSurprised: () => {
        weights.surprised = 1;
        actions.push({ kind: "surprised", at: clock.now() });
      },
      touchEar: (side, strength) => actions.push({ kind: "ear", side, strength, at: clock.now() }),
      debugPlayClip: (name) => {
        actions.push({ kind: "clip", name, at: clock.now() });
        return true;
      }
    },
    onMessage: (message) => messages.push(message)
  });
  return { director, clock, actions, messages, weights, get mode() { return mode; } };
}

function settle(actor, ms, step = 250) {
  for (let elapsed = 0; elapsed < ms; elapsed += step) {
    actor.clock.advance(step);
    actor.director.tick();
  }
}

// --- 1. Sleep / WakeUp / OnBreak, ten times --------------------------------
{
  const rounds = [];
  let stable = true;
  for (let run = 0; run < 10; run += 1) {
    const actor = harness();
    actor.director.start();
    actor.director.observe(baseSnapshot(), true);
    actor.clock.advance(1_000);

    actor.director.observe(
      baseSnapshot({
        scene: { scene: "rest", sessionState: "active" },
        timer: { state: "on_break", roundId: "round-1", canSkipBreak: true }
      }),
      true
    );
    // The on_break edge itself plays a short Happy; the posture follows when the
    // action lock expires.
    settle(actor, 2_000);
    const asleepMode = actor.mode;
    settle(actor, 3_000);
    const idleOverrode = actor.actions.some(
      (action) => action.kind === "setMode" && action.mode !== "sleepy" && action.at > 3_000
    );

    actor.director.observe(
      baseSnapshot({ timer: { state: "running", roundId: "round-2" } }),
      true
    );
    settle(actor, 2_000);
    const wokeUp = actor.actions.some((action) => action.kind === "ear" && action.side === "R");
    const residue = actor.weights.sleepy;
    const ok = asleepMode === "sleepy" && !idleOverrode && wokeUp && residue === 0;
    stable = stable && ok;
    rounds.push({ run, asleepMode, idleOverrode, wokeUp, residue, ok });
  }
  record("sleep_wake_up_10_runs_are_stable", stable, { runs: rounds.length, failed: rounds.filter((r) => !r.ok) });
}

// --- 2. SkipBreak: OnBreak -> Running resumes the scheduler ----------------
{
  const actor = harness();
  actor.director.start();
  actor.director.observe(baseSnapshot({ timer: { state: "running", roundId: "round-1" } }), true);
  actor.director.observe(
    baseSnapshot({ timer: { state: "on_break", roundId: "round-1", canSkipBreak: true } }),
    true
  );
  const pausedDuringBreak = actor.director.getScheduler().getState().paused;
  actor.director.observe(baseSnapshot({ timer: { state: "running", roundId: "round-2" } }), true);
  const resumed = !actor.director.getScheduler().getState().paused;
  settle(actor, 8_000);
  record("skip_break_returns_to_running_and_resumes", pausedDuringBreak && resumed && actor.mode === "idle", {
    pausedDuringBreak,
    resumed,
    mode: actor.mode
  });
}

// --- 3. Thirty simulated minutes ------------------------------------------
{
  const clock = new MockClock(1_000);
  const actor = harness({ clock, seed: 777 });
  actor.director.start();
  const start = clock.now();
  const end = start + 30 * 60_000;
  let tick = 0;
  let studyTicks = 0;
  let restTicks = 0;
  let dndTicks = 0;
  let completed = false;
  let breakDone = false;
  let sleepySeen = false;

  while (clock.now() < end) {
    clock.advance(250);
    tick += 1;
    const minute = (clock.now() - start) / 60_000;
    const rest = minute >= 10 && minute < 13;
    const dnd = minute >= 20 && minute < 22;
    const study = minute >= 3 && minute < 28;
    const timer = rest
      ? { state: "on_break", roundId: "round-rest", canSkipBreak: true }
      : study
        ? { state: "running", roundId: "round-study", focusElapsedMs: Math.round(minute * 60_000) }
        : { state: "stopped", roundId: null };
    if (!completed && minute >= 12.9) {
      timer.lastRound = {
        roundId: "round-a",
        sessionId: "session-a",
        focusElapsedMs: 45 * 60_000,
        endedBy: "finished",
        message: "本轮已结束"
      };
      timer.completedSessions = 1;
      completed = true;
    }
    if (!breakDone && minute >= 13.1) {
      timer.lastRound = {
        roundId: "round-a",
        sessionId: "session-a",
        focusElapsedMs: 45 * 60_000,
        endedBy: "break_completed",
        message: "休息完成，辛苦了"
      };
      timer.completedBreaks = 1;
      breakDone = true;
    }
    if (study) studyTicks += 1;
    if (rest) restTicks += 1;
    if (dnd) dndTicks += 1;
    actor.director.observe(
      baseSnapshot({
        scene: { scene: dnd ? "dnd" : rest ? "rest" : study ? "study" : "idle", fullscreen: dnd, sessionState: "active" },
        timer
      }),
      true
    );
    if (actor.mode === "sleepy") sleepySeen = true;
    if (tick % 40 === 0) actor.director.interaction({ type: "tap", region: "Head" });
    actor.director.tick();
  }

  const timeline = actor.director.getTimeline();
  const kinds = new Set(timeline.map((entry) => entry.kind));
  const celebrates = timeline.filter((entry) => entry.kind === "Celebrate" && entry.accepted).length;
  const wakeUps = timeline.filter((entry) => entry.kind === "WakeUp" && entry.accepted).length;
  const autonomous = timeline.filter((entry) => entry.reason.startsWith("autonomous:")).length;
  const schedulerState = actor.director.getScheduler().getState();
  // 30 minutes at the slowest blink interval is ~360; the study multiplier and
  // rest pauses only lower it. Anything above this is a burst, not a schedule.
  const burstFree = autonomous <= 500;
  const queueBounded = schedulerState.due.length === 3;
  const messagesDuringDnd = actor.messages.filter((message) => message.atMs >= start + 20 * 60_000 && message.atMs < start + 22 * 60_000);
  const ok =
    kinds.has("Study") &&
    kinds.has("Rest") &&
    sleepySeen &&
    celebrates === 1 &&
    wakeUps >= 1 &&
    burstFree &&
    queueBounded &&
    messagesDuringDnd.length === 0;

  await writeFile(
    path.join(artifacts, "behavior-timeline-day6.json"),
    JSON.stringify(
      {
        seed: 777,
        startMs: start,
        endMs: end,
        ticks: tick,
        studyTicks,
        restTicks,
        dndTicks,
        autonomousActions: autonomous,
        celebrates,
        wakeUps,
        scheduler: schedulerState,
        timeline
      },
      null,
      2
    )
  );
  record("thirty_minutes_no_pileup_and_events_consumed_once", ok, {
    ticks: tick,
    autonomous,
    celebrates,
    wakeUps,
    sleepySeen,
    messagesDuringDnd: messagesDuringDnd.length,
    queue: schedulerState.due
  });
}

// --- 4. Scheduler lifecycle: one instance, idempotent start, one action ----
{
  const before = BehaviorScheduler.liveInstanceCount;
  const clock = new MockClock();
  const scheduler = new BehaviorScheduler({
    clock,
    random: new SeededRandom(9),
    config: BEHAVIOR_CONFIG
  });
  const fired = [];
  const off = scheduler.on((action) => fired.push(action));
  scheduler.start();
  scheduler.start();
  clock.advance(10_000);
  scheduler.tick();
  scheduler.tick();
  // Re-subscribing the same callback would double the action; the director only
  // subscribes once in start(), and start() is guarded.
  const startTwice = fired.length;
  off();
  scheduler.dispose();
  const afterFirst = BehaviorScheduler.liveInstanceCount;
  scheduler.dispose();
  const afterSecond = BehaviorScheduler.liveInstanceCount;
  record(
    "scheduler_start_is_idempotent_and_dispose_releases_one_instance",
    startTwice === 1 && afterFirst === before && afterSecond === before,
    { startTwice, before, afterFirst, afterSecond }
  );
}

// --- 5. Remount does not duplicate the scheduler ---------------------------
{
  const before = BehaviorScheduler.liveInstanceCount;
  const first = harness();
  first.director.start();
  first.director.dispose();
  const second = harness();
  second.director.start();
  second.clock.advance(10_000);
  second.director.tick();
  const clips = second.actions.filter((action) => action.kind === "clip");
  const live = BehaviorScheduler.liveInstanceCount;
  second.director.dispose();
  // One director is live while the second runs; after both are disposed the
  // counter is back where it started.
  const liveAfter = BehaviorScheduler.liveInstanceCount;
  record("remount_keeps_one_scheduler_and_one_action", clips.length === 1 && live === before + 1 && liveAfter === before, {
    before,
    live,
    liveAfter,
    clips: clips.length
  });
}

// --- 6. A reload does not replay historical celebrations -------------------
{
  const historical = baseSnapshot({
    timer: {
      state: "stopped",
      lastRound: {
        roundId: "round-old",
        sessionId: "session-old",
        focusElapsedMs: 45 * 60_000,
        endedBy: "finished",
        message: "本轮已结束"
      }
    }
  });
  const actor = harness();
  actor.director.start();
  actor.director.observe(historical, true);
  settle(actor, 2_000);
  const celebrates = actor.actions.filter((action) => action.kind === "happy" || action.kind === "clip").length;
  const messages = actor.messages.length;
  record("page_reload_does_not_replay_history", celebrates === 0 && messages === 0, { celebrates, messages });
}

// --- 7. Tray pause suppresses events, resume does not replay them ----------
{
  const actor = harness();
  actor.director.start();
  actor.director.observe(baseSnapshot({ timer: { state: "running", roundId: "round-1" } }), true);
  actor.director.setCompanionPaused(true);
  const paused = actor.director.getScheduler().getState().paused;
  const completed = baseSnapshot({
    timer: {
      state: "stopped",
      lastRound: {
        roundId: "round-1",
        sessionId: "session-1",
        focusElapsedMs: 45 * 60_000,
        endedBy: "finished",
        message: "本轮已结束"
      }
    }
  });
  actor.director.observe(completed, true);
  const duringPause = actor.actions.filter((action) => action.kind === "happy").length;
  actor.director.setCompanionPaused(false);
  actor.director.observe(completed, true);
  settle(actor, 2_000);
  const afterResume = actor.actions.filter((action) => action.kind === "happy").length;
  record("pause_consumes_events_without_replaying_on_resume", paused && duringPause === 0 && afterResume === 0, {
    paused,
    duringPause,
    afterResume
  });
}

// --- 8. Sleep responds to a touch, and the posture restores ----------------
{
  const actor = harness();
  actor.director.start();
  actor.director.observe(baseSnapshot(), true);
  actor.director.observe(
    baseSnapshot({ scene: { scene: "rest" }, timer: { state: "on_break", roundId: "round-1" } }),
    true
  );
  settle(actor, 2_000);
  const asleep = actor.mode;
  actor.director.interaction({ type: "tap", region: "LeftEar" });
  const wokeFromTouch = actor.actions.some((action) => action.kind === "ear" && action.side === "L");
  settle(actor, 2_000);
  const restored = actor.mode;
  record("a_touch_reaches_a_sleeping_character", asleep === "sleepy" && wokeFromTouch && restored === "sleepy", {
    asleep,
    wokeFromTouch,
    restored
  });
}

const passed = checks.filter((check) => check.ok).length;
await writeFile(path.join(artifacts, "behavior-stability-day6.json"), JSON.stringify({ checks, passed, total: checks.length }, null, 2));
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
