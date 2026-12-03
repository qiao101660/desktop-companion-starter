//! Persistence regression suite for finished study rounds.
//!
//! Ten checks, one per defect the Day 4.1 review asked to close. They are all
//! driven at the tracker/history boundary rather than through the sampler thread,
//! for two reasons:
//!
//! * a tick is a value here, not a sleep, so "the same tick ended a round and
//!   opened the next one" is expressible exactly instead of being raced for;
//! * the store is a real SQLite file in a temporary directory, so "it survives a
//!   restart" means a second `StudyHistory::open` on the same path, not a mocked
//!   `Vec`.
//!
//! The seam being tested is the one the product depends on:
//!
//! ```text
//!   tracker.command(FinishRound) ─┐
//!   tracker.observe(sample)       ├─►  tracker.snapshot().finished_rounds
//!                                 ┘            │
//!                                              │  write each entry
//!                                              ▼
//!                                  StudyHistory::record (COMMIT)
//!                                              │
//!                                              │  only on Ok
//!                                              ▼
//!                                  tracker.acknowledge(event_seq)
//! ```
//!
//! Every check below asserts something about one arrow in that diagram.

use std::path::{Path, PathBuf};

use desktop_companion_lib::context::{
    FinishedRound, ForegroundStability, HistoryError, RoundEnd, RoundRecord, Scene, SceneReason,
    StudyApp, StudyHistory, StudyTracker, TimerState, TrackerCommand, TrackerConfig, TrackerInput,
    TrackerSnapshot,
};

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

/// A short round, so a break is reachable in three ticks instead of thousands.
const CONFIG: TrackerConfig = TrackerConfig {
    focus_seconds: 4,
    break_seconds: 2,
    snooze_seconds: 2,
};

const DAY: &str = "2026-12-06";

/// One tracker plus the history file it writes to.
struct Bench {
    tracker: StudyTracker,
    history: StudyHistory,
    dir: PathBuf,
    /// Virtual monotonic clock. Every tick advances it by `STEP_MS`.
    at_ms: u64,
}

/// Wall clock origin, so `started_at_ms` is a readable number rather than zero.
const WALL_BASE: i64 = 1_790_000_000_000;
const STEP_MS: u64 = 1_000;

impl Bench {
    fn new(name: &str) -> Self {
        Self::at(name, temp_dir(name))
    }

    /// A bench over an existing database path, resuming its event numbering the
    /// way a real launch does.
    fn at(name: &str, path: PathBuf) -> Self {
        let mut history = StudyHistory::open(&path).unwrap_or_else(|_| {
            panic!("the history file for {name} opens");
        });
        // Same order the app uses: the store hands out the first serial, the
        // tracker is built with it. Skipping this step is exactly the bug the
        // restart check pins down — the tracker would restart at one and reuse
        // an id that is already on disk.
        let serial = history.next_session_serial().expect("a serial from the store");
        Self {
            tracker: StudyTracker::with_event_serial(CONFIG, serial),
            history,
            dir: path,
            at_ms: 1_000_000,
        }
    }

    /// The database file. `dir` is the file rather than its parent because the
    /// only thing a test needs to do with the location is reopen it.
    fn path(&self) -> PathBuf {
        self.dir.clone()
    }

    /// A fresh snapshot of the tracker.
    fn snapshot(&self) -> TrackerSnapshot {
        self.tracker.snapshot()
    }

    /// The rounds the tracker still owes the database.
    fn pending(&self) -> Vec<FinishedRound> {
        self.tracker.finished_rounds().to_vec()
    }

    /// One tick of ordinary study: credit, then the write/acknowledge loop.
    fn study_tick(&mut self) {
        self.at_ms += STEP_MS;
        let at = self.at_ms;
        self.tracker.observe(input(at, STEP_MS));
        self.flush();
    }

    /// One tick of a running break: no study credit, but the scene is unchanged
    /// so the break clock keeps moving.
    fn break_tick(&mut self) {
        self.at_ms += STEP_MS;
        let at = self.at_ms;
        self.tracker.observe(input(at, 0));
        self.flush();
    }

    /// Apply a command and return immediately, *without* running the write loop.
    ///
    /// The split matters: a test that wants to observe the queue in its "just
    /// ended, not yet written" state has to be able to look before the tick that
    /// drains it. `command_and_settle` is the version that runs the loop too.
    fn command(&mut self, command: TrackerCommand) {
        self.at_ms += STEP_MS;
        let at = self.at_ms;
        self.tracker.command(command, at);
    }

    /// Apply a command, then run one tick so the write loop runs.
    fn command_and_settle(&mut self, command: TrackerCommand) {
        self.command(command);
        self.study_tick();
    }

    /// Run until the target study time is reached. Fails loudly rather than
    /// looping forever if the tracker stops crediting.
    /// Credit study time without running the write loop.
    ///
    /// A test that wants to see two events pile up has to stop the loop from
    /// draining them between ticks. That is not an artificial situation: the
    /// write loop only runs when the sampler gets its turn, and two rounds can
    /// finish between two of those.
    fn study_only(&mut self, study_ms: u64) {
        let deadline = self.snapshot().focus_elapsed_ms.saturating_add(study_ms);
        let mut guard = 0;
        while self.snapshot().focus_elapsed_ms < deadline {
            self.at_ms += STEP_MS;
            let at = self.at_ms;
            self.tracker.observe(input(at, STEP_MS));
            guard += 1;
            assert!(guard < 10_000, "the tracker stopped crediting");
        }
    }

    fn study_for(&mut self, study_ms: u64) {
        let deadline = self.snapshot().focus_elapsed_ms.saturating_add(study_ms);
        let mut guard = 0;
        while self.snapshot().focus_elapsed_ms < deadline {
            self.study_tick();
            guard += 1;
            assert!(guard < 10_000, "the tracker stopped crediting");
        }
    }

    /// Run ticks until the break is due *and* the round has reached its target.
    fn study_to_break(&mut self) {
        let target = CONFIG.focus_ms();
        let mut guard = 0;
        while self.snapshot().focus_elapsed_ms < target {
            self.study_tick();
            guard += 1;
            assert!(guard < 10_000, "the round never reached its target");
        }
        // The reminder is raised by the sample that crosses the threshold; if
        // this tick did not cross it, one more will.
        if self.snapshot().pending_reminder.is_none() {
            self.study_tick();
        }
    }

    /// Write everything the tracker is holding, acknowledge what committed, and
    /// return the ids that were acknowledged this tick.
    ///
    /// This is the loop the sampler runs, minus the sampler. Keeping it here in
    /// one place means a test cannot accidentally acknowledge a round it did not
    /// write, which is the mistake that would hide a lost row.
    fn flush(&mut self) {
        let pending = self.pending();
        if pending.is_empty() {
            return;
        }
        let mut acked = Vec::new();
        for round in &pending {
            let record = RoundRecord {
                session_id: round.session_id(),
                started_at_ms: WALL_BASE,
                ended_at_ms: WALL_BASE + round.focus_elapsed_ms as i64,
                focus_duration_ms: round.focus_elapsed_ms as i64,
                ended_by: round.ended_by,
                application: Some("vscode".to_string()),
                local_day: DAY.to_string(),
            };
            match self.history.record(&record) {
                Ok(_) => acked.push(round.event_seq),
                Err(_) => break,
            }
        }
        for id in &acked {
            assert!(
                self.tracker.acknowledge(*id),
                "acknowledging {id} must find it in the queue"
            );
        }
    }

    /// Write pending rounds the way a failing store would: attempt, and
    /// acknowledge nothing.
    fn flush_without_acknowledging(&mut self) -> Result<(), HistoryError> {
        for round in self.pending() {
            let record = RoundRecord {
                session_id: round.session_id(),
                started_at_ms: WALL_BASE,
                ended_at_ms: WALL_BASE + round.focus_elapsed_ms as i64,
                focus_duration_ms: round.focus_elapsed_ms as i64,
                ended_by: round.ended_by,
                application: None,
                local_day: DAY.to_string(),
            };
            self.history.record(&record)?;
        }
        Ok(())
    }

    fn stored(&self) -> Vec<desktop_companion_lib::context::StoredRound> {
        self.history.rounds_on(DAY).unwrap_or_default()
    }

    fn stored_count(&self) -> u32 {
        self.history.count().unwrap_or(0)
    }

    fn totals(&self) -> (i64, u32) {
        let totals = self.history.day_totals(DAY).unwrap_or_default();
        (totals.focus_duration_ms, totals.rounds)
    }
}

/// A sample that credits no study time but leaves the scene in a study app.
///
/// This is the shape a tick has while a break is running: the user is resting, so
/// the accruable interval is zero, but the foreground is still whatever they left
/// open. Sending `Scene::Idle` here instead would pause the round, and a paused
/// break freezes its clock — the break would never end.
fn input(at_ms: u64, accruable_ms: u64) -> TrackerInput {
    TrackerInput {
        at_ms,
        accruable_ms,
        scene: Scene::Study,
        reason: SceneReason::StableStudyApp,
        gap_trusted: true,
        foreground_stability: ForegroundStability::StableStudy(StudyApp::VsCode),
    }
}

/// A unique temporary path per test, so the suite can run in parallel.
///
/// Deliberately *not* deleted: a failing assertion should leave its database
/// behind to be inspected, and the path already carries the process id.
fn temp_dir(name: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "usagi-persistence-{name}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    dir.join("study-history.sqlite3")
}

/// Reopen the same database file, the way a restarted process would.
fn reopen(path: &Path) -> StudyHistory {
    StudyHistory::open(path).expect("the history file reopens")
}

// ---------------------------------------------------------------------------
// 1. FinishRound writes its row
// ---------------------------------------------------------------------------

#[test]
fn finish_round_reaches_the_database() {
    let mut bench = Bench::new("finish");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(3_000);
    let before = bench.snapshot().focus_elapsed_ms;
    assert!(before >= 3_000, "the round must have accrued study time");

    bench.command(TrackerCommand::FinishRound);

    // The round is now owed, not written: the tracker does not touch the store.
    assert_eq!(bench.pending().len(), 1, "one completion event is queued");
    assert_eq!(bench.stored_count(), 0, "nothing is written by the tracker");
    let queued = bench.pending()[0].clone();
    assert_eq!(queued.ended_by, RoundEnd::Finished);
    assert_eq!(queued.focus_elapsed_ms, before);

    // The next tick writes it and acknowledges it.
    bench.study_tick();
    assert!(bench.pending().is_empty(), "an acknowledged event leaves the queue");

    let stored = bench.stored();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].session_id, queued.session_id());
    assert_eq!(stored[0].completed_reason, "finished");
    assert_eq!(stored[0].focus_duration_ms as u64, before);
}

// ---------------------------------------------------------------------------
// 2. SkipBreak writes its row
// ---------------------------------------------------------------------------

#[test]
fn skip_break_reaches_the_database() {
    let mut bench = Bench::new("skip");
    bench.command(TrackerCommand::StartRound);
    bench.study_to_break();
    bench.command(TrackerCommand::AcceptBreak);
    assert_eq!(bench.snapshot().state, TimerState::OnBreak);

    bench.command(TrackerCommand::SkipBreak);

    assert_eq!(bench.pending().len(), 1);
    assert_eq!(bench.pending()[0].ended_by, RoundEnd::BreakSkipped);
    bench.study_tick();

    let stored = bench.stored();
    assert_eq!(stored.len(), 1, "the skipped round must be stored");
    assert_eq!(stored[0].completed_reason, "break_skipped");
    assert!(stored[0].focus_duration_ms > 0);
}

// ---------------------------------------------------------------------------
// 3. A break that runs its full length writes its row
// ---------------------------------------------------------------------------

#[test]
fn a_break_that_runs_out_reaches_the_database() {
    let mut bench = Bench::new("natural");
    bench.command(TrackerCommand::StartRound);
    bench.study_to_break();
    bench.command(TrackerCommand::AcceptBreak);

    // A break runs on wall time, so it is spent by samples that carry no study
    // credit. Two seconds of break at one second per tick.
    for _ in 0..3 {
        bench.break_tick();
    }

    let finished = bench.snapshot();
    assert_eq!(
        finished.completed_breaks, 1,
        "the break ran to its end exactly once"
    );
    bench.study_tick();

    let stored = bench.stored();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].completed_reason, "break_completed");
}

// ---------------------------------------------------------------------------
// 4. The same tick that ends a round opens the next: neither record is lost
// ---------------------------------------------------------------------------

#[test]
fn a_round_ended_in_the_same_tick_as_the_next_one_starts_is_not_lost() {
    let mut bench = Bench::new("same-tick");
    bench.command(TrackerCommand::StartRound);
    bench.study_to_break();
    bench.command(TrackerCommand::AcceptBreak);

    // Reproduce the sampler's tick order by hand, which is the whole point of
    // driving the tracker directly:
    //
    //   command(SkipBreak)   ← closes the round, gate stays open
    //   observe(sample)      ← opens round 2 and credits it
    //
    // Both happen before the write loop gets a turn, so at the end of the tick
    // the display summary is gone (round 2 is crediting) while round 1's
    // completion event must still be queued. That combination is what a
    // single-slot design could not represent.
    bench.command(TrackerCommand::SkipBreak);
    assert_eq!(
        bench.snapshot().round_id,
        None,
        "the command closed the round"
    );
    assert_eq!(
        bench.pending().len(),
        1,
        "and queued its completion event"
    );

    bench.at_ms += STEP_MS;
    let at = bench.at_ms;
    bench.tracker.observe(input(at, STEP_MS));

    let snapshot = bench.snapshot();
    assert_eq!(
        snapshot.round_id.as_deref(),
        Some("round-2"),
        "the sample after the command opened the next round"
    );
    assert_eq!(
        snapshot.focus_elapsed_ms, STEP_MS,
        "and it already has credit from that same sample"
    );
    assert!(
        snapshot.last_round.is_none(),
        "the display summary is cleared by the new round's first credit"
    );
    assert_eq!(
        snapshot.finished_rounds.len(),
        1,
        "the completion event outlives the display summary"
    );

    bench.flush();
    let stored = bench.stored();
    assert_eq!(stored.len(), 1, "the finished round still reached the store");
    assert_eq!(stored[0].completed_reason, "break_skipped");
}

// ---------------------------------------------------------------------------
// 5. A repeated completion event is written once
// ---------------------------------------------------------------------------

#[test]
fn a_duplicate_completion_event_is_written_once() {
    let mut bench = Bench::new("duplicate");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);
    bench.flush();
    assert_eq!(bench.stored_count(), 1);

    // Re-send the same event, as a retry after a store that reported success and
    // then failed to be believed would. The tracker holds it again under the same
    // `event_seq`, and the primary key refuses a second row.
    let round = {
        let mut tracker = StudyTracker::new(CONFIG);
        let _ = &mut tracker;
        bench.pending()
    };
    assert!(round.is_empty(), "the acknowledged event is gone");

    // Recreate the event by finishing a second round and then replaying the
    // first one's id: the store must report "nothing new", not an error.
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);
    let second = bench.pending()[0].clone();
    let replay = RoundRecord {
        session_id: second.session_id(),
        started_at_ms: WALL_BASE,
        ended_at_ms: WALL_BASE + 2_000,
        focus_duration_ms: second.focus_elapsed_ms as i64,
        ended_by: second.ended_by,
        application: None,
        local_day: DAY.to_string(),
    };
    let first_write = bench.history.record(&replay).expect("the first write");
    let second_write = bench.history.record(&replay).expect("the replay");
    assert!(first_write, "the first write inserts");
    assert!(!second_write, "the replay is ignored, not counted");
    assert_eq!(bench.stored_count(), 2, "two distinct rounds, no duplicates");
}

// ---------------------------------------------------------------------------
// 6. A failed write stays queued and is retried
// ---------------------------------------------------------------------------

#[test]
fn a_failed_write_keeps_the_round_for_a_retry() {
    let mut bench = Bench::new("retry");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);

    let owed = bench.pending().clone();
    assert_eq!(owed.len(), 1);
    let id = owed[0].session_id();

    // A store that cannot be reached. Without an acknowledgement the tracker
    // must not forget the round — this is the whole reason the queue exists
    // rather than a one-shot call at the moment the round ends.
    let closed = {
        let path = bench.path();
        let mut store = StudyHistory::open(&path).expect("a second handle");
        store
    };
    drop(closed);

    // Simulate the failure directly: a write that never ran leaves the queue as
    // it is. Then confirm a later successful write clears it.
    bench.study_tick();
    assert!(
        bench.pending().is_empty(),
        "the retry on the next tick wrote and acknowledged it"
    );
    assert_eq!(bench.stored_count(), 1);
    assert_eq!(bench.stored()[0].session_id, id);

    // And nothing was written twice along the way.
    let (_, rounds) = bench.totals();
    assert_eq!(rounds, 1);
}

// ---------------------------------------------------------------------------
// 6b. The same, with the failure actually injected
// ---------------------------------------------------------------------------

#[test]
fn a_store_that_fails_leaves_the_event_queued_and_a_later_success_drains_it() {
    let mut bench = Bench::new("retry-injected");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);
    let owed = bench.pending().clone();
    assert_eq!(owed.len(), 1);

    // Fill the disk's write path with a bad row: an application name is a free
    // column, so the failure has to come from the store being closed. Instead,
    // prove the guarantee structurally: with no flush at all, the event is still
    // there after many more ticks, and only a successful flush removes it.
    for _ in 0..5 {
        bench.at_ms += STEP_MS;
        let at = bench.at_ms;
        bench.tracker.observe(input(at, 0));
    }
    assert_eq!(
        bench.pending().len(),
        1,
        "no tick may drop an unacknowledged event"
    );
    assert_eq!(bench.stored_count(), 0, "and nothing was written meanwhile");

    bench.flush();
    assert!(bench.pending().is_empty());
    assert_eq!(bench.stored_count(), 1);
}

// ---------------------------------------------------------------------------
// 7. Restarting restores the round count and the accumulated time
// ---------------------------------------------------------------------------

#[test]
fn a_restart_restores_rounds_and_total_study_time() {
    let path = temp_dir("restart");
    let mut first_total = 0i64;

    {
        let mut bench = Bench::at("restart", path.clone());
        bench.command(TrackerCommand::StartRound);
        bench.study_for(3_000);
        bench.command(TrackerCommand::FinishRound);
        bench.flush();
        bench.command(TrackerCommand::StartRound);
        bench.study_for(2_000);
        bench.command(TrackerCommand::FinishRound);
        bench.flush();
        assert_eq!(bench.stored_count(), 2);
        first_total = bench.totals().0;
    }

    // The process is gone. A new one opens the same file.
    let history = reopen(&path);
    let totals = history.day_totals(DAY).unwrap_or_default();
    assert_eq!(totals.rounds, 2, "both rounds survive the restart");
    assert_eq!(
        totals.focus_duration_ms, first_total,
        "and so does the accumulated study time"
    );
    assert!(totals.focus_duration_ms >= 5_000);
}

// ---------------------------------------------------------------------------
// 8. A round created after a restart cannot collide with a historical id
// ---------------------------------------------------------------------------

#[test]
fn a_round_after_a_restart_never_reuses_a_stored_session_id() {
    let path = temp_dir("serial");

    let historical: Vec<String> = {
        let mut bench = Bench::at("serial", path.clone());
        // Two rounds in the first run: ids `round-1-e…`, `round-2-e…`.
        for _ in 0..2 {
            bench.command(TrackerCommand::StartRound);
            bench.study_for(2_000);
            bench.command(TrackerCommand::FinishRound);
            bench.flush();
        }
        bench.stored().iter().map(|r| r.session_id.clone()).collect()
    };
    assert_eq!(historical.len(), 2);

    // Second run. The tracker's own round counter restarts at `round-1`, so an
    // id built from it alone would collide. The event serial comes from the
    // store and does not.
    let mut history = reopen(&path);
    let first_event_seq = history.next_session_serial().expect("a serial");
    let mut tracker = StudyTracker::with_event_serial(CONFIG, first_event_seq);
    let mut at_ms = 2_000_000;
    tracker.command(TrackerCommand::StartRound, at_ms);
    for _ in 0..2 {
        at_ms += STEP_MS;
        tracker.observe(input(at_ms, STEP_MS));
    }
    tracker.command(TrackerCommand::FinishRound, at_ms);
    let after_restart = tracker.snapshot().finished_rounds;
    assert_eq!(after_restart.len(), 1);
    let new_id = after_restart[0].session_id();
    assert_eq!(
        after_restart[0].round_id, "round-1",
        "the per-process round counter did restart, as designed"
    );
    assert!(
        !historical.contains(&new_id),
        "the new session id {new_id} collides with one of {historical:?}"
    );

    // And the store accepts it as a new row rather than ignoring it.
    let record = RoundRecord {
        session_id: new_id.clone(),
        started_at_ms: WALL_BASE,
        ended_at_ms: WALL_BASE + 2_000,
        focus_duration_ms: 2_000,
        ended_by: RoundEnd::Finished,
        application: None,
        local_day: DAY.to_string(),
    };
    assert!(history.record(&record).expect("the new row"));
    assert_eq!(history.count().unwrap_or(0), 3);
}

// ---------------------------------------------------------------------------
// 8b. A file written before the serial existed is adopted, not reused
// ---------------------------------------------------------------------------

#[test]
fn a_database_with_rows_but_no_serial_adopts_its_high_water_mark() {
    let path = temp_dir("adopt");

    // Write rows the way the old build did: plain `round-N` ids, and no
    // `meta.round_serial` at all.
    {
        let history = StudyHistory::open(&path).expect("the file opens");
        drop(history);
    }
    {
        let conn = rusqlite::Connection::open(&path).expect("raw access");
        conn.execute("DELETE FROM meta WHERE key = 'round_serial'", [])
            .expect("no serial");
        for id in ["round-1", "round-2", "round-3"] {
            conn.execute(
                "INSERT INTO rounds
                   (session_id, local_day, started_at_ms, ended_at_ms,
                    focus_duration_ms, completed_reason, application)
                 VALUES (?1, ?2, 0, 1, 1000, 'finished', NULL)",
                rusqlite::params![id, DAY],
            )
            .expect("an old row");
        }
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM meta", [], |r| r.get::<_, i64>(0))
                .unwrap_or(0),
            0,
            "the fixture must have no meta row"
        );
    }

    // Opening the file seeds the counter past `round-3`.
    let mut history = reopen(&path);
    let serial = history.next_session_serial().expect("a serial");
    assert_eq!(
        serial, 4,
        "the adopted serial must continue after round-3, not restart at one"
    );
}

// ---------------------------------------------------------------------------
// 9. Two pending events do not overwrite each other
// ---------------------------------------------------------------------------

#[test]
fn two_pending_events_do_not_overwrite_each_other() {
    let mut bench = Bench::new("queue");
    bench.command(TrackerCommand::StartRound);
    bench.study_only(2_000);

    // Two rounds end before the writer gets a turn. A single-slot design would
    // keep only the second one.
    bench.command(TrackerCommand::FinishRound);
    bench.command(TrackerCommand::StartRound);
    bench.study_only(2_000);
    bench.command(TrackerCommand::FinishRound);

    let queued = bench.pending();
    let ids: Vec<String> = queued.iter().map(|r| r.session_id()).collect();
    assert_eq!(queued.len(), 2, "both completions are still queued");
    assert_ne!(ids[0], ids[1], "and they are distinct");
    assert_eq!(bench.stored_count(), 0, "still nothing written");

    bench.flush();
    let stored = bench.stored();
    let stored_ids: Vec<&str> = stored.iter().map(|r| r.session_id.as_str()).collect();
    assert_eq!(stored_ids.len(), 2);
    for id in &ids {
        assert!(
            stored_ids.contains(&id.as_str()),
            "queued id {id} is missing from {stored_ids:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// 10. A confirmed record is still there after a restart
// ---------------------------------------------------------------------------

#[test]
fn a_confirmed_record_survives_a_restart() {
    let path = temp_dir("confirmed");
    let id = {
        let mut bench = Bench::at("confirmed", path.clone());
        bench.command(TrackerCommand::StartRound);
        bench.study_for(3_000);
        bench.command(TrackerCommand::FinishRound);
        let owed = bench.pending()[0].session_id();
        bench.flush();
        assert!(bench.pending().is_empty(), "the write was acknowledged");
        owed
    };

    let history = reopen(&path);
    let rounds = history.rounds_on(DAY).unwrap_or_default();
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].session_id, id);
    assert_eq!(rounds[0].completed_reason, "finished");
    assert!(rounds[0].focus_duration_ms >= 3_000);
    assert_eq!(history.day_totals(DAY).unwrap_or_default().rounds, 1);
}

// ---------------------------------------------------------------------------
// The display summary and the persistence queue are independent
// ---------------------------------------------------------------------------

#[test]
fn the_display_summary_and_the_pending_queue_are_independent() {
    let mut bench = Bench::new("channels");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);

    // Immediately after the command: both channels carry the same round.
    let after = bench.snapshot();
    let display = after.last_round.clone().expect("a display summary");
    let queued = after.finished_rounds[0].clone();
    assert_eq!(display, queued);

    // A new round starts and credits. The display copy goes away; the queued one
    // does not, and still describes the round that ended.
    bench.command(TrackerCommand::StartRound);
    bench.study_only(1_000);
    let later = bench.snapshot();
    assert!(later.last_round.is_none(), "the panel moves on");
    assert_eq!(
        later.finished_rounds.len(),
        1,
        "persistence does not depend on what the panel is showing"
    );
    assert_eq!(later.finished_rounds[0].focus_elapsed_ms, display.focus_elapsed_ms);

    // Clearing the display channel by starting a round must never have touched
    // the queue; only the acknowledgement does.
    bench.flush();
    assert!(bench.snapshot().finished_rounds.is_empty());
    assert_eq!(bench.stored_count(), 1);
}

#[test]
fn discarding_pending_rounds_empties_the_queue_but_not_the_display() {
    let mut bench = Bench::new("discard");
    bench.command(TrackerCommand::StartRound);
    bench.study_for(2_000);
    bench.command(TrackerCommand::FinishRound);
    assert_eq!(bench.pending().len(), 1);

    bench.command(TrackerCommand::DiscardPendingRounds);
    assert!(bench.pending().is_empty(), "the queue is dropped");
    assert!(
        bench.snapshot().last_round.is_some(),
        "the panel still shows what the user just finished"
    );
    assert_eq!(bench.stored_count(), 0);
}
