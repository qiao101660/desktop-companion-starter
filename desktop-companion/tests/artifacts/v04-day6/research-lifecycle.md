# Day 6 lifecycle audit (read-only)

Scope: single instance, restart restore, sampler/service shutdown, Vue listener and
scheduler cleanup, SQLite durability, Tauri run-event hooks.

## Summary

| Area | Current state | Required change |
|---|---|---|
| Single instance | Missing | Add a Windows named mutex (preferred) or `tauri-plugin-single-instance`; second launch activates the first window and exits |
| Settings restore | Present | None |
| Completed-round restore | Present (SQLite + persisted serial) | Add exit checkpoint; add crash test |
| Unfinished-round restore | Missing | Decide explicitly; checkpoint active round or document loss |
| Window position restore | Missing | Persist outer position; restore on launch |
| ContextService stop | Implemented and idempotent | Call it from an app-exit hook |
| Lifecycle monitor stop | Implemented (`Drop` + `stop`) | Same exit hook |
| BehaviorScheduler stop | Present on Vue unmount | Add `pagehide` fallback; avoid double dispose |
| SQLite close | Implicit drop only | Checkpoint WAL on normal exit |
| Tauri exit handling | `app.run(\|_, _\| {})` | Handle `ExitRequested` / `Exit` / close-request and tray quit |

## 1. Single instance

`src-tauri/src/lib.rs:210-237` builds the app and creates `main` unconditionally.
There is no mutex, plugin, or `FindWindow` check in the repository. Two launches
therefore produce two windows, two samplers, two tray icons and two processes
writing the same SQLite file.

Recommended minimal fix: create a named mutex (`Local\UsagiDesktopCompanion-<identifier>`)
before `Builder::build`, using `CreateMutexW` + `GetLastError() == ERROR_ALREADY_EXISTS`.
Hold the handle for the process lifetime. On duplicate, find the existing window
by title/class and `ShowWindow`/`SetForegroundWindow`, then exit 0. This avoids a
new plugin dependency. If `tauri-plugin-single-instance` is available offline,
that is also acceptable, but it must be verified in `Cargo.lock`.

Evidence needed: launch twice, assert one `desktop-companion.exe`, one window,
`ServiceStats.live_samplers <= 1`, second process exit code 0.

## 2. Restart restore

**Settings.** `SettingsStore` writes `settings.json.tmp`, flushes, then renames
(`context/settings.rs:120-140`). `production()` loads it at startup
(`context/awareness.rs:236-242`). This is restart-safe.

**Completed rounds.** `StudyHistory` opens SQLite in WAL/NORMAL
(`context/history.rs:183-187`), inserts with `BEGIN IMMEDIATE ... COMMIT`
(`context/history.rs:206-255`), and the event serial is persisted before use
(`context/awareness.rs:351-366`). Today totals are recomputed from the DB on
every snapshot (`context/awareness.rs:790-810`). Completed rounds survive a
restart and a crash.

**Unfinished round.** The tracker lives only on the sampler thread. There is no
on-disk active-round record. A normal exit or crash loses `focus_elapsed_ms`,
`round_id`, `pause_reason`, `pending_reminder` and `RestartGate`. This is a real
gap against "程序异常退出后的学习数据恢复" if that phrase includes the active
round.

Two options:
1. Minimal and honest: on normal exit, end the active round through the existing
   tracker/repository path and mark the outcome; on crash, only completed rounds
   are recoverable. Document the limitation.
2. Full recovery: persist an `active_round.json` checkpoint (on round start,
   pause/resume/reminder changes, and at most every 30 s) containing round id,
   start wall time, effective focus, app id and restart gate. On launch, restore
   the timer into `StudyTracker` rather than reopening a round from zero.

Option 2 touches tracker construction and needs explicit tests for clock gaps;
Option 1 is much smaller and keeps `RestartGate` semantics unchanged. The Day 6
acceptance must state which was chosen.

**Window position.** Not persisted anywhere. Add `window-state.json` next to
settings, written on `WindowEvent::Moved` (debounced) and on exit, restored before
`builder.build()`. Clamp to the current monitor work area so a disconnected
monitor cannot place the pet off-screen.

## 3. ContextService and sampler thread

`ContextService::stop` (`context/service.rs:509-547`) does all of the following:

- atomically clears `running` and bumps `generation`;
- joins `sampler` (the loop sleeps in 20 ms slices, so join is prompt);
- stops `LifecycleMonitor`, which posts `WM_QUIT` and joins its thread
  (`context/lifecycle.rs:469-500`);
- clears the published snapshot and pending events.

`Drop` calls `stop`, and repeated `stop` is safe. `AwarenessState::stop`
(`context/awareness.rs:440-450`) takes the service out of its mutex and stops it.

**Gap:** `AwarenessState::stop` is only called when sensing is disabled via
`set_config` (`context/awareness.rs:585-595`). No app-exit or tray-quit hook
calls it. Process teardown currently relies on managed-state drop, which is not
ordered against WebView shutdown and gives no place to checkpoint SQLite.

Recommended: expose `stop_and_flush()` on `AwarenessState`:
1. `self.stop()`;
2. lock `inner.history` and run `PRAGMA wal_checkpoint(TRUNCATE)`;
3. mark shutdown complete.

Call it exactly once from the Tauri exit hook, guarded by an `AtomicBool`.

## 4. Vue listeners and BehaviorScheduler

- `App.vue:258-264` removes the resize listener, cancels the rAF loop, disposes
  the behavior director and clears the bubble timer in `onBeforeUnmount`.
- `useStudyPanel.ts:112-141` adds `pagehide`/`beforeunload` handlers and removes
  them in `onBeforeUnmount`; subscriptions are disposed through `disposers`.
- `AvatarStage.vue:61-64` disposes the Three.js scene on unmount.

**Gap:** `App.vue` has no `pagehide`/`beforeunload` fallback for the behavior
director. A WebView navigation/reload can destroy the document without running
Vue's `onBeforeUnmount`, leaving the scheduler instance counted until GC. Add a
single idempotent `disposeAll()` registered on mount for `pagehide` and
`beforeunload`, removed on unmount. `BehaviorDirector.dispose()` is already
idempotent (`scheduler.dispose()` checks `disposed`).

Test: 30 mount/unmount cycles, `BehaviorScheduler.liveInstanceCount` returns to
baseline and `getState().started === false`.

## 5. SQLite durability and close

- Writes are synchronous on the sampler thread, inside an immediate transaction.
  There is no separate writer thread; the "queue" is
  `StudyTracker::pending_rounds` (`context/tracker.rs:449-459`), and an entry is
  removed only after `record()` returns `Ok` (`context/awareness.rs:872-972`).
  This is the existing independent persistence queue and must be preserved.
- A failed write stays queued and is retried on the next tick. A duplicate is
  acknowledged because `INSERT OR IGNORE` means the row exists.
- WAL + `synchronous=NORMAL` means a committed row survives process death; an
  in-flight transaction rolls back.

**Gap:** no explicit WAL checkpoint or connection close on exit. Normal exit
should run `PRAGMA wal_checkpoint(TRUNCATE)` after the sampler stops. Do not open
a second connection to force this.

Crash semantics to test with a child process killed by `TerminateProcess`:
completed rows remain readable, `SUM(focus_duration_ms)` is unchanged, no
duplicate rows after relaunch, and the next serial is greater than every stored
session id suffix.

## 6. Tauri run events

`lib.rs:235` ends with `app.run(|_, _| {})`. Nothing handles
`RunEvent::ExitRequested`, `RunEvent::Exit`, or `WindowEvent::CloseRequested`.

Required behavior for Day 6:

| Event | Action |
|---|---|
| Window close request (X) | If tray mode is active, `api.prevent_close()` and hide the window; otherwise shut down |
| Tray "hide" | Hide window, keep sampler and scheduler alive |
| Tray "pause companion" | Emit an event to Vue and/or call `behavior` pause API; sampling for study may continue independently |
| Tray "quit" | Set `QUITTING=true`, stop awareness + checkpoint DB, then `app.exit(0)` |
| `ExitRequested` | If not `QUITTING` and tray is enabled, prevent exit; else run shutdown once |
| `Exit` | Run the same idempotent shutdown as a fallback |

Shutdown must be a single function, guarded by `AtomicBool`, because both
`ExitRequested` and `Exit` can fire and tray quit calls `app.exit` directly.

## 7. Tests to add

Rust integration / unit:

- named-mutex duplicate launch (spawn helper binary twice);
- 30x `start/stop` leaves `ServiceStats.live_samplers == 0` and
  `peak_samplers == 1`;
- `stop_and_flush` is idempotent and leaves a reopenable DB;
- child process killed after a completed round: totals and serial survive;
- window-state clamp for off-screen coordinates (pure function).

JS / native:

- two launches → one process/window; second exits;
- X hides to tray, tray show restores; real quit terminates the process;
- position survives restart and is clamped;
- pet 200×324 ↔ study 420×680 preserves full ears/face;
- click-through toggles and tray restores interactivity;
- drag release does not fire a tap gesture;
- Debug and Release exe both pass the same window/tray checks.

Environment-limited / likely NOT TESTED:

- clicking the real tray menu item through the Windows shell (can be simulated
  by invoking the same command path, but that is not a real mouse click);
- real monitor hot-unplug for position clamping.
